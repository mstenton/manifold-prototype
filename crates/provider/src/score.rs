//! The scale every Provider weighs on (§10.6), so that results from domains
//! that know nothing of each other can be put in one order.
//!
//! How well the typed text names a thing comes in steps of a hundred. Every
//! other consideration is capped, and the caps sum to less than one step: what
//! a thing is, how it has been used, how recent and how near it is can order
//! things that match equally well, and never lift one over a better match.
//!
//! With nothing typed there is no match to refine, and only the kind of thing
//! counts, leaving each Provider's own listing order alone.

use std::{ops::Range, path::Path, time::SystemTime};

pub const EXACT: i64 = 300;
pub const WORD: i64 = 200;
pub const INSIDE: i64 = 100;

/// The most the kind of thing is worth.
pub const KIND: i64 = 40;
/// The most the usage record is worth (§10.6). Eight of the points under a
/// step are left over, for a thing found in more than one place.
pub const USE: i64 = 22;
/// The most being found in several places is worth.
pub const SOURCES: i64 = 8;
/// The most being recent is worth.
pub const RECENCY: i64 = 20;
/// The most being near the top of a tree is worth.
pub const DEPTH: i64 = 9;

const _: () = assert!(KIND + USE + RECENCY + DEPTH + SOURCES < INSIDE);

/// How well `query`, already lower case, names `name`: exactly, at the start
/// of a word, inside one, or not at all. Several words that are not found
/// together count as the weakest of them, and never as exact.
pub fn matched(name: &str, query: &str) -> i64 {
    let name = name.to_lowercase();
    let one = |query: &str| {
        if name == query {
            EXACT
        } else if name.starts_with(query)
            || name
                .split(|c: char| !c.is_alphanumeric())
                .any(|word| word.starts_with(query))
        {
            WORD
        } else if name.contains(query) {
            INSIDE
        } else {
            0
        }
    };
    match one(query) {
        0 => query
            .split_whitespace()
            .map(one)
            .min()
            .map_or(0, |weakest| weakest.min(WORD)),
        found => found,
    }
}

/// Where `query`, already lower case, appears in `name`, as byte ranges in
/// `name` in order and not overlapping: the sibling of [`matched`], so that a
/// Frontend can show what the weight was earned by. The whole query where it
/// is found together, else each of its words, if all of them are. A word is taken at the start of
/// a word in `name` where it appears there, and anywhere otherwise, as
/// `matched` prefers.
///
/// Empty where nothing is found, and also where lower-casing changes the
/// text's length, since offsets in the lower-cased copy would then not be
/// offsets in `name`.
pub fn spans(name: &str, query: &str) -> Vec<Range<usize>> {
    let lower = name.to_lowercase();
    if lower.len() != name.len() || query.is_empty() {
        return Vec::new();
    }
    let find = |needle: &str| -> Option<Range<usize>> {
        let at_word_start = |at: &usize| {
            *at == 0
                || lower[..*at]
                    .chars()
                    .next_back()
                    .is_some_and(|before| !before.is_alphanumeric())
        };
        let starts: Vec<usize> = lower.match_indices(needle).map(|(at, _)| at).collect();
        let start = starts
            .iter()
            .copied()
            .find(at_word_start)
            .or_else(|| starts.first().copied())?;
        Some(start..start + needle.len())
    };
    let mut found: Vec<Range<usize>> = match find(query) {
        Some(whole) => vec![whole],
        // Every word, or nothing: `matched` gives no credit for some of them.
        None => query
            .split_whitespace()
            .map(find)
            .collect::<Option<Vec<_>>>()
            .unwrap_or_default(),
    };
    found.sort_by_key(|range| range.start);
    // Words that touch or overlap are one run.
    let mut merged: Vec<Range<usize>> = Vec::new();
    for range in found {
        match merged.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => merged.push(range),
        }
    }
    merged
}

/// Points for how long ago something last happened.
pub fn recency(when: Option<SystemTime>, now: SystemTime) -> i64 {
    const DAY: u64 = 24 * 60 * 60;
    let Some(when) = when else { return 0 };
    // A time ahead of the clock is as recent as can be.
    let age = now.duration_since(when).map_or(0, |age| age.as_secs());
    match age {
        _ if age < DAY => RECENCY,
        _ if age < 7 * DAY => 15,
        _ if age < 30 * DAY => 10,
        _ if age < 365 * DAY => 5,
        _ => 0,
    }
}

/// Points for how near `path` is to `root`: all of them directly inside it,
/// one fewer for each folder further down, and none for anything hidden.
///
/// Read as bytes in one pass, because a file search asks this of every match
/// in a tree (§1.2) and `Path::components` costs ten times as much.
pub fn nearness(path: &Path, root: &Path) -> i64 {
    let path = path.as_os_str().as_encoded_bytes();
    let root = root.as_os_str().as_encoded_bytes();
    let below = path.strip_prefix(root).unwrap_or(path);
    let below = below.strip_prefix(b"/").unwrap_or(below);
    if below.starts_with(b".") {
        return 0;
    }
    let mut folders = 0;
    for pair in below.windows(2) {
        if pair[0] == b'/' {
            if pair[1] == b'.' {
                return 0;
            }
            folders += 1;
        }
    }
    (DEPTH - folders).max(0)
}

/// Points for a thing found in `sources` places: nothing for one, then most
/// of it for a second, and the rest for any more. The caller adds it to the
/// best of the weights each place gave it.
pub fn corroboration(sources: usize) -> i64 {
    match sources {
        0 | 1 => 0,
        2 => 5,
        _ => SOURCES,
    }
}

/// What the usage record says about one thing (§10.6).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Used {
    /// Times it was chosen after typing what is typed now, or more of it.
    pub for_query: u32,
    /// Times it was chosen at all.
    pub total: u32,
}

impl Used {
    /// A habit with these letters outweighs any amount of use without them.
    fn points(self) -> i64 {
        let habit = match self.for_query {
            0 => 0,
            times => 10 + i64::from(times.min(5)),
        };
        (habit + i64::from(self.total.min(7))).min(USE)
    }
}

/// One thing's weight, built from what its Provider knows about it.
#[derive(Debug, Clone)]
pub struct Score {
    query: String,
    matched: i64,
    kind: i64,
    used: i64,
    recency: i64,
    nearness: i64,
}

impl Score {
    pub fn new(query: &str) -> Self {
        Self {
            query: query.trim().to_lowercase(),
            matched: 0,
            kind: 0,
            used: 0,
            recency: 0,
            nearness: 0,
        }
    }

    /// What the thing is called. The best of several names counts.
    pub fn name(mut self, name: &str) -> Self {
        self.matched = self.matched.max(matched(name, &self.query));
        self
    }

    /// Something else it can be found by, such as an address or a keyword:
    /// worth one step less than the same match on its name.
    pub fn also(mut self, text: &str) -> Self {
        self.matched = self.matched.max(matched(text, &self.query) - INSIDE);
        self
    }

    pub fn kind(mut self, points: i64) -> Self {
        self.kind = points.clamp(0, KIND);
        self
    }

    pub fn used(mut self, used: Used) -> Self {
        self.used = used.points();
        self
    }

    pub fn recent(mut self, when: Option<SystemTime>) -> Self {
        self.recency = recency(when, SystemTime::now());
        self
    }

    pub fn near(mut self, path: &Path, root: &Path) -> Self {
        self.nearness = nearness(path, root);
        self
    }

    pub fn total(self) -> i64 {
        if self.query.is_empty() {
            return self.kind;
        }
        self.matched + self.kind + self.used + self.recency + self.nearness
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn matching_comes_in_steps() {
        assert_eq!(matched("Steam", "steam"), EXACT);
        assert_eq!(matched("steam.txt", "steam"), WORD);
        assert_eq!(matched("my-notes.md", "notes"), WORD);
        assert_eq!(matched("qutebrowser", "browser"), INSIDE);
        assert_eq!(matched("Steam", "fire"), 0);
        assert_eq!(matched("My Notes", "notes my"), WORD);
        assert_eq!(matched("My Notes", "notes fire"), 0);
    }

    #[test]
    fn spans_show_where_the_query_was_found() {
        let one = |start, end| std::iter::once(start..end).collect::<Vec<_>>();
        assert_eq!(spans("Steam", "steam"), one(0, 5));
        assert_eq!(spans("my-notes.md", "notes"), one(3, 8));
        // A word start is preferred to an earlier match inside a word.
        assert_eq!(spans("snotes notes", "notes"), one(7, 12));
        // Words not found together are each marked, in text order.
        assert_eq!(spans("My Notes", "notes my"), [0..2, 3..8]);
        // Touching words are one run.
        assert_eq!(spans("notesmy", "my notes"), one(0, 7));
        assert!(spans("Steam", "fire").is_empty());
        assert!(spans("Steam", "").is_empty());
        // One word missing is no match at all.
        assert!(spans("My Notes", "notes fire").is_empty());
    }

    #[test]
    fn spans_and_matched_agree_on_whether_anything_was_found() {
        for (name, query) in [
            ("Steam", "steam"),
            ("steam.txt", "steam"),
            ("qutebrowser", "browser"),
            ("My Notes", "notes my"),
            ("My Notes", "notes fire"),
            ("Steam", "fire"),
        ] {
            assert_eq!(
                matched(name, query) > 0,
                !spans(name, query).is_empty(),
                "{name:?} for {query:?}"
            );
        }
    }

    #[test]
    fn spans_are_given_up_where_lowercasing_moves_the_offsets() {
        // U+0130 lower-cases to two characters, so offsets would be wrong.
        assert!(spans("İstanbul", "stan").is_empty());
    }

    #[test]
    fn nothing_else_outweighs_a_better_match() {
        let now = Some(SystemTime::now());
        let favoured = Score::new("fire")
            .name("Firefox")
            .kind(1000)
            .recent(now)
            .near(Path::new("/home/a"), Path::new("/home"));
        let plain = Score::new("fire").name("fire");
        assert!(favoured.total() < plain.total());
    }

    #[test]
    fn more_places_score_more_but_only_so_far() {
        assert_eq!(corroboration(1), 0);
        assert!(corroboration(2) < corroboration(3));
        assert_eq!(corroboration(30), SOURCES);
    }

    #[test]
    fn a_habit_with_these_letters_beats_general_use() {
        let points = |for_query, total| Used { for_query, total }.points();
        assert!(points(1, 1) > points(0, 100));
        assert!(points(3, 3) > points(1, 3));
        assert_eq!(points(100, 100), USE);
    }

    #[test]
    fn with_nothing_typed_only_the_kind_counts() {
        let score = Score::new("")
            .name("a")
            .kind(10)
            .recent(Some(SystemTime::now()));
        assert_eq!(score.total(), 10);
    }

    #[test]
    fn nearer_and_newer_score_more() {
        let root = Path::new("/home");
        assert_eq!(nearness(Path::new("/home/a.txt"), root), DEPTH);
        assert_eq!(nearness(Path::new("/home/x/y/a.txt"), root), DEPTH - 2);
        assert_eq!(nearness(Path::new("/home/.config/a"), root), 0);
        assert_eq!(nearness(Path::new("/home/x/.a"), root), 0);
        assert_eq!(nearness(Path::new("/x/a"), Path::new("/")), DEPTH - 1);
        let now = SystemTime::now();
        let ago = |days: u64| Some(now - Duration::from_secs(days * 86_400 + 60));
        assert!(recency(ago(0), now) > recency(ago(3), now));
        assert!(recency(ago(3), now) > recency(ago(400), now));
        assert_eq!(recency(None, now), 0);
    }
}
