use std::path::PathBuf;

/// One worktree discovered by a repository Integrator. `worktree` is the
/// actual worktree root, not merely the request root, so a Provider can attach
/// the description to items beneath it. `branch` is `None` for a new
/// repository with no HEAD or for detached HEAD; neither state is a source
/// failure, and callers that need the distinction must request it later.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryDescription {
    pub worktree: PathBuf,
    pub branch: Option<String>,
}
