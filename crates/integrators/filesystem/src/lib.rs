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

mod content;

use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use manifold_integrator::Integrator;
use manifold_protocols::{
    ContentSearchRequest, CopyFileRequest, DeleteFileRequest, FilesystemBatch, FilesystemEntry,
    FilesystemExclusion, FilesystemSnapshot, FilesystemSnapshotReadRequest, Measure,
    PathsExistRequest, RecordUseRequest,
};
use manifold_vocab::{
    InvocationRequest, Outcome, PremiseRequest, RequestKind, SourceRequest, SourceResponse,
    Unavailable,
};

/// Entries a walk thread gathers before publishing them.
const BATCH_SIZE: usize = 1_024;
/// The walk runs while the first frame is being drawn. The walker's default of
/// every core crowds that out and finishes barely sooner (§1.2).
const WALK_THREADS: usize = 4;

/// Which walk: its root, and the policy it was walked under.
type Key = (PathBuf, Policy);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Policy {
    /// Said by the policy itself, so any that says the same is served by it.
    MadeFrom(Vec<u8>),
    /// Otherwise the one object. `Collection` holds it, so the address cannot
    /// be reused while the key exists.
    At(usize),
}

type Collections = Mutex<HashMap<Key, Collection>>;
/// A content index, and the walk whose files it read.
type Text = (Arc<SharedSnapshot>, Arc<content::ContentIndex>);

/// The walks any Core may read (§4, §15). A walk of a home directory is a
/// hundred megabytes and seconds of work, and a daemon has several Cores.
/// Only those a policy can name go here, so what is held is bounded by the
/// roots and policies there are, and not by how many Cores have been.
static SHARED: std::sync::LazyLock<Collections> = std::sync::LazyLock::new(Collections::default);

#[derive(Default)]
pub struct FilesystemIntegrator {
    /// Walks under a policy that is like no other.
    own: Collections,
    /// The shared ones this Core has read, which are the ones its launch ending
    /// makes out of date: another surface closing says nothing about them.
    read: Mutex<std::collections::HashSet<Key>>,
    /// The text of a collection's files, and the walk it was read from.
    contents: Mutex<HashMap<Key, Text>>,
}

impl FilesystemIntegrator {
    /// The collection of `root` under `exclusion`, begun on first use.
    fn collection(
        &self,
        root: &Path,
        exclusion: &Arc<dyn FilesystemExclusion>,
    ) -> Result<(Arc<SharedSnapshot>, Instant), Unavailable> {
        let key = key(root, exclusion);
        let held = match key.1 {
            Policy::MadeFrom(_) => {
                self.read
                    .lock()
                    .map_err(|_| Unavailable::Failed)?
                    .insert(key.clone());
                &*SHARED
            }
            Policy::At(_) => &self.own,
        };
        let mut collections = held.lock().map_err(|_| Unavailable::Failed)?;
        let collection = collections
            .entry(key)
            .or_insert_with(|| Collection::start(root.to_path_buf(), Arc::clone(exclusion)));
        collection.refresh(root);
        Ok((Arc::clone(&collection.shared), collection.started))
    }

    fn search_contents(
        &self,
        request: &ContentSearchRequest,
    ) -> Result<SourceResponse, Unavailable> {
        let (snapshot, _) = self.collection(&request.root, &request.exclusion)?;
        let index = {
            let mut contents = self.contents.lock().map_err(|_| Unavailable::Failed)?;
            let start = || {
                Arc::new(content::ContentIndex::start(
                    Arc::clone(&snapshot),
                    Arc::clone(&request.admits),
                ))
            };
            let (walked, index) = contents
                .entry(key(&request.root, &request.exclusion))
                .or_insert_with(|| (Arc::clone(&snapshot), start()));
            // The text read from an old walk's files goes with it.
            if !Arc::ptr_eq(walked, &snapshot) {
                (*walked, *index) = (Arc::clone(&snapshot), start());
            }
            Arc::clone(index)
        };
        let deadline = index.started + request.wait;
        Ok(SourceResponse {
            payload: Box::new(index.search(&request.query, request.limit, deadline)),
        })
    }
}

fn key(root: &Path, exclusion: &Arc<dyn FilesystemExclusion>) -> Key {
    let policy = match exclusion.made_from() {
        Some(bytes) => Policy::MadeFrom(bytes.to_vec()),
        None => Policy::At(Arc::as_ptr(exclusion).cast::<()>() as usize),
    };
    (root.to_path_buf(), policy)
}

struct Collection {
    exclusion: Arc<dyn FilesystemExclusion>,
    started: Instant,
    shared: Arc<SharedSnapshot>,
    /// A launch has ended since `shared` was walked.
    stale: bool,
    /// The walk that will replace it. Until it is complete the old one is
    /// served, so a new launch does not begin from nothing.
    next: Option<Arc<SharedSnapshot>>,
}

impl Collection {
    /// Moves on to a finished walk, or begins one if this is out of date.
    fn refresh(&mut self, root: &Path) {
        if let Some(next) = &self.next {
            if next.snapshot.lock().is_ok_and(|walk| walk.complete) {
                self.shared = self.next.take().expect("just seen");
            }
        } else if self.stale {
            self.stale = false;
            self.next =
                Some(Collection::start(root.to_path_buf(), Arc::clone(&self.exclusion)).shared);
        }
    }
}

/// The condition variable is signalled once, when the walk finishes.
#[derive(Default)]
struct SharedSnapshot {
    snapshot: Mutex<FilesystemSnapshot>,
    finished: Condvar,
}

impl Integrator for FilesystemIntegrator {
    fn end_launch(&self) {
        if let Ok(mut own) = self.own.lock() {
            for collection in own.values_mut() {
                collection.stale = true;
            }
        }
        if let (Ok(mut read), Ok(mut shared)) = (self.read.lock(), SHARED.lock()) {
            for key in read.drain() {
                if let Some(collection) = shared.get_mut(&key) {
                    collection.stale = true;
                }
            }
        }
        // Files may have been edited without any appearing or going.
        if let Ok(mut contents) = self.contents.lock() {
            contents.clear();
        }
    }

    fn serves(&self) -> Vec<RequestKind> {
        vec![
            RequestKind("delete-file".into()),
            RequestKind("copy-file".into()),
            RequestKind("use-record".into()),
            RequestKind("filesystem-snapshot-read".into()),
            RequestKind("content-search".into()),
        ]
    }

    fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        if let Some(request) = request.payload.downcast_ref::<ContentSearchRequest>() {
            return self.search_contents(request);
        }
        let Some(request) = request
            .payload
            .downcast_ref::<FilesystemSnapshotReadRequest>()
        else {
            return Err(Unavailable::Failed);
        };
        let (shared, started) = self.collection(&request.root, &request.exclusion)?;
        let deadline = started + request.wait;
        let snapshot = shared.snapshot.lock().map_err(|_| Unavailable::Failed)?;
        let (snapshot, _) = shared
            .finished
            .wait_timeout_while(
                snapshot,
                deadline.saturating_duration_since(Instant::now()),
                |snapshot| !snapshot.complete,
            )
            .map_err(|_| Unavailable::Failed)?;
        Ok(SourceResponse {
            payload: Box::new(snapshot.clone()),
        })
    }

    fn invoke(&self, request: &InvocationRequest) -> Result<Outcome, Unavailable> {
        if let Some(request) = request.payload.downcast_ref::<DeleteFileRequest>() {
            return delete_file(&request.path);
        }
        if let Some(request) = request.payload.downcast_ref::<CopyFileRequest>() {
            return copy_file(&request.from, &request.to);
        }
        if let Some(request) = request.payload.downcast_ref::<RecordUseRequest>() {
            // Bookkeeping beside an action that has already happened: failing
            // to write it must not report that action as failed.
            let _ = record_use(&request.list, &request.value);
            return Ok(Outcome::Succeeded);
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

/// How many values a most-recently-used list keeps.
const RECENT_CAP: usize = 24;

/// Moves `value` to the front of the list at `list`. Written beside it and
/// renamed over it, so a reader never sees half a list.
fn record_use(list: &Path, value: &str) -> std::io::Result<()> {
    if value.is_empty() || value.contains('\n') {
        return Ok(());
    }
    let previous = std::fs::read_to_string(list).unwrap_or_default();
    let mut next = format!("{value}\n");
    for line in previous
        .lines()
        .filter(|line| *line != value)
        .take(RECENT_CAP - 1)
    {
        next.push_str(line);
        next.push('\n');
    }
    if let Some(parent) = list.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let draft = list.with_extension("new");
    std::fs::write(&draft, next)?;
    std::fs::rename(draft, list)
}

struct Batch {
    shared: Arc<SharedSnapshot>,
    entries: Vec<FilesystemEntry>,
}

impl Batch {
    fn push(&mut self, entry: FilesystemEntry) {
        self.entries.push(entry);
        if self.entries.len() == BATCH_SIZE {
            self.publish();
        }
    }

    fn publish(&mut self) {
        if self.entries.is_empty() {
            return;
        }
        // Indexed before taking the lock: the work belongs to this thread.
        let batch = Arc::new(FilesystemBatch::new(std::mem::take(&mut self.entries)));
        if let Ok(mut snapshot) = self.shared.snapshot.lock() {
            snapshot.batches.push(batch);
        }
    }
}

/// Publishes a walk thread's remainder when the walker drops its closure.
impl Drop for Batch {
    fn drop(&mut self) {
        self.publish();
    }
}

impl Collection {
    fn start(root: PathBuf, exclusion: Arc<dyn FilesystemExclusion>) -> Self {
        let shared = Arc::new(SharedSnapshot::default());
        let worker = Arc::clone(&shared);
        let policy = Arc::clone(&exclusion);
        let started = Instant::now();
        std::thread::Builder::new()
            .name("manifold-filesystem-snapshot".to_string())
            .spawn(move || collect(root, policy.as_ref(), worker))
            .expect("filesystem snapshot worker must start");
        Self {
            exclusion,
            stale: false,
            next: None,
            started,
            shared,
        }
    }
}

/// Reads every accessible descendant the caller's policy admits, without
/// following links. The walker's own ignore and visibility rules are disabled:
/// what a person should see is the Provider's judgement, not this crate's.
fn collect(root: PathBuf, exclusion: &dyn FilesystemExclusion, shared: Arc<SharedSnapshot>) {
    let mut builder = ignore::WalkBuilder::new(root);
    builder
        .follow_links(false)
        .hidden(false)
        .git_ignore(false)
        .git_global(false)
        .git_exclude(false)
        .ignore(false)
        .parents(false)
        .threads(WALK_THREADS);
    builder.build_parallel().run(|| {
        let mut batch = Batch {
            shared: Arc::clone(&shared),
            entries: Vec::with_capacity(BATCH_SIZE),
        };
        Box::new(move |entry| {
            let Ok(entry) = entry else {
                return ignore::WalkState::Continue;
            };
            if entry.depth() == 0 {
                return ignore::WalkState::Continue;
            }
            let Some(file_type) = entry.file_type() else {
                return ignore::WalkState::Continue;
            };
            // The type comes from the directory read, free. Size and time cost
            // one stat each, paid here on the walk's own threads so that a
            // request over either is a comparison in memory afterwards, never
            // a stat per name on the keystroke path (§1.2).
            let measure = entry.metadata().ok().and_then(|metadata| {
                Some(Measure {
                    size: metadata.len(),
                    modified: i64::try_from(
                        metadata
                            .modified()
                            .ok()?
                            .duration_since(std::time::UNIX_EPOCH)
                            .ok()?
                            .as_secs(),
                    )
                    .ok()?,
                })
            });
            let entry = FilesystemEntry {
                is_directory: file_type.is_dir(),
                path: entry.into_path(),
                measure,
            };
            if exclusion.excludes(&entry) {
                return ignore::WalkState::Skip;
            }
            batch.push(entry);
            ignore::WalkState::Continue
        })
    });
    if let Ok(mut snapshot) = shared.snapshot.lock() {
        snapshot.complete = true;
    }
    shared.finished.notify_all();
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

    match copy_new(from, to) {
        Ok(()) => Ok(Outcome::Succeeded),
        // Something is already there, the file itself included: a copy never
        // replaces what it did not make.
        Err(err) if err.kind() == ErrorKind::AlreadyExists => Err(Unavailable::NotApplicable),
        Err(err) if err.kind() == ErrorKind::NotFound => Err(Unavailable::NotApplicable),
        Err(_) => Err(Unavailable::Failed),
    }
}

/// Copies `from` to a `to` that must not exist. The bytes go to a draft beside
/// `to`, which takes the name only when it is whole, and only if the name is
/// still free at that moment: the kernel decides, so a file that appears after
/// the check is kept, and a copy cut short leaves no file under `to`.
fn copy_new(from: &Path, to: &Path) -> std::io::Result<()> {
    if std::fs::symlink_metadata(to).is_ok() {
        return Err(ErrorKind::AlreadyExists.into());
    }
    let draft = Draft::beside(to)?;
    std::fs::copy(from, &draft.0)?;
    draft.take_name(to)
}

/// A file being written, removed again unless it has taken its final name.
struct Draft(PathBuf);

impl Draft {
    fn beside(to: &Path) -> std::io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let directory = to.parent().ok_or(ErrorKind::InvalidInput)?;
        let path = directory.join(format!(
            ".manifold-copy-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::File::create_new(&path)?;
        Ok(Self(path))
    }

    fn take_name(self, to: &Path) -> std::io::Result<()> {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        use rustix::io::Errno;
        match renameat_with(CWD, &self.0, CWD, to, RenameFlags::NOREPLACE) {
            Ok(()) => Ok(()),
            // A filesystem without that flag: a hard link refuses an existing
            // name too, and dropping the draft then removes only its own name.
            Err(Errno::INVAL | Errno::NOSYS | Errno::OPNOTSUPP) => std::fs::hard_link(&self.0, to),
            Err(err) => Err(err.into()),
        }
    }
}

impl Drop for Draft {
    fn drop(&mut self) {
        // After a rename there is nothing under this name to remove.
        let _ = std::fs::remove_file(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_used_value_moves_to_the_front_once() {
        let dir = temp_dir("record-use");
        let list = dir.join("state").join("recent");
        for value in ["a", "b", "a"] {
            record_use(&list, value).unwrap();
        }
        assert_eq!(fs::read_to_string(&list).unwrap(), "a\nb\n");
    }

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

    /// The daemon keeps the Integrator, so a walk made for one launch must not
    /// be what every later one is answered from.
    #[test]
    fn a_later_launch_finds_a_file_made_since_without_starting_from_nothing() {
        struct Everything;
        impl FilesystemExclusion for Everything {
            fn excludes(&self, _: &FilesystemEntry) -> bool {
                false
            }
        }
        let dir = temp_dir("relaunch");
        fs::write(dir.join("before"), b"").unwrap();
        let integrator = FilesystemIntegrator::default();
        let exclusion: Arc<dyn FilesystemExclusion> = Arc::new(Everything);
        let names = || {
            let (shared, _) = integrator.collection(&dir, &exclusion).unwrap();
            let walk = shared
                .finished
                .wait_timeout_while(
                    shared.snapshot.lock().unwrap(),
                    Duration::from_secs(5),
                    |walk| !walk.complete,
                )
                .unwrap()
                .0;
            let mut names: Vec<String> = walk
                .batches
                .iter()
                .flat_map(|batch| batch.entries())
                .filter_map(|entry| Some(entry.path.file_name()?.to_str()?.to_string()))
                .filter(|name| name == "before" || name == "after")
                .collect();
            names.sort();
            names
        };
        assert_eq!(names(), ["before"]);

        fs::write(dir.join("after"), b"").unwrap();
        assert_eq!(names(), ["before"], "one launch sees one walk");
        integrator.end_launch();
        assert_eq!(
            names(),
            ["before"],
            "the old walk serves while it is redone"
        );

        let began = Instant::now();
        while names() != ["after", "before"] {
            assert!(began.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }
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
                RequestKind("use-record".into()),
                RequestKind("filesystem-snapshot-read".into()),
                RequestKind("content-search".into())
            ]
        );
    }

    #[test]
    fn sourcing_a_directory_returns_its_recursive_entries() {
        let dir = temp_dir("source");
        let nested = dir.join("nested");
        fs::create_dir(&nested).unwrap();
        fs::write(nested.join("entry.txt"), b"").unwrap();

        let snapshot = read(
            &FilesystemIntegrator::default(),
            FilesystemSnapshotReadRequest::unfiltered(dir.clone()),
        );
        let entries: Vec<_> = snapshot.entries().collect();
        assert!(snapshot.complete);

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

    fn read(
        integrator: &FilesystemIntegrator,
        request: FilesystemSnapshotReadRequest,
    ) -> FilesystemSnapshot {
        *integrator
            .source(&SourceRequest {
                kind: RequestKind("filesystem-snapshot-read".into()),
                payload: Box::new(request.waiting(Duration::from_secs(10))),
            })
            .expect("the readable directory must enumerate")
            .payload
            .downcast::<FilesystemSnapshot>()
            .expect("filesystem snapshot read must return a snapshot")
    }

    #[test]
    fn an_excluded_directory_is_neither_listed_nor_descended_into() {
        let dir = temp_dir("pruned-snapshot");
        fs::create_dir(dir.join("skip")).unwrap();
        fs::write(dir.join("skip").join("inside.txt"), b"").unwrap();
        fs::write(dir.join("keep.txt"), b"").unwrap();
        let policy: Arc<dyn FilesystemExclusion> = Arc::new(|entry: &FilesystemEntry| {
            entry.path.file_name().is_some_and(|name| name == "skip")
        });

        let integrator = FilesystemIntegrator::default();
        let snapshot = read(
            &integrator,
            FilesystemSnapshotReadRequest::new(dir.clone(), policy),
        );
        let paths: Vec<_> = snapshot.entries().map(|entry| entry.path.clone()).collect();

        assert_eq!(paths, [dir.join("keep.txt")]);
        // A different policy over the same root is its own collection.
        let everything = read(
            &integrator,
            FilesystemSnapshotReadRequest::unfiltered(dir.clone()),
        );
        assert_eq!(everything.entries().count(), 3);
        let _ = fs::remove_dir_all(&dir);
    }

    /// Nothing reads in between, so a walk that only advanced when read would
    /// never finish.
    #[test]
    fn a_collection_finishes_without_being_read() {
        let dir = temp_dir("unread-snapshot");
        let count = BATCH_SIZE * 12;
        for index in 0..count {
            fs::write(dir.join(format!("{index}")), b"").unwrap();
        }
        let integrator = FilesystemIntegrator::default();
        let request = || SourceRequest {
            kind: RequestKind("filesystem-snapshot-read".into()),
            payload: Box::new(FilesystemSnapshotReadRequest::unfiltered(dir.clone())),
        };
        integrator.source(&request()).unwrap();
        std::thread::sleep(Duration::from_secs(1));

        let snapshot = integrator
            .source(&request())
            .unwrap()
            .payload
            .downcast::<FilesystemSnapshot>()
            .unwrap();

        assert!(snapshot.complete);
        assert_eq!(snapshot.entries().count(), count);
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
    fn a_copy_never_replaces_what_is_already_there() {
        let dir = temp_dir("copy-existing");
        let from = dir.join("source.txt");
        let to = dir.join("destination.txt");
        fs::write(&from, b"new").unwrap();
        fs::write(&to, b"keep").unwrap();

        assert_eq!(copy_file(&from, &to), Err(Unavailable::NotApplicable));
        assert_eq!(fs::read(&to).unwrap(), b"keep");
        // Onto itself, by the same name or through a link to it.
        assert_eq!(copy_file(&from, &from), Err(Unavailable::NotApplicable));
        let link = dir.join("link.txt");
        std::os::unix::fs::symlink(&from, &link).unwrap();
        assert_eq!(copy_file(&from, &link), Err(Unavailable::NotApplicable));
        assert_eq!(fs::read(&from).unwrap(), b"new");

        // A name taken after the first look is kept, and no draft is left.
        let late = dir.join("late.txt");
        let draft = Draft::beside(&late).unwrap();
        fs::write(&late, b"keep").unwrap();
        assert!(draft.take_name(&late).is_err());
        assert_eq!(fs::read(&late).unwrap(), b"keep");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 4);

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

    /// A policy that says what it is made from, excluding nothing.
    struct Named(&'static [u8]);

    impl FilesystemExclusion for Named {
        fn excludes(&self, _: &manifold_protocols::FilesystemEntry) -> bool {
            false
        }
        fn made_from(&self) -> Option<&[u8]> {
            Some(self.0)
        }
    }

    #[test]
    fn two_cores_alike_walk_a_root_once() {
        let root = std::env::temp_dir().join(format!("manifold-shared-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let (one, two) = (
            FilesystemIntegrator::default(),
            FilesystemIntegrator::default(),
        );
        let walk = |integrator: &FilesystemIntegrator, made_from| {
            let policy: Arc<dyn FilesystemExclusion> = Arc::new(Named(made_from));
            integrator.collection(&root, &policy).unwrap().0
        };
        let first = walk(&one, b"same");
        assert!(Arc::ptr_eq(&first, &walk(&two, b"same")));
        assert!(!Arc::ptr_eq(&first, &walk(&two, b"other")));

        // A Core that never read it does not make it out of date.
        let idle = FilesystemIntegrator::default();
        idle.end_launch();
        let held = SHARED.lock().unwrap();
        let key = (root.clone(), Policy::MadeFrom(b"same".to_vec()));
        assert!(!held[&key].stale);
        drop(held);
        one.end_launch();
        assert!(SHARED.lock().unwrap()[&key].stale);
        let _ = std::fs::remove_dir_all(&root);
    }
}
