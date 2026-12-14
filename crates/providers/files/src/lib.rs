//! The files Provider (§17: Files is stage one): fresh one-level listings
//! for its root and containers (§8.2), plus recursive search from a
//! background walk.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant, SystemTime};

use manifold_protocols::{
    ContentMatch, ContentMatches, ContentSearchRequest, FilesystemEntry, FilesystemExclusion,
    FilesystemSnapshot, FilesystemSnapshotReadRequest, Measure,
};
use manifold_provider::score::{DEPTH, Score, Used, nearness};
use manifold_provider::{Presents, Provider, SearchResult, SourceAccess, age};
use manifold_vocab::{
    Attribute, AttributeName, AttributeShape, CardKey, CardVisual, CommittedToken,
    CommittedTokenKind, Conditions, Detail, Facet, FacetContract, IdentityKey, Integers, Item,
    ItemId, Meaning, Modifier, ModifierId, PresentationHints, Registrations, RelationName,
    RelationOffer, ScopeName, Sighting, SourceRequest, Unavailable, Unit, ValueKind,
    VisualProminence,
};

const PARENT_GLYPH: &str = "\u{f060}";
const PARENT_LABEL: &str = "..";

const PROVENANCE: &str = "files";
const DIRECTORY_GLYPH: &str = "\u{f07b}";
const FILE_GLYPH: &str = "\u{f15b}";
/// Marks a card that opens onto more.
const CHEVRON: &str = "\u{f105}";

const PATH_ATTRIBUTE: &str = "path";
const SIZE_ATTRIBUTE: &str = "size";
const MODIFIED_ATTRIBUTE: &str = "modified";
const MIME_TYPE_ATTRIBUTE: &str = "mime-type";
const WIDTH_ATTRIBUTE: &str = "width";
const HEIGHT_ATTRIBUTE: &str = "height";
const PATH_FACET: &str = "path";
const CONTAINER_FACET: &str = "container";
const HIDDEN_MODIFIER: &str = "files:hidden";
const DIR_MODIFIER: &str = "files:dir";
const FILE_MODIFIER: &str = "files:file";
const SIZE_MODIFIER: &str = "files:size";
const MODIFIED_MODIFIER: &str = "files:modified";
const NEWEST_MODIFIER: &str = "files:newest";
const OLDEST_MODIFIER: &str = "files:oldest";
const LARGEST_MODIFIER: &str = "files:largest";
const SMALLEST_MODIFIER: &str = "files:smallest";

/// How long a search may spend reading metadata to apply a size or an age. The
/// name walk keeps none, so each name that passes the cheaper tests costs a
/// stat; a filter that matches almost nothing would otherwise stat the whole
/// tree inside one keystroke (measured at 1.4 s on a real home, §1.2). Past
/// this the answer is what was found so far, and says so.
const MEASURE_BUDGET: Duration = Duration::from_millis(50);
/// How many matches an ordered search keeps before choosing the best of them.
const ORDERED_SCAN: usize = 200_000;
const TYPE_MODIFIER_PREFIX: &str = "files:type:";
const MIME_DATABASE_DIR: &str = "/usr/share/mime";
const TYPE_CANDIDATE_LIMIT: usize = 64;
const PARENT_RELATION: &str = "parent";
const OPENABLE_FACET: &str = "openable";
const TEXT_FACET: &str = "text-file";
const LINE_ATTRIBUTE: &str = "line";
/// What was found inside a file, for whoever shows it (§10.2).
const MATCHED_ATTRIBUTE: &str = "matched-text";
const CONTENT_MODIFIER: &str = "files:content";
/// Shorter than this matches nearly every file.
const CONTENT_QUERY: usize = 3;
/// How many files matched by content sit beside those matched by name.
const CONTENT_SHOWN: usize = 12;
const CONTENT_WAIT: Duration = Duration::from_millis(120);
/// Endings that hold writing but which the MIME database does not call text.
const TEXT_ENDINGS: &[&str] = &[
    "bash", "c", "cfg", "conf", "cpp", "css", "csv", "el", "fish", "go", "h", "hpp", "html", "ini",
    "java", "js", "json", "jsx", "lisp", "lua", "md", "nix", "org", "py", "rb", "rs", "rst", "scm",
    "sh", "sql", "tex", "toml", "ts", "tsx", "txt", "vim", "xml", "yaml", "yml", "zig", "zsh",
];
// This is intentionally only a disambiguation layer over the installed MIME
// database: an override may name only a MIME type the database already has.
const MIME_NAME_OVERRIDES: &[(&str, &str)] = &[];
// How long after the walk begins a search will wait for it to finish (§1.2).
// Past that, the answer is whatever has been reached, marked partial (§6.2).
const WALK_WAIT: Duration = Duration::from_millis(20);
#[cfg(test)]
const TEST_RESULT_BUDGET: usize = 50;
// PNG needs 24 bytes. JPEG frame markers can follow metadata segments, but
// probing beyond this fixed header budget would turn image inspection into an
// unbounded file read.
const IMAGE_HEADER_READ_LIMIT: u64 = 8 * 1024;

/// Lists one directory, fresh, on every `search` — the same "a Provider
/// is stateless about results; the Layer holds them" shape §7 requires,
/// and the same freshness `children` already gave a bound container
/// query. No navigation: a directory becomes an Item, not a place
/// `search` can descend into.
pub struct FilesProvider {
    /// What has been chosen before, so that a limit does not drop it.
    chosen: OnceLock<Vec<PathBuf>>,
    dir: std::path::PathBuf,
    mime: Option<MimeIndex>,
    // Built on first use and then kept: the Integrator knows a collection by
    // its root and this policy, so every read must pass the same one.
    policy: OnceLock<Option<Arc<IgnorePolicy>>>,
    unread: OnceLock<Arc<Option<ignore::gitignore::Gitignore>>>,
}

#[derive(Default)]
struct MimeIndex {
    extensions: HashMap<String, String>,
    basenames: HashMap<String, String>,
    #[allow(dead_code)]
    fallback: Vec<GlobPattern>,
    known_extensions: Arc<HashSet<String>>,
    parents: HashMap<String, Vec<String>>,
    names: HashMap<String, MimeName>,
    unprompted: BTreeSet<String>,
    ids: BTreeMap<ModifierId, String>,
    resolved: Mutex<BTreeMap<ModifierId, Arc<ResolvedType>>>,
    // Which type names a MIME type answers to, as the facets an Item of that
    // type carries. Cached because a search builds many Items of few types.
    facets_of: Mutex<HashMap<String, Arc<Vec<Facet>>>>,
}

#[derive(Clone)]
#[allow(dead_code)]
struct GlobPattern {
    pattern: String,
    mime: String,
    weight: u32,
    case_sensitive: bool,
}

enum MimeName {
    Types(Vec<String>),
    Family(Vec<String>),
    Override(Vec<String>),
}

struct ResolvedType {
    extensions: HashSet<String>,
    // The last dot-separated part of each extension, so a name that cannot
    // match is rejected with one lookup.
    tails: HashSet<String>,
    known_extensions: Arc<HashSet<String>>,
}

/// What recursive search leaves out: the derived cache and trash locations,
/// the shipped baseline, and each directory's own ignore files.
///
/// Rules are read when the first entry beneath a directory is asked about, so
/// the answer does not depend on the order a walk happens to take.
struct IgnorePolicy {
    root: PathBuf,
    baseline: Option<ignore::gitignore::Gitignore>,
    excluded: Vec<PathBuf>,
    per_volume_trash: Option<std::ffi::OsString>,
    /// The baseline's own bytes. With the root, all that two policies of one
    /// process can differ by.
    made_from: Vec<u8>,
    // The walk asks from several threads at once, and nearly every question
    // finds its directory already read: many readers, rare writers.
    by_directory: RwLock<HashMap<PathBuf, Arc<Vec<ignore::gitignore::Gitignore>>>>,
}

impl IgnorePolicy {
    fn load(root: &Path) -> io::Result<Self> {
        let mut made_from = Vec::new();
        let baseline = match write_default_ignore()? {
            Some(path) => {
                made_from = fs::read(&path)?;
                let mut builder = ignore::gitignore::GitignoreBuilder::new(root);
                builder.add(path);
                Some(builder.build().map_err(io::Error::other)?)
            }
            None => None,
        };
        Ok(Self {
            root: root.to_path_buf(),
            baseline,
            excluded: [cache_home(), trash_home()].into_iter().flatten().collect(),
            per_volume_trash: per_volume_trash(),
            made_from,
            by_directory: RwLock::default(),
        })
    }

    fn rules_in(&self, directory: &Path) -> Arc<Vec<ignore::gitignore::Gitignore>> {
        if let Some(rules) = self
            .by_directory
            .read()
            .expect("ignore rules lock poisoned")
            .get(directory)
        {
            return Arc::clone(rules);
        }
        let rules = [".ignore", ".gitignore"]
            .into_iter()
            .map(|name| directory.join(name))
            .filter(|file| file.is_file())
            .filter_map(|file| {
                let mut builder = ignore::gitignore::GitignoreBuilder::new(directory);
                builder.add(file);
                builder.build().ok()
            })
            .collect();
        Arc::clone(
            self.by_directory
                .write()
                .expect("ignore rules lock poisoned")
                .entry(directory.to_path_buf())
                .or_insert_with(|| Arc::new(rules)),
        )
    }
}

impl FilesystemExclusion for IgnorePolicy {
    fn made_from(&self) -> Option<&[u8]> {
        Some(&self.made_from)
    }

    fn excludes(&self, entry: &FilesystemEntry) -> bool {
        if self
            .excluded
            .iter()
            .any(|excluded| entry.path.starts_with(excluded))
            || (self.per_volume_trash.is_some()
                && entry.path.file_name() == self.per_volume_trash.as_deref())
        {
            return true;
        }
        // Nearest directory first; the first rule with an opinion decides. The
        // entry's ancestors were admitted already, so only the entry itself is
        // matched.
        for directory in entry
            .path
            .ancestors()
            .skip(1)
            .take_while(|directory| directory.starts_with(&self.root))
        {
            let rules = self.rules_in(directory);
            let baseline = self.baseline.iter().filter(|_| directory == self.root);
            for matcher in baseline.chain(rules.iter()) {
                let matched = matcher.matched(&entry.path, entry.is_directory);
                if !matched.is_none() {
                    return matched.is_ignore();
                }
            }
        }
        false
    }
}

impl FilesProvider {
    /// Holds `dir` for `search` to list on every call. A failure to open
    /// `dir` itself (missing, permission denied) is returned to the
    /// caller here, at construction, rather than surfacing only on the
    /// first search — the same up-front check `dir` deserves whether it
    /// is read once or on every call. A failure reading one *entry*
    /// inside an otherwise-readable directory (a racing delete, a
    /// permission oddity on a single inode) is skipped rather than
    /// aborting the whole listing — flagged here because the alternative
    /// (fail the whole directory for one bad entry) seemed worse for a
    /// lister, but nothing surfaces that a listing was partial. §11.5's
    /// unavailability type is the eventual home for that signal; wiring
    /// it through is not this task.
    pub fn from_dir(dir: impl AsRef<Path>) -> io::Result<Self> {
        Self::from_dir_with_mime_dir(dir, Path::new(MIME_DATABASE_DIR))
    }

    fn from_dir_with_mime_dir(dir: impl AsRef<Path>, mime_dir: &Path) -> io::Result<Self> {
        Self::from_dir_with_mime_dir_and_overrides(dir, mime_dir, MIME_NAME_OVERRIDES)
    }

    fn from_dir_with_mime_dir_and_overrides(
        dir: impl AsRef<Path>,
        mime_dir: &Path,
        overrides: &[(&str, &str)],
    ) -> io::Result<Self> {
        let dir = dir.as_ref().to_path_buf();
        list_dir(&dir)?; // validate now, at construction, not silently deferred to the first search
        let mime = MimeIndex::load(mime_dir, overrides)?;
        Ok(Self {
            chosen: OnceLock::new(),
            dir,
            mime,
            policy: OnceLock::new(),
            unread: OnceLock::new(),
        })
    }

    /// Lists the user's home directory. Fixed, not configurable, and not
    /// the current working directory — `$HOME`, read directly, since
    /// this project is Linux-first and `std::env::home_dir` is not it
    /// (no external crate for a well-behaved lookup is in scope here).
    pub fn from_home() -> io::Result<Self> {
        let home = std::env::var("HOME").map_err(|_| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "HOME is not set in the environment",
            )
        })?;
        Self::from_dir(home)
    }
}

impl MimeIndex {
    fn mime_for_path(&self, path: &Path) -> Option<&str> {
        let basename = path.file_name()?.to_string_lossy().to_lowercase();
        self.basenames
            .get(&basename)
            .map(String::as_str)
            .or_else(|| {
                basename
                    .match_indices('.')
                    .map(|(index, _)| &basename[index + 1..])
                    .find_map(|extension| self.extensions.get(extension).map(String::as_str))
            })
    }
    fn load(dir: &Path, overrides: &[(&str, &str)]) -> io::Result<Option<Self>> {
        let globs = match fs::read_to_string(dir.join("globs2")) {
            Ok(globs) => globs,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
                ) =>
            {
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        let subclasses = match fs::read_to_string(dir.join("subclasses")) {
            Ok(subclasses) => subclasses,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
                ) =>
            {
                return Ok(None);
            }
            Err(error) => return Err(error),
        };

        let mut index = Self::default();
        let mut types = HashSet::new();
        for line in globs.lines().filter(|line| !line.starts_with('#')) {
            let mut fields = line.splitn(4, ':');
            let (Some(weight), Some(mime), Some(pattern)) =
                (fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            let Ok(weight) = weight.parse() else {
                continue;
            };
            let flags = fields.next().unwrap_or_default();
            let case_sensitive = flags.split(',').any(|flag| flag == "cs");
            if pattern == "__NOGLOBS__" {
                types.insert(mime.to_string());
                continue;
            }
            types.insert(mime.to_string());
            index.insert_glob(pattern, mime, weight, case_sensitive);
        }
        index.finish_weights();
        index.known_extensions = Arc::new(index.extensions.keys().cloned().collect());
        for line in subclasses.lines() {
            let mut types_on_line = line.split_ascii_whitespace();
            let (Some(child), Some(parent)) = (types_on_line.next(), types_on_line.next()) else {
                continue;
            };
            types.insert(child.to_string());
            types.insert(parent.to_string());
            index
                .parents
                .entry(child.to_string())
                .or_default()
                .push(parent.to_string());
        }
        for &(name, mime) in overrides {
            if !types.contains(mime) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("MIME override {name} names absent type {mime}"),
                ));
            }
        }
        for mime in &types {
            if let Some(name) = mime_name(mime) {
                index.add_type_name(name, mime.clone());
            }
        }
        for (extension, mime) in &index.extensions.clone() {
            index.add_type_name(extension.clone(), mime.clone());
        }
        for (name, mime) in overrides {
            index.names.insert(
                (*name).to_string(),
                MimeName::Override(vec![(*mime).to_string()]),
            );
        }
        let families: BTreeSet<_> = types
            .iter()
            .filter_map(|mime| mime.split_once('/').map(|(family, _)| family.to_string()))
            .collect();
        for family in &families {
            index
                .names
                .insert(family.clone(), MimeName::Family(vec![format!("{family}/")]));
        }
        let media_families: Vec<_> = ["image", "video", "audio"]
            .into_iter()
            .filter(|family| families.contains(*family))
            .map(|family| format!("{family}/"))
            .collect();
        if !media_families.is_empty() {
            index
                .names
                .insert("media".to_string(), MimeName::Family(media_families));
        }
        index.unprompted = families;
        if index.names.contains_key("media") {
            index.unprompted.insert("media".to_string());
        }
        index.ids = index
            .names
            .keys()
            .map(|name| {
                (
                    ModifierId::from_str(&format!("{TYPE_MODIFIER_PREFIX}{name}")),
                    name.clone(),
                )
            })
            .collect();
        Ok(Some(index))
    }

    fn insert_glob(&mut self, pattern: &str, mime: &str, weight: u32, case_sensitive: bool) {
        let key = if case_sensitive {
            pattern.to_string()
        } else {
            pattern.to_lowercase()
        };
        if let Some(extension) = key.strip_prefix("*.").filter(|extension| {
            !extension.is_empty() && !extension.contains(['*', '?', '[', ']', '\\'])
        }) {
            Self::insert_weighted(&mut self.extensions, extension, mime, weight);
        } else if !key.contains(['*', '?', '[', ']', '\\']) {
            Self::insert_weighted(&mut self.basenames, &key, mime, weight);
        } else {
            self.fallback.push(GlobPattern {
                pattern: key,
                mime: mime.to_string(),
                weight,
                case_sensitive,
            });
        }
    }

    fn insert_weighted(map: &mut HashMap<String, String>, key: &str, mime: &str, weight: u32) {
        // The stored MIME is prefixed with its weight so a HashMap remains the
        // hot lookup structure while parsing can still retain the best rule.
        let value = format!("{weight}\0{mime}");
        if map.get(key).is_none_or(|current| {
            current
                .as_bytes()
                .split(|byte| *byte == 0)
                .next()
                .and_then(|weight| std::str::from_utf8(weight).ok())
                .and_then(|weight| weight.parse::<u32>().ok())
                .is_none_or(|current_weight| weight > current_weight)
        }) {
            map.insert(key.to_string(), value);
        }
    }

    fn add_type_name(&mut self, name: String, mime: String) {
        match self.names.entry(name) {
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(MimeName::Types(vec![mime]));
            }
            std::collections::hash_map::Entry::Occupied(mut entry) => {
                if let MimeName::Types(types) = entry.get_mut() {
                    types.push(mime);
                }
            }
        }
    }

    fn finish_weights(&mut self) {
        for map in [&mut self.extensions, &mut self.basenames] {
            for value in map.values_mut() {
                *value = value
                    .split_once('\0')
                    .expect("weighted MIME has a separator")
                    .1
                    .to_string();
            }
        }
    }

    fn resolve(&self, id: &ModifierId) -> Option<Arc<ResolvedType>> {
        if let Some(resolved) = self
            .resolved
            .lock()
            .expect("MIME resolution mutex poisoned")
            .get(id)
            .cloned()
        {
            return Some(resolved);
        }

        let name = self.ids.get(id)?;
        let extensions: HashSet<String> = self
            .extensions
            .iter()
            .filter_map(|(extension, mime)| {
                self.name_matches_mime(name, mime)
                    .then_some(extension.clone())
            })
            .collect();
        let tails = extensions
            .iter()
            .map(|extension: &String| {
                extension
                    .rsplit_once('.')
                    .map_or(extension.as_str(), |(_, tail)| tail)
                    .to_string()
            })
            .collect();
        let resolved = Arc::new(ResolvedType {
            extensions,
            tails,
            known_extensions: Arc::clone(&self.known_extensions),
        });
        self.resolved
            .lock()
            .expect("MIME resolution mutex poisoned")
            .insert(id.clone(), Arc::clone(&resolved));
        Some(resolved)
    }

    /// The facets (`files:type:<name>`) for every type name `mime` answers to:
    /// `image/png` is `png`, `image` and `media`. An Item carries them so that
    /// Core's check of what a Provider returned (`Conditions::refutes`) agrees
    /// with the Provider's own filter.
    fn type_facets(&self, mime: &str) -> Arc<Vec<Facet>> {
        let mut cache = self.facets_of.lock().expect("MIME facet mutex poisoned");
        if let Some(found) = cache.get(mime) {
            return Arc::clone(found);
        }
        let mut names: Vec<_> = self
            .names
            .keys()
            .filter(|name| self.name_matches_mime(name, mime))
            .map(|name| Facet(format!("{TYPE_MODIFIER_PREFIX}{name}")))
            .collect();
        names.sort();
        let names = Arc::new(names);
        cache.insert(mime.to_string(), Arc::clone(&names));
        names
    }

    fn name_matches_mime(&self, name: &str, actual: &str) -> bool {
        // #lua asserts that a file is Lua, not merely that it has a Lua
        // extension. Extensions are today's only evidence; later evidence can
        // strengthen this answer without changing the Modifier's meaning.
        match self.names.get(name) {
            Some(MimeName::Types(types)) => {
                types.iter().any(|expected| self.is_a(actual, expected))
            }
            Some(MimeName::Family(prefixes)) => {
                prefixes.iter().any(|prefix| actual.starts_with(prefix))
            }
            Some(MimeName::Override(types)) => {
                types.iter().any(|expected| self.is_a(actual, expected))
                    // An override redirects an existing name only; its current
                    // extension evidence remains valid until stronger evidence
                    // can answer the redirected MIME directly.
                    || self
                        .extensions
                        .get(name)
                        .is_some_and(|mime| actual == mime)
            }
            None => false,
        }
    }

    fn is_a(&self, actual: &str, expected: &str) -> bool {
        let mut pending = vec![actual];
        let mut visited = HashSet::new();
        while let Some(current) = pending.pop() {
            if !visited.insert(current) {
                continue;
            }
            if current == expected {
                return true;
            }
            if let Some(parents) = self.parents.get(current) {
                pending.extend(parents.iter().map(String::as_str));
            }
        }
        false
    }
}

impl ResolvedType {
    fn matches(&self, lower_basename: &str) -> bool {
        if !lower_basename
            .rsplit_once('.')
            .is_some_and(|(_, tail)| self.tails.contains(tail))
        {
            return false;
        }
        lower_basename
            .match_indices('.')
            .map(|(index, _)| &lower_basename[index + 1..])
            .find(|extension| self.known_extensions.contains(*extension))
            .is_some_and(|extension| self.extensions.contains(extension))
    }
}

fn mime_name(mime: &str) -> Option<String> {
    let (_, subtype) = mime.split_once('/')?;
    // MIME names are the subtype with conventional x-/vnd. vendor markers
    // removed: text/x-lua becomes lua and application/pdf remains pdf.
    Some(
        subtype
            .strip_prefix("x-")
            .or_else(|| subtype.strip_prefix("vnd."))
            .unwrap_or(subtype)
            .to_string(),
    )
}

#[allow(dead_code)]
fn glob_matches(pattern: &str, value: &str) -> bool {
    enum Token {
        AnySequence,
        AnyByte,
        Literal(u8),
        Class {
            negated: bool,
            ranges: Vec<(u8, u8)>,
        },
    }

    let pattern = pattern.as_bytes();
    let mut tokens = Vec::new();
    let mut index = 0;
    while index < pattern.len() {
        match pattern[index] {
            b'*' => tokens.push(Token::AnySequence),
            b'?' => tokens.push(Token::AnyByte),
            b'\\' if index + 1 < pattern.len() => {
                index += 1;
                tokens.push(Token::Literal(pattern[index]));
            }
            b'[' => {
                let end = pattern[index + 1..]
                    .iter()
                    .position(|byte| *byte == b']')
                    .map(|offset| index + offset + 1);
                if let Some(end) = end {
                    let mut contents = &pattern[index + 1..end];
                    let negated = matches!(contents.first(), Some(b'!' | b'^'));
                    if negated {
                        contents = &contents[1..];
                    }
                    let mut ranges = Vec::new();
                    let mut class_index = 0;
                    while class_index < contents.len() {
                        let start = contents[class_index];
                        if class_index + 2 < contents.len() && contents[class_index + 1] == b'-' {
                            ranges.push((start, contents[class_index + 2]));
                            class_index += 3;
                        } else {
                            ranges.push((start, start));
                            class_index += 1;
                        }
                    }
                    tokens.push(Token::Class { negated, ranges });
                    index = end;
                } else {
                    tokens.push(Token::Literal(b'['));
                }
            }
            literal => tokens.push(Token::Literal(literal)),
        }
        index += 1;
    }

    let value = value.as_bytes();
    let mut states = vec![false; value.len() + 1];
    states[0] = true;
    for token in tokens {
        let mut next = vec![false; value.len() + 1];
        match token {
            Token::AnySequence => {
                next[0] = states[0];
                for index in 1..=value.len() {
                    next[index] = states[index] || next[index - 1];
                }
            }
            Token::AnyByte => {
                next[1..].copy_from_slice(&states[..value.len()]);
            }
            Token::Literal(token) => {
                for index in 1..=value.len() {
                    next[index] = states[index - 1] && token == value[index - 1];
                }
            }
            Token::Class { negated, ranges } => {
                for index in 1..=value.len() {
                    let in_class = ranges
                        .iter()
                        .any(|(start, end)| *start <= value[index - 1] && value[index - 1] <= *end);
                    next[index] = states[index - 1] && (in_class != negated);
                }
            }
        }
        states = next;
    }
    states[value.len()]
}

fn config_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
}

fn cache_home() -> Option<PathBuf> {
    std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))
}

fn trash_home() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
        // Trash is a correctness exclusion: deleted files must not be searchable,
        // so it is derived rather than left in editable ignore-file data.
        .map(|data_home| data_home.join("Trash"))
}

fn per_volume_trash() -> Option<std::ffi::OsString> {
    use std::os::unix::fs::MetadataExt;

    let home = std::env::var_os("HOME")?;
    let uid = fs::metadata(home).ok()?.uid();
    Some(format!(".Trash-{uid}").into())
}

fn write_default_ignore() -> io::Result<Option<PathBuf>> {
    write_default(".ignore", include_bytes!("../default.ignore"))
}

/// What is not read for content search, though it is still found by name.
fn unread(root: &Path) -> Option<ignore::gitignore::Gitignore> {
    let path = write_default(".contentignore", include_bytes!("../default.contentignore"))
        .ok()
        .flatten()?;
    let mut builder = ignore::gitignore::GitignoreBuilder::new(root);
    builder.add(path);
    builder.build().ok()
}

fn write_default(name: &str, shipped: &[u8]) -> io::Result<Option<PathBuf>> {
    let Some(config_dir) = config_dir() else {
        return Ok(None);
    };
    let path = config_dir.join("manifold").join(name);
    if path.exists() {
        return Ok(Some(path));
    }
    fs::create_dir_all(path.parent().expect("ignore file has a parent"))?;
    // This shipped baseline is editable data in the user's config directory,
    // rather than a directory list compiled into the walker.
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
    {
        Ok(mut file) => {
            use std::io::Write;
            file.write_all(shipped)?;
            Ok(Some(path))
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(Some(path)),
        Err(error) => Err(error),
    }
}

/// The listing logic shared by construction (`from_dir`, over `$HOME` or
/// whatever directory was named) and `children` (over a directory found
/// through a container Item's `path` attribute, §8.2) — the same walk,
/// the same per-entry rules, the only difference is where `dir` comes
/// from. Walk exclusions deliberately stop at recursive search: a directory
/// the user opens must show its filesystem contents, even if those contents
/// would otherwise be search noise.
fn list_dir(dir: &Path) -> io::Result<Vec<(PathBuf, bool)>> {
    let mut entries = Vec::new();

    for entry in std::fs::read_dir(dir)? {
        let Ok(entry) = entry else {
            continue;
        };
        let Ok(file_type) = entry.file_type() else {
            continue;
        };

        entries.push((entry.path(), file_type.is_dir()));
    }

    entries.sort_unstable_by(compare_listings);
    Ok(entries)
}

/// Listings have no relevance signal: directories lead for navigation, then
/// case-insensitive basename order keeps each group predictable.
fn compare_listings(left: &(PathBuf, bool), right: &(PathBuf, bool)) -> std::cmp::Ordering {
    let (left_path, left_is_directory) = left;
    let (right_path, right_is_directory) = right;

    right_is_directory
        .cmp(left_is_directory)
        .then_with(|| lower_basename(left_path).cmp(&lower_basename(right_path)))
        .then_with(|| left_path.cmp(right_path))
}

fn lower_basename(path: &Path) -> String {
    path.file_name()
        .expect("directory entries have a basename")
        .to_string_lossy()
        .to_lowercase()
}

fn is_hidden(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.to_string_lossy().starts_with('.'))
}

/// Whether a name says its file holds writing.
fn reads_as_text(path: &Path, mime: Option<&MimeIndex>) -> bool {
    path.extension()
        .and_then(|ending| ending.to_str())
        .is_some_and(|ending| {
            TEXT_ENDINGS
                .iter()
                .any(|known| ending.eq_ignore_ascii_case(known))
        })
        || mime
            .and_then(|index| index.mime_for_path(path))
            .is_some_and(|kind| kind.starts_with("text/"))
}

fn item_from_path(path: std::path::PathBuf, is_directory: bool, mime: Option<&MimeIndex>) -> Item {
    // ItemId is built from the exact bytes of the path, not a
    // lossy conversion — two entries differing only in a byte a
    // lossy conversion would map identically must not collide
    // (§3.2, §12.4). Presentation stays lossy (§10.4): a user
    // seeing a replacement character in a filename is being told
    // the truth, since something odd genuinely is there.
    let identity = ItemId::from_os_str(path.as_os_str());
    let name = path
        .file_name()
        .expect("walk entries beneath the root have a basename")
        .to_string_lossy()
        .into_owned();

    // §3.2's test: can the Provider know this from work it was
    // already doing? Reading the directory already told us
    // whether each entry is a directory; anything further (does
    // a symlink point at one) is a per-entry stat this stage
    // does not pay for. A symlink is therefore classed as a
    // file here, matching what `file_type()` reports without
    // following it.
    let mut facets = BTreeSet::new();
    facets.insert(Facet(PATH_FACET.to_string()));
    if is_directory {
        facets.insert(Facet(CONTAINER_FACET.to_string()));
    } else {
        facets.insert(Facet(OPENABLE_FACET.to_string()));
        if reads_as_text(&path, mime) {
            facets.insert(Facet(TEXT_FACET.to_string()));
        }
    }

    let mut attributes = std::collections::BTreeMap::new();
    attributes.insert(
        AttributeName::new(PATH_ATTRIBUTE),
        Attribute::Path(path.clone()),
    );
    if let Some(mime_type) = mime.and_then(|index| index.mime_for_path(&path)) {
        if let Some(index) = mime {
            facets.extend(index.type_facets(mime_type).iter().cloned());
        }
        attributes.insert(
            AttributeName::new(MIME_TYPE_ATTRIBUTE),
            Attribute::Text(mime_type.to_string()),
        );
    }
    let image = (!is_directory && named_as_previewable_image(&path)).then(|| CardVisual {
        image: path.clone(),
        prominence: VisualProminence::Prominent,
        badge: None,
    });
    let glyph = if is_directory {
        DIRECTORY_GLYPH
    } else {
        file_glyph(&path)
    };
    Item {
        identity,
        // Placeholder: kind's only mechanical job is supplying a
        // default action (§3.2), and no actions exist yet. "File"
        // / "Directory" is simply the cheapest true label
        // available from `file_type()` — not a considered taxonomy.
        kind: if is_directory { "Directory" } else { "File" }.to_string(),
        facets,
        attributes,
        provenance: PROVENANCE.to_string(),
        presentation_hints: PresentationHints {
            found_in: None,
            gauges: Default::default(),
            glyph: glyph.to_string(),
            primary: name,
            trailing: trailing_details(&BTreeMap::new(), is_directory, SystemTime::now()),
            supporting: Vec::new(),
            visual: image,
            bound_slots: Vec::new(),
        },
    }
}

/// Files owns the order and units of its metadata. A directory shows no size:
/// `metadata.len()` describes its entry, not what is in it.
fn trailing_details(
    attributes: &BTreeMap<AttributeName, Attribute>,
    is_directory: bool,
    now: SystemTime,
) -> Vec<String> {
    let integer = |name| match attributes.get(&AttributeName::new(name)) {
        Some(Attribute::Integer { value, .. }) => Some(*value),
        _ => None,
    };
    let mut details = Vec::new();
    if !is_directory {
        if let (Some(width), Some(height)) = (integer(WIDTH_ATTRIBUTE), integer(HEIGHT_ATTRIBUTE)) {
            details.push(format!("{width}×{height}"));
        }
        details.extend(integer(SIZE_ATTRIBUTE).map(readable_size));
    }
    details.extend(integer(MODIFIED_ATTRIBUTE).and_then(|seconds| age(seconds, now)));
    if is_directory {
        details.push(CHEVRON.to_string());
    }
    details
}

/// How many entries a directory is counted to before it is reported as "at
/// least": a listing's own cost, not worth paying in full for `node_modules`.
const CONTENTS_COUNT_LIMIT: usize = 10_000;
/// The largest text file whose lines are counted when its Layer opens.
const LINE_COUNT_LIMIT: u64 = 1 << 20;

/// What the filesystem says of `path`, in the order a person asks: where it is,
/// what it is, how big, how recent, who may touch it.
fn file_details(path: &Path, mime: Option<&str>, is_text: bool, now: SystemTime) -> Vec<Detail> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    let detail = |label: &str, value: String| Detail {
        label: label.to_string(),
        value,
    };
    let mut details = vec![detail("Path", shown_path(path))];
    if let Ok(target) = fs::read_link(path) {
        details.push(detail("Link to", shown_path(&target)));
    }
    let Ok(metadata) = fs::metadata(path) else {
        // A link to nowhere, or a file gone since it was listed: say so
        // rather than showing a half-empty card (§11.5).
        details.push(detail("State", "Unreadable".to_string()));
        return details;
    };
    if metadata.is_dir() {
        details.push(detail("Type", "Folder".to_string()));
        details.push(detail("Contains", contents_count(path)));
    } else {
        if let Some(mime) = mime {
            details.push(detail("Type", mime.to_string()));
        }
        details.push(detail("Size", readable_size(metadata.len() as i64)));
        if let Some((width, height)) = named_as_measurable_image(path)
            .then(|| image_dimensions(path))
            .flatten()
        {
            details.push(detail("Dimensions", format!("{width} × {height} px")));
        }
        if is_text
            && metadata.len() <= LINE_COUNT_LIMIT
            && let Ok(bytes) = fs::read(path)
        {
            let breaks = memchr::memchr_iter(b'\n', &bytes).count();
            let unfinished = bytes.last().is_some_and(|last| *last != b'\n');
            details.push(detail(
                "Lines",
                (breaks + usize::from(unfinished)).to_string(),
            ));
        }
    }
    let seconds = |time: io::Result<SystemTime>| {
        time.ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .and_then(|since| age(since.as_secs() as i64, now))
    };
    details.extend(seconds(metadata.modified()).map(|when| detail("Modified", when)));
    details.extend(seconds(metadata.created()).map(|when| detail("Created", when)));
    let mode = metadata.permissions().mode();
    details.push(detail(
        "Permissions",
        format!("{} ({:03o})", permission_string(mode), mode & 0o777),
    ));
    details.push(detail(
        "Owner",
        format!(
            "{}:{}",
            name_for_id("/etc/passwd", metadata.uid()),
            name_for_id("/etc/group", metadata.gid())
        ),
    ));
    details
}

/// A path as a person writes it: the home directory as `~`.
fn shown_path(path: &Path) -> String {
    let full = path.to_string_lossy();
    match std::env::var("HOME") {
        Ok(home) if !home.is_empty() => match path.strip_prefix(&home) {
            Ok(rest) if rest.as_os_str().is_empty() => "~".to_string(),
            Ok(rest) => format!("~/{}", rest.to_string_lossy()),
            Err(_) => full.into_owned(),
        },
        _ => full.into_owned(),
    }
}

/// `rwxr-xr-x`, for the nine permission bits.
fn permission_string(mode: u32) -> String {
    "rwxrwxrwx"
        .chars()
        .enumerate()
        .map(|(index, letter)| {
            if mode & (0o400 >> index) != 0 {
                letter
            } else {
                '-'
            }
        })
        .collect()
}

/// The name a user or group id has in `database` (`/etc/passwd` or
/// `/etc/group`: `name:x:id:…`), or the number when it has none.
fn name_for_id(database: &str, id: u32) -> String {
    fs::read_to_string(database)
        .ok()
        .and_then(|text| {
            text.lines().find_map(|line| {
                let mut fields = line.split(':');
                let name = fields.next()?;
                (fields.nth(1)? == id.to_string()).then(|| name.to_string())
            })
        })
        .unwrap_or_else(|| id.to_string())
}

/// What is directly inside a directory, counted up to a limit.
fn contents_count(path: &Path) -> String {
    let Ok(entries) = fs::read_dir(path) else {
        return "Unreadable".to_string();
    };
    let counted = entries.take(CONTENTS_COUNT_LIMIT + 1).count();
    match counted {
        1 => "1 item".to_string(),
        count if count > CONTENTS_COUNT_LIMIT => format!("{CONTENTS_COUNT_LIMIT}+ items"),
        count => format!("{count} items"),
    }
}

fn readable_size(bytes: i64) -> String {
    let mut size = bytes as f64;
    for unit in ["B", "kB", "MB", "GB"] {
        if size < 1000.0 {
            return if unit == "B" || size >= 100.0 {
                format!("{size:.0} {unit}")
            } else {
                format!("{size:.1} {unit}")
            };
        }
        size /= 1000.0;
    }
    format!("{size:.1} TB")
}

/// A directory with the home directory abbreviated.
fn location(directory: &Path) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    match home.and_then(|home| directory.strip_prefix(home).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Some(rest) => format!("~/{}", rest.to_string_lossy()),
        None => directory.to_string_lossy().into_owned(),
    }
}

/// What the name claims the file holds. A claim is enough for a glyph.
fn file_glyph(path: &Path) -> &'static str {
    let extension = path
        .extension()
        .map(|extension| extension.to_string_lossy().to_lowercase());
    match extension.as_deref() {
        Some("png" | "jpg" | "jpeg" | "gif" | "webp" | "svg") => "\u{f1c5}",
        Some("mp3" | "flac" | "ogg" | "opus" | "wav" | "m4a") => "\u{f1c7}",
        Some("mp4" | "mkv" | "webm" | "mov" | "avi") => "\u{f1c8}",
        Some("zip" | "tar" | "gz" | "xz" | "zst" | "7z" | "rar") => "\u{f1c6}",
        Some("pdf") => "\u{f1c1}",
        Some("rs" | "py" | "lua" | "js" | "ts" | "c" | "h" | "cpp" | "go" | "sh") => "\u{f1c9}",
        Some("txt" | "md" | "org" | "log") => "\u{f15c}",
        _ => FILE_GLYPH,
    }
}

/// Formats a Frontend can be expected to decode.
fn named_as_previewable_image(path: &Path) -> bool {
    path.extension().is_some_and(|extension| {
        ["png", "jpg", "jpeg", "gif", "webp"]
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
    })
}

/// Whether the name claims a format `image_dimensions` can read. Opening every
/// listed file to look would put a disk read per card on the keystroke path.
fn named_as_measurable_image(path: &Path) -> bool {
    path.extension().is_some_and(|extension| {
        ["png", "jpg", "jpeg"]
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
    })
}

fn image_dimensions(path: &Path) -> Option<(u32, u32)> {
    image_dimensions_from_reader(fs::File::open(path).ok()?)
}

fn image_dimensions_from_reader(mut reader: impl Read) -> Option<(u32, u32)> {
    let mut bytes = Vec::with_capacity(IMAGE_HEADER_READ_LIMIT as usize);
    reader
        .by_ref()
        .take(IMAGE_HEADER_READ_LIMIT)
        .read_to_end(&mut bytes)
        .ok()?;
    if let [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, ..] = bytes.as_slice() {
        return Some((
            u32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?),
            u32::from_be_bytes(bytes.get(20..24)?.try_into().ok()?),
        ));
    }
    if bytes.starts_with(&[0xff, 0xd8]) {
        let mut index = 2;
        while index + 9 <= bytes.len() {
            if bytes[index] != 0xff {
                return None;
            }
            let marker = bytes[index + 1];
            index += 2;
            if marker == 0xd9 || marker == 0xda {
                return None;
            }
            let length = u16::from_be_bytes(bytes.get(index..index + 2)?.try_into().ok()?) as usize;
            if length < 2 || index + length > bytes.len() {
                return None;
            }
            if matches!(marker, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) {
                let height = u16::from_be_bytes(bytes.get(index + 3..index + 5)?.try_into().ok()?);
                let width = u16::from_be_bytes(bytes.get(index + 5..index + 7)?.try_into().ok()?);
                return Some((u32::from(width), u32::from(height)));
            }
            index += length;
        }
    }
    None
}

/// Case-insensitive basename matching supplies Provider-side match quality:
/// prefix matches first, then shorter basenames, then alphabetical order.
fn matches_query(name: &str, lower_query: &str) -> bool {
    lower_query.is_empty() || name.to_lowercase().contains(lower_query)
}

/// Deliberate first-pass ordering only. Real weight may need Integrator and
/// reference input, so it cannot remain a comparator baked into this Provider.
/// One name that matched, borrowed from the snapshot. The derived ordering is
/// the ranking: prefix matches, then shorter names, then by name and path.
/// Ordered as the weights will be, so the matches kept are those that would
/// rank highest: how well the name matches, then how near the file is.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Match<'a> {
    miss: i64,
    far: i64,
    length: usize,
    name: &'a str,
    path: &'a Path,
    is_directory: bool,
    measure: Option<Measure>,
}

/// The best `limit` matches seen so far. A common letter matches most of a
/// tree, so matches are discarded as they arrive rather than all kept and
/// then sorted.
struct Best<'a> {
    limit: usize,
    matches: Vec<Match<'a>>,
    /// Anything not ahead of this cannot make the cut.
    cutoff: Option<(i64, i64, usize)>,
}

impl<'a> Best<'a> {
    fn new(limit: usize) -> Self {
        Self {
            limit,
            matches: Vec::new(),
            cutoff: None,
        }
    }

    /// `far` is asked for only when the match alone does not settle it.
    fn admits(&self, miss: i64, far: impl FnOnce() -> i64, length: usize) -> Option<i64> {
        if self.limit == 0 {
            return None;
        }
        match self.cutoff {
            Some((worst, ..)) if miss > worst => None,
            Some(cutoff) => {
                let far = far();
                ((miss, far, length) <= cutoff).then_some(far)
            }
            None => Some(far()),
        }
    }

    fn push(&mut self, found: Match<'a>) {
        self.matches.push(found);
        if self.matches.len() >= self.limit.saturating_mul(4).max(64) {
            self.trim();
        }
    }

    fn trim(&mut self) {
        if self.matches.len() > self.limit {
            self.matches.select_nth_unstable(self.limit);
            self.matches.truncate(self.limit);
            self.cutoff = self
                .matches
                .iter()
                .max()
                .map(|worst| (worst.miss, worst.far, worst.length));
        }
    }

    fn into_sorted(mut self) -> Vec<Match<'a>> {
        self.trim();
        self.matches.sort_unstable();
        self.matches
    }
}

/// A type filter with no text can be scanned for by how its names end, as long
/// as there are few enough endings that one pass each beats visiting everything.
const SCANNABLE_ENDINGS: usize = 8;

/// Every name in the snapshot that contains `lower_query` and satisfies
/// `admit`, best first. `endings`, when given, names the only ways an admitted
/// name can end.
/// How far short of an exact match `name` falls, in the steps names are
/// weighed in. Both are already lower case, and nothing is allocated: this
/// runs for every name in the tree.
fn missed(name: &str, query: &str) -> i64 {
    if name == query {
        return 0;
    }
    let starts_a_word = name.match_indices(query).any(|(at, _)| {
        name[..at]
            .chars()
            .next_back()
            .is_none_or(|before| !before.is_alphanumeric())
    });
    if starts_a_word { 1 } else { 2 }
}

/// What the request's conditions ask of a file, in this Provider's terms.
/// Core composed them from every Modifier (§4.2); this only reads the result,
/// so a contradiction, a range, a set or a negation arrives already settled and
/// is no business of the walk.
#[derive(Default)]
struct Wanted {
    /// `Some(true)` for folders only, `Some(false)` for files only.
    directories: Option<bool>,
    size: Option<Integers>,
    modified: Option<Integers>,
    /// What to order by, and whether largest or newest comes first.
    order: Option<(Sort, bool)>,
}

#[derive(Clone, Copy, PartialEq)]
enum Sort {
    Size,
    Modified,
}

impl Wanted {
    fn from(conditions: &Conditions) -> Self {
        let integers = |attribute: &str, unit: &str| {
            conditions
                .integer(&AttributeName::new(attribute))
                .filter(|(held, _)| **held == Unit::new(unit))
                .map(|(_, set)| set.clone())
        };
        Self {
            directories: conditions.facet(&Facet(CONTAINER_FACET.to_string())),
            size: integers(SIZE_ATTRIBUTE, "bytes"),
            modified: integers(MODIFIED_ATTRIBUTE, "seconds"),
            order: conditions.order().and_then(|order| {
                let sort = match order.by.as_str() {
                    SIZE_ATTRIBUTE => Sort::Size,
                    MODIFIED_ATTRIBUTE => Sort::Modified,
                    _ => return None,
                };
                Some((sort, order.descending))
            }),
        }
    }

    fn dirs(&self) -> bool {
        self.directories == Some(true)
    }

    fn files(&self) -> bool {
        self.directories == Some(false)
    }

    /// Whether a size or a time narrows the result.
    fn filters(&self) -> bool {
        self.size.is_some() || self.modified.is_some()
    }

    /// Whether a size or a time is asked about at all.
    fn measures(&self) -> bool {
        self.size.is_some() || self.modified.is_some() || self.order.is_some()
    }

    fn admits(&self, is_directory: bool, measure: Measure) -> bool {
        // A directory has no size of its own (see `trailing_details`).
        if self.size.is_some() && is_directory {
            return false;
        }
        self.size
            .as_ref()
            .is_none_or(|size| size.contains(i64::try_from(measure.size).unwrap_or(i64::MAX)))
            && self
                .modified
                .as_ref()
                .is_none_or(|modified| modified.contains(measure.modified))
    }

    /// The key an ordering ranks by.
    fn key(&self, measure: Measure) -> i64 {
        match self.order {
            Some((Sort::Size, _)) => i64::try_from(measure.size).unwrap_or(i64::MAX),
            _ => measure.modified,
        }
    }
}

/// Puts what the walk measured on the Item as the attributes everything else
/// reads them as, so that a result Core can check carries what to check it by.
fn carry(item: &mut Item, is_directory: bool, measure: Option<Measure>) {
    let Some(measure) = measure else {
        return;
    };
    if !is_directory {
        item.attributes.insert(
            AttributeName::new(SIZE_ATTRIBUTE),
            Attribute::Integer {
                value: i64::try_from(measure.size).unwrap_or(i64::MAX),
                unit: Unit::new("bytes"),
            },
        );
    }
    item.attributes.insert(
        AttributeName::new(MODIFIED_ATTRIBUTE),
        Attribute::Integer {
            value: measure.modified,
            unit: Unit::new("seconds"),
        },
    );
}

/// One stat. Only for an entry whose walk did not record it: every other test
/// has already run, and the caller bounds the time spent here (`MEASURE_BUDGET`,
/// §1.2).
fn stat(path: &Path) -> Option<Measure> {
    let metadata = fs::metadata(path).ok()?;
    Some(Measure {
        size: metadata.len(),
        modified: i64::try_from(
            metadata
                .modified()
                .ok()?
                .duration_since(std::time::UNIX_EPOCH)
                .ok()?
                .as_secs(),
        )
        .ok()?,
    })
}

fn search_names<'a>(
    snapshot: &'a FilesystemSnapshot,
    lower_query: &str,
    endings: Option<&HashSet<String>>,
    limit: usize,
    root: &Path,
    beneath: &[u8],
    admit: impl Fn(&str, bool, &Path, Option<Measure>) -> bool,
) -> Vec<Match<'a>> {
    // Each needle's matches are disjoint from the others': a query is one
    // needle, and a name has only one ending.
    let needles: Vec<String> = match endings {
        _ if !lower_query.is_empty() => vec![lower_query.to_string()],
        Some(endings) if endings.len() <= SCANNABLE_ENDINGS => endings
            .iter()
            // The NUL that closes every name anchors the match to its end.
            .map(|ending| format!(".{ending}\0"))
            .collect(),
        _ => Vec::new(),
    };
    let finders: Vec<_> = needles
        .iter()
        .map(|needle| memchr::memmem::Finder::new(needle.as_bytes()))
        .collect();
    let visit_all = lower_query.is_empty()
        && !endings.is_some_and(|endings| endings.len() <= SCANNABLE_ENDINGS);
    let mut best = Best::new(limit);
    for batch in &snapshot.batches {
        let mut consider = |index: usize| {
            let name = batch.name(index);
            let entry = &batch.entries()[index];
            let miss = missed(name, lower_query);
            // Cheapest test first: once `limit` good matches are held, nearly
            // everything else is rejected here.
            let far = || DEPTH - nearness(&entry.path, root);
            let Some(far) = best.admits(miss, far, name.len()) else {
                return;
            };
            // Only what lies under the directory being searched, if any.
            if !beneath.is_empty()
                && !entry
                    .path
                    .as_os_str()
                    .as_encoded_bytes()
                    .starts_with(beneath)
            {
                return;
            }
            if admit(name, entry.is_directory, &entry.path, entry.measure) {
                best.push(Match {
                    miss,
                    far,
                    length: name.len(),
                    name,
                    path: &entry.path,
                    is_directory: entry.is_directory,
                    measure: entry.measure,
                });
            }
        };
        if visit_all {
            (0..batch.entries().len()).for_each(&mut consider);
            continue;
        }
        for finder in &finders {
            let mut next = 0;
            for offset in finder.find_iter(batch.names().as_bytes()) {
                // A name may contain the query more than once.
                if next < batch.entries().len() {
                    let index = batch.index_at(next.saturating_sub(1), offset);
                    if index >= next {
                        consider(index);
                        next = index + 1;
                    }
                }
            }
        }
    }
    best.into_sorted()
}

impl FilesProvider {
    /// The file types a request asks for. A type Modifier has a `Meaning` (a
    /// facet, §12), so Core composes it and hands it over as `Conditions` and
    /// does not forward its id (`modifiers_for`); the ids are still honoured
    /// for a caller that has none, which is every direct test of this Provider.
    fn type_filters(
        &self,
        modifiers: &[ModifierId],
        conditions: &Conditions,
    ) -> Vec<Arc<ResolvedType>> {
        let Some(mime) = self.mime.as_ref() else {
            return Vec::new();
        };
        let asked = conditions
            .facets()
            .filter(|(facet, present)| *present && facet.0.starts_with(TYPE_MODIFIER_PREFIX))
            .map(|(facet, _)| ModifierId::from_str(&facet.0));
        modifiers
            .iter()
            .cloned()
            .chain(asked)
            .filter_map(|id| mime.resolve(&id))
            .collect()
    }

    /// The name search, over the whole tree or only beneath `within`.
    fn find(
        &self,
        within: Option<&Path>,
        query: &str,
        modifiers: &[manifold_vocab::ModifierId],
        conditions: &Conditions,
        source: &dyn manifold_provider::SourceAccess,
        limit: usize,
    ) -> SearchResult {
        let hidden = modifiers.contains(&ModifierId::from_str(HIDDEN_MODIFIER));
        let wanted = Wanted::from(conditions);
        let (dirs, files) = (wanted.dirs(), wanted.files());
        let type_filters = self.type_filters(modifiers, conditions);
        let inside_only = modifiers.contains(&ModifierId::from_str(CONTENT_MODIFIER));
        if modifiers.iter().any(|modifier| {
            ![HIDDEN_MODIFIER, CONTENT_MODIFIER]
                .iter()
                .any(|id| modifier == &ModifierId::from_str(id))
                && !self
                    .mime
                    .as_ref()
                    .is_some_and(|mime| mime.ids.contains_key(modifier))
        }) || (dirs && inside_only)
        {
            return SearchResult::default();
        }
        // A type narrows the whole tree, not one listing: `#lua` alone asks
        // for Lua files wherever they are (§10.1).
        if within.is_none()
            && query.is_empty()
            && type_filters.is_empty()
            && !wanted.measures()
            && !inside_only
        {
            return match list_dir(&self.dir) {
                Ok(items) => SearchResult {
                    items: items
                        .into_iter()
                        .filter(|(path, is_directory)| {
                            (hidden || !is_hidden(path))
                                && (!dirs || *is_directory)
                                && (!files || !*is_directory)
                                && type_filters
                                    .iter()
                                    .all(|filter| filter.matches(&lower_basename(path)))
                        })
                        .take(limit)
                        .map(|(path, is_directory)| {
                            item_from_path(path, is_directory, self.mime.as_ref())
                        })
                        .collect(),
                    reason: None,
                },
                Err(_) => SearchResult {
                    items: Vec::new(),
                    reason: Some(Unavailable::Failed),
                },
            };
        }

        let Ok(snapshot) = self.snapshot(source, WALK_WAIT) else {
            return SearchResult {
                items: Vec::new(),
                reason: Some(Unavailable::Failed),
            };
        };
        let lower_query = query.to_lowercase();
        let endings = type_filters.first().map(|filter| &filter.tails);
        let started = Instant::now();
        let cut_short = Cell::new(false);
        let admit = |name: &str, is_directory: bool, path: &Path, measure: Option<Measure>| {
            (hidden || !name.starts_with('.'))
                && (!dirs || is_directory)
                && (!files || !is_directory)
                && type_filters.iter().all(|filter| filter.matches(name))
                && (!wanted.filters()
                    || match measure {
                        // Recorded by the walk: a comparison, with no cost to cap.
                        Some(measure) => wanted.admits(is_directory, measure),
                        // Not recorded: a stat, which is the one test that has to
                        // be bounded (§1.2).
                        None => {
                            let in_time = started.elapsed() < MEASURE_BUDGET;
                            cut_short.set(cut_short.get() || !in_time);
                            in_time
                                && stat(path)
                                    .is_some_and(|measure| wanted.admits(is_directory, measure))
                        }
                    })
        };
        let root = within.unwrap_or(&self.dir);
        let beneath = within.map_or(Vec::new(), |within| {
            let mut bytes = within.as_os_str().as_encoded_bytes().to_vec();
            bytes.push(b'/');
            bytes
        });
        // Name relevance decides which `limit` matches are kept, so asking for
        // another order means every admitted match has to be seen before the
        // best are chosen, whatever its name: that is the cost of a sort over
        // a tree, and it is bounded, not avoided.
        let scan = if wanted.order.is_some() {
            ORDERED_SCAN
        } else {
            limit
        };
        let mut found = search_names(
            &snapshot,
            &lower_query,
            endings,
            scan,
            root,
            &beneath,
            admit,
        );
        if let Some((_, descending)) = wanted.order {
            let mut keyed: Vec<_> = found
                .into_iter()
                .map(|found| {
                    let key = found
                        .measure
                        .or_else(|| stat(found.path))
                        .map(|measure| wanted.key(measure));
                    (key, found)
                })
                .collect();
            // What cannot be ranked goes last, whichever way it runs.
            let ranked = |(a, _): &(Option<i64>, Match), (b, _): &(Option<i64>, Match)| match (a, b)
            {
                (Some(a), Some(b)) if descending => b.cmp(a),
                (Some(a), Some(b)) => a.cmp(b),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => std::cmp::Ordering::Equal,
            };
            // Only the best `limit` need to be in order, so the rest of a
            // tree's worth is partitioned off in one pass instead of sorted.
            if limit < keyed.len() {
                keyed.select_nth_unstable_by(limit, ranked);
                keyed.truncate(limit);
            }
            keyed.sort_by(ranked);
            found = keyed.into_iter().map(|(_, found)| found).collect();
            found.truncate(limit);
        }
        let mut found: Vec<(PathBuf, bool, Option<Measure>)> = found
            .into_iter()
            .map(|found| (found.path.to_path_buf(), found.is_directory, found.measure))
            .collect();
        if within.is_none() && wanted.order.is_none() {
            self.keep_chosen(&mut found, &lower_query, limit, admit);
        }
        let mut items: Vec<Item> = found
            .into_iter()
            .map(|(path, is_directory, measure)| {
                // Found anywhere in the tree, so say where. A listing need not.
                let whereabouts = path.parent().map(location).into_iter().collect();
                let mut item = item_from_path(path, is_directory, self.mime.as_ref());
                item.presentation_hints.supporting = whereabouts;
                // What was asked about, said eagerly: it is already in hand,
                // and Core holds what comes back to the same conditions.
                if wanted.measures() {
                    carry(&mut item, is_directory, measure);
                }
                item
            })
            .collect();

        let mut complete = snapshot.complete && !cut_short.get();
        if inside_only {
            items.clear();
        }
        if !dirs && within.is_none() && query.chars().count() >= CONTENT_QUERY {
            let shown = if inside_only {
                limit.min(200)
            } else {
                CONTENT_SHOWN.min(limit)
            };
            let found = self.contents(source, query, shown, CONTENT_WAIT);
            complete &= found.complete || !inside_only;
            let named: BTreeSet<ItemId> = items.iter().map(|item| item.identity.clone()).collect();
            let inside: Vec<Item> = found
                .matches
                .into_iter()
                .filter(|found| {
                    let name = lower_basename(&found.path);
                    type_filters.iter().all(|filter| filter.matches(&name))
                })
                .map(|found| self.content_item(found))
                .filter(|item| !named.contains(&item.identity))
                .collect();
            // Names come first, but leave room for what was found inside.
            items.truncate(limit.saturating_sub(inside.len()));
            items.extend(inside);
        }

        SearchResult {
            items,
            reason: (!complete).then_some(Unavailable::TimedOut),
        }
    }

    /// Puts back what has been chosen before and matches, should the limit
    /// have dropped it, in place of the weakest of the rest.
    fn keep_chosen(
        &self,
        found: &mut Vec<(PathBuf, bool, Option<Measure>)>,
        query: &str,
        limit: usize,
        admit: impl Fn(&str, bool, &Path, Option<Measure>) -> bool,
    ) {
        let Some(chosen) = self.chosen.get().filter(|_| !query.is_empty()) else {
            return;
        };
        let missing: Vec<(PathBuf, bool, Option<Measure>)> = chosen
            .iter()
            .filter(|path| path.starts_with(&self.dir))
            .filter(|path| !found.iter().any(|(listed, ..)| listed == *path))
            .filter_map(|path| {
                let name = lower_basename(path);
                if !name.contains(query) {
                    return None;
                }
                // Gone since it was chosen, it is not offered again.
                let is_directory = std::fs::symlink_metadata(path).ok()?.is_dir();
                admit(&name, is_directory, path, None).then(|| (path.clone(), is_directory, None))
            })
            .take(limit)
            .collect();
        found.truncate(limit.saturating_sub(missing.len()));
        found.extend(missing);
    }

    fn snapshot(
        &self,
        source: &dyn SourceAccess,
        wait: Duration,
    ) -> Result<FilesystemSnapshot, Unavailable> {
        let policy = self
            .policy
            .get_or_init(|| IgnorePolicy::load(&self.dir).ok().map(Arc::new))
            .clone()
            .ok_or(Unavailable::Failed)?;
        source
            .source(&SourceRequest {
                kind: manifold_vocab::RequestKind("filesystem-snapshot-read".into()),
                payload: Box::new(
                    FilesystemSnapshotReadRequest::new(self.dir.clone(), policy).waiting(wait),
                ),
            })?
            .payload
            .downcast::<FilesystemSnapshot>()
            .map(|snapshot| *snapshot)
            .map_err(|_| Unavailable::Failed)
    }
}

impl FilesProvider {
    /// Files whose text holds `query`. Hidden files are not read.
    fn contents(
        &self,
        source: &dyn SourceAccess,
        query: &str,
        limit: usize,
        wait: Duration,
    ) -> ContentMatches {
        let Some(Some(policy)) = self.policy.get() else {
            return ContentMatches::default();
        };
        let root = self.dir.clone();
        let unread = Arc::clone(self.unread.get_or_init(|| Arc::new(unread(&self.dir))));
        let admits = Arc::new(move |path: &Path| {
            if unread
                .as_ref()
                .as_ref()
                .is_some_and(|rules| rules.matched_path_or_any_parents(path, false).is_ignore())
            {
                return false;
            }
            let inside = path.strip_prefix(&root).unwrap_or(path);
            !inside
                .components()
                .any(|part| part.as_os_str().to_string_lossy().starts_with('.'))
                && reads_as_text(path, None)
        });
        source
            .source(&SourceRequest {
                kind: manifold_vocab::RequestKind("content-search".into()),
                payload: Box::new(ContentSearchRequest {
                    root: self.dir.clone(),
                    exclusion: Arc::clone(policy) as Arc<dyn FilesystemExclusion>,
                    admits,
                    query: query.to_string(),
                    limit,
                    wait,
                }),
            })
            .ok()
            .and_then(|response| response.payload.downcast::<ContentMatches>().ok())
            .map(|matches| *matches)
            .unwrap_or_default()
    }

    /// A file surfaced by what is in it says what matched, and where it is.
    fn content_item(&self, found: ContentMatch) -> Item {
        let mut item = item_from_path(found.path.clone(), false, self.mime.as_ref());
        item.facets.insert(Facet(TEXT_FACET.to_string()));
        let text = |name: &str, value: String| (AttributeName::new(name), Attribute::Text(value));
        item.attributes.extend([
            text(LINE_ATTRIBUTE, found.line.to_string()),
            text(MATCHED_ATTRIBUTE, format!("{}: {}", found.line, found.text)),
        ]);
        let prefix = format!("{}: ", found.line);
        item.presentation_hints.found_in = Some(manifold_vocab::FoundIn {
            line: 0,
            from: prefix.len(),
        });
        item.presentation_hints.supporting = vec![format!("{prefix}{}", found.text)];
        item.presentation_hints.trailing = found.path.parent().map(location).into_iter().collect();
        item
    }
}

impl Provider for FilesProvider {
    fn ranks(&self) -> Option<&dyn manifold_provider::Ranks> {
        Some(self)
    }

    fn completes(&self) -> Option<&dyn manifold_provider::Completes> {
        Some(self)
    }

    fn relates(&self) -> Option<&dyn manifold_provider::Relates> {
        Some(self)
    }

    fn browses(&self) -> Option<&dyn manifold_provider::Browses> {
        Some(self)
    }

    fn presents(&self) -> Option<&dyn manifold_provider::Presents> {
        Some(self)
    }

    /// Starts the walk at launch, so that it is under way, and usually done,
    /// by the time anything is typed.
    fn initialize(&self, source: Arc<dyn SourceAccess>) {
        let _ = self.snapshot(source.as_ref(), Duration::ZERO);
        self.contents(source.as_ref(), "", 0, Duration::ZERO);
    }

    fn search(
        &self,
        query: &str,
        modifiers: &[manifold_vocab::ModifierId],
        source: &dyn manifold_provider::SourceAccess,
    ) -> SearchResult {
        self.search_limited(query, modifiers, source, usize::MAX)
    }

    fn search_limited(
        &self,
        query: &str,
        modifiers: &[manifold_vocab::ModifierId],
        source: &dyn manifold_provider::SourceAccess,
        limit: usize,
    ) -> SearchResult {
        self.find(
            None,
            query,
            modifiers,
            &Conditions::default(),
            source,
            limit,
        )
    }

    fn search_under(
        &self,
        query: &str,
        modifiers: &[manifold_vocab::ModifierId],
        conditions: &Conditions,
        source: &dyn manifold_provider::SourceAccess,
        limit: usize,
    ) -> SearchResult {
        self.find(None, query, modifiers, conditions, source, limit)
    }

    /// This Provider is the first to register anything (§3.2): `path`
    /// obliges a `path` attribute shaped `Path` (not `Text` — see
    /// `Attribute::Path`), `container` obliges nothing, and the `path`
    /// attribute name itself is declared `Path`. Nothing speculative — no
    /// facet is registered ahead of something that matches it.
    fn registrations(&self) -> Registrations {
        let mut registrations = Registrations {
            facets: vec![
                (
                    Facet(PATH_FACET.to_string()),
                    FacetContract::RequiresAttribute {
                        name: AttributeName::new(PATH_ATTRIBUTE),
                        shape: AttributeShape::Path,
                    },
                ),
                (Facet(CONTAINER_FACET.to_string()), FacetContract::None),
                (Facet(OPENABLE_FACET.to_string()), FacetContract::None),
                (Facet(TEXT_FACET.to_string()), FacetContract::None),
            ],
            attribute_names: vec![
                (AttributeName::new(PATH_ATTRIBUTE), AttributeShape::Path),
                (AttributeName::new(LINE_ATTRIBUTE), AttributeShape::Text),
                (AttributeName::new(MATCHED_ATTRIBUTE), AttributeShape::Text),
                (AttributeName::new(SIZE_ATTRIBUTE), AttributeShape::Integer),
                (
                    AttributeName::new(MODIFIED_ATTRIBUTE),
                    AttributeShape::Integer,
                ),
                (
                    AttributeName::new(MIME_TYPE_ATTRIBUTE),
                    AttributeShape::Text,
                ),
                (AttributeName::new(WIDTH_ATTRIBUTE), AttributeShape::Integer),
                (
                    AttributeName::new(HEIGHT_ATTRIBUTE),
                    AttributeShape::Integer,
                ),
            ],
            lazy_attribute_names: vec![
                AttributeName::new(SIZE_ATTRIBUTE),
                AttributeName::new(MODIFIED_ATTRIBUTE),
                AttributeName::new(WIDTH_ATTRIBUTE),
                AttributeName::new(HEIGHT_ATTRIBUTE),
            ],
            relation_names: vec![RelationName::new(PARENT_RELATION)],
            scope: Some(ScopeName("files".to_string())),
            scope_card: Some(manifold_vocab::ScopeCard::new("\u{f07b}", "Files")),
            ..Registrations::default()
        };
        // One facet per type name the installed MIME database knows, so that a
        // type Modifier can mean "has this facet" (§12) and Items can carry it.
        registrations
            .facets
            .extend(
                self.mime
                    .iter()
                    .flat_map(|mime| mime.names.keys())
                    .map(|name| {
                        (
                            Facet(format!("{TYPE_MODIFIER_PREFIX}{name}")),
                            FacetContract::None,
                        )
                    }),
            );
        registrations
    }
}

impl manifold_provider::Ranks for FilesProvider {
    fn remember(&self, keys: &[Vec<u8>]) {
        let paths = keys.iter().map(|key| {
            PathBuf::from(<std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(key))
        });
        let _ = self.chosen.set(paths.collect());
    }
    fn weight(&self, item: &Item, query: &str, used: Used) -> i64 {
        let score = Score::new(query)
            .used(used)
            .name(&item.presentation_hints.primary)
            .kind(10);
        // Only the matches that made the cut are weighed, so reading when
        // each was changed stays cheap.
        match item.attributes.get(&AttributeName::new(PATH_ATTRIBUTE)) {
            Some(Attribute::Path(path)) => {
                let changed = std::fs::metadata(path)
                    .and_then(|file| file.modified())
                    .ok();
                score.recent(changed).near(path, &self.dir).total()
            }
            _ => score.total(),
        }
    }
}

impl manifold_provider::Completes for FilesProvider {
    fn modifier_candidates(&self, partial: &str) -> Vec<manifold_provider::SigilCandidate> {
        let mut candidates: Vec<_> = [
            (
                HIDDEN_MODIFIER,
                "#hidden",
                "\u{f070}",
                "hidden",
                "Hidden files and folders",
            ),
            (
                CONTENT_MODIFIER,
                "#content",
                "\u{f002}",
                "content",
                "Search inside files",
            ),
        ]
        .into_iter()
        .filter(|(_, label, ..)| label[1..].starts_with(partial))
        .map(|(id, label, glyph, title, detail)| {
            manifold_provider::SigilCandidate::Modifier(
                Modifier::new(ModifierId::from_str(id), label, glyph)
                    .titled(title)
                    .about(detail),
            )
        })
        .collect();
        // What follows is declared as data (`Meaning`), not interpreted here:
        // Core composes these with every other Modifier, settles a
        // contradiction, and hands this Provider the result as `Conditions`.
        // A Modifier that takes a value names what it needs and nothing about
        // who supplies it (§11.3); typing `#size(` is answered by Core.
        let container = || Facet(CONTAINER_FACET.to_string());
        let by = |attribute: &str, descending: bool| Meaning::Order {
            by: AttributeName::new(attribute),
            descending,
        };
        candidates.extend(
            [
                (
                    DIR_MODIFIER,
                    "#dir",
                    "\u{f07b}",
                    "folders",
                    "Folders",
                    Meaning::Facet {
                        facet: container(),
                        present: true,
                    },
                ),
                (
                    FILE_MODIFIER,
                    "#file",
                    "\u{f15b}",
                    "files",
                    "Files",
                    Meaning::Facet {
                        facet: container(),
                        present: false,
                    },
                ),
                (
                    NEWEST_MODIFIER,
                    "#newest",
                    "\u{f017}",
                    "newest first",
                    "Most recently changed first",
                    by(MODIFIED_ATTRIBUTE, true),
                ),
                (
                    OLDEST_MODIFIER,
                    "#oldest",
                    "\u{f017}",
                    "oldest first",
                    "Least recently changed first",
                    by(MODIFIED_ATTRIBUTE, false),
                ),
                (
                    LARGEST_MODIFIER,
                    "#largest",
                    "\u{f1c0}",
                    "largest first",
                    "Biggest first",
                    by(SIZE_ATTRIBUTE, true),
                ),
                (
                    SMALLEST_MODIFIER,
                    "#smallest",
                    "\u{f1c0}",
                    "smallest first",
                    "Smallest first",
                    by(SIZE_ATTRIBUTE, false),
                ),
            ]
            .into_iter()
            .filter(|(_, label, ..)| label[1..].starts_with(partial))
            .map(|(id, label, glyph, title, detail, meaning)| {
                manifold_provider::SigilCandidate::Modifier(
                    Modifier::new(ModifierId::from_str(id), label, glyph)
                        .titled(title)
                        .about(detail)
                        .meaning(meaning),
                )
            }),
        );
        candidates.extend(
            [
                (
                    SIZE_MODIFIER,
                    "#size",
                    "Size",
                    "\u{f1c0}",
                    ValueKind::Size,
                    "Filter by file size",
                    Meaning::Within {
                        attribute: AttributeName::new(SIZE_ATTRIBUTE),
                        unit: Unit::new("bytes"),
                    },
                ),
                (
                    MODIFIED_MODIFIER,
                    "#modified",
                    "Modified",
                    "\u{f017}",
                    ValueKind::Age,
                    "Filter by when a file changed",
                    Meaning::Within {
                        attribute: AttributeName::new(MODIFIED_ATTRIBUTE),
                        unit: Unit::new("seconds"),
                    },
                ),
            ]
            .into_iter()
            .filter(|(_, label, ..)| label[1..].starts_with(partial))
            .map(|(id, label, title, glyph, kind, detail, meaning)| {
                manifold_provider::SigilCandidate::Modifier(
                    Modifier::new(ModifierId::from_str(id), label, glyph)
                        .titled(title)
                        .about(detail)
                        .taking(kind)
                        .meaning(meaning),
                )
            }),
        );
        if let Some(mime) = &self.mime {
            // Structural names are filesystem facts and therefore literals;
            // unprompted families instead come from this installed database.
            let mut names: Vec<_> = mime
                .unprompted
                .iter()
                .filter(|name| partial.is_empty() || name.starts_with(partial))
                .collect();
            names.sort_unstable();
            if !partial.is_empty() {
                let mut matches: Vec<_> = mime
                    .names
                    .keys()
                    .filter(|name| name.starts_with(partial))
                    .collect();
                matches.sort_unstable();
                matches.truncate(TYPE_CANDIDATE_LIMIT);
                names = matches;
            }
            candidates.extend(names.into_iter().map(|name| {
                manifold_provider::SigilCandidate::Modifier(
                    Modifier::new(
                        ModifierId::from_str(&format!("{TYPE_MODIFIER_PREFIX}{name}")),
                        &format!("#{name}"),
                        "\u{f02b}",
                    )
                    .titled(&format!("type:{name}"))
                    .about(&format!("{name} files"))
                    .meaning(Meaning::Facet {
                        facet: Facet(format!("{TYPE_MODIFIER_PREFIX}{name}")),
                        present: true,
                    }),
                )
            }));
        }
        candidates
    }
}

impl manifold_provider::Relates for FilesProvider {
    /// An empty query re-reads `self.dir` on every call: it is the fresh
    /// one-level listing for the first frame. A non-empty query takes the
    /// background walk's current path-set snapshot, waiting only briefly
    /// for completion; an unfinished answer carries §11.5's `TimedOut`
    /// rather than pretending a partial set is a successful empty one.
    fn sighting(&self, item: &Item) -> Option<Sighting> {
        match item.attributes.get(&AttributeName::new(PATH_ATTRIBUTE)) {
            Some(Attribute::Path(path)) if item.kind == "File" => {
                Some(Sighting::Raw(IdentityKey::Path(path.clone())))
            }
            _ => None,
        }
    }
    fn relations(&self, item: &Item) -> Vec<RelationOffer> {
        item.attributes
            .contains_key(&AttributeName::new(PATH_ATTRIBUTE))
            .then(|| RelationOffer {
                volatile: false,
                name: RelationName::new(PARENT_RELATION),
                label: "Parent".to_string(),
            })
            .into_iter()
            .collect()
    }
    fn resolve_relation(
        &self,
        item: &Item,
        relation: &RelationName,
        _source: &dyn SourceAccess,
    ) -> Option<Vec<Item>> {
        if relation != &RelationName::new(PARENT_RELATION) {
            return None;
        }
        let Attribute::Path(path) = item.attributes.get(&AttributeName::new(PATH_ATTRIBUTE))?
        else {
            return None;
        };
        let parent = path.parent()?;
        Some(vec![item_from_path(
            parent.to_path_buf(),
            true,
            self.mime.as_ref(),
        )])
    }
    fn resolve_attributes(
        &self,
        item: &Item,
        names: &[AttributeName],
        _source: &dyn SourceAccess,
    ) -> BTreeMap<AttributeName, Attribute> {
        let Some(Attribute::Path(path)) = item.attributes.get(&AttributeName::new(PATH_ATTRIBUTE))
        else {
            return BTreeMap::new();
        };
        let requested = |name: &str| names.contains(&AttributeName::new(name));
        let mut attributes = BTreeMap::new();
        if (requested(SIZE_ATTRIBUTE) || requested(MODIFIED_ATTRIBUTE))
            && let Ok(metadata) = fs::metadata(path)
        {
            if requested(SIZE_ATTRIBUTE)
                && !item.facets.contains(&Facet(CONTAINER_FACET.to_string()))
            {
                attributes.insert(
                    AttributeName::new(SIZE_ATTRIBUTE),
                    Attribute::Integer {
                        value: metadata.len() as i64,
                        unit: Unit::new("bytes"),
                    },
                );
            }
            if requested(MODIFIED_ATTRIBUTE)
                && let Ok(modified) = metadata.modified()
                && let Ok(duration) = modified.duration_since(std::time::UNIX_EPOCH)
            {
                attributes.insert(
                    AttributeName::new(MODIFIED_ATTRIBUTE),
                    Attribute::Integer {
                        value: duration.as_secs() as i64,
                        unit: Unit::new("seconds"),
                    },
                );
            }
        }
        if (requested(WIDTH_ATTRIBUTE) || requested(HEIGHT_ATTRIBUTE))
            && named_as_measurable_image(path)
            && let Some((width, height)) = image_dimensions(path)
        {
            if requested(WIDTH_ATTRIBUTE) {
                attributes.insert(
                    AttributeName::new(WIDTH_ATTRIBUTE),
                    Attribute::Integer {
                        value: i64::from(width),
                        unit: Unit::new("pixels"),
                    },
                );
            }
            if requested(HEIGHT_ATTRIBUTE) {
                attributes.insert(
                    AttributeName::new(HEIGHT_ATTRIBUTE),
                    Attribute::Integer {
                        value: i64::from(height),
                        unit: Unit::new("pixels"),
                    },
                );
            }
        }
        attributes
    }
}

impl manifold_provider::Browses for FilesProvider {
    /// Answers §8.2's "list this container's children" for a directory
    /// Item this Provider emitted. `None` if `container` is not one of
    /// ours: provenance is the ownership check (§4.2), read here rather
    /// than assumed from the presence of a `path` attribute another
    /// Provider might also use. Core does not construct the path — it
    /// was already sitting on the Item this Provider handed back
    /// earlier, in the same `Attribute::Path` `from_dir`/`from_home`
    /// always attach.
    ///
    /// A read failure (permission revoked between listing and drill-in,
    /// say) is reported as unavailability rather than an empty listing
    /// (§11.5: "empty is not unavailability").
    fn children(
        &self,
        container: &Item,
        query: &str,
        modifiers: &[ModifierId],
    ) -> Option<SearchResult> {
        self.children_limited(container, query, modifiers, usize::MAX)
    }
    fn children_limited(
        &self,
        container: &Item,
        query: &str,
        modifiers: &[ModifierId],
        limit: usize,
    ) -> Option<SearchResult> {
        self.children_under(container, query, modifiers, &Conditions::default(), limit)
    }
    fn children_under(
        &self,
        container: &Item,
        query: &str,
        modifiers: &[ModifierId],
        conditions: &Conditions,
        limit: usize,
    ) -> Option<SearchResult> {
        if container.provenance != PROVENANCE {
            return None;
        }
        let Some(Attribute::Path(path)) = container
            .attributes
            .get(&AttributeName::new(PATH_ATTRIBUTE))
        else {
            return None;
        };
        let hidden = modifiers.contains(&ModifierId::from_str(HIDDEN_MODIFIER));
        let wanted = Wanted::from(conditions);
        let (dirs, files) = (wanted.dirs(), wanted.files());
        // One directory's own entries, so a stat each is bounded by the
        // directory and not by the tree.
        let measured = |path: &Path, is_directory: bool| {
            !wanted.filters()
                || stat(path).is_some_and(|measure| wanted.admits(is_directory, measure))
        };
        let type_filters = self.type_filters(modifiers, conditions);
        if modifiers.iter().any(|modifier| {
            modifier != &ModifierId::from_str(HIDDEN_MODIFIER)
                && !self
                    .mime
                    .as_ref()
                    .is_some_and(|mime| mime.ids.contains_key(modifier))
        }) {
            return Some(SearchResult::default());
        }

        let mut result = match list_dir(path) {
            Ok(entries) => SearchResult {
                items: if query.is_empty() {
                    entries
                        .into_iter()
                        .filter(|(path, is_directory)| {
                            (hidden || !is_hidden(path))
                                && (!dirs || *is_directory)
                                && (!files || !*is_directory)
                                && type_filters
                                    .iter()
                                    .all(|filter| filter.matches(&lower_basename(path)))
                                && measured(path, *is_directory)
                        })
                        .take(limit)
                        .map(|(path, is_directory)| {
                            item_from_path(path, is_directory, self.mime.as_ref())
                        })
                        .collect()
                } else {
                    let lower_query = query.to_lowercase();
                    let mut matches: Vec<_> = entries
                        .into_iter()
                        .filter_map(|(path, is_directory)| {
                            let name = lower_basename(&path);
                            ((modifiers.is_empty() || hidden || !is_hidden(&path))
                                && (!dirs || is_directory)
                                && (!files || !is_directory)
                                && type_filters.iter().all(|filter| filter.matches(&name))
                                && measured(&path, is_directory)
                                && matches_query(&name, &lower_query))
                            .then_some((path, is_directory, name))
                        })
                        .collect();
                    // Directories lead only in an unfiltered listing; with a query,
                    // match quality must outrank navigability.
                    matches.sort_unstable_by(|left, right| {
                        let order = |name: &str| (!name.starts_with(&lower_query), name.len());
                        order(&left.2)
                            .cmp(&order(&right.2))
                            .then_with(|| left.2.cmp(&right.2))
                            .then_with(|| left.0.cmp(&right.0))
                    });
                    matches
                        .into_iter()
                        .take(limit)
                        .map(|(path, is_directory, _)| {
                            item_from_path(path, is_directory, self.mime.as_ref())
                        })
                        .collect()
                },
                reason: None,
            },
            Err(_) => SearchResult {
                items: Vec::new(),
                reason: Some(Unavailable::Failed),
            },
        };
        // Said eagerly, so that what Core checks and orders by is on the Item.
        if wanted.measures() {
            for item in &mut result.items {
                if let Some(Attribute::Path(path)) = item
                    .attributes
                    .get(&AttributeName::new(PATH_ATTRIBUTE))
                    .cloned()
                {
                    let is_directory = item.facets.contains(&Facet(CONTAINER_FACET.to_string()));
                    carry(item, is_directory, stat(&path));
                }
            }
        }
        Some(result)
    }
    /// Typing inside a directory searches everything beneath it, not only
    /// what it lists directly (§10.6). Nearness counts from that directory.
    fn search_within(
        &self,
        container: &Item,
        query: &str,
        modifiers: &[ModifierId],
        source: &dyn manifold_provider::SourceAccess,
        limit: usize,
    ) -> Option<SearchResult> {
        self.search_within_under(
            container,
            query,
            modifiers,
            &Conditions::default(),
            source,
            limit,
        )
    }
    fn search_within_under(
        &self,
        container: &Item,
        query: &str,
        modifiers: &[ModifierId],
        conditions: &Conditions,
        source: &dyn manifold_provider::SourceAccess,
        limit: usize,
    ) -> Option<SearchResult> {
        if container.provenance != PROVENANCE || query.is_empty() {
            return None;
        }
        let Some(Attribute::Path(path)) = container
            .attributes
            .get(&AttributeName::new(PATH_ATTRIBUTE))
        else {
            return None;
        };
        Some(self.find(Some(path), query, modifiers, conditions, source, limit))
    }
    /// A directory's committed token (§12.3, §12.4) is its own presentation
    /// hints, carried across unchanged — this Provider already decided
    /// what a directory's glyph and name are for the Selection View, and
    /// nothing about drilling into it changes either. Declines (`None`)
    /// for an item this Provider did not emit, the same provenance check
    /// `children` makes, rather than guessing from shape alone.
    fn commit(&self, item: &Item) -> Option<CommittedToken> {
        if item.provenance != PROVENANCE {
            return None;
        }
        Some(CommittedToken {
            key: CardKey::Item(item.identity.clone()),
            label: item.presentation_hints.primary.clone(),
            glyph: item.presentation_hints.glyph.clone(),
            kind: CommittedTokenKind::Container,
        })
    }
    /// `..` is this Provider's own idiom for "the parent" (§9.1), true of
    /// every destination it owns rather than a fact about one particular
    /// directory — so a bound `container` only needs its provenance
    /// checked, and an unbound destination (`None`, meaning root or a
    /// Layer reached by typing a prefix) gets the same answer, since
    /// nothing about the idiom changes when there is no specific
    /// directory to name. Declines only when `container` names a
    /// directory this Provider did not emit, the same recognition
    /// `children` and `commit` already make.
    #[allow(clippy::collapsible_if)]
    fn back_presentation(&self, container: Option<&Item>) -> Option<PresentationHints> {
        if let Some(item) = container {
            if item.provenance != PROVENANCE {
                return None;
            }
        }
        Some(PresentationHints {
            found_in: None,
            gauges: Default::default(),
            glyph: PARENT_GLYPH.to_string(),
            primary: PARENT_LABEL.to_string(),
            supporting: Vec::new(),
            bound_slots: Vec::new(),
            trailing: Vec::new(),
            visual: None,
        })
    }
}

impl Presents for FilesProvider {
    /// Everything this Provider can say of a file or directory from the
    /// filesystem itself (§13.1), read when its Layer opens. The OS is not an
    /// external program (§5.1), so a stat here is the Provider's own business.
    ///
    /// Asked of anything that *has a path*, by facet, whoever emitted it: an
    /// editor's recent file is a file, and what a file is, is said here.
    fn details(&self, item: &Item, _source: &dyn SourceAccess) -> Vec<Detail> {
        if !item.facets.contains(&Facet(PATH_FACET.to_string())) {
            return Vec::new();
        }
        let Some(Attribute::Path(path)) = item.attributes.get(&AttributeName::new(PATH_ATTRIBUTE))
        else {
            return Vec::new();
        };
        // Another Provider's item has no type of ours on it; the index knows.
        let mime = match item
            .attributes
            .get(&AttributeName::new(MIME_TYPE_ATTRIBUTE))
        {
            Some(Attribute::Text(mime)) => Some(mime.as_str()),
            _ => self
                .mime
                .as_ref()
                .and_then(|index| index.mime_for_path(path)),
        };
        let is_text = item.facets.contains(&Facet(TEXT_FACET.to_string()));
        file_details(path, mime, is_text, SystemTime::now())
    }
    fn presentation_hints(
        &self,
        item: &Item,
        attributes: &BTreeMap<AttributeName, Attribute>,
    ) -> PresentationHints {
        let mut hints = item.presentation_hints.clone();
        hints.trailing = trailing_details(
            attributes,
            item.facets.contains(&Facet(CONTAINER_FACET.to_string())),
            SystemTime::now(),
        );
        hints
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use manifold_provider::{Browses, Completes, Ranks, Relates};
    use manifold_vocab::Predicate;

    struct NoSource;

    impl manifold_provider::SourceAccess for NoSource {
        fn source(
            &self,
            request: &manifold_vocab::SourceRequest,
        ) -> Result<manifold_vocab::SourceResponse, Unavailable> {
            let Some(request) = request
                .payload
                .downcast_ref::<FilesystemSnapshotReadRequest>()
            else {
                return Err(Unavailable::Failed);
            };
            let mut entries = Vec::new();
            collect_test_entries(&request.root, request.exclusion.as_ref(), &mut entries)?;
            Ok(manifold_vocab::SourceResponse {
                payload: Box::new(FilesystemSnapshot::completed(entries)),
            })
        }
    }

    impl FilesProvider {
        fn search(&self, query: &str, modifiers: &[ModifierId]) -> SearchResult {
            self.search_where(query, modifiers, &Conditions::default())
        }

        fn search_where(
            &self,
            query: &str,
            modifiers: &[ModifierId],
            conditions: &Conditions,
        ) -> SearchResult {
            self.initialize(Arc::new(NoSource));
            self.search_under(query, modifiers, conditions, &NoSource, usize::MAX)
        }
    }

    fn collect_test_entries(
        dir: &Path,
        exclusion: &dyn FilesystemExclusion,
        entries: &mut Vec<FilesystemEntry>,
    ) -> Result<(), Unavailable> {
        for entry in std::fs::read_dir(dir).map_err(|_| Unavailable::Failed)? {
            let entry = entry.map_err(|_| Unavailable::Failed)?;
            let file_type = entry.file_type().map_err(|_| Unavailable::Failed)?;
            let entry = FilesystemEntry {
                // Measured as the real walk measures, so these tests take the
                // path the product takes.
                measure: stat(&entry.path()),
                path: entry.path(),
                is_directory: file_type.is_dir(),
            };
            if exclusion.excludes(&entry) {
                continue;
            }
            if entry.is_directory {
                collect_test_entries(&entry.path, exclusion, entries)?;
            }
            entries.push(entry);
        }
        Ok(())
    }

    struct CountingSource {
        calls: Arc<AtomicUsize>,
    }

    impl manifold_provider::SourceAccess for CountingSource {
        fn source(
            &self,
            request: &manifold_vocab::SourceRequest,
        ) -> Result<manifold_vocab::SourceResponse, Unavailable> {
            self.calls.fetch_add(1, Ordering::Relaxed);
            NoSource.source(request)
        }
    }

    struct WrongSource;

    impl manifold_provider::SourceAccess for WrongSource {
        fn source(
            &self,
            _request: &manifold_vocab::SourceRequest,
        ) -> Result<manifold_vocab::SourceResponse, Unavailable> {
            Ok(manifold_vocab::SourceResponse {
                payload: Box::new(()),
            })
        }
    }
    use std::ffi::OsString;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    use std::sync::{MutexGuard, OnceLock};
    use std::time::{Duration, Instant};

    static COUNTER: AtomicU64 = AtomicU64::new(0);
    static ENV_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

    fn env_lock() -> MutexGuard<'static, ()> {
        ENV_LOCK
            .get_or_init(|| Mutex::new(()))
            .lock()
            .expect("environment test mutex poisoned")
    }

    struct CacheHome {
        previous: Option<OsString>,
    }

    impl CacheHome {
        unsafe fn set(path: &Path) -> Self {
            let previous = std::env::var_os("XDG_CACHE_HOME");
            // Tests exercise the specified process-wide XDG input directly.
            unsafe { std::env::set_var("XDG_CACHE_HOME", path) };
            Self { previous }
        }
    }

    impl Drop for CacheHome {
        fn drop(&mut self) {
            // Restore the caller's environment after testing the XDG override.
            unsafe {
                if let Some(value) = &self.previous {
                    std::env::set_var("XDG_CACHE_HOME", value);
                } else {
                    std::env::remove_var("XDG_CACHE_HOME");
                }
            }
        }
    }

    struct EnvironmentVariable {
        name: &'static str,
        previous: Option<OsString>,
    }

    impl EnvironmentVariable {
        unsafe fn set(name: &'static str, value: &Path) -> Self {
            let previous = std::env::var_os(name);
            unsafe { std::env::set_var(name, value) };
            Self { name, previous }
        }
    }

    impl Drop for EnvironmentVariable {
        fn drop(&mut self) {
            unsafe {
                if let Some(value) = &self.previous {
                    std::env::set_var(self.name, value);
                } else {
                    std::env::remove_var(self.name);
                }
            }
        }
    }

    /// A uniquely-named directory under the OS temp dir, built and torn
    /// down by the test itself. A test that lists a real machine's home
    /// directory is not a test — its contents are whatever the machine
    /// happens to have.
    struct TempDir {
        path: std::path::PathBuf,
    }

    impl TempDir {
        fn new() -> Self {
            let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "manifold-provider-files-test-{}-{unique}",
                std::process::id()
            ));
            std::fs::create_dir_all(&path).unwrap();
            Self { path }
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn item_named<'a>(items: &'a [Item], name: &str) -> &'a Item {
        items
            .iter()
            .find(|item| item.presentation_hints.primary == name)
            .unwrap_or_else(|| panic!("no item named {name}"))
    }

    fn rendered_hints(provider: &FilesProvider, item: &Item) -> PresentationHints {
        let names = [
            AttributeName::new(SIZE_ATTRIBUTE),
            AttributeName::new(MODIFIED_ATTRIBUTE),
            AttributeName::new(WIDTH_ATTRIBUTE),
            AttributeName::new(HEIGHT_ATTRIBUTE),
        ];
        let mut attributes = item.attributes.clone();
        attributes.extend(provider.resolve_attributes(item, &names, &NoSource));
        provider.presentation_hints(item, &attributes)
    }

    fn search_until_complete(provider: &FilesProvider, query: &str) -> SearchResult {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            let result = provider.search(query, &[]);
            if result.reason.is_none() || Instant::now() >= deadline {
                return result;
            }
        }
    }

    fn search_until_complete_limited(
        provider: &FilesProvider,
        query: &str,
        limit: usize,
    ) -> SearchResult {
        let _ = search_until_complete(provider, query);
        provider.search_limited(query, &[], &NoSource, limit)
    }

    fn fixture_mime_dir() -> &'static Path {
        Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/testdata/mime"))
    }

    fn provider_with_fixture(dir: &TempDir) -> FilesProvider {
        FilesProvider::from_dir_with_mime_dir(&dir.path, fixture_mime_dir()).unwrap()
    }

    #[test]
    fn a_directory_of_known_entries_produces_one_item_per_entry() {
        let dir = TempDir::new();
        std::fs::write(dir.path.join("a.txt"), b"").unwrap();
        std::fs::write(dir.path.join("B.txt"), b"").unwrap();
        std::fs::create_dir(dir.path.join("zebra")).unwrap();
        std::fs::create_dir(dir.path.join("Alpha")).unwrap();

        let provider = FilesProvider::from_dir(&dir.path).unwrap();
        let result = provider.search("", &[]);

        let names: Vec<_> = result
            .items
            .iter()
            .map(|item| item.presentation_hints.primary.clone())
            .collect();
        assert_eq!(names, ["Alpha", "zebra", "a.txt", "B.txt"]);
    }

    #[test]
    fn empty_listings_hide_dotfiles_but_a_hidden_directory_lists_normally() {
        let dir = TempDir::new();
        let hidden = dir.path.join(".config");
        std::fs::create_dir(&hidden).unwrap();
        std::fs::write(hidden.join("settings.toml"), b"").unwrap();
        std::fs::write(dir.path.join("visible.txt"), b"").unwrap();

        let provider = FilesProvider::from_dir(&dir.path).unwrap();
        let root = provider.search("", &[]);
        assert_eq!(
            root.items
                .iter()
                .map(|item| item.presentation_hints.primary.as_str())
                .collect::<Vec<_>>(),
            ["visible.txt"]
        );

        let hidden_container = item_from_path(hidden, true, None);
        let children = provider.children(&hidden_container, "", &[]).unwrap();
        assert_eq!(
            children
                .items
                .iter()
                .map(|item| item.presentation_hints.primary.as_str())
                .collect::<Vec<_>>(),
            ["settings.toml"]
        );
    }

    /// §1.2: setup may validate the root, but must not wait for recursive
    /// discovery before the first frame can ask for its direct listing.
    #[test]
    fn construction_over_a_large_tree_returns_promptly() {
        let dir = TempDir::new();
        for directory in 0..64 {
            let path = dir.path.join(format!("directory-{directory}"));
            std::fs::create_dir(&path).unwrap();
            for file in 0..64 {
                std::fs::write(path.join(format!("file-{file}")), b"").unwrap();
            }
        }

        let started = Instant::now();
        let provider = FilesProvider::from_dir(&dir.path).unwrap();

        assert!(
            started.elapsed() < Duration::from_millis(250),
            "construction waited for the recursive walk: {:?}",
            started.elapsed()
        );
        assert_eq!(provider.search("", &[]).items.len(), 64);
    }

    #[test]
    fn recursive_search_reads_the_snapshot_synchronously() {
        let dir = TempDir::new();
        std::fs::write(dir.path.join("alpha.txt"), b"").unwrap();
        std::fs::write(dir.path.join("beta.txt"), b"").unwrap();
        let provider = FilesProvider::from_dir(&dir.path).unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let source = CountingSource {
            calls: Arc::clone(&calls),
        };

        let _ = <FilesProvider as Provider>::search(&provider, "alpha", &[], &source);
        let _ = <FilesProvider as Provider>::search(&provider, "beta", &[], &source);

        // One read of the names and one of the contents, for each.
        assert_eq!(calls.load(Ordering::Relaxed), 4);
    }

    #[test]
    fn a_wrong_filesystem_source_response_reports_failed() {
        let dir = TempDir::new();
        let provider = FilesProvider::from_dir(&dir.path).unwrap();
        assert_eq!(
            <FilesProvider as Provider>::search(&provider, "anything", &[], &WrongSource).reason,
            Some(Unavailable::Failed)
        );
    }

    /// §7: the root listing must be as fresh as a container query already
    /// is — a file that did not exist when the Provider was constructed
    /// must still show up once it exists, because `search` re-reads the
    /// directory rather than replaying what `from_dir` saw.
    #[test]
    fn a_file_created_after_construction_appears_in_a_later_search() {
        let dir = TempDir::new();
        std::fs::write(dir.path.join("a.txt"), b"").unwrap();

        let provider = FilesProvider::from_dir(&dir.path).unwrap();
        assert_eq!(
            provider.search("", &[]).items.len(),
            1,
            "only \"a.txt\" exists yet"
        );

        std::fs::write(dir.path.join("b.txt"), b"").unwrap();

        let names: Vec<_> = provider
            .search("", &[])
            .items
            .iter()
            .map(|item| item.presentation_hints.primary.clone())
            .collect();
        assert!(
            names.contains(&"b.txt".to_string()),
            "a file created after construction must appear in a later search, got {names:?}"
        );
    }

    /// The mirror image: a file deleted after construction must stop
    /// appearing, the same freshness in the other direction.
    #[test]
    fn a_file_deleted_after_construction_does_not_appear_in_a_later_search() {
        let dir = TempDir::new();
        std::fs::write(dir.path.join("a.txt"), b"").unwrap();
        std::fs::write(dir.path.join("b.txt"), b"").unwrap();

        let provider = FilesProvider::from_dir(&dir.path).unwrap();
        assert_eq!(
            provider.search("", &[]).items.len(),
            2,
            "both files exist yet"
        );

        std::fs::remove_file(dir.path.join("b.txt")).unwrap();

        let names: Vec<_> = provider
            .search("", &[])
            .items
            .iter()
            .map(|item| item.presentation_hints.primary.clone())
            .collect();
        assert!(
            !names.contains(&"b.txt".to_string()),
            "a file deleted after construction must not appear in a later search, got {names:?}"
        );
    }

    #[test]
    fn directory_items_carry_container_and_path_file_items_carry_only_path() {
        let dir = TempDir::new();
        std::fs::write(dir.path.join("a.txt"), b"").unwrap();
        std::fs::create_dir(dir.path.join("sub")).unwrap();

        let provider = FilesProvider::from_dir(&dir.path).unwrap();
        let result = provider.search("", &[]);

        let file_item = item_named(&result.items, "a.txt");
        assert!(file_item.facets.contains(&Facet(PATH_FACET.to_string())));
        assert!(
            !file_item
                .facets
                .contains(&Facet(CONTAINER_FACET.to_string()))
        );

        let dir_item = item_named(&result.items, "sub");
        assert!(dir_item.facets.contains(&Facet(PATH_FACET.to_string())));
        assert!(
            dir_item
                .facets
                .contains(&Facet(CONTAINER_FACET.to_string()))
        );
    }

    #[test]
    fn every_item_carries_a_path_attribute_matching_its_identity() {
        let dir = TempDir::new();
        std::fs::write(dir.path.join("a.txt"), b"").unwrap();
        std::fs::create_dir(dir.path.join("sub")).unwrap();

        let provider = FilesProvider::from_dir(&dir.path).unwrap();
        let result = provider.search("", &[]);

        for item in &result.items {
            // ItemId has no accessor back to a path or a string
            // (by design), so "matching" is checked the only way
            // available: the path attribute's bytes, run back through
            // the same constructor, must equal the item's identity.
            let Some(Attribute::Path(path)) =
                item.attributes.get(&AttributeName::new(PATH_ATTRIBUTE))
            else {
                panic!("expected a Path attribute");
            };
            assert_eq!(item.identity, ItemId::from_os_str(path.as_os_str()));
        }
    }

    #[test]
    fn query_matches_expected_subset_case_insensitively() {
        let dir = TempDir::new();
        std::fs::write(dir.path.join("Documentation.md"), b"").unwrap();
        std::fs::write(dir.path.join("readme.txt"), b"").unwrap();
        std::fs::write(dir.path.join("DOCKERFILE"), b"").unwrap();

        let provider = FilesProvider::from_dir(&dir.path).unwrap();
        let result = search_until_complete(&provider, "doc");

        let mut names: Vec<_> = result
            .items
            .iter()
            .map(|item| item.presentation_hints.primary.clone())
            .collect();
        names.sort();
        assert_eq!(names, ["DOCKERFILE", "Documentation.md"]);
    }

    #[test]
    fn prefix_basename_match_precedes_a_mid_string_match() {
        let dir = TempDir::new();
        std::fs::write(dir.path.join("my-hypr-notes.txt"), b"").unwrap();
        std::fs::write(dir.path.join("hyprland.lua"), b"").unwrap();

        let provider = FilesProvider::from_dir(&dir.path).unwrap();
        let result = search_until_complete(&provider, "HYPR");

        assert_eq!(result.items[0].presentation_hints.primary, "hyprland.lua");
    }

    #[test]
    fn a_deep_prefix_match_survives_the_cap_over_earlier_mid_string_matches() {
        let dir = TempDir::new();
        let config = dir.path.join(".config").join("hypr");
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(config.join("hyprland.lua"), b"").unwrap();
        for index in 0..TEST_RESULT_BUDGET {
            std::fs::write(dir.path.join(format!("aaa-mid-hypr-{index:04}.txt")), b"").unwrap();
        }

        let provider = FilesProvider::from_dir(&dir.path).unwrap();
        let result = search_until_complete(&provider, "hypr");

        assert!(
            result
                .items
                .iter()
                .any(|item| item.presentation_hints.primary == "hyprland.lua")
        );
    }

    #[test]
    fn walk_includes_hidden_directories() {
        let dir = TempDir::new();
        std::fs::create_dir_all(dir.path.join(".config").join("app")).unwrap();
        std::fs::write(dir.path.join(".config").join("app").join("kept.txt"), b"").unwrap();

        let provider = FilesProvider::from_dir(&dir.path).unwrap();

        assert_eq!(search_until_complete(&provider, "kept").items.len(), 1);
    }

    #[test]
    fn walk_skips_paths_excluded_by_dot_ignore() {
        let dir = TempDir::new();
        std::fs::write(dir.path.join(".ignore"), "excluded/\n").unwrap();
        std::fs::create_dir_all(dir.path.join("excluded").join("hidden")).unwrap();
        std::fs::write(
            dir.path.join("excluded").join("hidden").join("skipped.txt"),
            b"",
        )
        .unwrap();

        let provider = FilesProvider::from_dir(&dir.path).unwrap();

        assert!(search_until_complete(&provider, "skipped").items.is_empty());
    }

    #[test]
    fn a_nested_ignore_skips_only_its_own_descendants() {
        let dir = TempDir::new();
        let ignored_root = dir.path.join("one").join("two").join("three");
        std::fs::create_dir_all(&ignored_root).unwrap();
        std::fs::write(ignored_root.join(".gitignore"), "ignored.txt\n").unwrap();
        std::fs::write(ignored_root.join("ignored.txt"), b"").unwrap();
        std::fs::write(dir.path.join("Documents"), b"").unwrap();

        let provider = FilesProvider::from_dir(&dir.path).unwrap();

        let unrelated = search_until_complete(&provider, "Documents");
        assert_eq!(unrelated.items.len(), 1);
        assert_eq!(unrelated.items[0].presentation_hints.primary, "Documents");
        assert!(search_until_complete(&provider, "ignored").items.is_empty());
    }

    #[test]
    fn the_nearest_ignore_rule_decides_and_only_beneath_its_directory() {
        let dir = TempDir::new();
        let nested = dir.path.join("nested");
        std::fs::create_dir(&nested).unwrap();
        std::fs::write(dir.path.join(".ignore"), "*.log\n").unwrap();
        std::fs::write(nested.join(".ignore"), "!kept.log\n").unwrap();
        let policy = IgnorePolicy::load(&dir.path).unwrap();
        let excludes = |path: PathBuf| {
            policy.excludes(&FilesystemEntry {
                path,
                is_directory: false,
                measure: None,
            })
        };

        assert!(excludes(dir.path.join("kept.log")));
        assert!(!excludes(nested.join("kept.log")));
        assert!(excludes(nested.join("other.log")));
    }

    struct UnfinishedSource;

    impl manifold_provider::SourceAccess for UnfinishedSource {
        fn source(
            &self,
            _request: &manifold_vocab::SourceRequest,
        ) -> Result<manifold_vocab::SourceResponse, Unavailable> {
            Ok(manifold_vocab::SourceResponse {
                payload: Box::new(FilesystemSnapshot {
                    complete: false,
                    ..FilesystemSnapshot::completed(vec![FilesystemEntry {
                        path: PathBuf::from("/reached/needle.txt"),
                        is_directory: false,
                        measure: None,
                    }])
                }),
            })
        }
    }

    /// The bounded selection must give exactly what ranking everything would.
    #[test]
    fn keeping_only_the_best_matches_gives_the_same_answer_as_ranking_them_all() {
        let entries: Vec<_> = (0..2_000)
            .map(|index| {
                // Lengths and prefixes vary, so later entries displace earlier.
                let name = match index % 3 {
                    0 => format!("ab-{index:0width$}", width = 1 + index % 7),
                    1 => format!("x-ab-ab-{}", index % 11),
                    _ => format!("unrelated-{index}"),
                };
                FilesystemEntry {
                    path: PathBuf::from(format!("/d{index}/{name}")),
                    is_directory: false,
                    measure: None,
                }
            })
            .collect();
        let snapshot = FilesystemSnapshot::completed(entries);
        let ranked = |limit| {
            search_names(
                &snapshot,
                "ab",
                None,
                limit,
                Path::new("/"),
                b"",
                |_, _, _, _| true,
            )
            .into_iter()
            .map(|found| found.path.to_path_buf())
            .collect::<Vec<_>>()
        };

        let everything = ranked(usize::MAX);

        assert_eq!(everything.len(), 1_334);
        assert_eq!(ranked(50), everything[..50]);
        assert_eq!(ranked(1), everything[..1]);
        assert!(ranked(0).is_empty());
    }

    #[test]
    fn scanning_by_ending_finds_what_visiting_everything_would() {
        let entries = [
            "/a/x.lua",
            "/a/lua",
            "/a/x.lua.bak",
            "/b/y.luau",
            "/b/z.lua",
        ]
        .map(|path| FilesystemEntry {
            path: path.into(),
            is_directory: false,
            measure: None,
        })
        .into();
        let snapshot = FilesystemSnapshot::completed(entries);
        let endings = HashSet::from(["lua".to_string()]);
        let found = |endings| {
            search_names(
                &snapshot,
                "",
                endings,
                50,
                Path::new("/"),
                b"",
                |name, _, _, _| name.ends_with(".lua"),
            )
            .into_iter()
            .map(|found| found.path.to_path_buf())
            .collect::<Vec<_>>()
        };

        assert_eq!(found(Some(&endings)), found(None));
        assert_eq!(found(Some(&endings)).len(), 2);
    }

    /// The keystroke path over a large tree (§1.2). Meaningful only optimised:
    /// `cargo test --release -p manifold-provider-files -- --ignored budget`.
    #[test]
    #[ignore = "latency budget: run with --release"]
    fn name_search_over_200k_entries_stays_within_budget() {
        let snapshot = FilesystemSnapshot::completed(
            (0..200_000)
                .map(|index| FilesystemEntry {
                    path: PathBuf::from(format!("/tree/{}/entry-{index}.txt", index % 997)),
                    is_directory: false,
                    measure: None,
                })
                .collect(),
        );
        // A rare query, and one every name contains.
        for (query, budget) in [("-1234", 2), ("e", 15)] {
            let mut times: Vec<_> = (0..21)
                .map(|_| {
                    let started = Instant::now();
                    let root = Path::new("/tree");
                    std::hint::black_box(search_names(
                        &snapshot,
                        query,
                        None,
                        50,
                        root,
                        b"",
                        |_, _, _, _| true,
                    ));
                    started.elapsed()
                })
                .collect();
            times.sort();
            println!("{query:?}: median {:?}", times[10]);
            assert!(times[10] < Duration::from_millis(budget), "{query:?}");
        }
    }

    #[test]
    fn an_unfinished_walk_answers_with_what_it_has_and_says_so() {
        let dir = TempDir::new();
        let provider = FilesProvider::from_dir(&dir.path).unwrap();

        let result =
            <FilesProvider as Provider>::search(&provider, "needle", &[], &UnfinishedSource);

        assert_eq!(result.items.len(), 1);
        assert_eq!(result.reason, Some(Unavailable::TimedOut));
    }

    #[test]
    fn listing_shows_a_directory_excluded_from_recursive_search() {
        let dir = TempDir::new();
        std::fs::write(dir.path.join(".ignore"), "node_modules/\n").unwrap();
        std::fs::create_dir(dir.path.join("node_modules")).unwrap();

        let provider = FilesProvider::from_dir(&dir.path).unwrap();
        let listing = provider.search("", &[]);

        assert_eq!(
            listing
                .items
                .iter()
                .map(|item| item.presentation_hints.primary.as_str())
                .collect::<Vec<_>>(),
            ["node_modules"]
        );
    }

    #[test]
    fn walk_skips_paths_excluded_by_gitignore() {
        let dir = TempDir::new();
        std::fs::create_dir(dir.path.join(".git")).unwrap();
        std::fs::write(dir.path.join(".gitignore"), "generated/\n").unwrap();
        std::fs::create_dir_all(dir.path.join("generated").join("hidden")).unwrap();
        std::fs::write(
            dir.path
                .join("generated")
                .join("hidden")
                .join("skipped.txt"),
            b"",
        )
        .unwrap();

        let provider = FilesProvider::from_dir(&dir.path).unwrap();

        assert!(search_until_complete(&provider, "skipped").items.is_empty());
    }

    #[test]
    fn walk_skips_the_xdg_cache_home_root() {
        let _environment = env_lock();
        let dir = TempDir::new();
        let cache_home = dir.path.join("cache");
        std::fs::create_dir_all(cache_home.join("nested")).unwrap();
        std::fs::write(cache_home.join("nested").join("skipped.txt"), b"").unwrap();
        let _cache_home = unsafe { CacheHome::set(&cache_home) };

        let provider = FilesProvider::from_dir(&dir.path).unwrap();

        assert!(search_until_complete(&provider, "skipped").items.is_empty());
    }

    #[test]
    fn shipped_default_ignores_slashed_paths_relative_to_the_walk_root() {
        let _environment = env_lock();
        let dir = TempDir::new();
        let config = TempDir::new();
        let _config_home = unsafe { EnvironmentVariable::set("XDG_CONFIG_HOME", &config.path) };
        let steam = dir.path.join(".local").join("share").join("Steam");
        std::fs::create_dir_all(&steam).unwrap();
        std::fs::write(steam.join("leaked.txt"), b"").unwrap();

        let provider = FilesProvider::from_dir(&dir.path).unwrap();

        assert!(search_until_complete(&provider, "leaked").items.is_empty());
    }

    #[test]
    fn walk_skips_the_derived_xdg_trash_home_without_an_ignore_rule() {
        let _environment = env_lock();
        let dir = TempDir::new();
        let config = TempDir::new();
        let _config_home = unsafe { EnvironmentVariable::set("XDG_CONFIG_HOME", &config.path) };
        let data_home = dir.path.join("data");
        let _data_home = unsafe { EnvironmentVariable::set("XDG_DATA_HOME", &data_home) };
        let trash = data_home.join("Trash");
        std::fs::create_dir_all(&trash).unwrap();
        std::fs::write(trash.join("deleted.txt"), b"").unwrap();

        let provider = FilesProvider::from_dir(&dir.path).unwrap();

        assert!(search_until_complete(&provider, "deleted").items.is_empty());
    }

    #[test]
    fn walk_skips_the_derived_per_volume_trash_directory() {
        let dir = TempDir::new();
        let volume_trash = dir
            .path
            .join(per_volume_trash().expect("HOME has an owner"));
        std::fs::create_dir_all(&volume_trash).unwrap();
        std::fs::write(volume_trash.join("deleted.txt"), b"").unwrap();

        let provider = FilesProvider::from_dir(&dir.path).unwrap();

        assert!(search_until_complete(&provider, "deleted").items.is_empty());
    }

    #[test]
    fn nonempty_query_finds_an_entry_beneath_the_root() {
        let dir = TempDir::new();
        let nested = dir.path.join("one").join("two");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(nested.join("needle.txt"), b"").unwrap();

        let provider = FilesProvider::from_dir(&dir.path).unwrap();
        let result = search_until_complete(&provider, "NEEDLE");

        assert_eq!(result.reason, None);
        assert_eq!(result.items.len(), 1);
        assert_eq!(result.items[0].presentation_hints.primary, "needle.txt");
    }

    #[test]
    fn recursive_search_cap_keeps_the_best_ordered_matches() {
        let dir = TempDir::new();
        let nested = dir.path.join("nested");
        std::fs::create_dir(&nested).unwrap();
        for index in 0..TEST_RESULT_BUDGET + 1 {
            std::fs::write(nested.join(format!("match-{index:04}.txt")), b"").unwrap();
        }

        let provider = FilesProvider::from_dir(&dir.path).unwrap();
        let result = search_until_complete_limited(&provider, "match", TEST_RESULT_BUDGET);
        let names: Vec<_> = result
            .items
            .iter()
            .map(|item| item.presentation_hints.primary.as_str())
            .collect();

        assert_eq!(result.reason, None);
        assert_eq!(names.len(), TEST_RESULT_BUDGET);
        assert_eq!(names[0], "match-0000.txt");
        assert_eq!(names.last(), Some(&"match-0049.txt"));
    }

    #[test]
    fn children_re_reads_a_directory_after_a_recursive_search() {
        let dir = TempDir::new();
        let child_dir = dir.path.join("child");
        std::fs::create_dir(&child_dir).unwrap();
        std::fs::write(child_dir.join("gone.txt"), b"").unwrap();

        let provider = FilesProvider::from_dir(&dir.path).unwrap();
        let root = provider.search("", &[]);
        let child = item_named(&root.items, "child");
        let _ = search_until_complete(&provider, "gone");

        std::fs::remove_file(child_dir.join("gone.txt")).unwrap();
        let children = provider.children(child, "", &[]).unwrap();

        assert!(children.items.is_empty());
        assert_eq!(children.reason, None);
    }

    #[test]
    fn a_queried_directory_includes_dotfiles_and_ranks_prefix_matches_first() {
        let dir = TempDir::new();
        let child_dir = dir.path.join("child");
        std::fs::create_dir(&child_dir).unwrap();
        std::fs::write(child_dir.join(".hyprland.conf"), b"").unwrap();
        std::fs::write(child_dir.join("my-hypr-notes.txt"), b"").unwrap();
        std::fs::write(child_dir.join("hyprland.lua"), b"").unwrap();

        let provider = FilesProvider::from_dir(&dir.path).unwrap();
        let root = provider.search("", &[]);
        let child = item_named(&root.items, "child");
        let children = provider.children(child, "hypr", &[]).unwrap();

        assert_eq!(
            children
                .items
                .iter()
                .map(|item| item.presentation_hints.primary.as_str())
                .collect::<Vec<_>>(),
            ["hyprland.lua", ".hyprland.conf", "my-hypr-notes.txt"]
        );
    }

    #[test]
    fn modifiers_filter_children_without_changing_the_default_hidden_behavior() {
        let dir = TempDir::new();
        let child_dir = dir.path.join("child");
        std::fs::create_dir(&child_dir).unwrap();
        std::fs::write(child_dir.join("script.lua"), b"").unwrap();
        std::fs::write(child_dir.join("notes.txt"), b"").unwrap();
        std::fs::write(child_dir.join(".hidden.lua"), b"").unwrap();

        let provider = provider_with_fixture(&dir);
        let root = provider.search("", &[]);
        let child = item_named(&root.items, "child");
        let names = |modifiers: &[ModifierId]| {
            provider
                .children(child, "", modifiers)
                .unwrap()
                .items
                .into_iter()
                .map(|item| item.presentation_hints.primary)
                .collect::<Vec<_>>()
        };

        assert_eq!(names(&[]), ["notes.txt", "script.lua"]);
        assert_eq!(
            names(&[ModifierId::from_str("files:type:lua")]),
            ["script.lua"]
        );
    }

    #[test]
    fn modifiers_filter_files_and_compose() {
        let dir = TempDir::new();
        std::fs::write(dir.path.join("visible.txt"), b"").unwrap();
        std::fs::write(dir.path.join(".hidden.txt"), b"").unwrap();
        std::fs::create_dir(dir.path.join("folder")).unwrap();
        std::fs::create_dir(dir.path.join(".hidden-folder")).unwrap();
        let provider = FilesProvider::from_dir(&dir.path).unwrap();

        // `#hidden` is this Provider's own; `#dir` and `#file` are declarative,
        // so Core composes them and the Provider reads the result.
        let container = |present: bool| Predicate::Facet {
            facet: Facet(CONTAINER_FACET.to_string()),
            present,
        };
        let names = |modifiers: &[ModifierId], asked: &[Predicate]| {
            let (conditions, _) = Conditions::compose(asked.iter().cloned(), None);
            provider
                .search_where("", modifiers, &conditions)
                .items
                .into_iter()
                .map(|item| item.presentation_hints.primary)
                .collect::<Vec<_>>()
        };
        let hidden = [ModifierId::from_str(HIDDEN_MODIFIER)];
        assert_eq!(names(&[], &[]), ["folder", "visible.txt"]);
        assert_eq!(
            names(&hidden, &[]),
            [".hidden-folder", "folder", ".hidden.txt", "visible.txt"]
        );
        assert_eq!(names(&[], &[container(true)]), ["folder"]);
        assert_eq!(names(&[], &[container(false)]), ["visible.txt"]);
        assert_eq!(
            names(&hidden, &[container(true)]),
            [".hidden-folder", "folder"]
        );
        // Core resolves `#dir #file` to the later one before a Provider sees
        // it; there is no empty screen for the Provider to produce.
        assert_eq!(
            names(&[], &[container(true), container(false)]),
            ["visible.txt"]
        );
    }

    #[test]
    fn mime_derived_name_resolves_and_narrows_by_path_evidence() {
        let dir = TempDir::new();
        std::fs::write(dir.path.join("script.lua"), b"not read").unwrap();
        std::fs::write(dir.path.join("paper.pdf"), b"not read").unwrap();
        let provider = provider_with_fixture(&dir);

        let items = provider
            .search("", &[ModifierId::from_str("files:type:lua")])
            .items;
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].presentation_hints.primary, "script.lua");
    }

    #[test]
    fn type_names_are_answered_on_demand() {
        let dir = TempDir::new();
        let provider = provider_with_fixture(&dir);

        assert!(provider.modifier_candidates("lu").iter().any(|candidate| {
            matches!(
                candidate,
                manifold_provider::SigilCandidate::Modifier(Modifier { label, .. }) if label == "#lua"
            )
        }));
        assert!(provider.modifier_candidates("").len() <= TYPE_CANDIDATE_LIMIT + 3);
    }

    #[test]
    fn empty_modifier_token_offers_only_structural_names_and_derived_families() {
        let dir = TempDir::new();
        let provider = provider_with_fixture(&dir);
        let mut labels: Vec<_> = provider
            .modifier_candidates("")
            .into_iter()
            .map(|candidate| match candidate {
                manifold_provider::SigilCandidate::Modifier(modifier) => modifier.label,
                manifold_provider::SigilCandidate::Control(_) => {
                    unreachable!("files offers no controls")
                }
                manifold_provider::SigilCandidate::Scope(_) => {
                    unreachable!("files offers no scopes")
                }
            })
            .collect();
        labels.sort();

        assert_eq!(
            labels,
            [
                "#application",
                "#audio",
                "#content",
                "#dir",
                "#file",
                "#hidden",
                "#image",
                "#largest",
                "#media",
                "#modified",
                "#newest",
                "#oldest",
                "#size",
                "#smallest",
                "#text",
                "#video",
            ]
        );
        assert!(provider.modifier_candidates("mkv").iter().any(|candidate| {
            matches!(
                candidate,
                manifold_provider::SigilCandidate::Modifier(Modifier { label, .. }) if label == "#mkv"
            )
        }));
    }

    #[test]
    fn families_and_media_are_derived_from_the_fixture_database() {
        let database = TempDir::new();
        std::fs::write(
            database.path.join("globs2"),
            "50:image/png:*.png\n50:text/plain:*.txt\n",
        )
        .unwrap();
        std::fs::write(database.path.join("subclasses"), "").unwrap();
        let index = MimeIndex::load(&database.path, &[]).unwrap().unwrap();

        assert!(index.unprompted.contains("image"));
        assert!(index.unprompted.contains("text"));
        assert!(!index.unprompted.contains("audio"));
        assert!(index.unprompted.contains("media"));

        std::fs::write(database.path.join("globs2"), "50:text/plain:*.txt\n").unwrap();
        let index = MimeIndex::load(&database.path, &[]).unwrap().unwrap();
        assert!(!index.unprompted.contains("media"));
    }

    #[test]
    fn family_names_include_their_declared_members_and_media_is_the_three_way_union() {
        let dir = TempDir::new();
        for name in ["picture.png", "movie.mkv", "song.flac", "script.lua"] {
            std::fs::write(dir.path.join(name), b"").unwrap();
        }
        let provider = provider_with_fixture(&dir);
        let names = |modifier| {
            provider
                .search("", &[ModifierId::from_str(modifier)])
                .items
                .into_iter()
                .map(|item| item.presentation_hints.primary)
                .collect::<Vec<_>>()
        };

        assert_eq!(names("files:type:image"), ["picture.png"]);
        assert_eq!(
            names("files:type:media"),
            ["movie.mkv", "song.flac", "picture.png"]
        );
    }

    #[test]
    fn extension_derived_name_resolves() {
        let dir = TempDir::new();
        std::fs::write(dir.path.join("clip.mkv"), b"").unwrap();
        let provider = provider_with_fixture(&dir);

        assert_eq!(
            provider
                .search("", &[ModifierId::from_str("files:type:mkv")])
                .items[0]
                .presentation_hints
                .primary,
            "clip.mkv"
        );
    }

    #[test]
    fn a_resolved_type_name_without_matching_paths_is_an_empty_result() {
        let dir = TempDir::new();
        std::fs::write(dir.path.join("script.lua"), b"").unwrap();
        let provider = provider_with_fixture(&dir);

        let result = provider.search("", &[ModifierId::from_str("files:type:pdf")]);
        assert!(result.items.is_empty());
        assert_eq!(result.reason, None);
    }

    #[test]
    fn override_redirects_a_colliding_extension_name() {
        let dir = TempDir::new();
        std::fs::write(dir.path.join("source.ts"), b"").unwrap();
        let provider = FilesProvider::from_dir_with_mime_dir_and_overrides(
            &dir.path,
            fixture_mime_dir(),
            &[("ts", "text/typescript")],
        )
        .unwrap();

        assert!(
            provider
                .search("", &[ModifierId::from_str("files:type:ts")])
                .items
                .iter()
                .any(|item| item.presentation_hints.primary == "source.ts")
        );
        assert!(matches!(
            provider.mime.as_ref().unwrap().names.get("ts"),
            Some(MimeName::Override(types)) if types == &vec!["text/typescript".to_string()]
        ));
    }

    #[test]
    fn an_override_target_absent_from_the_database_fails_at_startup() {
        let dir = TempDir::new();
        let mime = TempDir::new();
        std::fs::write(mime.path.join("globs2"), "50:text/x-lua:*.lua\n").unwrap();
        std::fs::write(mime.path.join("subclasses"), "").unwrap();

        let error = FilesProvider::from_dir_with_mime_dir_and_overrides(
            &dir.path,
            &mime.path,
            &[("ts", "text/typescript")],
        )
        .err()
        .expect("the absent override target must fail");
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn ancestry_traversal_handles_a_type_with_multiple_parents() {
        let dir = TempDir::new();
        let provider = provider_with_fixture(&dir);
        let mime = provider.mime.as_ref().unwrap();

        assert!(mime.is_a("text/x-lua", "text/plain"));
        assert!(mime.is_a("text/x-lua", "application/x-executable"));
    }

    #[test]
    fn absent_mime_database_degrades_without_type_modifiers() {
        let dir = TempDir::new();
        std::fs::write(dir.path.join("script.lua"), b"").unwrap();
        let missing = dir.path.join("no-mime-database");
        let provider = FilesProvider::from_dir_with_mime_dir(&dir.path, &missing).unwrap();

        assert!(provider.mime.is_none());
        assert!(provider.modifier_candidates("lua").is_empty());
        assert_eq!(provider.search("", &[]).items.len(), 1);
    }

    #[test]
    fn a_type_modifier_alone_reaches_below_the_listing() {
        let dir = TempDir::new();
        std::fs::create_dir_all(dir.path.join("nested")).unwrap();
        std::fs::write(dir.path.join("nested/deep.lua"), b"").unwrap();
        std::fs::write(dir.path.join("notes.txt"), b"").unwrap();
        let provider = provider_with_fixture(&dir);

        let names: Vec<_> = provider
            .search("", &[ModifierId::from_str("files:type:lua")])
            .items
            .into_iter()
            .map(|item| item.presentation_hints.primary)
            .collect();

        assert_eq!(names, ["deep.lua"]);
    }

    #[test]
    fn a_limit_does_not_drop_what_was_chosen_before() {
        let dir = TempDir::new();
        for name in ["plan", "plan-b", "plan-chosen-long-ago", "other"] {
            std::fs::write(dir.path.join(name), b"").unwrap();
        }
        let provider = provider_with_fixture(&dir);
        let chosen = |name: &str| dir.path.join(name).into_os_string().into_encoded_bytes();
        provider.remember(&[
            chosen("plan-chosen-long-ago"),
            chosen("other"),
            chosen("plan-gone"),
        ]);
        let mut found = vec![
            (dir.path.join("plan"), false, None),
            (dir.path.join("plan-b"), false, None),
        ];

        provider.keep_chosen(&mut found, "plan", 2, |_, _, _, _| true);

        let names: Vec<_> = found
            .iter()
            .map(|(path, ..)| lower_basename(path))
            .collect();
        assert_eq!(names, ["plan", "plan-chosen-long-ago"]);
    }

    #[test]
    fn better_name_matches_weigh_more() {
        let dir = TempDir::new();
        for name in ["note", "notes.txt", "keynote"] {
            std::fs::write(dir.path.join(name), b"").unwrap();
        }
        let provider = provider_with_fixture(&dir);
        let weights: Vec<_> = provider
            .search("note", &[])
            .items
            .iter()
            .map(|item| provider.weight(item, "note", Used::default()))
            .collect();

        // Each is a new file directly in the folder, so only the match differs.
        assert_eq!(weights, [339, 239, 139]);
    }

    #[test]
    fn type_and_hidden_modifiers_compose() {
        let dir = TempDir::new();
        std::fs::write(dir.path.join("visible.lua"), b"").unwrap();
        std::fs::write(dir.path.join(".hidden.lua"), b"").unwrap();
        let provider = provider_with_fixture(&dir);

        assert_eq!(
            provider
                .search(
                    "",
                    &[
                        ModifierId::from_str("files:type:lua"),
                        ModifierId::from_str(HIDDEN_MODIFIER),
                    ],
                )
                .items
                .into_iter()
                .map(|item| item.presentation_hints.primary)
                .collect::<Vec<_>>(),
            ["visible.lua", ".hidden.lua"]
        );
    }

    #[test]
    fn compiled_type_filter_matches_the_previous_extension_classification() {
        let mut index = MimeIndex::load(fixture_mime_dir(), &[]).unwrap().unwrap();
        let id = ModifierId::from_str("files:type:lua");
        let resolved = index.resolve(&id).unwrap();
        let paths = [Path::new("script.lua"), Path::new("paper.pdf")];
        let before: Vec<_> = paths
            .iter()
            .filter(|path| {
                let name = path.file_name().unwrap().to_string_lossy().to_lowercase();
                let actual = name
                    .match_indices('.')
                    .map(|(index, _)| &name[index + 1..])
                    .find_map(|extension| index.extensions.get(extension));
                actual.is_some_and(|mime| index.name_matches_mime("lua", mime))
            })
            .collect();
        let after: Vec<_> = paths
            .iter()
            .filter(|path| {
                resolved.matches(&path.file_name().unwrap().to_string_lossy().to_lowercase())
            })
            .collect();

        assert_eq!(before, after);
        index.parents.clear();
        assert!(resolved.matches("script.lua"));
    }

    #[test]
    #[ignore = "records the live $HOME type-filter baseline"]
    fn measure_live_type_filter_baseline() {
        let provider = FilesProvider::from_home().expect("HOME is readable");
        loop {
            if provider.search("a", &[]).reason.is_none() {
                break;
            }
        }
        let paths = provider.search("a", &[]).items;
        let modifier = ModifierId::from_str("files:type:lua");
        let started = Instant::now();
        for _ in 0..20 {
            let _ = provider.search("a", std::slice::from_ref(&modifier));
        }
        eprintln!(
            "live type filter: {} paths, {:.3}ms/search",
            paths.len(),
            started.elapsed().as_secs_f64() * 1_000.0 / 20.0,
        );
    }

    #[test]
    fn an_image_card_formats_all_present_attributes_in_a_fixed_order() {
        let dir = TempDir::new();
        let image = dir.path.join("image.png");
        let mut png = vec![0; 24];
        png[..8].copy_from_slice(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
        png[16..20].copy_from_slice(&2_u32.to_be_bytes());
        png[20..24].copy_from_slice(&3_u32.to_be_bytes());
        std::fs::write(&image, png).unwrap();

        let provider = provider_with_fixture(&dir);
        let result = provider.search("", &[]);
        let item = item_named(&result.items, "image.png");

        let hints = rendered_hints(&provider, item);
        assert_eq!(hints.trailing[..2], ["2×3", "24 B"]);
        assert!(hints.trailing[2].ends_with("just now") || hints.trailing[2].ends_with("ago"));
        // Details arriving late must not change the card's shape (§10.5).
        assert_eq!(hints.visual, item.presentation_hints.visual);
        assert_eq!(hints.supporting, item.presentation_hints.supporting);
        assert_eq!(hints.visual.map(|visual| visual.image), Some(image));
    }

    #[test]
    fn a_directory_card_omits_file_size_and_dimensions() {
        let dir = TempDir::new();
        let folder = dir.path.join("folder");
        std::fs::create_dir(&folder).unwrap();

        let item = item_from_path(folder.clone(), true, None);

        let hints = rendered_hints(&FilesProvider::from_dir(&dir.path).unwrap(), &item);
        assert_eq!(hints.trailing.len(), 2);
        assert_eq!(hints.trailing[1], CHEVRON);
        assert!(hints.visual.is_none());
    }

    #[test]
    fn details_use_readable_units() {
        let now = std::time::UNIX_EPOCH + Duration::from_secs(2 * 60 * 60);

        assert_eq!(age(0, now).as_deref(), Some("2 hours ago"));
        assert_eq!(age(2 * 60 * 60 + 60, now).as_deref(), Some("in 1 minute"));
        assert_eq!(
            [999, 1_500, 250_000_000].map(readable_size),
            ["999 B", "1.5 kB", "250 MB"]
        );
    }

    #[test]
    fn image_dimensions_reads_at_most_the_header_limit() {
        struct CountingReader {
            remaining: usize,
            read: usize,
        }

        impl Read for CountingReader {
            fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
                let count = self.remaining.min(buffer.len());
                self.remaining -= count;
                self.read += count;
                buffer[..count].fill(0);
                Ok(count)
            }
        }

        let mut reader = CountingReader {
            remaining: 4 * 1024 * 1024 * 1024_usize,
            read: 0,
        };
        assert_eq!(image_dimensions_from_reader(&mut reader), None);
        assert_eq!(reader.read, IMAGE_HEADER_READ_LIMIT as usize);
    }

    #[test]
    fn declared_registrations_match_the_spec() {
        let dir = TempDir::new();
        let provider = FilesProvider::from_dir(&dir.path).unwrap();
        let mut registrations = provider.registrations();

        // The four fixed facets, exactly; then one per type name the machine's
        // MIME database knows (so none at all where there is no database).
        let types = registrations.facets.split_off(4);
        assert!(
            types.iter().all(
                |(facet, contract)| facet.0.starts_with(TYPE_MODIFIER_PREFIX)
                    && *contract == FacetContract::None
            ),
            "everything after the fixed facets is a type facet"
        );
        assert_eq!(
            registrations.facets,
            vec![
                (
                    Facet(PATH_FACET.to_string()),
                    FacetContract::RequiresAttribute {
                        name: AttributeName::new(PATH_ATTRIBUTE),
                        shape: AttributeShape::Path,
                    },
                ),
                (Facet(CONTAINER_FACET.to_string()), FacetContract::None),
                (Facet(OPENABLE_FACET.to_string()), FacetContract::None),
                (Facet(TEXT_FACET.to_string()), FacetContract::None),
            ]
        );
        assert_eq!(
            registrations.attribute_names,
            vec![
                (AttributeName::new(PATH_ATTRIBUTE), AttributeShape::Path),
                (AttributeName::new(LINE_ATTRIBUTE), AttributeShape::Text),
                (AttributeName::new(MATCHED_ATTRIBUTE), AttributeShape::Text),
                (AttributeName::new(SIZE_ATTRIBUTE), AttributeShape::Integer),
                (
                    AttributeName::new(MODIFIED_ATTRIBUTE),
                    AttributeShape::Integer
                ),
                (
                    AttributeName::new(MIME_TYPE_ATTRIBUTE),
                    AttributeShape::Text
                ),
                (AttributeName::new(WIDTH_ATTRIBUTE), AttributeShape::Integer),
                (
                    AttributeName::new(HEIGHT_ATTRIBUTE),
                    AttributeShape::Integer
                ),
            ]
        );
    }

    #[test]
    fn offers_and_resolves_parent_for_any_path_item() {
        let dir = TempDir::new();
        let nested = dir.path.join("nested");
        std::fs::create_dir(&nested).unwrap();
        let item = Item {
            identity: ItemId::from_os_str(nested.as_os_str()),
            kind: "Directory".to_string(),
            facets: BTreeSet::from([Facet(PATH_FACET.to_string())]),
            attributes: BTreeMap::from([(
                AttributeName::new(PATH_ATTRIBUTE),
                Attribute::Path(nested),
            )]),
            provenance: "another-provider".to_string(),
            presentation_hints: PresentationHints::default(),
        };
        let provider = FilesProvider::from_dir(&dir.path).unwrap();

        assert_eq!(
            provider.relations(&item),
            vec![RelationOffer {
                volatile: false,
                name: RelationName::new(PARENT_RELATION),
                label: "Parent".to_string(),
            }]
        );
        let resolved = provider
            .resolve_relation(&item, &RelationName::new(PARENT_RELATION), &NoSource)
            .unwrap();
        assert_eq!(resolved.len(), 1);
        assert_eq!(
            resolved[0]
                .attributes
                .get(&AttributeName::new(PATH_ATTRIBUTE)),
            Some(&Attribute::Path(dir.path.clone()))
        );
    }

    #[test]
    fn a_directory_commits_a_token_carrying_its_identity_label_and_glyph() {
        let dir = TempDir::new();
        std::fs::create_dir(dir.path.join("sub")).unwrap();

        let provider = FilesProvider::from_dir(&dir.path).unwrap();
        let result = provider.search("", &[]);
        let dir_item = item_named(&result.items, "sub");

        let token = provider
            .commit(dir_item)
            .expect("this provider emitted dir_item");
        assert_eq!(token.key, CardKey::Item(dir_item.identity.clone()));
        assert_eq!(token.label, "sub");
        assert_eq!(token.glyph, DIRECTORY_GLYPH);
        assert_eq!(token.kind, CommittedTokenKind::Container);
    }

    #[test]
    fn commit_declines_an_item_it_did_not_emit() {
        let dir = TempDir::new();
        let provider = FilesProvider::from_dir(&dir.path).unwrap();

        let foreign = Item {
            identity: ItemId::from_str("elsewhere"),
            kind: "Directory".to_string(),
            facets: Default::default(),
            attributes: Default::default(),
            provenance: "not-files".to_string(),
            presentation_hints: PresentationHints::default(),
        };

        assert_eq!(provider.commit(&foreign), None);
    }

    #[test]
    fn a_file_states_what_the_filesystem_knows_of_it() {
        let directory =
            std::env::temp_dir().join(format!("manifold-details-{}", std::process::id()));
        std::fs::create_dir_all(directory.join("inside")).unwrap();
        std::fs::write(directory.join("note.txt"), b"one\ntwo\nthree").unwrap();
        std::fs::write(directory.join("inside/a"), b"").unwrap();

        let labelled = |path: &Path, is_text: bool| -> Vec<(String, String)> {
            file_details(path, Some("text/plain"), is_text, SystemTime::now())
                .into_iter()
                .map(|detail| (detail.label, detail.value))
                .collect()
        };
        let file = labelled(&directory.join("note.txt"), true);
        let labels: Vec<_> = file.iter().map(|(label, _)| label.as_str()).collect();
        // Creation time is not kept by every filesystem, so it may be absent.
        assert_eq!(labels[..5], ["Path", "Type", "Size", "Lines", "Modified"]);
        assert_eq!(labels[labels.len() - 2..], ["Permissions", "Owner"]);
        let value = |label: &str| file.iter().find(|(l, _)| l == label).unwrap().1.clone();
        assert_eq!(value("Type"), "text/plain");
        assert_eq!(value("Lines"), "3", "an unfinished last line still counts");
        assert!(value("Permissions").contains('('));

        let folder = labelled(&directory.join("inside"), false);
        assert!(folder.contains(&("Type".to_string(), "Folder".to_string())));
        assert!(folder.contains(&("Contains".to_string(), "1 item".to_string())));
        assert!(
            !folder
                .iter()
                .any(|(label, _)| label == "Size" || label == "Lines")
        );
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn a_path_that_is_gone_says_it_is_unreadable() {
        let said = file_details(Path::new("/nonexistent/x"), None, false, SystemTime::now());
        assert_eq!(said.last().map(|d| d.value.as_str()), Some("Unreadable"));
    }

    #[test]
    fn permissions_read_as_rwx() {
        assert_eq!(permission_string(0o644), "rw-r--r--");
        assert_eq!(permission_string(0o755), "rwxr-xr-x");
    }

    #[test]
    fn home_is_written_as_a_tilde() {
        if let Ok(home) = std::env::var("HOME") {
            assert_eq!(shown_path(&Path::new(&home).join("a/b")), "~/a/b");
            assert_eq!(shown_path(Path::new(&home)), "~");
        }
    }
}
