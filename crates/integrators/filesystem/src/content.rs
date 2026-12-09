//! Text held in memory so that a search of it is a scan, not a walk and a
//! read per keystroke (§1.2).

use std::{
    path::PathBuf,
    sync::{Arc, Condvar, Mutex},
    time::{Instant, SystemTime},
};

use manifold_protocols::{ContentMatch, ContentMatches, ReadsAsText};

use crate::SharedSnapshot;

/// A file larger than this is data more often than writing.
const FILE_LIMIT: u64 = 512 * 1024;
/// What one session will hold.
const TOTAL_LIMIT: usize = 128 * 1024 * 1024;
const READERS: usize = 3;
const BEFORE_MATCH: usize = 24;
const SHOWN: usize = 120;

struct Document {
    path: PathBuf,
    modified: SystemTime,
    text: String,
    /// ASCII-lowercased, so offsets into it are offsets into `text`.
    lower: String,
}

#[derive(Default)]
struct Shared {
    /// `None` until everything has been read.
    documents: Mutex<Option<Arc<Vec<Document>>>>,
    finished: Condvar,
}

pub(crate) struct ContentIndex {
    pub(crate) started: Instant,
    shared: Arc<Shared>,
}

impl ContentIndex {
    /// Reads in the background, once the walk that names the files is done.
    pub(crate) fn start(snapshot: Arc<SharedSnapshot>, admits: ReadsAsText) -> Self {
        let shared = Arc::new(Shared::default());
        let worker = Arc::clone(&shared);
        let started = Instant::now();
        std::thread::spawn(move || {
            let documents = read_all(&snapshot, &admits);
            if let Ok(mut slot) = worker.documents.lock() {
                *slot = Some(Arc::new(documents));
            }
            worker.finished.notify_all();
        });
        Self { started, shared }
    }

    /// The documents, if reading is over by `deadline`.
    fn ready(&self, deadline: Instant) -> Option<Arc<Vec<Document>>> {
        let slot = self.shared.documents.lock().ok()?;
        let (slot, _) = self
            .shared
            .finished
            .wait_timeout_while(
                slot,
                deadline.saturating_duration_since(Instant::now()),
                |slot| slot.is_none(),
            )
            .ok()?;
        slot.clone()
    }

    pub(crate) fn search(&self, query: &str, limit: usize, deadline: Instant) -> ContentMatches {
        if query.is_empty() {
            return ContentMatches::default();
        }
        let Some(documents) = self.ready(deadline) else {
            return ContentMatches::default();
        };
        let needle = query.to_ascii_lowercase();
        let finder = memchr::memmem::Finder::new(needle.as_bytes());
        ContentMatches {
            // Already newest first, so the search stops at `limit`.
            matches: documents
                .iter()
                .filter_map(|document| {
                    let at = finder.find(document.lower.as_bytes())?;
                    Some(found(document, at))
                })
                .take(limit)
                .collect(),
            complete: true,
        }
    }
}

fn found(document: &Document, at: usize) -> ContentMatch {
    let before = &document.text[..at];
    let start = before.rfind('\n').map_or(0, |newline| newline + 1);
    let end = document.text[at..]
        .find('\n')
        .map_or(document.text.len(), |newline| at + newline);
    let line = &document.text[start..end];
    // Keep a little of what leads up to the match, so it is in view.
    let skip = line[..at - start]
        .chars()
        .count()
        .saturating_sub(BEFORE_MATCH);
    let mut text: String = line.chars().skip(skip).take(SHOWN).collect();
    text = text.trim().to_string();
    if skip > 0 {
        text.insert(0, '\u{2026}');
    }
    ContentMatch {
        path: document.path.clone(),
        line: memchr::memchr_iter(b'\n', before.as_bytes()).count() as u64 + 1,
        text,
    }
}

fn read(path: &PathBuf) -> Option<Document> {
    let metadata = std::fs::symlink_metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > FILE_LIMIT {
        return None;
    }
    let text = String::from_utf8(std::fs::read(path).ok()?).ok()?;
    if text.contains('\0') {
        return None;
    }
    Some(Document {
        path: path.clone(),
        modified: metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH),
        lower: text.to_ascii_lowercase(),
        text,
    })
}

fn read_all(snapshot: &SharedSnapshot, admits: &ReadsAsText) -> Vec<Document> {
    let batches = {
        let Ok(slot) = snapshot.snapshot.lock() else {
            return Vec::new();
        };
        let Ok(slot) = snapshot.finished.wait_while(slot, |slot| !slot.complete) else {
            return Vec::new();
        };
        slot.batches.clone()
    };
    let paths: Vec<PathBuf> = batches
        .iter()
        .flat_map(|batch| batch.entries())
        .filter(|entry| !entry.is_directory && admits(&entry.path))
        .map(|entry| entry.path.clone())
        .collect();
    let share = paths.len().div_ceil(READERS).max(1);
    let mut documents: Vec<Document> = std::thread::scope(|scope| {
        let readers: Vec<_> = paths
            .chunks(share)
            .map(|chunk| scope.spawn(move || chunk.iter().filter_map(read).collect::<Vec<_>>()))
            .collect();
        readers
            .into_iter()
            .flat_map(|reader| reader.join().unwrap_or_default())
            .collect()
    });
    documents.sort_by_key(|document| std::cmp::Reverse(document.modified));
    let mut held = 0;
    documents.retain(|document| {
        held += document.text.len();
        held <= TOTAL_LIMIT
    });
    documents
}
