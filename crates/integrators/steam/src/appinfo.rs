//! Steam's `appinfo.vdf`: what the client knows of every app it has seen, in
//! Valve's binary key-value format. Only the entries asked for are read, so
//! the cost follows the library and not the five megabytes of file.
//!
//! Version 41 only (the string table at the end names every key). An older or
//! newer file reads as nothing: no genres is a smaller launcher, never a wrong
//! one.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const VERSION: u32 = 41;
/// Before an entry's key-value data: state, update time, token, two hashes and
/// a change number.
const ENTRY_HEADER: usize = 60;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct App {
    pub name: Option<String>,
    /// `game`, `dlc`, `tool`, lowercased.
    pub kind: Option<String>,
    /// Valve's numeric genre ids.
    pub genres: Vec<u32>,
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// The strings keys are named by, from the table at the file's end.
fn strings(bytes: &[u8], table: usize) -> Option<Vec<String>> {
    let count = word(bytes, table)? as usize;
    let mut strings = Vec::with_capacity(count);
    let mut at = table + 4;
    for _ in 0..count {
        let end = at + bytes.get(at..)?.iter().position(|byte| *byte == 0)?;
        strings.push(String::from_utf8_lossy(&bytes[at..end]).into_owned());
        at = end + 1;
    }
    Some(strings)
}

enum Value {
    Text(String),
    Number(u64),
    Map(Vec<(String, Value)>),
}

/// Steps over a map without building it: depots, launch options and the rest
/// are most of an entry and none of what is wanted.
fn skip(bytes: &[u8], at: &mut usize) -> Option<()> {
    loop {
        let kind = *bytes.get(*at)?;
        *at += 1;
        if kind == 8 {
            return Some(());
        }
        *at += 4;
        match kind {
            0 => skip(bytes, at)?,
            1 => *at += bytes.get(*at..)?.iter().position(|byte| *byte == 0)? + 1,
            2..=4 | 6 => *at += 4,
            7 | 10 => *at += 8,
            _ => return None,
        }
    }
}

/// `depth` 0 is an entry's top, whose only map of interest is `appinfo`; 1 is
/// inside it, where only `common` is kept; below that everything is.
fn map(
    bytes: &[u8],
    at: &mut usize,
    strings: &[String],
    depth: u8,
) -> Option<Vec<(String, Value)>> {
    let mut entries = Vec::new();
    loop {
        let kind = *bytes.get(*at)?;
        *at += 1;
        if kind == 8 {
            return Some(entries);
        }
        let key = strings.get(word(bytes, *at)? as usize)?;
        *at += 4;
        let value = match kind {
            0 if (depth == 0 && key != "appinfo") || (depth == 1 && key != "common") => {
                skip(bytes, at)?;
                continue;
            }
            0 => Value::Map(map(bytes, at, strings, depth + 1)?),
            1 => {
                let end = *at + bytes.get(*at..)?.iter().position(|byte| *byte == 0)?;
                let text = String::from_utf8_lossy(&bytes[*at..end]).into_owned();
                *at = end + 1;
                Value::Text(text)
            }
            2..=4 | 6 => {
                let number = word(bytes, *at)?;
                *at += 4;
                Value::Number(u64::from(number))
            }
            7 | 10 => {
                let number = u64::from_le_bytes(bytes.get(*at..*at + 8)?.try_into().ok()?);
                *at += 8;
                Value::Number(number)
            }
            _ => return None,
        };
        entries.push((key.clone(), value));
    }
}

fn find<'a>(entries: &'a [(String, Value)], name: &str) -> Option<&'a Value> {
    entries
        .iter()
        .find_map(|(key, value)| (key == name).then_some(value))
}

fn app(entries: &[(String, Value)]) -> App {
    let Some(Value::Map(info)) = find(entries, "appinfo") else {
        return App::default();
    };
    let Some(Value::Map(common)) = find(info, "common") else {
        return App::default();
    };
    let text = |name| match find(common, name) {
        Some(Value::Text(text)) => Some(text.clone()),
        _ => None,
    };
    let genres = match find(common, "genres") {
        Some(Value::Map(genres)) => genres
            .iter()
            .filter_map(|(_, value)| match value {
                Value::Number(number) => u32::try_from(*number).ok(),
                Value::Text(text) => text.parse().ok(),
                Value::Map(_) => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    App {
        name: text("name"),
        kind: text("type").map(|kind| kind.to_lowercase()),
        genres,
    }
}

/// The apps in `wanted` that the file knows. Nothing if it cannot be read or
/// is not the version this understands.
pub(crate) fn read(path: &Path, wanted: &BTreeSet<u32>) -> BTreeMap<u32, App> {
    let Ok(bytes) = std::fs::read(path) else {
        return BTreeMap::new();
    };
    read_bytes(&bytes, wanted).unwrap_or_default()
}

fn read_bytes(bytes: &[u8], wanted: &BTreeSet<u32>) -> Option<BTreeMap<u32, App>> {
    if word(bytes, 0)? & 0xff != VERSION {
        return None;
    }
    let table = usize::try_from(i64::from_le_bytes(bytes.get(8..16)?.try_into().ok()?)).ok()?;
    let strings = strings(bytes, table)?;
    let mut found = BTreeMap::new();
    let mut at = 16;
    while at + 8 <= table {
        let (id, size) = (word(bytes, at)?, word(bytes, at + 4)? as usize);
        if id == 0 {
            break;
        }
        let body = at + 8;
        if wanted.contains(&id) {
            let mut cursor = body + ENTRY_HEADER;
            if let Some(entries) = map(bytes, &mut cursor, &strings, 0) {
                found.insert(id, app(&entries));
            }
        }
        at = body + size;
    }
    Some(found)
}

/// Valve's genre ids. They are Steam's own and have not changed.
pub(crate) fn genre(id: u32) -> Option<&'static str> {
    Some(match id {
        1 => "Action",
        2 => "Strategy",
        3 => "RPG",
        4 => "Casual",
        9 => "Racing",
        18 => "Sports",
        23 => "Indie",
        25 => "Adventure",
        28 => "Simulation",
        29 => "Massively Multiplayer",
        37 => "Free to Play",
        70 => "Early Access",
        _ => return None,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A version-41 file holding the given apps: `(id, name, type, genres)`.
    pub(crate) fn file(apps: &[(u32, &str, &str, &[u32])]) -> Vec<u8> {
        let keys = [
            "appinfo", "common", "name", "type", "genres", "0", "1", "2", "3",
        ];
        let index = |key: &str| keys.iter().position(|k| *k == key).unwrap() as u32;
        let mut body = Vec::new();
        for (id, name, kind, genres) in apps {
            let mut kv = Vec::new();
            let key = |kv: &mut Vec<u8>, kind: u8, name: &str| {
                kv.push(kind);
                kv.extend(index(name).to_le_bytes());
            };
            key(&mut kv, 0, "appinfo");
            key(&mut kv, 0, "common");
            key(&mut kv, 1, "name");
            kv.extend(name.bytes().chain([0]));
            key(&mut kv, 1, "type");
            kv.extend(kind.bytes().chain([0]));
            key(&mut kv, 0, "genres");
            for (position, genre) in genres.iter().enumerate() {
                key(&mut kv, 2, &position.to_string());
                kv.extend(genre.to_le_bytes());
            }
            kv.extend([8, 8, 8, 8]);
            let size = (ENTRY_HEADER + kv.len()) as u32;
            body.extend(id.to_le_bytes());
            body.extend(size.to_le_bytes());
            body.extend([0; ENTRY_HEADER]);
            body.extend(kv);
        }
        body.extend(0_u32.to_le_bytes());
        let table = 16 + body.len();
        let mut file = Vec::new();
        file.extend((0x0756_4400 | VERSION).to_le_bytes());
        file.extend(1_u32.to_le_bytes());
        file.extend((table as i64).to_le_bytes());
        file.extend(body);
        file.extend((keys.len() as u32).to_le_bytes());
        for key in keys {
            file.extend(key.bytes().chain([0]));
        }
        file
    }

    #[test]
    fn only_the_apps_asked_for_are_read_with_their_name_type_and_genres() {
        let bytes = file(&[
            (10, "First", "Game", &[1, 23]),
            (20, "Second", "DLC", &[]),
            (30, "Third", "game", &[3]),
        ]);
        let found = read_bytes(&bytes, &BTreeSet::from([10, 30, 99])).unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(
            found[&10],
            App {
                name: Some("First".into()),
                kind: Some("game".into()),
                genres: vec![1, 23],
            }
        );
        assert_eq!(found[&30].genres, [3]);
    }

    #[test]
    fn another_version_or_a_truncated_file_reads_as_nothing_and_never_panics() {
        let mut bytes = file(&[(10, "First", "game", &[1])]);
        let wanted = BTreeSet::from([10]);
        assert_eq!(read_bytes(&bytes, &wanted).unwrap().len(), 1);
        for cut in [0, 7, 20, 40, bytes.len() - 5] {
            let _ = read_bytes(&bytes[..cut], &wanted);
        }
        bytes[0] = 40;
        assert!(read_bytes(&bytes, &wanted).is_none());
    }

    #[test]
    fn genres_are_named_and_an_unknown_one_is_not() {
        assert_eq!(genre(3), Some("RPG"));
        assert_eq!(genre(23), Some("Indie"));
        assert_eq!(genre(99_999), None);
    }
}
