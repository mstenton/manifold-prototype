use std::path::PathBuf;

/// Ask whether one filesystem candidate is a worktree and, if so, describe it.
/// Candidate discovery belongs to the caller's filesystem enumeration; this
/// request only reads git state for the path it was handed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryDescriptionRequest {
    pub path: PathBuf,
}
