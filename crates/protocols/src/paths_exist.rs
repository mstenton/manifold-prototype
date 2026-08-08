use std::path::PathBuf;

/// Whether every path in the fixed subject still exists. The file capability
/// declares this before Delete is offered; the filesystem Integrator answers
/// it again immediately before invocation (§6.1).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct PathsExistRequest {
    pub paths: Vec<PathBuf>,
}
