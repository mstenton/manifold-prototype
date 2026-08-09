use std::path::PathBuf;

/// Ask for repository descriptions discovered from these filesystem roots.
/// The caller supplies roots rather than a program-specific repository name:
/// an Integrator decides how its own repository metadata is found beneath each
/// root, while the Provider decides which parts of its domain need describing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryDescriptorsRequest {
    pub roots: Vec<PathBuf>,
}
