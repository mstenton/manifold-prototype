//! The first Integrator (§4, §17). Everything about reading a git
//! worktree's state: not a connection to an external program in §5.1's
//! sense, because git's own state lives entirely in the filesystem, and
//! the filesystem is the operating system rather than an external
//! program (§5.1, §17).
//!
//! Built on `gix` rather than shelling out to a `git` binary (§5.1 would
//! still permit spawning one from an Integrator, but a fork+exec per
//! query is the wrong cost for something that will later run once per
//! keystroke to list commits and branches as items). `gix` was chosen
//! over `git2` because it is pure Rust: this project must build on Linux
//! and on an ARM Mac with no C toolchain and no system `libgit2`, and a
//! C dependency would make that a per-machine setup problem rather than
//! `cargo build` just working.
//!
//! `default-features = false`, with only `sha1` turned on. `gix` compiles
//! with zero hash algorithms enabled by default, which does not build —
//! at least one is required, and every repository this project will ever
//! open used to use SHA-1 (SHA-256 repositories exist but are still rare
//! in the wild, and nothing here reads their objects). Every other
//! default feature — `status`, `worktree-mutation`, `credentials`,
//! `blame`, `mailmap`, `dirwalk`, `attributes`, `command`, and the rest of
//! `extras`/`max-performance-safe` — pulls in object diffing, working-tree
//! writes, network credential helpers, or spawning conventions this slice
//! never touches: discovering a repository and reading its current branch
//! needs none of them.

use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;

use manifold_integrator::Integrator;
use manifold_protocols::{
    RepositoryDescription, RepositoryDescriptorsRequest, RepositoryStateRequest, WorktreeRequest,
};
use manifold_vocab::{
    InvocationRequest, Outcome, PremiseRequest, RequestKind, SourceRequest, SourceResponse,
    Unavailable,
};

pub struct GitIntegrator;

impl Integrator for GitIntegrator {
    fn serves(&self) -> Vec<RequestKind> {
        vec![
            RequestKind("repository-state".into()),
            RequestKind("repository-descriptors".into()),
        ]
    }

    fn invoke(&self, request: &InvocationRequest) -> Result<Outcome, Unavailable> {
        let Some(request) = request.payload.downcast_ref::<RepositoryStateRequest>() else {
            return Err(Unavailable::Failed);
        };
        // Reading a repository's state changes nothing about the subject it
        // was read from (§11's last paragraph) — its outcome is the plain
        // "it worked" case, never `SubjectGone`, which belongs to an action
        // like delete that makes its subject stop existing.
        repository_state(&request.path).map(|_state| Outcome::Succeeded)
    }

    fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        let Some(request) = request
            .payload
            .downcast_ref::<RepositoryDescriptorsRequest>()
        else {
            return Err(Unavailable::Failed);
        };
        let descriptions = request
            .roots
            .iter()
            .flat_map(|root| repository_descriptions(root))
            .collect::<Vec<_>>();
        Ok(SourceResponse {
            payload: Box::new(descriptions),
        })
    }

    /// The repository capability's premise (§6.1, §17): whether `path`
    /// lies inside a worktree at all — the same `gix::discover` walk
    /// `invoke` above already performs for `RepositoryState`, reused here
    /// rather than a second lookup, because "does a worktree exist" and
    /// "read its state" ask the filesystem the same question.
    fn probes(&self) -> Vec<RequestKind> {
        vec![RequestKind("worktree".into())]
    }

    fn probe(&self, request: &PremiseRequest) -> Result<bool, Unavailable> {
        let Some(request) = request.payload.downcast_ref::<WorktreeRequest>() else {
            return Err(Unavailable::Failed);
        };
        repository_state(&request.path).map(|state| state.is_some())
    }

    /// A worktree's presence is stable for a session (§6.1's own worked
    /// example: "a worktree check is stable for a session") — nobody
    /// moves a directory in or out of version control while browsing it.
    /// Chosen as a fixed duration rather than "forever" because this
    /// slice has no session-scoped cache to hook a true session boundary
    /// into yet (§6.2's Layer-pop eviction is the coarser mechanism this
    /// slice does build); revisit once one exists.
    fn probe_freshness(&self, kind: RequestKind) -> Duration {
        if kind == RequestKind("worktree".into()) {
            Duration::from_secs(30)
        } else {
            Duration::ZERO
        }
    }
}

/// What this Integrator can currently say about a worktree (§17: "the
/// simplest genuine git operation that proves the path end to end"). One
/// field — the branch HEAD currently points at, if any — because that is
/// enough to prove the path works; commits and branches as items are a
/// later capability, not this one (§17, and this crate's own doc comment:
/// "do not build a git capability's full surface").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryState {
    /// `None` covers both "no repository has a HEAD yet" (a brand-new
    /// repository with no commits) and "HEAD is detached" — neither is a
    /// failure, and this slice has no consumer that needs to tell them
    /// apart.
    pub branch: Option<String>,
}

/// Finds the worktree containing `path`, if any, and reads its current
/// branch (§17's one real operation). `Ok(None)` is not a failure —
/// `path` simply is not inside a repository, which is a premise not
/// holding (§6, §11.1) and not this slice's job to encode as an error
/// (§11.5: "empty is not unavailability"). `Err(Unavailable::Failed)` is
/// reserved for what `gix` cannot explain as "no repository here": a
/// filesystem it could not read, or a repository it found but could not
/// open.
///
/// Never spawns a process (§17): `gix::discover` walks the filesystem
/// directly, and reading a branch name is a lookup in `.git/HEAD` and
/// `.git/packed-refs`, not an external call.
pub fn repository_state(path: &Path) -> Result<Option<RepositoryState>, Unavailable> {
    match gix::discover(path) {
        Ok(repo) => {
            let branch = repo
                .head_name()
                .ok()
                .flatten()
                .map(|name| name.shorten().to_string());
            Ok(Some(RepositoryState { branch }))
        }
        // Every variant `gix_discover::upwards::Error` has for "the walk
        // reached the top without finding a `.git`" — under whatever
        // ceiling or trust policy was in effect. None of these are a
        // failure; they are the premise not holding.
        Err(gix::discover::Error::Discover(
            gix::discover::upwards::Error::NoGitRepository { .. }
            | gix::discover::upwards::Error::NoGitRepositoryWithinCeiling { .. }
            | gix::discover::upwards::Error::NoGitRepositoryWithinFs { .. }
            | gix::discover::upwards::Error::NoMatchingCeilingDir
            | gix::discover::upwards::Error::NoTrustedGitRepository { .. },
        )) => Ok(None),
        Err(_) => Err(Unavailable::Failed),
    }
}

/// Finds worktrees below `root`, without following links or walking inside an
/// accepted worktree. Nested repositories are deliberately out of scope: the
/// common source layout has sibling worktrees, and pruning keeps discovery from
/// scanning every file beneath each one.
fn repository_descriptions(root: &Path) -> Vec<RepositoryDescription> {
    let mut pending = vec![root.to_path_buf()];
    let mut descriptions = Vec::new();
    let mut seen = HashSet::new();

    while let Some(path) = pending.pop() {
        let Ok(metadata) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if !metadata.is_dir() {
            continue;
        }

        if path.join(".git").symlink_metadata().is_ok() {
            if let Some(description) = repository_description(&path)
                && seen.insert(description.worktree.clone())
            {
                descriptions.push(description);
            }
            continue;
        }

        let Ok(entries) = std::fs::read_dir(&path) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_dir() {
                pending.push(entry.path());
            }
        }
    }

    descriptions.sort_by(|left, right| left.worktree.cmp(&right.worktree));
    descriptions
}

/// Confirms one `.git` candidate and reads its branch. Invalid repositories and
/// bare repositories are absent descriptions: neither describes a worktree a
/// Provider could attach to an item.
fn repository_description(path: &Path) -> Option<RepositoryDescription> {
    match gix::discover(path) {
        Ok(repo) => {
            let worktree = repo.workdir()?;
            let branch = repo
                .head_name()
                .ok()
                .flatten()
                .map(|name| name.shorten().to_string());
            Some(RepositoryDescription {
                worktree: worktree.to_path_buf(),
                branch,
            })
        }
        Err(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "manifold-integrator-git-{label}-{}-{}",
            std::process::id(),
            label.len()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn source_descriptions(root: std::path::PathBuf) -> Vec<RepositoryDescription> {
        let response = GitIntegrator
            .source(&SourceRequest {
                kind: RequestKind("repository-descriptors".into()),
                payload: Box::new(RepositoryDescriptorsRequest { roots: vec![root] }),
            })
            .expect("repository discovery must not fail for inaccessible or invalid entries");
        *response
            .payload
            .downcast::<Vec<RepositoryDescription>>()
            .expect("git must return repository descriptions")
    }

    /// §17's own conformance target: invoking against a real repository
    /// returns a result. The repository is built here with `gix::init`
    /// rather than shelling out to `git init` — this crate never spawns a
    /// process, including in its own tests.
    #[test]
    fn reading_state_for_a_real_repository_returns_a_result() {
        let dir = temp_dir("real-repo");
        gix::init(&dir).expect("gix::init must succeed in a fresh directory");

        let state =
            repository_state(&dir).expect("a freshly initialised repository must not error");

        assert!(
            state.is_some(),
            "a real repository must report Some state, not empty"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// §11.5: empty is not unavailability. A path outside any repository
    /// is a premise not holding, not a failure.
    #[test]
    fn reading_state_for_a_path_outside_any_repository_does_not_error() {
        let dir = temp_dir("no-repo");

        let state = repository_state(&dir);

        assert_eq!(
            state,
            Ok(None),
            "a path outside a repository must report Ok(None), not Err"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_integrator_declares_its_invocation_and_source_request_kinds() {
        let served = GitIntegrator.serves();
        assert_eq!(
            served,
            vec![
                RequestKind("repository-state".into()),
                RequestKind("repository-descriptors".into()),
            ]
        );
    }

    #[test]
    fn invoking_through_the_integrator_trait_succeeds_for_a_real_repository() {
        let dir = temp_dir("via-trait");
        gix::init(&dir).expect("gix::init must succeed in a fresh directory");

        let result = GitIntegrator.invoke(&InvocationRequest {
            kind: RequestKind("repository-state".into()),
            payload: Box::new(RepositoryStateRequest { path: dir.clone() }),
        });

        assert_eq!(result, Ok(Outcome::Succeeded));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn invoking_a_foreign_payload_returns_failed() {
        let result = GitIntegrator.invoke(&InvocationRequest {
            kind: RequestKind("repository-state".into()),
            payload: Box::new(()),
        });

        assert!(matches!(result, Err(Unavailable::Failed)));
    }

    #[test]
    fn sourcing_a_real_repository_returns_its_worktree_description() {
        let dir = temp_dir("source");
        gix::init(&dir).expect("gix::init must succeed in a fresh directory");

        let descriptions = source_descriptions(dir.clone());
        assert_eq!(descriptions.len(), 1);
        assert_eq!(descriptions[0].worktree, dir);
        assert!(
            descriptions[0].branch.is_some(),
            "a newly initialised repository has a named default branch"
        );

        let _ = std::fs::remove_dir_all(&descriptions[0].worktree);
    }

    #[test]
    fn sourcing_a_directory_finds_each_worktree_beneath_it() {
        let root = temp_dir("several-worktrees");
        let first = root.join("first");
        let second = root.join("second");
        let third = root.join("third");
        let fourth = root.join("fourth");
        gix::init(&first).expect("first worktree must initialise");
        gix::init(&second).expect("second worktree must initialise");
        gix::init(&third).expect("third worktree must initialise");
        gix::init(&fourth).expect("fourth worktree must initialise");

        let descriptions = source_descriptions(root.clone());

        assert_eq!(
            descriptions
                .iter()
                .map(|description| description.worktree.clone())
                .collect::<Vec<_>>(),
            vec![first, fourth, second, third]
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn sourcing_a_directory_without_worktrees_is_empty() {
        let root = temp_dir("no-worktrees");
        std::fs::create_dir(root.join("ordinary-directory")).unwrap();

        assert!(source_descriptions(root.clone()).is_empty());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn sourcing_skips_corrupted_git_entries() {
        let root = temp_dir("corrupted-entry");
        let valid = root.join("valid");
        let corrupted = root.join("corrupted");
        gix::init(&valid).expect("valid worktree must initialise");
        std::fs::create_dir(&corrupted).unwrap();
        std::fs::write(corrupted.join(".git"), "not a gitdir\n").unwrap();

        let descriptions = source_descriptions(root.clone());

        assert_eq!(descriptions.len(), 1);
        assert_eq!(descriptions[0].worktree, valid);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn sourcing_does_not_descend_into_worktrees_for_nested_repositories() {
        let root = temp_dir("nested-worktree");
        let outer = root.join("outer");
        let nested = outer.join("nested");
        gix::init(&outer).expect("outer worktree must initialise");
        gix::init(&nested).expect("nested worktree must initialise");

        let descriptions = source_descriptions(root.clone());

        assert_eq!(descriptions.len(), 1);
        assert_eq!(descriptions[0].worktree, outer);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn sourcing_excludes_bare_repositories() {
        let root = temp_dir("bare-repository");
        let bare = root.join("bare.git");
        gix::init_bare(&bare).expect("bare repository must initialise");

        assert!(source_descriptions(root.clone()).is_empty());
        assert!(source_descriptions(bare).is_empty());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn sourcing_a_foreign_payload_returns_failed() {
        let result = GitIntegrator.source(&SourceRequest {
            kind: RequestKind("repository-descriptors".into()),
            payload: Box::new(()),
        });

        assert!(matches!(result, Err(Unavailable::Failed)));
    }

    #[test]
    fn the_integrator_declares_it_probes_worktree_presence() {
        let probed = GitIntegrator.probes();
        assert_eq!(probed, vec![RequestKind("worktree".into())]);
    }

    #[test]
    fn probing_worktree_presence_answers_true_inside_a_real_repository() {
        let dir = temp_dir("probe-inside");
        gix::init(&dir).expect("gix::init must succeed in a fresh directory");

        let answer = GitIntegrator.probe(&PremiseRequest::new(
            RequestKind("worktree".into()),
            WorktreeRequest { path: dir.clone() },
        ));

        assert_eq!(answer, Ok(true));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn probing_worktree_presence_answers_false_outside_any_repository() {
        let dir = temp_dir("probe-outside");

        let answer = GitIntegrator.probe(&PremiseRequest::new(
            RequestKind("worktree".into()),
            WorktreeRequest { path: dir.clone() },
        ));

        assert_eq!(answer, Ok(false));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn probing_a_foreign_payload_returns_failed() {
        let answer = GitIntegrator.probe(&PremiseRequest::new(RequestKind("worktree".into()), ()));

        assert_eq!(answer, Err(Unavailable::Failed));
    }

    #[test]
    fn the_worktree_premise_declares_a_nonzero_freshness() {
        // §6.1: "a worktree check is stable for a session" — this only
        // checks the declared policy is not the zero-reuse default every
        // other premise kind gets, not any particular value.
        assert!(GitIntegrator.probe_freshness(RequestKind("worktree".into())) > Duration::ZERO);
    }
}
