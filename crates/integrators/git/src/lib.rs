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

use std::path::Path;

use manifold_integrator::Integrator;
use manifold_vocab::{InvocationRequest, InvocationRequestKind, Unavailable};

pub struct GitIntegrator;

impl Integrator for GitIntegrator {
    fn serves(&self) -> Vec<InvocationRequestKind> {
        vec![InvocationRequestKind::RepositoryState]
    }

    fn invoke(&self, request: &InvocationRequest) -> Result<(), Unavailable> {
        match request {
            InvocationRequest::RepositoryState { path } => repository_state(path).map(|_state| ()),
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

    /// §17's own conformance target: invoking against a real repository
    /// returns a result. The repository is built here with `gix::init`
    /// rather than shelling out to `git init` — this crate never spawns a
    /// process, including in its own tests.
    #[test]
    fn reading_state_for_a_real_repository_returns_a_result() {
        let dir = temp_dir("real-repo");
        gix::init(&dir).expect("gix::init must succeed in a fresh directory");

        let state = repository_state(&dir).expect("a freshly initialised repository must not error");

        assert!(state.is_some(), "a real repository must report Some state, not empty");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// §11.5: empty is not unavailability. A path outside any repository
    /// is a premise not holding, not a failure.
    #[test]
    fn reading_state_for_a_path_outside_any_repository_does_not_error() {
        let dir = temp_dir("no-repo");

        let state = repository_state(&dir);

        assert_eq!(state, Ok(None), "a path outside a repository must report Ok(None), not Err");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_integrator_declares_it_serves_repository_state() {
        let served = GitIntegrator.serves();
        assert_eq!(served, vec![InvocationRequestKind::RepositoryState]);
    }

    #[test]
    fn invoking_through_the_integrator_trait_succeeds_for_a_real_repository() {
        let dir = temp_dir("via-trait");
        gix::init(&dir).expect("gix::init must succeed in a fresh directory");

        let result = GitIntegrator.invoke(&InvocationRequest::RepositoryState { path: dir.clone() });

        assert_eq!(result, Ok(()));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
