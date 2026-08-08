use std::path::PathBuf;

/// Whether the worktree containing `path` exists, right now (§17's git
/// capability's premise). Not "is `path` a git repository" — the request
/// names the shape of the answer wanted; which Integrator resolves it is
/// Core's decision (§4.2), never this type naming git.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct WorktreeRequest {
    pub path: PathBuf,
}
