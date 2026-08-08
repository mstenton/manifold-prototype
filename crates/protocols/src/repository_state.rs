use std::path::PathBuf;

/// Read the version-control state of whichever worktree contains `path`, if
/// any (§17's git capability). Not "the git status of `path`" — the request
/// names the shape of the answer wanted, and which Integrator resolves it is
/// Core's decision (§4.2), never this type naming git.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryStateRequest {
    pub path: PathBuf,
}
