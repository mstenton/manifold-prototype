use std::path::PathBuf;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

/// The facts a filesystem walk already obtains for each entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilesystemEntry {
    pub path: PathBuf,
    pub is_directory: bool,
}

/// A caller-owned visibility policy for a filesystem snapshot. The Integrator
/// owns collection and lifetime; Providers retain their domain policy (§4).
///
/// It is asked once per entry, from the Integrator's walk threads, in no
/// particular order across directories. An excluded directory is not descended
/// into, so an entry's ancestors have always been admitted before it is asked
/// about.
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

/// One policy for every caller that excludes nothing, so that they share a
/// collection.
static UNFILTERED: LazyLock<Arc<dyn FilesystemExclusion>> =
    LazyLock::new(|| Arc::new(|_: &FilesystemEntry| false));

/// Reads the session-local snapshot of `root` under one policy. The first read
/// starts a collection that runs to completion on its own; every read returns
/// what it has reached so far.
pub struct FilesystemSnapshotReadRequest {
    pub root: PathBuf,
    /// Identifies the collection along with `root`: pass the same `Arc` to
    /// read the same snapshot.
    pub exclusion: Arc<dyn FilesystemExclusion>,
    /// How long after the collection began this read is willing to wait for it
    /// to finish. Once that moment has passed, no read waits.
    pub wait: Duration,
}

impl FilesystemSnapshotReadRequest {
    pub fn new(root: impl Into<PathBuf>, exclusion: Arc<dyn FilesystemExclusion>) -> Self {
        Self {
            root: root.into(),
            exclusion,
            wait: Duration::ZERO,
        }
    }

    pub fn unfiltered(root: impl Into<PathBuf>) -> Self {
        Self::new(root, Arc::clone(&UNFILTERED))
    }

    pub fn waiting(mut self, wait: Duration) -> Self {
        self.wait = wait;
        self
    }
}

/// What a collection has reached. Batches are only ever appended, and shared
/// rather than copied, so a read costs the same however large the tree is.
#[derive(Debug, Clone, Default)]
pub struct FilesystemSnapshot {
    pub batches: Vec<Arc<[FilesystemEntry]>>,
    /// False means the answer drawn from this is partial (§6.2).
    pub complete: bool,
}

impl FilesystemSnapshot {
    pub fn completed(entries: Vec<FilesystemEntry>) -> Self {
        Self {
            batches: vec![entries.into()],
            complete: true,
        }
    }

    pub fn entries(&self) -> impl Iterator<Item = &FilesystemEntry> {
        self.batches.iter().flat_map(|batch| batch.iter())
    }
}
