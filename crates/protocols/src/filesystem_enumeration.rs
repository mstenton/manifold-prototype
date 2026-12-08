use std::path::PathBuf;
use std::sync::Arc;

/// The facts a filesystem walk already obtains for each entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilesystemEntry {
    pub path: PathBuf,
    pub is_directory: bool,
}

/// A caller-owned visibility policy for a filesystem snapshot. The Integrator
/// owns collection and lifetime; Providers retain their domain policy (§4).
pub trait FilesystemExclusion: Send + Sync {
    fn excludes(&self, entry: &FilesystemEntry) -> bool;
}

impl<F> FilesystemExclusion for F
where
    F: Fn(&FilesystemEntry) -> bool + Send + Sync,
{
    fn excludes(&self, entry: &FilesystemEntry) -> bool {
        self(entry)
    }
}

/// Reads the accumulated session-local snapshot for `root`. The first read
/// starts incremental collection; later reads return the current entries.
pub struct FilesystemSnapshotReadRequest {
    pub root: PathBuf,
    pub exclusion: Arc<dyn FilesystemExclusion>,
}

impl FilesystemSnapshotReadRequest {
    pub fn new(root: impl Into<PathBuf>, exclusion: Arc<dyn FilesystemExclusion>) -> Self {
        Self {
            root: root.into(),
            exclusion,
        }
    }

    pub fn unfiltered(root: impl Into<PathBuf>) -> Self {
        Self::new(root, Arc::new(|_: &FilesystemEntry| false))
    }
}
