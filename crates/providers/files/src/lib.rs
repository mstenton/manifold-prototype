//! The files Provider (§17: Files is stage one): fresh one-level listings
//! for its root and containers (§8.2), plus recursive search from a
//! background walk.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, SystemTime};

use manifold_protocols::{FilesystemEntry, FilesystemEnumerationRequest};
use manifold_provider::{Provider, SearchResult, SourceAccess};
use manifold_vocab::{
    Attribute, AttributeName, AttributeShape, CardKey, CommittedToken, CommittedTokenKind, Facet,
    FacetContract, Item, ItemId, Modifier, ModifierId, PresentationHints, Registrations,
    RelationName, RelationOffer, ScopeName, SourceRequest, Unavailable, Unit,
};

const PARENT_GLYPH: &str = "\u{f060}";
const PARENT_LABEL: &str = "..";

const PROVENANCE: &str = "files";
const DIRECTORY_GLYPH: &str = "\u{f07b}";
const FILE_GLYPH: &str = "\u{f15b}";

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
const TYPE_MODIFIER_PREFIX: &str = "files:type:";
const MIME_DATABASE_DIR: &str = "/usr/share/mime";
const TYPE_CANDIDATE_LIMIT: usize = 64;
const PARENT_RELATION: &str = "parent";
// This is intentionally only a disambiguation layer over the installed MIME
// database: an override may name only a MIME type the database already has.
const MIME_NAME_OVERRIDES: &[(&str, &str)] = &[];
// Deliberate stand-in until the answer defines how a search reruns when a walk
// finishes after the `TimedOut` result returned from this budget.
const SEARCH_WAIT_BUDGET: Duration = Duration::from_millis(50);
#[cfg(test)]
const TEST_RESULT_BUDGET: usize = 50;
const WALK_MERGE_BATCH_SIZE: usize = 4_096;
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
    dir: std::path::PathBuf,
    mime: Option<MimeIndex>,
    // `search` has only `&self`, while this worker must keep adding paths
    // independently. Arc shares the state with that worker; Mutex and Condvar
    // make each snapshot coherent and let a later search wait for progress.
    walk: Arc<(Mutex<WalkState>, Condvar)>,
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
    known_extensions: Arc<HashSet<String>>,
}

struct WalkState {
    entries: Vec<(std::path::PathBuf, bool)>,
    complete: bool,
    failed: bool,
    started: bool,
}

struct WalkBatch {
    walk: Arc<(Mutex<WalkState>, Condvar)>,
    entries: Vec<(std::path::PathBuf, bool)>,
}

#[derive(Default)]
struct MatcherIndex {
    by_root: HashMap<PathBuf, Vec<ignore::gitignore::Gitignore>>,
}

impl MatcherIndex {
    fn add(&mut self, matcher: ignore::gitignore::Gitignore) {
        self.by_root
            .entry(matcher.path().to_path_buf())
            .or_default()
            .push(matcher);
    }

    fn matches(&self, path: &Path, is_directory: bool) -> bool {
        // Walking ancestors finds only roots that structurally contain `path`.
        // This preserves Gitignore's precondition without scanning unrelated
        // matchers elsewhere in the tree.
        path.ancestors()
            .filter_map(|ancestor| self.by_root.get(ancestor))
            .flat_map(|matchers| matchers.iter())
            .find_map(|matcher| {
                let matched = matcher.matched_path_or_any_parents(path, is_directory);
                (!matched.is_none()).then_some(matched.is_ignore())
            })
            .unwrap_or(false)
    }

    #[cfg(test)]
    fn matcher_count_for(&self, path: &Path) -> usize {
        path.ancestors()
            .filter_map(|ancestor| self.by_root.get(ancestor))
            .map(Vec::len)
            .sum()
    }
}

impl WalkBatch {
    fn new(walk: Arc<(Mutex<WalkState>, Condvar)>) -> Self {
        Self {
            walk,
            entries: Vec::with_capacity(WALK_MERGE_BATCH_SIZE),
        }
    }

    fn push(&mut self, entry: (std::path::PathBuf, bool)) {
        self.entries.push(entry);
        if self.entries.len() == WALK_MERGE_BATCH_SIZE {
            merge_walk_entries(&self.walk, &mut self.entries);
        }
    }
}

impl Drop for WalkBatch {
    fn drop(&mut self) {
        merge_walk_entries(&self.walk, &mut self.entries);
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
        let walk = Arc::new((
            Mutex::new(WalkState {
                entries: Vec::new(),
                complete: false,
                failed: false,
                started: false,
            }),
            Condvar::new(),
        ));
        Ok(Self { dir, mime, walk })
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
        let extensions = self
            .extensions
            .iter()
            .filter_map(|(extension, mime)| {
                self.name_matches_mime(name, mime)
                    .then_some(extension.clone())
            })
            .collect();
        let resolved = Arc::new(ResolvedType {
            extensions,
            known_extensions: Arc::clone(&self.known_extensions),
        });
        self.resolved
            .lock()
            .expect("MIME resolution mutex poisoned")
            .insert(id.clone(), Arc::clone(&resolved));
        Some(resolved)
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

fn start_walk(
    dir: std::path::PathBuf,
    walk: Arc<(Mutex<WalkState>, Condvar)>,
    source: Arc<dyn SourceAccess>,
) -> io::Result<()> {
    std::thread::Builder::new()
        .name("manifold-files-walk".to_string())
        .spawn(move || {
            let entries = source.source(&SourceRequest {
                kind: manifold_vocab::RequestKind("filesystem-enumeration".into()),
                payload: Box::new(FilesystemEnumerationRequest { root: dir.clone() }),
            });
            let entries = entries
                .and_then(|response| {
                    response
                        .payload
                        .downcast::<Vec<FilesystemEntry>>()
                        .map(|entries| *entries)
                        .map_err(|_| Unavailable::Failed)
                })
                .and_then(|entries| {
                    let mut batch = WalkBatch::new(Arc::clone(&walk));
                    filter_walk_entries(&dir, entries, |entry| {
                        batch.push((entry.path, entry.is_directory));
                    })?;
                    // Publish the trailing partial batch before marking the
                    // walk complete; full batches publish as filtering reaches
                    // them, so searches can use progress immediately.
                    drop(batch);
                    Ok(())
                });
            match entries {
                Ok(()) => {
                    finish_walk(&walk, false);
                }
                Err(reason) => {
                    eprintln!("files walk could not enumerate {dir:?}: {reason:?}");
                    finish_walk(&walk, true);
                }
            }
        })
        .map(|_| ())
        .map_err(io::Error::other)
}

fn filter_walk_entries(
    root: &Path,
    entries: Vec<FilesystemEntry>,
    mut publish: impl FnMut(FilesystemEntry),
) -> Result<(), Unavailable> {
    let default_ignore = write_default_ignore().map_err(|_| Unavailable::Failed)?;
    let mut matchers = MatcherIndex::default();
    if let Some(path) = default_ignore {
        let mut builder = ignore::gitignore::GitignoreBuilder::new(root);
        builder.add(path);
        matchers.add(builder.build().map_err(|_| Unavailable::Failed)?);
    }
    for entry in &entries {
        if !matches!(
            entry.path.file_name().and_then(|name| name.to_str()),
            Some(".gitignore" | ".ignore")
        ) {
            continue;
        }
        let Some(parent) = entry.path.parent() else {
            continue;
        };
        let mut builder = ignore::gitignore::GitignoreBuilder::new(parent);
        builder.add(&entry.path);
        if let Ok(matcher) = builder.build() {
            matchers.add(matcher);
        }
    }
    let cache_home = cache_home();
    let trash_home = trash_home();
    let per_volume_trash = per_volume_trash();
    for entry in entries {
        let keep = [cache_home.as_ref(), trash_home.as_ref()]
            .into_iter()
            .flatten()
            .all(|excluded| !entry.path.starts_with(excluded))
            && !per_volume_trash.as_ref().is_some_and(|name| {
                entry
                    .path
                    .ancestors()
                    .any(|ancestor| ancestor.file_name() == Some(name))
            })
            && !matchers.matches(&entry.path, entry.is_directory);
        if keep {
            publish(entry);
        }
    }
    Ok(())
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
    let Some(config_dir) = config_dir() else {
        return Ok(None);
    };
    let path = config_dir.join("manifold").join(".ignore");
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
            file.write_all(include_bytes!("../default.ignore"))?;
            Ok(Some(path))
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(Some(path)),
        Err(error) => Err(error),
    }
}

fn finish_walk(walk: &Arc<(Mutex<WalkState>, Condvar)>, failed: bool) {
    let (state, ready) = &**walk;
    let mut state = state.lock().expect("files walk state mutex poisoned");
    state.complete = true;
    state.failed = failed;
    drop(state);
    ready.notify_all();
}

/// The walker keeps its hot path local. A vector is sufficient because only a
/// query needs ordering; inserting every discovered path into a BTreeMap made
/// the parallel walk serialize on comparison-heavy shared mutations.
fn merge_walk_entries(
    walk: &Arc<(Mutex<WalkState>, Condvar)>,
    entries: &mut Vec<(std::path::PathBuf, bool)>,
) {
    if entries.is_empty() {
        return;
    }

    let (state, ready) = &**walk;
    state
        .lock()
        .expect("files walk state mutex poisoned")
        .entries
        .append(entries);
    ready.notify_one();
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
    }

    let mut attributes = std::collections::BTreeMap::new();
    attributes.insert(
        AttributeName::new(PATH_ATTRIBUTE),
        Attribute::Path(path.clone()),
    );
    if let Some(mime_type) = mime.and_then(|index| index.mime_for_path(&path)) {
        attributes.insert(
            AttributeName::new(MIME_TYPE_ATTRIBUTE),
            Attribute::Text(mime_type.to_string()),
        );
    }
    let supporting = supporting_lines(&attributes, is_directory);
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
            glyph: if is_directory {
                DIRECTORY_GLYPH
            } else {
                FILE_GLYPH
            }
            .to_string(),
            primary: name,
            supporting,
            bound_slots: Vec::new(),
        },
    }
}

/// Files owns the display order and units for its metadata. Directories keep
/// their path and modification time, but not `metadata.len()`: that byte count
/// describes the directory entry rather than a useful directory size.
fn supporting_lines(
    attributes: &BTreeMap<AttributeName, Attribute>,
    is_directory: bool,
) -> Vec<String> {
    let attribute = |name| attributes.get(&AttributeName::new(name));
    let mut lines = Vec::new();
    if let Some(Attribute::Path(path)) = attribute(PATH_ATTRIBUTE) {
        lines.push(format!("Path: {}", path.display()));
    }
    if let Some(Attribute::Text(mime_type)) = attribute(MIME_TYPE_ATTRIBUTE) {
        lines.push(format!("Type: {mime_type}"));
    }
    if !is_directory && let Some(Attribute::Integer { value, .. }) = attribute(SIZE_ATTRIBUTE) {
        lines.push(format!("Size: {value} bytes"));
    }
    if !is_directory
        && let (
            Some(Attribute::Integer { value: width, .. }),
            Some(Attribute::Integer { value: height, .. }),
        ) = (attribute(WIDTH_ATTRIBUTE), attribute(HEIGHT_ATTRIBUTE))
    {
        lines.push(format!("Dimensions: {width} x {height} px"));
    }
    if let Some(Attribute::Integer { value, .. }) = attribute(MODIFIED_ATTRIBUTE) {
        lines.push(modified_line(*value, SystemTime::now()));
    }
    lines
}

fn modified_line(seconds_since_epoch: i64, now: SystemTime) -> String {
    let Some(modified) = u64::try_from(seconds_since_epoch)
        .ok()
        .and_then(|seconds| std::time::UNIX_EPOCH.checked_add(Duration::from_secs(seconds)))
    else {
        return "Modified: unavailable".to_string();
    };
    match now.duration_since(modified) {
        Ok(age) => format!("Modified: {} ago", relative_duration(age)),
        Err(error) => format!("Modified: in {}", relative_duration(error.duration())),
    }
}

fn relative_duration(duration: Duration) -> String {
    for (unit, seconds) in [
        ("year", 365 * 24 * 60 * 60),
        ("month", 30 * 24 * 60 * 60),
        ("day", 24 * 60 * 60),
        ("hour", 60 * 60),
        ("minute", 60),
        ("second", 1),
    ] {
        let count = duration.as_secs() / seconds;
        if count > 0 {
            let suffix = if count == 1 { "" } else { "s" };
            return format!("{count} {unit}{suffix}");
        }
    }
    "just now".to_string()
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
fn compare_matches(
    left_name: &str,
    left_path: &Path,
    right_name: &str,
    right_path: &Path,
    lower_query: &str,
) -> std::cmp::Ordering {
    right_name
        .starts_with(lower_query)
        .cmp(&left_name.starts_with(lower_query))
        .then_with(|| left_name.len().cmp(&right_name.len()))
        .then_with(|| left_name.cmp(right_name))
        .then_with(|| left_path.cmp(right_path))
}

impl Provider for FilesProvider {
    fn initialize(&self, source: Arc<dyn SourceAccess>) {
        let mut state = self.walk.0.lock().expect("files walk state mutex poisoned");
        if state.started {
            return;
        }
        state.started = true;
        drop(state);
        if start_walk(self.dir.clone(), Arc::clone(&self.walk), source).is_err() {
            finish_walk(&self.walk, true);
        }
    }

    fn modifier_candidates(&self, partial: &str) -> Vec<manifold_provider::SigilCandidate> {
        let mut candidates: Vec<_> = [
            (HIDDEN_MODIFIER, "#hidden", "\u{f070}"),
            (DIR_MODIFIER, "#dir", "\u{f07b}"),
            (FILE_MODIFIER, "#file", "\u{f15b}"),
        ]
        .into_iter()
        .filter(|(_, label, _)| label[1..].starts_with(partial))
        .map(|(id, label, glyph)| {
            manifold_provider::SigilCandidate::Modifier(Modifier {
                id: ModifierId::from_str(id),
                label: label.to_string(),
                glyph: glyph.to_string(),
            })
        })
        .collect();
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
                manifold_provider::SigilCandidate::Modifier(Modifier {
                    id: ModifierId::from_str(&format!("{TYPE_MODIFIER_PREFIX}{name}")),
                    label: format!("#{name}"),
                    glyph: "\u{f02b}".to_string(),
                })
            }));
        }
        candidates
    }

    /// An empty query re-reads `self.dir` on every call: it is the fresh
    /// one-level listing for the first frame. A non-empty query takes the
    /// background walk's current path-set snapshot, waiting only briefly
    /// for completion; an unfinished answer carries §11.5's `TimedOut`
    /// rather than pretending a partial set is a successful empty one.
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
        _source: &dyn manifold_provider::SourceAccess,
        limit: usize,
    ) -> SearchResult {
        let hidden = modifiers.contains(&ModifierId::from_str(HIDDEN_MODIFIER));
        let dirs = modifiers.contains(&ModifierId::from_str(DIR_MODIFIER));
        let files = modifiers.contains(&ModifierId::from_str(FILE_MODIFIER));
        let type_filters: Vec<_> = modifiers
            .iter()
            .filter_map(|modifier| self.mime.as_ref().and_then(|mime| mime.resolve(modifier)))
            .collect();
        if modifiers.iter().any(|modifier| {
            ![HIDDEN_MODIFIER, DIR_MODIFIER, FILE_MODIFIER]
                .iter()
                .any(|id| modifier == &ModifierId::from_str(id))
                && !self
                    .mime
                    .as_ref()
                    .is_some_and(|mime| mime.ids.contains_key(modifier))
        }) || (dirs && files)
        {
            return SearchResult::default();
        }
        // A type narrows the whole tree, not one listing: `#lua` alone asks
        // for Lua files wherever they are (§10.1).
        if query.is_empty() && type_filters.is_empty() {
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

        let (state, ready) = &*self.walk;
        let state = state.lock().expect("files walk state mutex poisoned");
        // Once a batch exists, answer from it immediately. Waiting again on
        // every keystroke only delays a useful partial answer.
        let state = if state.entries.is_empty() && !state.complete {
            ready
                .wait_timeout_while(state, SEARCH_WAIT_BUDGET, |state| {
                    state.entries.is_empty() && !state.complete
                })
                .expect("files walk state mutex poisoned")
                .0
        } else {
            state
        };
        let lower_query = query.to_lowercase();
        let mut matches: Vec<_> = state
            .entries
            .iter()
            .filter_map(|(path, is_directory)| {
                let name = path.file_name()?.to_string_lossy().to_lowercase();
                ((hidden || !is_hidden(path))
                    && (!dirs || *is_directory)
                    && (!files || !*is_directory)
                    && type_filters.iter().all(|filter| filter.matches(&name))
                    && name.contains(&lower_query))
                .then_some((path, *is_directory, name))
            })
            .collect();
        if matches.len() > limit {
            matches.select_nth_unstable_by(limit, |left, right| {
                compare_matches(&left.2, left.0, &right.2, right.0, &lower_query)
            });
            matches.truncate(limit);
        }
        matches.sort_unstable_by(|left, right| {
            compare_matches(&left.2, left.0, &right.2, right.0, &lower_query)
        });
        let items = matches
            .into_iter()
            .map(|(path, is_directory, _)| {
                item_from_path(path.clone(), is_directory, self.mime.as_ref())
            })
            .collect();

        SearchResult {
            items,
            // Deliberate stand-in until the answer defines how this query
            // reruns once the background walk finishes.
            reason: if state.failed {
                Some(Unavailable::Failed)
            } else {
                (!state.complete).then_some(Unavailable::TimedOut)
            },
        }
    }

    /// Match tier in tens, the scale the other Providers weigh on, so a
    /// global result set interleaves by how well each name matches (§10.6).
    fn weight(&self, item: &Item, query: &str) -> i64 {
        let name = item.presentation_hints.primary.to_lowercase();
        let query = query.to_lowercase();
        let tier = if query.is_empty() {
            0
        } else if name == query {
            3
        } else if name.starts_with(&query) {
            2
        } else {
            1
        };
        tier * 10
    }

    /// This Provider is the first to register anything (§3.2): `path`
    /// obliges a `path` attribute shaped `Path` (not `Text` — see
    /// `Attribute::Path`), `container` obliges nothing, and the `path`
    /// attribute name itself is declared `Path`. Nothing speculative — no
    /// facet is registered ahead of something that matches it.
    fn registrations(&self) -> Registrations {
        Registrations {
            facets: vec![
                (
                    Facet(PATH_FACET.to_string()),
                    FacetContract::RequiresAttribute {
                        name: AttributeName::new(PATH_ATTRIBUTE),
                        shape: AttributeShape::Path,
                    },
                ),
                (Facet(CONTAINER_FACET.to_string()), FacetContract::None),
            ],
            attribute_names: vec![
                (AttributeName::new(PATH_ATTRIBUTE), AttributeShape::Path),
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
        }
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

    fn presentation_hints(
        &self,
        item: &Item,
        attributes: &BTreeMap<AttributeName, Attribute>,
    ) -> PresentationHints {
        let mut hints = item.presentation_hints.clone();
        hints.supporting = supporting_lines(
            attributes,
            item.facets.contains(&Facet(CONTAINER_FACET.to_string())),
        );
        hints
    }

    fn relations(&self, item: &Item) -> Vec<RelationOffer> {
        item.attributes
            .contains_key(&AttributeName::new(PATH_ATTRIBUTE))
            .then(|| RelationOffer {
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
        let dirs = modifiers.contains(&ModifierId::from_str(DIR_MODIFIER));
        let files = modifiers.contains(&ModifierId::from_str(FILE_MODIFIER));
        let type_filters: Vec<_> = modifiers
            .iter()
            .filter_map(|modifier| self.mime.as_ref().and_then(|mime| mime.resolve(modifier)))
            .collect();
        if modifiers.iter().any(|modifier| {
            ![HIDDEN_MODIFIER, DIR_MODIFIER, FILE_MODIFIER]
                .iter()
                .any(|id| modifier == &ModifierId::from_str(id))
                && !self
                    .mime
                    .as_ref()
                    .is_some_and(|mime| mime.ids.contains_key(modifier))
        }) || (dirs && files)
        {
            return Some(SearchResult::default());
        }

        Some(match list_dir(path) {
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
                                && matches_query(&name, &lower_query))
                            .then_some((path, is_directory, name))
                        })
                        .collect();
                    // Directories lead only in an unfiltered listing; with a query,
                    // match quality must outrank navigability.
                    matches.sort_unstable_by(|left, right| {
                        compare_matches(&left.2, &left.0, &right.2, &right.0, &lower_query)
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
        })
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
            glyph: PARENT_GLYPH.to_string(),
            primary: PARENT_LABEL.to_string(),
            supporting: Vec::new(),
            bound_slots: Vec::new(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoSource;

    impl manifold_provider::SourceAccess for NoSource {
        fn source(
            &self,
            request: &manifold_vocab::SourceRequest,
        ) -> Result<manifold_vocab::SourceResponse, Unavailable> {
            let Some(request) = request
                .payload
                .downcast_ref::<FilesystemEnumerationRequest>()
            else {
                return Err(Unavailable::Failed);
            };
            let mut entries = Vec::new();
            collect_test_entries(&request.root, &mut entries)?;
            Ok(manifold_vocab::SourceResponse {
                payload: Box::new(entries),
            })
        }
    }

    impl FilesProvider {
        fn search(&self, query: &str, modifiers: &[ModifierId]) -> SearchResult {
            self.initialize(Arc::new(NoSource));
            <Self as Provider>::search(self, query, modifiers, &NoSource)
        }
    }

    fn collect_test_entries(
        dir: &Path,
        entries: &mut Vec<FilesystemEntry>,
    ) -> Result<(), Unavailable> {
        for entry in std::fs::read_dir(dir).map_err(|_| Unavailable::Failed)? {
            let entry = entry.map_err(|_| Unavailable::Failed)?;
            let file_type = entry.file_type().map_err(|_| Unavailable::Failed)?;
            let entry = FilesystemEntry {
                path: entry.path(),
                is_directory: file_type.is_dir(),
            };
            if entry.is_directory {
                collect_test_entries(&entry.path, entries)?;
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

    /// Walks the fixture to completion first. The walk publishes its last
    /// entries before marking itself complete, so a search that merely starts
    /// it can see them with `TimedOut`.
    fn provider_with_fixture(dir: &TempDir) -> FilesProvider {
        let provider =
            FilesProvider::from_dir_with_mime_dir(&dir.path, fixture_mime_dir()).unwrap();
        provider.initialize(Arc::new(NoSource));
        let (state, ready) = &*provider.walk;
        drop(
            ready
                .wait_while(state.lock().unwrap(), |state| !state.complete)
                .unwrap(),
        );
        provider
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
    fn recursive_sourcing_happens_once_per_provider_lifetime() {
        let dir = TempDir::new();
        std::fs::write(dir.path.join("alpha.txt"), b"").unwrap();
        std::fs::write(dir.path.join("beta.txt"), b"").unwrap();
        let provider = FilesProvider::from_dir(&dir.path).unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        provider.initialize(Arc::new(CountingSource {
            calls: Arc::clone(&calls),
        }));

        let _ = search_until_complete(&provider, "alpha");
        let _ = search_until_complete(&provider, "beta");

        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn a_wrong_filesystem_source_response_reports_failed() {
        let dir = TempDir::new();
        let provider = FilesProvider::from_dir(&dir.path).unwrap();
        provider.initialize(Arc::new(WrongSource));

        assert_eq!(
            search_until_complete(&provider, "anything").reason,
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
    fn matcher_lookup_visits_only_roots_on_an_entries_ancestor_path() {
        let dir = TempDir::new();
        let nested = dir.path.join("one").join("two");
        let unrelated = dir.path.join("elsewhere");
        let mut index = MatcherIndex::default();
        for root in [&dir.path, nested.as_path(), unrelated.as_path()] {
            index.add(
                ignore::gitignore::GitignoreBuilder::new(root)
                    .build()
                    .expect("an empty matcher must build"),
            );
        }

        assert_eq!(index.matcher_count_for(&nested.join("entry.txt")), 2);
        assert_eq!(index.matcher_count_for(&unrelated.join("entry.txt")), 2);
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
    fn incomplete_walk_returns_its_matches_with_a_timeout_reason() {
        let dir = TempDir::new();
        let path = dir.path.join("partial-match.txt");
        let provider = FilesProvider {
            dir: dir.path.clone(),
            mime: None,
            // This is the deterministic state immediately after a worker has
            // made some progress but has not completed the large walk.
            walk: Arc::new((
                Mutex::new(WalkState {
                    entries: vec![(path, false)],
                    complete: false,
                    failed: false,
                    started: true,
                }),
                Condvar::new(),
            )),
        };

        let started = Instant::now();
        let result = provider.search("match", &[]);

        assert_eq!(result.reason, Some(Unavailable::TimedOut));
        assert!(
            started.elapsed() < Duration::from_millis(25),
            "an accumulated partial result must not consume the 50ms wait budget"
        );
        assert_eq!(result.items.len(), 1);
        assert_eq!(
            result.items[0].presentation_hints.primary,
            "partial-match.txt"
        );
    }

    #[test]
    fn filtering_publishes_a_batch_before_the_full_walk_finishes() {
        let dir = TempDir::new();
        let walk = Arc::new((
            Mutex::new(WalkState {
                entries: Vec::new(),
                complete: false,
                failed: false,
                started: true,
            }),
            Condvar::new(),
        ));
        let provider = FilesProvider {
            dir: dir.path.clone(),
            mime: None,
            walk: Arc::clone(&walk),
        };
        let entries = (0..WALK_MERGE_BATCH_SIZE + 1)
            .map(|index| FilesystemEntry {
                path: dir.path.join(format!("partial-{index:04}.txt")),
                is_directory: false,
            })
            .collect();
        let (published, wait_for_search) = std::sync::mpsc::sync_channel(0);
        let (continue_filtering, search_finished) = std::sync::mpsc::sync_channel(0);
        let root = dir.path.clone();
        let worker = std::thread::spawn(move || {
            let mut batch = WalkBatch::new(Arc::clone(&walk));
            let mut count = 0;
            filter_walk_entries(&root, entries, |entry| {
                batch.push((entry.path, entry.is_directory));
                count += 1;
                if count == WALK_MERGE_BATCH_SIZE {
                    published.send(()).expect("test must await the batch");
                    search_finished.recv().expect("test must release filtering");
                }
            })
            .expect("filtering test entries must succeed");
            drop(batch);
            finish_walk(&walk, false);
        });
        wait_for_search
            .recv()
            .expect("a filtered batch must publish before the test searches");

        let result = provider.search("partial", &[]);

        assert_eq!(result.reason, Some(Unavailable::TimedOut));
        assert!(!result.items.is_empty());
        continue_filtering
            .send(())
            .expect("filtering worker must still be waiting");
        worker.join().expect("filtering worker must not panic");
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

        let names = |modifiers: &[ModifierId]| {
            provider
                .search("", modifiers)
                .items
                .into_iter()
                .map(|item| item.presentation_hints.primary)
                .collect::<Vec<_>>()
        };
        assert_eq!(names(&[]), ["folder", "visible.txt"]);
        assert_eq!(
            names(&[ModifierId::from_str(HIDDEN_MODIFIER)]),
            [".hidden-folder", "folder", ".hidden.txt", "visible.txt"]
        );
        assert_eq!(names(&[ModifierId::from_str(DIR_MODIFIER)]), ["folder"]);
        assert_eq!(
            names(&[ModifierId::from_str(FILE_MODIFIER)]),
            ["visible.txt"]
        );
        assert_eq!(
            names(&[
                ModifierId::from_str(HIDDEN_MODIFIER),
                ModifierId::from_str(DIR_MODIFIER)
            ]),
            [".hidden-folder", "folder"]
        );
        assert!(
            names(&[
                ModifierId::from_str(DIR_MODIFIER),
                ModifierId::from_str(FILE_MODIFIER)
            ])
            .is_empty()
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
                "#dir",
                "#file",
                "#hidden",
                "#image",
                "#media",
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
            .map(|item| provider.weight(item, "note"))
            .collect();

        assert_eq!(weights, [30, 20, 10]);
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
            [".hidden.lua", "visible.lua"]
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
        let paths: Vec<_> = provider
            .walk
            .0
            .lock()
            .expect("files walk state mutex poisoned")
            .entries
            .iter()
            .map(|(path, _)| path.clone())
            .collect();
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
        assert_eq!(
            hints.supporting[..4],
            [
                format!("Path: {}", image.display()),
                "Type: image/png".to_string(),
                "Size: 24 bytes".to_string(),
                "Dimensions: 2 x 3 px".to_string(),
            ]
        );
        assert!(hints.supporting[4].starts_with("Modified: "));
        assert!(!hints.supporting[4].contains("Unix epoch"));
    }

    #[test]
    fn a_directory_card_omits_file_size_and_dimensions() {
        let dir = TempDir::new();
        let folder = dir.path.join("folder");
        std::fs::create_dir(&folder).unwrap();

        let item = item_from_path(folder.clone(), true, None);

        let hints = rendered_hints(&FilesProvider::from_dir(&dir.path).unwrap(), &item);
        assert_eq!(hints.supporting[0], format!("Path: {}", folder.display()));
        assert_eq!(hints.supporting.len(), 2);
        assert!(hints.supporting[1].starts_with("Modified: "));
    }

    #[test]
    fn modified_timestamps_use_readable_relative_time() {
        let now = std::time::UNIX_EPOCH + Duration::from_secs(2 * 60 * 60);

        assert_eq!(modified_line(0, now), "Modified: 2 hours ago");
        assert_eq!(
            modified_line(2 * 60 * 60 + 60, now),
            "Modified: in 1 minute"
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
        let registrations = provider.registrations();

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
            ]
        );
        assert_eq!(
            registrations.attribute_names,
            vec![
                (AttributeName::new(PATH_ATTRIBUTE), AttributeShape::Path),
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
}
