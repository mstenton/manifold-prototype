//! The usage record (§10.6): which thing was chosen, from which domain, and
//! what had been typed. Core writes it because Core performs every choice, and
//! hands each Provider only the counts for its own things.
//!
//! One line per choice, appended and never rewritten. It is read once, on the
//! first search that has text to refine, so opening the launcher costs nothing.

use std::{
    cell::{Cell, OnceCell},
    collections::HashMap,
    fs::{File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use manifold_provider::score::Used;

/// Choices older than this say nothing about habits now.
const REMEMBERED: u64 = 90 * 24 * 60 * 60;
/// Only the newest end is read, which bounds the cost however long it grows.
const READ: u64 = 512 * 1024;

type Choices = HashMap<(String, Vec<u8>), Vec<(u64, String)>>;

pub(crate) struct Usage {
    path: PathBuf,
    choices: OnceCell<Choices>,
    read_at: Cell<Option<(u64, std::time::SystemTime)>>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// Keeps a field to one column of one line, whatever bytes it holds.
fn escape(field: &[u8], line: &mut Vec<u8>) {
    for &byte in field {
        match byte {
            b'\\' => line.extend(b"\\\\"),
            b'\t' => line.extend(b"\\t"),
            b'\n' => line.extend(b"\\n"),
            _ => line.push(byte),
        }
    }
}

fn unescape(field: &[u8]) -> Vec<u8> {
    let mut bytes = field.iter().copied();
    std::iter::from_fn(|| {
        Some(match bytes.next()? {
            b'\\' => match bytes.next()? {
                b't' => b'\t',
                b'n' => b'\n',
                other => other,
            },
            other => other,
        })
    })
    .collect()
}

fn read(path: &PathBuf) -> std::io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    let skipped = file.metadata()?.len().saturating_sub(READ);
    file.seek(SeekFrom::Start(skipped))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    // Starting part way in lands inside a line.
    if skipped > 0 {
        let whole = bytes.iter().position(|&byte| byte == b'\n');
        bytes.drain(..whole.map_or(bytes.len(), |end| end + 1));
    }
    Ok(bytes)
}

/// A line that does not parse is skipped, not an error: losing one choice
/// costs a little ordering.
fn parse(bytes: &[u8], since: u64) -> Choices {
    let mut choices = Choices::new();
    for line in bytes.split(|&byte| byte == b'\n') {
        let mut fields = line.split(|&byte| byte == b'\t');
        let (Some(when), Some(domain), Some(key), Some(typed)) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let text = |field: &[u8]| String::from_utf8_lossy(&unescape(field)).into_owned();
        let Some(when) = std::str::from_utf8(when)
            .ok()
            .and_then(|when| when.parse::<u64>().ok())
            .filter(|when| *when >= since)
        else {
            continue;
        };
        choices
            .entry((text(domain), unescape(key)))
            .or_default()
            .push((when, text(typed)));
    }
    choices
}

/// The record's length and time, enough to tell that it has grown.
fn stamp(path: &Path) -> Option<(u64, std::time::SystemTime)> {
    let metadata = std::fs::metadata(path).ok()?;
    Some((metadata.len(), metadata.modified().ok()?))
}

impl Usage {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self {
            path,
            choices: OnceCell::new(),
            read_at: Cell::new(None),
        }
    }

    /// Forgets what was read if the file has changed since, so the next look
    /// includes what this Core, another, or another process has added. Called
    /// between sessions, not during one: the order under someone's hands does
    /// not shift.
    pub(crate) fn refresh(&mut self) {
        if stamp(&self.path) != self.read_at.get() {
            self.choices.take();
        }
    }

    fn choices(&self) -> &Choices {
        self.choices.get_or_init(|| {
            // Before the read: a line added in between is seen next time.
            self.read_at.set(stamp(&self.path));
            let bytes = read(&self.path).unwrap_or_default();
            parse(&bytes, now().saturating_sub(REMEMBERED))
        })
    }

    /// `typed` is lower case. A choice made after typing more counts for what
    /// is typed on the way there.
    pub(crate) fn used(&self, domain: &str, key: &[u8], typed: &str) -> Used {
        let Some(chosen) = self.choices().get(&(domain.to_string(), key.to_vec())) else {
            return Used::default();
        };
        let for_query = chosen
            .iter()
            .filter(|(_, then)| !typed.is_empty() && then.starts_with(typed))
            .count();
        Used {
            for_query: for_query as u32,
            total: chosen.len() as u32,
        }
    }

    /// Everything of a domain's that has been chosen lately.
    pub(crate) fn keys(&self, domain: &str) -> Vec<Vec<u8>> {
        self.choices()
            .keys()
            .filter(|(theirs, _)| theirs == domain)
            .map(|(_, key)| key.clone())
            .collect()
    }

    /// A record that cannot be written costs future ordering and nothing now,
    /// so the choice itself goes ahead. Readable by its owner alone.
    pub(crate) fn record(&self, domain: &str, key: &[u8], typed: &str) {
        let mut line = now().to_string().into_bytes();
        for field in [domain.as_bytes(), key, typed.as_bytes()] {
            line.push(b'\t');
            escape(field, &mut line);
        }
        line.push(b'\n');
        if let Some(folder) = self.path.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        let file = OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .open(&self.path);
        if let Ok(mut file) = file {
            let _ = file.write_all(&line);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_bytes_survive_a_line() {
        let awkward = b"a\tb\nc\\d\xff";
        let mut line = Vec::new();
        escape(awkward, &mut line);
        assert!(!line.contains(&b'\t') && !line.contains(&b'\n'));
        assert_eq!(unescape(&line), awkward);
    }

    #[test]
    fn old_and_broken_lines_are_ignored() {
        let choices = parse(b"5\tfiles\ta\tx\n500\tfiles\ta\ty\nnonsense\n", 100);
        assert_eq!(
            choices[&("files".to_string(), b"a".to_vec())],
            [(500, "y".to_string())]
        );
    }
}
