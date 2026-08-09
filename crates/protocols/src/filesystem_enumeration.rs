use std::path::PathBuf;

/// Ask for every accessible entry beneath one filesystem root. Exclusion is
/// deliberately absent: deciding which entries are noise remains Provider
/// domain knowledge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilesystemEnumerationRequest {
    pub root: PathBuf,
}

/// The facts a filesystem walk already obtains for each entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilesystemEntry {
    pub path: PathBuf,
    pub is_directory: bool,
}
