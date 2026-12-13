use std::path::PathBuf;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

/// The facts a filesystem walk already obtains for each entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilesystemEntry {
    pub path: PathBuf,
    pub is_directory: bool,
    /// What the walk read of the entry alongside its name, when it was asked
    /// to. Kept in the snapshot so that a request over size or time is a
    /// comparison against memory, not a stat per name on the keystroke path
    /// (§1.2).
    pub measure: Option<Measure>,
}

/// An entry's size and when it was last changed, as the walk saw them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Measure {
    /// Bytes. A directory's own size is not a quantity anyone asks about, so it
    /// is carried as the filesystem reports it and not interpreted.
    pub size: u64,
    /// Seconds since the epoch.
    pub modified: i64,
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
    /// What this policy is made from, where that says everything about what it
    /// excludes: two of one root that answer alike may share a walk. `None`
    /// is a policy like no other.
    fn made_from(&self) -> Option<&[u8]> {
        None
    }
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

/// A run of entries with their names already lowercased into one buffer, so
/// that a name search is a single scan rather than a visit to every path. It
/// is built where the entries are collected, off the keystroke path (§1.2).
#[derive(Debug, Default)]
pub struct FilesystemBatch {
    entries: Vec<FilesystemEntry>,
    // Every lowercased basename, each followed by NUL, which no name contains.
    names: String,
    // Where each name's NUL sits.
    ends: Vec<u32>,
}

impl FilesystemBatch {
    pub fn new(entries: Vec<FilesystemEntry>) -> Self {
        let mut names = String::new();
        let mut ends = Vec::with_capacity(entries.len());
        for entry in &entries {
            if let Some(name) = entry.path.file_name() {
                let name = name.to_string_lossy();
                if name.is_ascii() {
                    let start = names.len();
                    names.push_str(&name);
                    names[start..].make_ascii_lowercase();
                } else {
                    names.push_str(&name.to_lowercase());
                }
            }
            ends.push(u32::try_from(names.len()).expect("a batch of names fits in 4 GiB"));
            names.push('\0');
        }
        Self {
            entries,
            names,
            ends,
        }
    }

    pub fn entries(&self) -> &[FilesystemEntry] {
        &self.entries
    }

    /// The buffer to scan. A match for text without NUL lies within one name.
    pub fn names(&self) -> &str {
        &self.names
    }

    /// The lowercased basename of entry `index`.
    pub fn name(&self, index: usize) -> &str {
        let start = index
            .checked_sub(1)
            .map_or(0, |previous| self.ends[previous] as usize + 1);
        &self.names[start..self.ends[index] as usize]
    }

    /// The entry whose name covers `offset` of `names`, searching forward from
    /// `from`. Scan matches arrive in order, so the cursor only advances.
    pub fn index_at(&self, from: usize, offset: usize) -> usize {
        from + self.ends[from..]
            .iter()
            .position(|end| offset < *end as usize)
            .expect("offset lies within a name")
    }
}

/// What a collection has reached. Batches are only ever appended, and shared
/// rather than copied, so a read costs the same however large the tree is.
#[derive(Debug, Clone, Default)]
pub struct FilesystemSnapshot {
    pub batches: Vec<Arc<FilesystemBatch>>,
    /// False means the answer drawn from this is partial (§6.2).
    pub complete: bool,
}

impl FilesystemSnapshot {
    pub fn completed(entries: Vec<FilesystemEntry>) -> Self {
        Self {
            batches: vec![Arc::new(FilesystemBatch::new(entries))],
            complete: true,
        }
    }

    pub fn entries(&self) -> impl Iterator<Item = &FilesystemEntry> {
        self.batches.iter().flat_map(|batch| batch.entries())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_batch_maps_each_scan_position_back_to_its_entry() {
        let batch = FilesystemBatch::new(
            ["/a/README.md", "/a/\u{c9}t\u{e9}", "/a/notes"]
                .map(|path| FilesystemEntry {
                    path: path.into(),
                    is_directory: false,
                    measure: None,
                })
                .into(),
        );

        assert_eq!(batch.name(0), "readme.md");
        assert_eq!(batch.name(1), "\u{e9}t\u{e9}");
        assert_eq!(batch.name(2), "notes");
        let offset = batch.names().find("note").unwrap();
        assert_eq!(batch.index_at(0, offset), 2);
        assert_eq!(batch.index_at(0, 0), 0);
    }
}
