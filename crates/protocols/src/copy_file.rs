use std::path::PathBuf;

/// Copy the file at `from` to `to` (§11.3's argument-resolution task). `to`
/// already names the final path — the destination file's own name included,
/// not just the directory it lands in — because `FileAdapter` is the one role
/// that knows how many requests a copy of several files becomes
/// (`Adapter::invoke`'s own doc comment) and therefore the one role that
/// decides each request's own target name; the filesystem Integrator that
/// carries this out just copies bytes from one exact path to another. Files
/// only, the same restriction `DeleteFile` already carries and for the same
/// reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyFileRequest {
    pub from: PathBuf,
    pub to: PathBuf,
}
