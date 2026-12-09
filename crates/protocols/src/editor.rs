//! What a running text editor holds, and what can be asked of it.

use std::path::PathBuf;

#[derive(Debug, Clone, Copy)]
pub struct EditorStateRequest;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorBuffer {
    pub name: String,
    pub file: Option<PathBuf>,
    /// Changed since it was saved.
    pub unsaved: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EditorState {
    pub buffers: Vec<EditorBuffer>,
    /// Files edited lately, newest first.
    pub recent: Vec<PathBuf>,
}

#[derive(Debug, Clone, Copy)]
pub struct AgendaRequest;

/// An unfinished entry: something to do, or something with a date.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgendaEntry {
    pub title: String,
    pub state: Option<String>,
    /// Days from today to its date; negative once that has passed.
    pub days: Option<i64>,
    pub deadline: bool,
    pub file: PathBuf,
    pub line: u64,
}

#[derive(Debug, Clone, Copy)]
pub struct CaptureTargetsRequest;

/// Somewhere a new entry can be written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureTarget {
    pub id: String,
    pub label: String,
    pub file: PathBuf,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CaptureRequest {
    pub target: String,
    pub title: String,
    pub body: String,
    /// As typed: a day name, `+3d`, a date.
    pub when: Option<String>,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BufferOperation {
    Show,
    Save,
    Close,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BufferRequest {
    pub name: String,
    pub operation: BufferOperation,
}

/// Mark an entry done, if it is still where it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompleteEntryRequest {
    pub file: PathBuf,
    pub line: u64,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditorPlace {
    Agenda,
    Scratch,
    Directory(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenEditorPlaceRequest {
    pub place: EditorPlace,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForgetRecentRequest {
    pub path: PathBuf,
}
