//! The filesystem Integrator (§4, §5.1, §17): everything about carrying
//! out a request against the local filesystem.
//!
//! Named for what it acts on, not for a program (§4.1, this crate's own
//! task brief) — it is not paired with any one Adapter or Provider; it
//! serves whichever request kind names a filesystem operation, today
//! `delete-file`, from whichever capability produces one.
//!
//! Holds no connection and spawns no process, unlike `manifold-integrator-git`'s
//! own `gix` dependency: the filesystem is the operating system rather
//! than an external program (§5.1), so this Integrator performs syscalls
//! directly through `std::fs`. No external crates — `std::fs` already
//! has what deleting a file needs.

use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, mpsc};
use std::time::Duration;

use manifold_integrator::Integrator;
use manifold_protocols::{
    CopyFileRequest, DeleteFileRequest, FilesystemEntry, FilesystemSnapshotReadRequest,
    PathsExistRequest,
};
use manifold_vocab::{
    InvocationRequest, Outcome, PremiseRequest, RequestKind, SourceRequest, SourceResponse,
    Unavailable,
};

pub struct FilesystemIntegrator {
    snapshots: Mutex<HashMap<PathBuf, FilesystemSnapshot>>,
}

struct FilesystemSnapshot {
    entries: Vec<FilesystemEntry>,
    batches: mpsc::Receiver<Vec<FilesystemEntry>>,
}

impl Default for FilesystemIntegrator {
    fn default() -> Self {
        Self {
            snapshots: Mutex::new(HashMap::new()),
        }
    }
}

impl Integrator for FilesystemIntegrator {
    fn serves(&self) -> Vec<RequestKind> {
        vec![
            RequestKind("delete-file".into()),
            RequestKind("copy-file".into()),
            RequestKind("filesystem-snapshot-read".into()),
        ]
    }

    fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        let Some(request) = request
            .payload
            .downcast_ref::<FilesystemSnapshotReadRequest>()
        else {
            return Err(Unavailable::Failed);
        };
        let mut snapshots = self.snapshots.lock().map_err(|_| Unavailable::Failed)?;
        let snapshot = snapshots
            .entry(request.root.clone())
            .or_insert_with(|| FilesystemSnapshot::start(request.root.clone()));
        // A non-live query gets no completion event to cause a second search.
        // Its first read therefore receives one bounded worker batch; later
        // reads only drain what is already available.
        if snapshot.entries.is_empty()
            && let Ok(batch) = snapshot.batches.recv()
        {
            snapshot.entries.extend(batch);
        }
        while let Ok(batch) = snapshot.batches.try_recv() {
            snapshot.entries.extend(batch);
        }
        Ok(SourceResponse {
            payload: Box::new(
                snapshot
                    .entries
                    .iter()
                    .filter(|entry| !request.exclusion.excludes(entry))
                    .cloned()
                    .collect::<Vec<_>>(),
            ),
        })
    }

    fn invoke(&self, request: &InvocationRequest) -> Result<Outcome, Unavailable> {
        if let Some(request) = request.payload.downcast_ref::<DeleteFileRequest>() {
            return delete_file(&request.path);
        }
        if let Some(request) = request.payload.downcast_ref::<CopyFileRequest>() {
            return copy_file(&request.from, &request.to);
        }
        Err(Unavailable::Failed)
    }

    fn probes(&self) -> Vec<RequestKind> {
        vec![RequestKind("paths-exist".into())]
    }

    fn probe(&self, request: &PremiseRequest) -> Result<bool, Unavailable> {
        let Some(request) = request.payload.downcast_ref::<PathsExistRequest>() else {
            return Err(Unavailable::Failed);
        };
        Ok(request
            .paths
            .iter()
            .all(|path| std::fs::symlink_metadata(path).is_ok()))
    }

    /// The state behind an existence premise can change between the action
    /// Layer and confirmation, so a cached answer must never mask §6.1's
    /// second checkpoint.
    fn probe_freshness(&self, _kind: RequestKind) -> Duration {
        Duration::ZERO
    }
}

/// Reads every accessible descendant without following links. Ignore files and
/// visibility policy are intentionally disabled: this reports filesystem facts
/// for a Provider to judge, rather than deciding what a person should see.
struct SnapshotBatch {
    sender: mpsc::SyncSender<Vec<FilesystemEntry>>,
    entries: Vec<FilesystemEntry>,
}

impl SnapshotBatch {
    fn push(&mut self, entry: FilesystemEntry) -> bool {
        self.entries.push(entry);
        self.entries.len() < 256 || self.flush()
    }

    fn flush(&mut self) -> bool {
        !self.entries.is_empty() && self.sender.send(std::mem::take(&mut self.entries)).is_ok()
    }
}

impl Drop for SnapshotBatch {
    fn drop(&mut self) {
        let _ = self.flush();
    }
}

impl FilesystemSnapshot {
    fn start(root: PathBuf) -> Self {
        let (sender, receiver) = mpsc::sync_channel(8);
        std::thread::Builder::new()
            .name("manifold-filesystem-snapshot".to_string())
            .spawn(move || collect_snapshot(root, sender))
            .expect("filesystem snapshot worker must start");
        Self {
            entries: Vec::new(),
            batches: receiver,
        }
    }
}

fn collect_snapshot(root: PathBuf, sender: mpsc::SyncSender<Vec<FilesystemEntry>>) {
    let mut builder = ignore::WalkBuilder::new(root);
    builder
        .follow_links(false)
        .hidden(false)
        .git_ignore(false)
        .git_global(false)
        .git_exclude(false)
        .ignore(false)
        .parents(false);
    builder.build_parallel().run(|| {
        let mut entries = SnapshotBatch {
            sender: sender.clone(),
            entries: Vec::with_capacity(256),
        };
        Box::new(move |entry| {
            let Ok(entry) = entry else {
                return ignore::WalkState::Continue;
            };
            if entry.depth() == 0 {
                return ignore::WalkState::Continue;
            }
            let Ok(metadata) = entry.metadata() else {
                return ignore::WalkState::Continue;
            };
            if entries.push(FilesystemEntry {
                path: entry.into_path(),
                is_directory: metadata.is_dir(),
            }) {
                ignore::WalkState::Continue
            } else {
                ignore::WalkState::Quit
            }
        })
    });
}

/// Deletes the file at `path` (§17). Files only — a directory delete is
/// recursive and needs confirmation of a different shape (§11.4), so it
/// is reported not applicable rather than performed.
///
/// **Unguarded.** Delete requires confirmation (§11.3, §11.4), and
/// confirmation does not exist yet — no Layer, no Core mechanism, and
/// none of `FileAdapter`'s actions declare the requirement, because
/// there is nothing for that declaration to resolve against. Until
/// §11.4 lands and `FileAdapter`'s delete action grows a confirmation
/// requirement, a request that reaches this function performs
/// immediately. This is the attachment point for that requirement, not
/// a decision that it is unneeded.
///
/// Checked with `symlink_metadata` rather than `metadata`, so a symlink
/// is deleted as the file-like path entry it is — `unlink` on a symlink
/// removes the link itself, never the target, and a symlink pointing at
/// a directory must not be misread as one.
///
/// §11.5's closed set, and only the reasons a filesystem operation can
/// actually produce: `NotFound` is the premise no longer holding — the
/// file vanished between offer and invocation (§6.1's second checkpoint,
/// which this action has no declared premise to attach to yet; see
/// `FileAdapter`'s own comment on its delete action) — reported as
/// `Unavailable::NotApplicable`, the same reason a premise that never
/// held would produce. `PermissionDenied` and anything else the
/// operating system reports (a full disk among them, though unlink
/// itself rarely meets one) are genuine failures, reported as
/// `Unavailable::Failed`. Never `NotInstalled` or `NotRunning` — those
/// describe an external program's absence, and the filesystem is never
/// absent in that sense (§5.1).
///
/// On success, reports `Outcome::SubjectGone` (§11's last paragraph,
/// §5.13) — not `Outcome::Succeeded`: the whole point of a delete is that
/// `path` no longer names anything, and this is the one place that fact
/// is known first-hand, from the same `remove_file` call that just made
/// it true. Core reads this to pop whichever Layer's fixed subject was
/// this path; this function has no notion of a Layer to pop one itself.
fn delete_file(path: &Path) -> Result<Outcome, Unavailable> {
    let metadata = match std::fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(err) if err.kind() == ErrorKind::NotFound => return Err(Unavailable::NotApplicable),
        Err(_) => return Err(Unavailable::Failed),
    };

    if metadata.is_dir() {
        return Err(Unavailable::NotApplicable);
    }

    match std::fs::remove_file(path) {
        Ok(()) => Ok(Outcome::SubjectGone),
        Err(err) if err.kind() == ErrorKind::NotFound => Err(Unavailable::NotApplicable),
        Err(_) => Err(Unavailable::Failed),
    }
}

/// Copies the file at `from` to `to` (§11.3's argument-resolution task).
/// Files only, the same restriction `delete_file` already carries and for
/// the same reason: a directory copy is recursive, a different operation
/// with different failure modes, so it is reported not applicable rather
/// than attempted.
///
/// Checked with `symlink_metadata`, the same reason `delete_file` is: a
/// symlink is copied as the file-like path entry it is, never followed
/// and misread as whatever it points at.
///
/// §11.5's closed set: `NotFound` is the premise no longer holding — the
/// source vanished between offer and invocation — reported as
/// `Unavailable::NotApplicable`, the same reason `delete_file` gives for
/// its own version of that race. Anything else `std::fs::copy` reports
/// (permission denied, a destination directory that has itself vanished,
/// a full disk) is a genuine failure, reported as `Unavailable::Failed`.
///
/// On success, reports `Outcome::Succeeded`, not `Outcome::SubjectGone`:
/// unlike a delete, the whole point of a copy is that `from` still names
/// something afterwards, so nothing about the subject that was copied
/// has vanished (§5.13) — Core's Layer stack is left exactly as it was.
fn copy_file(from: &Path, to: &Path) -> Result<Outcome, Unavailable> {
    let metadata = match std::fs::symlink_metadata(from) {
        Ok(metadata) => metadata,
        Err(err) if err.kind() == ErrorKind::NotFound => return Err(Unavailable::NotApplicable),
        Err(_) => return Err(Unavailable::Failed),
    };

    if metadata.is_dir() {
        return Err(Unavailable::NotApplicable);
    }

    match std::fs::copy(from, to) {
        Ok(_) => Ok(Outcome::Succeeded),
        Err(err) if err.kind() == ErrorKind::NotFound => Err(Unavailable::NotApplicable),
        Err(_) => Err(Unavailable::Failed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_dir(label: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "manifold-integrator-filesystem-{label}-{}-{}",
            std::process::id(),
            label.len()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn deleting_a_file_removes_it_and_reports_success() {
        let dir = temp_dir("delete-ok");
        let file = dir.join("victim.txt");
        fs::write(&file, b"gone soon").unwrap();

        let result = delete_file(&file);

        assert_eq!(result, Ok(Outcome::SubjectGone));
        assert!(!file.exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn probing_a_foreign_payload_returns_failed() {
        let answer = FilesystemIntegrator::default().probe(&PremiseRequest::new(
            RequestKind("paths-exist".into()),
            manifold_vocab::PremiseFailure::Unavailable,
            (),
        ));

        assert_eq!(answer, Err(Unavailable::Failed));
    }

    #[test]
    fn deleting_a_file_that_is_already_gone_reports_a_reason_rather_than_succeeding() {
        let dir = temp_dir("delete-missing");
        let file = dir.join("never-existed.txt");

        let result = delete_file(&file);

        assert_eq!(result, Err(Unavailable::NotApplicable));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn deleting_a_file_with_no_permission_reports_a_reason_and_does_not_panic() {
        // Deleting a file is a write to the directory that holds it, not
        // to the file itself, so the directory — not the file — is what
        // must be made unwritable to exercise this path.
        let dir = temp_dir("delete-no-permission");
        let file = dir.join("unreachable.txt");
        fs::write(&file, b"protected").unwrap();
        std::fs::set_permissions(&dir, std::os::unix::fs::PermissionsExt::from_mode(0o555))
            .unwrap();

        let result = delete_file(&file);

        assert_eq!(result, Err(Unavailable::Failed));
        assert!(
            file.exists(),
            "a permission failure must leave the file in place"
        );

        // Restore permissions so the temp directory can be cleaned up.
        std::fs::set_permissions(&dir, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn deleting_a_directory_reports_not_applicable_and_leaves_it_in_place() {
        let dir = temp_dir("delete-directory");
        let subdir = dir.join("a-directory");
        fs::create_dir(&subdir).unwrap();

        let result = delete_file(&subdir);

        assert_eq!(result, Err(Unavailable::NotApplicable));
        assert!(subdir.exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_integrator_declares_it_serves_delete_file_and_copy_file() {
        let served = FilesystemIntegrator::default().serves();
        assert_eq!(
            served,
            vec![
                RequestKind("delete-file".into()),
                RequestKind("copy-file".into()),
                RequestKind("filesystem-snapshot-read".into())
            ]
        );
    }

    #[test]
    fn sourcing_a_directory_returns_its_recursive_entries() {
        let dir = temp_dir("source");
        let nested = dir.join("nested");
        fs::create_dir(&nested).unwrap();
        fs::write(nested.join("entry.txt"), b"").unwrap();

        let integrator = FilesystemIntegrator::default();
        let entries = std::iter::repeat_with(|| {
            integrator.source(&SourceRequest {
                kind: RequestKind("filesystem-snapshot-read".into()),
                payload: Box::new(FilesystemSnapshotReadRequest::unfiltered(dir.clone())),
            })
        })
        .map(|response| {
            *response
                .expect("the readable directory must enumerate")
                .payload
                .downcast::<Vec<FilesystemEntry>>()
                .expect("filesystem snapshot must return filesystem entries")
        })
        .find(|entries| entries.len() == 2)
        .expect("the worker must publish both entries");

        assert!(
            entries
                .iter()
                .any(|entry| entry.path == nested && entry.is_directory)
        );
        assert!(
            entries
                .iter()
                .any(|entry| entry.path == dir.join("nested/entry.txt") && !entry.is_directory)
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn snapshot_reads_share_one_root_and_apply_each_callers_exclusion() {
        let dir = temp_dir("shared-snapshot");
        fs::write(dir.join("keep.txt"), b"").unwrap();
        fs::write(dir.join("hidden.txt"), b"").unwrap();
        let integrator = FilesystemIntegrator::default();
        let request = || SourceRequest {
            kind: RequestKind("filesystem-snapshot-read".into()),
            payload: Box::new(FilesystemSnapshotReadRequest::new(
                dir.clone(),
                std::sync::Arc::new(|entry: &FilesystemEntry| {
                    entry
                        .path
                        .file_name()
                        .is_some_and(|name| name == "hidden.txt")
                }),
            )),
        };
        let entries = std::iter::repeat_with(|| integrator.source(&request()))
            .map(|response| {
                *response
                    .unwrap()
                    .payload
                    .downcast::<Vec<FilesystemEntry>>()
                    .unwrap()
            })
            .find(|entries| !entries.is_empty())
            .expect("the worker must publish the root snapshot");

        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, dir.join("keep.txt"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sourcing_a_foreign_payload_returns_failed() {
        let result = FilesystemIntegrator::default().source(&SourceRequest {
            kind: RequestKind("filesystem-snapshot-read".into()),
            payload: Box::new(()),
        });

        assert!(matches!(result, Err(Unavailable::Failed)));
    }

    #[test]
    fn probing_subject_existence_answers_for_every_path_without_mutating_them() {
        let dir = temp_dir("probe-exists");
        let present = dir.join("present.txt");
        let missing = dir.join("missing.txt");
        fs::write(&present, b"present").unwrap();

        let present_answer = FilesystemIntegrator::default().probe(&PremiseRequest::new(
            RequestKind("paths-exist".into()),
            manifold_vocab::PremiseFailure::Unavailable,
            PathsExistRequest {
                paths: vec![present.clone()],
            },
        ));
        let missing_answer = FilesystemIntegrator::default().probe(&PremiseRequest::new(
            RequestKind("paths-exist".into()),
            manifold_vocab::PremiseFailure::Unavailable,
            PathsExistRequest {
                paths: vec![present.clone(), missing],
            },
        ));

        assert_eq!(present_answer, Ok(true));
        assert_eq!(missing_answer, Ok(false));
        assert!(
            present.exists(),
            "a premise probe only observes the filesystem"
        );
        assert_eq!(
            FilesystemIntegrator::default().probe_freshness(RequestKind("paths-exist".into())),
            Duration::ZERO,
            "the second §6.1 checkpoint must not reuse the offering answer"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn copying_a_file_leaves_the_original_and_creates_the_destination() {
        let dir = temp_dir("copy-ok");
        let from = dir.join("source.txt");
        let to = dir.join("destination.txt");
        fs::write(&from, b"payload").unwrap();

        let result = copy_file(&from, &to);

        assert_eq!(result, Ok(Outcome::Succeeded));
        assert!(from.exists(), "the original must remain after a copy");
        assert_eq!(fs::read(&to).unwrap(), b"payload");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn copying_a_file_that_is_already_gone_reports_a_reason_rather_than_succeeding() {
        let dir = temp_dir("copy-missing");
        let from = dir.join("never-existed.txt");
        let to = dir.join("destination.txt");

        let result = copy_file(&from, &to);

        assert_eq!(result, Err(Unavailable::NotApplicable));
        assert!(!to.exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn copying_a_directory_reports_not_applicable_and_leaves_it_in_place() {
        let dir = temp_dir("copy-directory");
        let subdir = dir.join("a-directory");
        fs::create_dir(&subdir).unwrap();
        let to = dir.join("destination");

        let result = copy_file(&subdir, &to);

        assert_eq!(result, Err(Unavailable::NotApplicable));
        assert!(subdir.exists());
        assert!(!to.exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn invoking_through_the_integrator_trait_copies_the_file() {
        let dir = temp_dir("copy-via-trait");
        let from = dir.join("source.txt");
        let to = dir.join("destination.txt");
        fs::write(&from, b"payload").unwrap();

        let result = FilesystemIntegrator::default().invoke(&InvocationRequest {
            kind: RequestKind("copy-file".into()),
            payload: Box::new(CopyFileRequest {
                from: from.clone(),
                to: to.clone(),
            }),
        });

        assert_eq!(result, Ok(Outcome::Succeeded));
        assert!(from.exists());
        assert_eq!(fs::read(&to).unwrap(), b"payload");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn invoking_through_the_integrator_trait_deletes_the_file() {
        let dir = temp_dir("delete-via-trait");
        let file = dir.join("victim.txt");
        fs::write(&file, b"gone soon").unwrap();

        let result = FilesystemIntegrator::default().invoke(&InvocationRequest {
            kind: RequestKind("delete-file".into()),
            payload: Box::new(DeleteFileRequest { path: file.clone() }),
        });

        assert_eq!(result, Ok(Outcome::SubjectGone));
        assert!(!file.exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn invoking_a_foreign_payload_returns_failed() {
        let result = FilesystemIntegrator::default().invoke(&InvocationRequest {
            kind: RequestKind("delete-file".into()),
            payload: Box::new(()),
        });

        assert_eq!(result, Err(Unavailable::Failed));
    }
}
