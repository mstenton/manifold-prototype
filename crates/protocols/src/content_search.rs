//! Searching inside files, and opening one to be edited.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use crate::FilesystemExclusion;

/// Which files are worth reading as text.
pub type ReadsAsText = Arc<dyn Fn(&Path) -> bool + Send + Sync>;

/// Finds `query` inside the files of one collection. The first request reads
/// them in the background; an empty query only starts that.
pub struct ContentSearchRequest {
    pub root: PathBuf,
    /// Names the collection, as for a snapshot read.
    pub exclusion: Arc<dyn FilesystemExclusion>,
    pub admits: ReadsAsText,
    pub query: String,
    pub limit: usize,
    /// How long after reading began this request will wait for it to finish.
    pub wait: Duration,
}

/// The first line of one file that holds the query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentMatch {
    pub path: PathBuf,
    /// Counted from one.
    pub line: u64,
    /// That line, cut down around the match.
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ContentMatches {
    /// Most recently changed file first.
    pub matches: Vec<ContentMatch>,
    pub complete: bool,
}

/// Open a file to be edited, at a line if one is known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditPathRequest {
    pub path: PathBuf,
    pub line: Option<u64>,
}
