use std::path::PathBuf;

/// Delete the file at `path` (§17's file capability). Domain terms only —
/// what to delete, nothing about how — the same shape `RepositoryState`
/// already has. Files only: a directory is a different operation with
/// different confirmation needs (§11.4), and the filesystem Integrator that
/// carries this out reports `Unavailable::NotApplicable` rather than
/// recursing into one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeleteFileRequest {
    pub path: PathBuf,
}
