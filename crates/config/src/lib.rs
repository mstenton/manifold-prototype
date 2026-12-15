//! The user's configuration: a file that may be absent, empty or wrong, and in
//! every one of those cases leaves a working system (see
//! `docs/notes/config-and-query-language.md`).
//!
//! Three rules shape everything here.
//!
//! 1. **Absent is complete.** No file is the full default, and no file is ever
//!    written or required. The file only adds, renames or disables.
//! 2. **A bad entry costs that entry.** Each entry is validated on its own and
//!    skipped with a [`Problem`] saying where and why; the rest still loads. A
//!    file that is not valid TOML at all yields the default and one problem.
//! 3. **No key widens permissions.** There is nothing here for a worker's
//!    allowed hosts, roots or checks. A command names its program as data
//!    fixed in the file, and what it is given is arguments, never a shell string.
//!
//! This crate reads text and says what it means. It does not know what a
//! Provider or a kind is called, does not run anything and does not search, so
//! it depends on nothing in the workspace.

use std::path::PathBuf;

use toml::{Table, Value};

/// The placeholders a command's arguments may hold, and nothing else: each is
/// filled from the item the command is run on (`manifold-adapter-command`). A
/// closed list so that a typo is caught when the file is read and not when a
/// program is started with a literal `{pth}` in its arguments.
pub const PLACEHOLDERS: [&str; 2] = ["path", "name"];

/// The most a config file may be. A real one is a few hundred bytes; a
/// megabyte of "config" is a mistake, or an attempt to make the launcher slow.
const LARGEST: u64 = 256 * 1024;

/// An explicitly included endpoint and just the parameters to change.
pub type AudioGoal = (String, Option<u32>, Option<bool>);
fn scene(name: &str, value: &Value) -> Option<Vec<AudioGoal>> {
    let table = value.as_table()?;
    if name.trim().is_empty()
        || name.chars().any(char::is_control)
        || !(1..=16).contains(&table.len())
    {
        return None;
    }
    table
        .iter()
        .map(|(key, value)| {
            let (class, id) = key.split_once(':')?;
            if !matches!(class, "input" | "output")
                || id.trim().is_empty()
                || id.chars().any(char::is_control)
            {
                return None;
            }
            let params = value.as_table()?;
            if params.is_empty()
                || params
                    .keys()
                    .any(|k| !matches!(k.as_str(), "level" | "muted"))
            {
                return None;
            }
            let level = match params.get("level") {
                Some(v) => Some(u32::try_from(v.as_integer()?).ok().filter(|n| *n <= 100)? * 1000),
                None => None,
            };
            let mute = match params.get("muted") {
                Some(v) => Some(v.as_bool()?),
                None => None,
            };
            Some((key.clone(), level, mute))
        })
        .collect()
}

/// What the user has asked for beyond the defaults.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Config {
    /// Ordered endpoint selectors. Missing entries retain their positions.
    pub audio_cycle: Vec<String>,
    pub audio_pairs: std::collections::BTreeMap<String, [String; 2]>,
    pub audio_scenes: std::collections::BTreeMap<String, Vec<AudioGoal>>,
    pub media_targets: std::collections::BTreeMap<String, String>,
    pub local_artwork: Option<bool>,
    /// Provider names removed from the default session. Whether each names a
    /// real Provider is the caller's to check; this crate has no list.
    pub disabled: Vec<String>,
    pub searches: Vec<Search>,
    pub commands: Vec<Command>,
    pub presets: Vec<Preset>,
    pub web: WebSearch,
    /// Actions, by name, and the character each is bound to with Control;
    /// `None` takes an action's key away.
    pub keys: Vec<(String, Option<char>)>,
    /// Everything that was skipped or ignored, in file order.
    pub problems: Vec<Problem>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WebSearch {
    pub url: Option<String>,
    /// Whether to send text typed in Web Search to the suggestion service.
    pub suggestions: Option<bool>,
}

/// A query kept under a name. Its text is not read here: only Core can say
/// whether it resolves (`Core::saved_search`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Search {
    pub name: String,
    pub query: String,
}

/// A way of opening a session, named once and used by every way in: a key
/// after the bar, a compositor binding, a script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preset {
    pub name: String,
    /// The one character that chooses it from the bar, if any does.
    pub key: Option<char>,
    /// What the session searches, comma separated; empty is the default
    /// session. Whether each names a real Provider is the caller's to check.
    pub providers: String,
    /// What it begins with already committed.
    pub start: String,
    /// Begin on the second result and not the first: a switcher starts on what
    /// was in front before this.
    pub step: bool,
    /// Be about the window that was in front when it was asked for (§8.3).
    pub attach: bool,
    /// Its first lines stand in the bar.
    pub bar: bool,
}

/// An action the user defined, on subjects of one kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    pub name: String,
    /// The kind of subject it appears on (`Repository`), matched by kind and
    /// not by query text: a query has no way to name a kind.
    pub kind: String,
    /// The program, then its arguments. `argv[0]` is fixed text. Later
    /// arguments may hold `{placeholders}`, each filled as one argument.
    pub argv: Vec<String>,
    pub outcome: Outcome,
}

/// What becomes of what the command prints. Plain, capped text in every case:
/// it never becomes a card, an action or a control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing: it ran for its effect.
    Run,
    /// The output goes on the clipboard.
    Copy,
    /// The output is shown as text.
    Show,
}

/// An entry that was skipped, or a key that was ignored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// Where, in the file's own terms (`search "Rust repos"`, `[providers]`).
    pub at: String,
    pub message: String,
}

impl Problem {
    fn new(at: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            at: at.into(),
            message: message.into(),
        }
    }

    /// One line for a card.
    pub fn say(&self) -> String {
        format!("{}: {}", self.at, self.message)
    }
}

impl Config {
    /// Where the file is looked for: `$XDG_CONFIG_HOME/manifold/config.toml`,
    /// else `~/.config/manifold/config.toml`.
    pub fn path() -> Option<PathBuf> {
        std::env::var_os("XDG_CONFIG_HOME")
            .filter(|dir| !dir.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
            .map(|dir| dir.join("manifold/config.toml"))
    }

    /// The configuration on disk. No file is not a problem; a file that cannot
    /// be read is one, and the default stands.
    pub fn load() -> Self {
        let Some(path) = Self::path() else {
            return Self::default();
        };
        Self::load_from(&path)
    }

    pub fn load_from(path: &std::path::Path) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let size = match std::fs::metadata(path) {
            // A file others can write is a way to make this launcher start a
            // program of theirs, since a command is just a program named here.
            // So it is not read at all, and the reason says how to fix it.
            Ok(meta) if meta.permissions().mode() & 0o022 != 0 => {
                return Self::unreadable(
                    path,
                    "other users can write to it, so it is not read (chmod go-w)",
                );
            }
            Ok(meta) => meta.len(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Self::default();
            }
            Err(error) => return Self::unreadable(path, &error.to_string()),
        };
        if size > LARGEST {
            return Self::unreadable(path, "larger than a config file should be");
        }
        match std::fs::read_to_string(path) {
            Ok(text) => Self::parse(&text),
            Err(error) => Self::unreadable(path, &error.to_string()),
        }
    }

    fn unreadable(path: &std::path::Path, why: &str) -> Self {
        Self {
            problems: vec![Problem::new(path.display().to_string(), why)],
            ..Self::default()
        }
    }

    /// Reads `text`. Never fails: whatever cannot be used is a [`Problem`].
    pub fn parse(text: &str) -> Self {
        let table: Table = match text.parse() {
            Ok(table) => table,
            Err(error) => {
                return Self {
                    problems: vec![Problem::new("the file", error.message().trim().to_string())],
                    ..Self::default()
                };
            }
        };
        let mut config = Self::default();
        for (key, value) in &table {
            match key.as_str() {
                "search" => config.read_searches(value),
                "command" => config.read_commands(value),
                "providers" => config.read_providers(value),
                "preset" => config.read_presets(value),
                "keys" => config.read_keys(value),
                "web" => config.read_web(value),
                "audio" => match value.as_table() {
                    Some(table) => {
                        for (key, value) in table {
                            if key == "balance"
                                && let Some(pairs) = value.as_table()
                            {
                                for (name, value) in pairs {
                                    if let Some(keys) =
                                        strings(value).and_then(|v| <[String; 2]>::try_from(v).ok())
                                        && !name.trim().is_empty()
                                        && name.len() <= 128
                                        && !name.contains(char::is_control)
                                        && keys[0] != keys[1]
                                        && keys.iter().all(|k| {
                                            k.len() <= 512
                                                && !k.contains(char::is_control)
                                                && k.split_once(':').is_some_and(|(kind, key)| {
                                                    !key.is_empty()
                                                        && match kind {
                                                            "input" | "output" => true,
                                                            "playback" | "capture" => key
                                                                .split_once('/')
                                                                .is_some_and(|(a, b)| {
                                                                    !a.is_empty() && !b.is_empty()
                                                                }),
                                                            _ => false,
                                                        }
                                                })
                                        })
                                    {
                                        config.audio_pairs.insert(name.clone(), keys);
                                    } else {
                                        config.problems.push(Problem::new(format!("[audio.balance] {name}"),"expected two distinct endpoint or application stream selectors"))
                                    }
                                }
                                continue;
                            }
                            if key == "scenes"
                                && let Some(scenes) = value.as_table()
                            {
                                for (name, value) in scenes {
                                    if let Some(targets) = scene(name, value) {
                                        config.audio_scenes.insert(name.clone(), targets);
                                    } else {
                                        config.problems.push(Problem::new(
                                            format!("[audio.scenes.{name}]"),
                                            "expected 1–16 input: or output: targets with integer level 0–100 or boolean muted",
                                        ));
                                    }
                                }
                                continue;
                            }
                            if key == "local_artwork"
                                && let Some(enabled) = value.as_bool()
                            {
                                config.local_artwork = Some(enabled);
                                continue;
                            }
                            if key == "targets"
                                && let Some(targets) = value.as_table()
                            {
                                for (desktop, target) in targets {
                                    if let Some(t) = target.as_str().filter(|t| {
                                        !desktop.is_empty()
                                            && (matches!(*t, "stream" | "player" | "bus")
                                                || t.strip_prefix("output:").is_some_and(|name| {
                                                    !name.is_empty()
                                                        && !name.chars().any(char::is_control)
                                                }))
                                    }) {
                                        config.media_targets.insert(desktop.clone(), t.into());
                                    } else {
                                        config.problems.push(Problem::new(
                                            format!("[audio.targets] {desktop}"),
                                            "expected player, stream, bus or output:node-name",
                                        ));
                                    }
                                }
                                continue;
                            }
                            match (key.as_str(), strings(value)) {
                                ("cycle", Some(keys))
                                    if keys.iter().all(|k| {
                                        k.split_once(':').is_some_and(|(kind, id)| {
                                            matches!(kind, "input" | "output")
                                                && !id.is_empty()
                                                && !id.chars().any(char::is_control)
                                        })
                                    }) && keys
                                        .iter()
                                        .collect::<std::collections::BTreeSet<_>>()
                                        .len()
                                        == keys.len() =>
                                {
                                    config.audio_cycle = keys
                                }
                                _ => config.problems.push(Problem::new(
                                    format!("[audio] {key}"),
                                    "expected cycle with unique input: or output: node names",
                                )),
                            }
                        }
                    }
                    None => config
                        .problems
                        .push(Problem::new("[audio]", "should be a table")),
                },
                other => config.problems.push(Problem::new(
                    format!("[{other}]"),
                    "not something this version reads",
                )),
            }
        }
        config
    }

    fn read_web(&mut self, value: &Value) {
        let Some(table) = value.as_table() else {
            self.problems
                .push(Problem::new("[web]", "should be a table"));
            return;
        };
        let mut invalid_url = false;
        for (key, value) in table {
            match key.as_str() {
                "url" => match value.as_str().filter(|url| is_search_url(url)) {
                    Some(url) => self.web.url = Some(url.to_string()),
                    None => {
                        invalid_url = true;
                        self.problems.push(Problem::new(
                            "[web] url",
                            "needs an HTTP(S) URL with one `{query}` in its path or query string",
                        ));
                    }
                },
                "suggestions" => match value.as_bool() {
                    Some(enabled) => self.web.suggestions = Some(enabled),
                    None => self
                        .problems
                        .push(Problem::new("[web] suggestions", "should be true or false")),
                },
                _ => self.problems.push(Problem::new(
                    format!("[web] {key}"),
                    "not something this version reads",
                )),
            }
        }
        if invalid_url {
            self.web.suggestions.get_or_insert(false);
        }
    }

    fn read_providers(&mut self, value: &Value) {
        let Some(table) = value.as_table() else {
            self.problems
                .push(Problem::new("[providers]", "should be a table"));
            return;
        };
        for (key, value) in table {
            if key != "disable" {
                self.problems.push(Problem::new(
                    format!("[providers] {key}"),
                    "can only be `disable`: a Provider can be turned off here, never given more",
                ));
                continue;
            }
            match strings(value) {
                Some(names) => self.disabled.extend(names),
                None => self.problems.push(Problem::new(
                    "[providers] disable",
                    "should be a list of names",
                )),
            }
        }
    }

    fn read_searches(&mut self, value: &Value) {
        let Some(entries) = value.as_array() else {
            self.problems
                .push(Problem::new("[[search]]", "should be written [[search]]"));
            return;
        };
        for (index, entry) in entries.iter().enumerate() {
            let label = || {
                entry.get("name").and_then(Value::as_str).map_or_else(
                    || format!("search #{}", index + 1),
                    |n| format!("search \"{n}\""),
                )
            };
            let Some(table) = entry.as_table() else {
                self.problems
                    .push(Problem::new(label(), "should be a table"));
                continue;
            };
            if let Some(extra) = table
                .keys()
                .find(|k| !["name", "query"].contains(&k.as_str()))
            {
                self.problems.push(Problem::new(
                    label(),
                    format!("`{extra}` is not a search key"),
                ));
                continue;
            }
            let (Some(name), Some(query)) = (
                table.get("name").and_then(Value::as_str),
                table.get("query").and_then(Value::as_str),
            ) else {
                self.problems.push(Problem::new(
                    label(),
                    "needs a `name` and a `query`, both text",
                ));
                continue;
            };
            if name.trim().is_empty() {
                self.problems
                    .push(Problem::new(label(), "its name is empty"));
                continue;
            }
            if self.searches.iter().any(|search| search.name == name) {
                self.problems.push(Problem::new(
                    label(),
                    "another search already has this name",
                ));
                continue;
            }
            self.searches.push(Search {
                name: name.to_string(),
                query: query.to_string(),
            });
        }
    }

    fn read_keys(&mut self, value: &Value) {
        let Some(table) = value.as_table() else {
            self.problems
                .push(Problem::new("[keys]", "should be a table"));
            return;
        };
        for (action, value) in table {
            let label = || format!("[keys] {action}");
            let key = match value.as_str() {
                Some("") => None,
                text => {
                    let mut rest = text
                        .and_then(|text| text.strip_prefix("ctrl+"))
                        .unwrap_or_default()
                        .chars();
                    match (rest.next(), rest.next()) {
                        (Some(key), None) if !key.is_control() => Some(key),
                        _ => {
                            self.problems.push(Problem::new(
                                label(),
                                "should be `ctrl+` and one character, or empty for no key",
                            ));
                            continue;
                        }
                    }
                }
            };
            if key.is_some() && self.keys.iter().any(|(_, taken)| *taken == key) {
                self.problems
                    .push(Problem::new(label(), "another action already has this key"));
                continue;
            }
            self.keys.push((action.clone(), key));
        }
    }

    fn read_presets(&mut self, value: &Value) {
        let Some(entries) = value.as_array() else {
            self.problems
                .push(Problem::new("[[preset]]", "should be written [[preset]]"));
            return;
        };
        for (index, entry) in entries.iter().enumerate() {
            let label = entry.get("name").and_then(Value::as_str).map_or_else(
                || format!("preset #{}", index + 1),
                |n| format!("preset \"{n}\""),
            );
            match read_preset(entry) {
                Err(message) => self.problems.push(Problem::new(label, message)),
                Ok(preset) if self.presets.iter().any(|p| p.name == preset.name) => {
                    self.problems
                        .push(Problem::new(label, "another preset already has this name"));
                }
                Ok(preset)
                    if preset.key.is_some() && self.presets.iter().any(|p| p.key == preset.key) =>
                {
                    self.problems
                        .push(Problem::new(label, "another preset already has this key"));
                }
                Ok(preset) => self.presets.push(preset),
            }
        }
    }

    fn read_commands(&mut self, value: &Value) {
        let Some(entries) = value.as_array() else {
            self.problems
                .push(Problem::new("[[command]]", "should be written [[command]]"));
            return;
        };
        for (index, entry) in entries.iter().enumerate() {
            let label = entry.get("name").and_then(Value::as_str).map_or_else(
                || format!("command #{}", index + 1),
                |n| format!("command \"{n}\""),
            );
            match read_command(entry) {
                Err(message) => self.problems.push(Problem::new(label, message)),
                Ok(command) if self.commands.iter().any(|c| c.name == command.name) => {
                    self.problems
                        .push(Problem::new(label, "another command already has this name"));
                }
                Ok(command) => self.commands.push(command),
            }
        }
    }
}

fn is_search_url(url: &str) -> bool {
    let Some(address) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
    else {
        return false;
    };
    let Some(delimiter) = address.find(['/', '?']) else {
        return false;
    };
    let (authority, suffix) = address.split_at(delimiter);
    let path_and_query = suffix.split('#').next().unwrap_or_default();
    !authority.is_empty()
        && !authority.contains(['@', '#', '{', '}'])
        && !address.contains(|c: char| c.is_whitespace() || c.is_control() || c == '\\')
        && address.matches("{query}").count() == 1
        && path_and_query.contains("{query}")
}

fn strings(value: &Value) -> Option<Vec<String>> {
    value
        .as_array()?
        .iter()
        .map(|item| item.as_str().map(str::to_string))
        .collect()
}

fn read_preset(entry: &Value) -> Result<Preset, String> {
    let table = entry.as_table().ok_or("should be a table")?;
    if let Some(extra) = table.keys().find(|key| {
        !["name", "key", "providers", "start", "step", "attach", "bar"].contains(&key.as_str())
    }) {
        return Err(format!("`{extra}` is not a preset key"));
    }
    let text = |key: &str| match table.get(key) {
        None => Ok(""),
        Some(value) => value.as_str().ok_or(format!("`{key}` should be text")),
    };
    let name = text("name")?;
    if name.trim().is_empty() {
        return Err("needs a `name`".to_string());
    }
    let mut characters = text("key")?.chars();
    let key = characters.next();
    if characters.next().is_some() || key.is_some_and(char::is_control) {
        return Err("`key` is one character".to_string());
    }
    let flag = |key: &str| match table.get(key) {
        None => Ok(false),
        Some(value) => value.as_bool().ok_or(format!("`{key}` is true or false")),
    };
    Ok(Preset {
        name: name.to_string(),
        key,
        providers: text("providers")?.replace(' ', ""),
        start: text("start")?.to_string(),
        step: flag("step")?,
        attach: flag("attach")?,
        bar: flag("bar")?,
    })
}

fn read_command(entry: &Value) -> Result<Command, String> {
    let table = entry.as_table().ok_or("should be a table")?;
    if let Some(extra) = table
        .keys()
        .find(|key| !["name", "for", "argv", "outcome"].contains(&key.as_str()))
    {
        return Err(format!("`{extra}` is not a command key"));
    }
    let name = table
        .get("name")
        .and_then(Value::as_str)
        .filter(|name| !name.trim().is_empty())
        .ok_or("needs a `name`")?;
    let kind = table
        .get("for")
        .and_then(Value::as_table)
        .and_then(|target| {
            // Only `kind` today, and only that: anything else would be a way to
            // match by something this crate cannot vouch for.
            (target.len() == 1).then(|| target.get("kind")?.as_str())?
        })
        .ok_or("needs `for = { kind = \"...\" }`, so it is clear where it appears")?;
    let argv = table
        .get("argv")
        .and_then(strings)
        .filter(|argv| !argv.is_empty())
        .ok_or("needs `argv`, a list of the program then its arguments")?;
    if argv[0].is_empty() || argv[0].contains(['{', '}']) {
        return Err("the program (argv[0]) must be fixed text, not a placeholder".to_string());
    }
    for argument in &argv[1..] {
        placeholders_ok(argument)?;
    }
    let outcome = match table.get("outcome").map(|value| value.as_str()) {
        None => Outcome::Run,
        Some(Some("run")) => Outcome::Run,
        Some(Some("copy")) => Outcome::Copy,
        Some(Some("show")) => Outcome::Show,
        Some(_) => return Err("`outcome` is `run`, `copy` or `show`".to_string()),
    };
    Ok(Command {
        name: name.to_string(),
        kind: kind.to_string(),
        argv,
        outcome,
    })
}

/// Braces in an argument are placeholders and must be well formed, so that a
/// stray one is caught here and not half-substituted later.
fn placeholders_ok(argument: &str) -> Result<(), String> {
    let mut open = false;
    let mut name = String::new();
    for character in argument.chars() {
        match (character, open) {
            ('{', false) => {
                open = true;
                name.clear();
            }
            ('{', true) | ('}', false) => {
                return Err(format!("`{argument}` has a brace that does not pair up"));
            }
            ('}', true) => {
                if !PLACEHOLDERS.contains(&name.as_str()) {
                    return Err(format!(
                        "`{{{name}}}` is not a placeholder (there are {})",
                        PLACEHOLDERS.join(", ")
                    ));
                }
                open = false;
            }
            (c, true) => name.push(c),
            _ => {}
        }
    }
    if open {
        return Err(format!("`{argument}` has a brace that is never closed"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_the_complete_default() {
        assert_eq!(Config::parse(""), Config::default());
        assert_eq!(Config::parse("# only a comment\n"), Config::default());
    }

    #[test]
    fn a_missing_file_is_the_default_and_not_a_problem() {
        let config = Config::load_from(std::path::Path::new("/nonexistent/manifold/config.toml"));
        assert_eq!(config, Config::default());
    }

    #[test]
    fn one_line_is_a_whole_config() {
        let config = Config::parse("[[search]]\nname = \"a\"\nquery = \"#dir\"\n");
        assert_eq!(config.searches.len(), 1);
        assert!(config.problems.is_empty());
    }

    #[test]
    fn a_file_that_is_not_toml_is_the_default_and_one_problem() {
        let config = Config::parse("[[search\nname =");
        assert!(config.searches.is_empty() && config.commands.is_empty());
        assert_eq!(config.problems.len(), 1);
        assert_eq!(config.problems[0].at, "the file");
    }

    #[test]
    fn a_bad_entry_costs_only_that_entry() {
        let config = Config::parse(
            "[[search]]\nname = \"good\"\nquery = \"#dir\"\n\
             [[search]]\nname = \"no query\"\n\
             [[search]]\nname = \"also good\"\nquery = \"notes\"\n",
        );
        let names: Vec<_> = config.searches.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["good", "also good"]);
        assert_eq!(config.problems.len(), 1);
        assert_eq!(config.problems[0].at, "search \"no query\"");
    }

    #[test]
    fn a_duplicate_name_is_skipped_not_silently_replaced() {
        let config = Config::parse(
            "[[search]]\nname = \"a\"\nquery = \"x\"\n[[search]]\nname = \"a\"\nquery = \"y\"\n",
        );
        assert_eq!(config.searches.len(), 1);
        assert_eq!(config.searches[0].query, "x");
        assert_eq!(config.problems.len(), 1);
    }

    #[test]
    fn unknown_keys_are_reported_not_ignored() {
        let config = Config::parse("[sandbox]\nallow = \"all\"\n");
        assert_eq!(config.problems.len(), 1);
        assert_eq!(config.problems[0].at, "[sandbox]");
    }

    #[test]
    fn a_key_is_control_and_one_character() {
        let config = Config::parse(
            "[keys]\nplay = \"ctrl+y\"\nnext = \"\"\nstop = \"y\"\nprevious = \"ctrl+y\"\n",
        );
        assert_eq!(
            config.keys,
            [("next".to_string(), None), ("play".to_string(), Some('y'))]
        );
        assert_eq!(config.problems.len(), 2, "{:?}", config.problems);
    }

    #[test]
    fn a_preset_is_a_name_and_at_most_one_key() {
        let config = Config::parse(
            "[[preset]]\nname = \"dirs\"\nkey = \"d\"\nproviders = \"files\"\nstart = \"#dir\"\n\
             [[preset]]\nname = \"long\"\nkey = \"dd\"\n\
             [[preset]]\nname = \"taken\"\nkey = \"d\"\n",
        );
        assert_eq!(config.presets.len(), 1);
        assert_eq!(config.presets[0].start, "#dir");
        assert_eq!(config.problems.len(), 2, "{:?}", config.problems);
    }

    #[test]
    fn a_preset_can_stand_in_the_bar() {
        let config =
            Config::parse("[[preset]]\nname = \"due\"\nproviders = \"files\"\nbar = true\n");
        assert!(config.presets[0].bar, "{:?}", config.problems);
    }

    #[test]
    fn providers_can_be_turned_off_and_nothing_else() {
        let config = Config::parse("[providers]\ndisable = [\"games\", \"yt\"]\n");
        assert_eq!(config.disabled, ["games", "yt"]);

        let more = Config::parse("[providers]\nenable = [\"x\"]\nhosts = [\"evil.example\"]\n");
        assert!(more.disabled.is_empty());
        assert_eq!(more.problems.len(), 2, "{:?}", more.problems);
    }

    #[test]
    fn a_web_template_keeps_the_query_out_of_the_authority_and_the_fragment() {
        let valid = Config::parse("[web]\nurl = 'https://example.org/search?q={query}'");
        assert_eq!(
            valid.web.url.as_deref(),
            Some("https://example.org/search?q={query}")
        );
        assert!(valid.problems.is_empty());
        for url in [
            "https://{query}.example.org/search",
            "https://example.org/#q={query}",
        ] {
            let invalid = Config::parse(&format!("[web]\nurl = '{url}'"));
            assert!(invalid.web.url.is_none());
            assert_eq!(invalid.web.suggestions, Some(false));
            assert_eq!(invalid.problems.len(), 1);
        }
    }

    const COMMAND: &str = "[[command]]\nname = \"Open in Zed\"\nfor = { kind = \"Repository\" }\nargv = [\"zed\", \"{path}\"]\n";

    #[test]
    fn a_command_is_a_program_and_arguments_for_one_kind() {
        let config = Config::parse(COMMAND);
        assert!(config.problems.is_empty(), "{:?}", config.problems);
        let command = &config.commands[0];
        assert_eq!(command.argv, ["zed", "{path}"]);
        assert_eq!(command.kind, "Repository");
        assert_eq!(command.outcome, Outcome::Run, "run is the default");
    }

    #[test]
    fn the_program_is_fixed_text_never_a_placeholder() {
        let config = Config::parse(
            "[[command]]\nname = \"x\"\nfor = { kind = \"File\" }\nargv = [\"{path}\"]\n",
        );
        assert!(config.commands.is_empty());
        assert!(config.problems[0].message.contains("program"));
    }

    #[test]
    fn a_command_must_say_where_it_appears() {
        let config = Config::parse("[[command]]\nname = \"x\"\nargv = [\"true\"]\n");
        assert!(config.commands.is_empty());
        assert_eq!(config.problems.len(), 1);
    }

    #[test]
    fn a_command_cannot_match_by_anything_but_kind() {
        let config = Config::parse(
            "[[command]]\nname = \"x\"\nfor = { kind = \"File\", host = \"a\" }\nargv = [\"true\"]\n",
        );
        assert!(config.commands.is_empty());
    }

    #[test]
    fn an_outcome_is_run_copy_or_show() {
        for word in ["run", "copy", "show"] {
            let text = COMMAND.replace("argv", &format!("outcome = \"{word}\"\nargv"));
            assert!(Config::parse(&text).problems.is_empty(), "{word}");
        }
        let text = COMMAND.replace("argv", "outcome = \"cards\"\nargv");
        assert_eq!(Config::parse(&text).commands.len(), 0);
    }

    #[test]
    fn a_placeholder_must_be_one_of_the_known_ones() {
        for good in ["{path}", "{name}", "--at={path}", "{name}:{path}"] {
            let text = COMMAND.replace("{path}", good);
            assert_eq!(Config::parse(&text).commands.len(), 1, "{good}");
        }
        let unknown = COMMAND.replace("{path}", "{pth}");
        let config = Config::parse(&unknown);
        assert!(config.commands.is_empty());
        assert!(config.problems[0].message.contains("path, name"));
    }

    #[test]
    fn a_file_other_users_can_write_is_not_read() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("manifold-config-mode-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("config.toml");
        std::fs::write(&file, COMMAND).unwrap();

        for mode in [0o666, 0o662, 0o626] {
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
            let config = Config::load_from(&file);
            assert!(config.commands.is_empty(), "{mode:o} must not be read");
            assert!(config.problems[0].message.contains("chmod"));
        }
        for mode in [0o600, 0o644, 0o640] {
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
            assert_eq!(
                Config::load_from(&file).commands.len(),
                1,
                "{mode:o} is fine"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_malformed_placeholder_is_caught_now() {
        for bad in ["{path", "path}", "{}", "{Path}", "{{path}}"] {
            let text = COMMAND.replace("{path}", bad);
            assert_eq!(Config::parse(&text).commands.len(), 0, "{bad}");
        }
    }

    #[test]
    fn a_shell_string_is_just_a_program_name() {
        // There is no shell here: this asks for a program literally called
        // `rm -rf ~`, with no arguments, and finds none. Nothing parses it.
        let config = Config::parse(
            "[[command]]\nname = \"x\"\nfor = { kind = \"File\" }\nargv = [\"rm -rf ~; echo\"]\n",
        );
        assert_eq!(config.commands[0].argv, ["rm -rf ~; echo"]);
    }

    #[test]
    fn audio_selectors_are_ordered_and_explicit() {
        let c = Config::parse(
            r#"[audio]
cycle=["output:sink","input:mic"]
local_artwork=false
[audio.targets]
"org.browser"="output:music"
"org.player"="stream"
"org.missing"="default"
"#,
        );
        assert_eq!(c.audio_cycle, ["output:sink", "input:mic"]);
        assert_eq!(c.media_targets["org.browser"], "output:music");
        assert_eq!(c.local_artwork, Some(false));
        assert_eq!(c.problems.len(), 1);
    }
}

#[cfg(test)]
mod scene_tests {
    use super::*;
    #[test]
    fn skip_a_whole_invalid_scene_and_keep_its_neighbours() {
        let c = Config::parse(
            r#"
[audio.scenes.Meeting]
"output:speaker"={level=45}
"input:mic"={muted=true}
[audio.scenes.Broken]
"output:speaker"={level=101}
"input:mic"={muted=true}
[audio.scenes.Typo]
"input:mic"={mute=true}
"#,
        );
        assert_eq!(c.audio_scenes.len(), 1);
        assert_eq!(c.audio_scenes["Meeting"].len(), 2);
        assert_eq!(c.problems.len(), 2);
    }
}
