//! The freedesktop Desktop Entry format. A library, not a role: it holds no
//! connection and spawns nothing. It is a standard rather than any one
//! program's format (§5.1), shared by the Provider that lists applications
//! and the Integrator that starts them.

mod icons;
pub use icons::Icons;

use std::{
    collections::{HashMap, HashSet},
    env, fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopEntry {
    pub path: PathBuf,
    pub name: String,
    pub generic_name: Option<String>,
    pub keywords: Vec<String>,
    /// `Exec` split into arguments, with field codes resolved.
    pub command: Vec<String>,
    pub terminal: bool,
    pub directory: Option<PathBuf>,
    /// An icon name or absolute path, as written. See [`Icons`].
    pub icon: Option<String>,
    /// The class its windows announce, where the entry says.
    pub window_class: Option<String>,
    /// The other ways it says it can be started ("New Window"), in its order.
    pub actions: Vec<DesktopAction>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopAction {
    /// The name of its group, by which it is found again.
    pub id: String,
    pub name: String,
    pub command: Vec<String>,
}

/// The application directories, most preferred first.
pub fn application_dirs() -> Vec<PathBuf> {
    let home = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| Path::new(&home).join(".local/share")));
    let system = env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".to_string());
    home.into_iter()
        .chain(system.split(':').map(PathBuf::from))
        .map(|dir| dir.join("applications"))
        .collect()
}

/// Every entry a menu would show. An earlier directory's file shadows a later
/// one of the same id, including when it hides the application.
pub fn discover(dirs: &[PathBuf]) -> Vec<DesktopEntry> {
    let desktop = env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let mut seen = HashSet::new();
    let mut entries = Vec::new();
    for dir in dirs {
        let mut files = Vec::new();
        collect(dir, &mut files);
        files.sort();
        for path in files {
            let Ok(relative) = path.strip_prefix(dir) else {
                continue;
            };
            let id = relative.to_string_lossy().replace('/', "-");
            if seen.insert(id)
                && let Some(entry) = load(&path, &desktop)
            {
                entries.push(entry);
            }
        }
    }
    entries
}

fn collect(dir: &Path, files: &mut Vec<PathBuf>) {
    let Ok(read) = fs::read_dir(dir) else {
        return;
    };
    for entry in read.flatten() {
        let path = entry.path();
        // `file_type` does not follow links, so a linked directory cannot loop.
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            collect(&path, files);
        } else if path.extension().is_some_and(|ext| ext == "desktop") {
            files.push(path);
        }
    }
}

/// Reads one entry. `None` if it is not an application `desktop` should show.
pub fn load(path: &Path, desktop: &str) -> Option<DesktopEntry> {
    parse(path, &fs::read_to_string(path).ok()?, desktop)
}

fn parse(path: &Path, text: &str, desktop: &str) -> Option<DesktopEntry> {
    let mut groups: HashMap<&str, HashMap<&str, String>> = HashMap::new();
    let mut group = None;
    for line in text.lines().map(str::trim) {
        if let Some(named) = line.strip_prefix('[') {
            group = named.strip_suffix(']');
        } else if let Some(group) = group
            && !line.starts_with('#')
            && let Some((key, value)) = line.split_once('=')
        {
            let keys = groups.entry(group).or_default();
            keys.insert(key.trim(), unescape(value.trim()));
        }
    }
    let keys = groups.remove("Desktop Entry")?;
    let get = |key: &str| keys.get(key).map(String::as_str);
    let flag = |key: &str| get(key) == Some("true");
    let listed = |key: &str| {
        get(key).map(|list| {
            desktop
                .split(':')
                .any(|current| list.split(';').any(|name| name == current))
        })
    };
    if get("Type") != Some("Application")
        || flag("NoDisplay")
        || flag("Hidden")
        || listed("OnlyShowIn") == Some(false)
        || listed("NotShowIn") == Some(true)
        || get("TryExec").is_some_and(|program| !installed(program))
    {
        return None;
    }
    let name = get("Name")?.to_string();
    // An action that cannot be read is left out, and the application is not.
    let actions = get("Actions")
        .unwrap_or_default()
        .split(';')
        .filter(|id| !id.is_empty())
        .filter_map(|id| {
            let keys = groups.get(format!("Desktop Action {id}").as_str())?;
            let name = keys.get("Name")?;
            let command = command(keys.get("Exec")?, name, get("Icon"), path)?;
            // Both travel as lines of one attribute, so neither may break one.
            let plain = |text: &str| !text.contains(['\t', '\n', '\r']);
            (plain(id) && plain(name)).then(|| DesktopAction {
                id: id.to_string(),
                name: name.clone(),
                command,
            })
        })
        .collect();
    let command = command(get("Exec")?, &name, get("Icon"), path)?;
    Some(DesktopEntry {
        actions,
        path: path.to_path_buf(),
        generic_name: get("GenericName").map(str::to_string),
        keywords: get("Keywords")
            .map(|list| {
                list.split(';')
                    .filter(|word| !word.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default(),
        command,
        terminal: flag("Terminal"),
        icon: get("Icon").map(str::to_string),
        window_class: get("StartupWMClass").map(str::to_string),
        directory: get("Path").filter(|p| !p.is_empty()).map(PathBuf::from),
        name,
    })
}

/// Terminals tried in order when none is preferred, with the arguments that
/// precede the command. Stands in for a config binding (§4.1).
const TERMINALS: [(&str, &[&str]); 4] = [
    ("xdg-terminal-exec", &[]),
    ("kitty", &["-e"]),
    ("foot", &[]),
    ("alacritty", &["-e"]),
];

/// The words that open a terminal, preferring what `$TERMINAL` names. `None`
/// if there is no terminal to be had.
pub fn terminal(preferred: Option<&str>, installed: impl Fn(&str) -> bool) -> Option<Vec<String>> {
    chosen(preferred, installed).map(|(words, _)| words)
}

/// The words to put before a command to run it in a terminal.
pub fn terminal_prefix(
    preferred: Option<&str>,
    installed: impl Fn(&str) -> bool,
) -> Option<Vec<String>> {
    let (mut words, run) = chosen(preferred, installed)?;
    words.extend(run.iter().map(|part| part.to_string()));
    Some(words)
}

/// A terminal, and what it wants before a command. One the user named is
/// assumed to take `-e`.
fn chosen(
    preferred: Option<&str>,
    installed: impl Fn(&str) -> bool,
) -> Option<(Vec<String>, &'static [&'static str])> {
    if let Some(named) = preferred.filter(|value| !value.trim().is_empty()) {
        let words = named.split_whitespace().map(str::to_string).collect();
        return Some((words, &["-e"]));
    }
    let (program, run) = TERMINALS.iter().find(|(program, _)| installed(program))?;
    Some((vec![program.to_string()], run))
}

/// Whether `program` is an existing path or a name found on `PATH`.
pub fn installed(program: &str) -> bool {
    if program.contains('/') {
        return Path::new(program).is_file();
    }
    env::var_os("PATH")
        .is_some_and(|path| env::split_paths(&path).any(|dir| dir.join(program).is_file()))
}

/// The string-value escapes, applied before `Exec` quoting. An unknown escape
/// is left whole for the quoting rules to read.
fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut characters = value.chars();
    while let Some(character) = characters.next() {
        if character != '\\' {
            out.push(character);
            continue;
        }
        match characters.next() {
            Some('s') => out.push(' '),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => out.extend(['\\', other]),
            None => out.push('\\'),
        }
    }
    out
}

/// Splits `Exec` without a shell, so nothing in an entry is interpreted.
/// Manifold passes no files or URLs, so those field codes vanish.
fn command(exec: &str, name: &str, icon: Option<&str>, path: &Path) -> Option<Vec<String>> {
    let mut arguments = Vec::new();
    let mut current = String::new();
    let mut started = false;
    let mut quoted = false;
    let mut characters = exec.chars();
    while let Some(character) = characters.next() {
        match character {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            '\\' if quoted => current.push(characters.next()?),
            '%' => match characters.next()? {
                '%' => {
                    current.push('%');
                    started = true;
                }
                'c' => {
                    current.push_str(name);
                    started = true;
                }
                'k' => {
                    current.push_str(&path.to_string_lossy());
                    started = true;
                }
                'i' => {
                    if let Some(icon) = icon {
                        arguments.push("--icon".to_string());
                        current.push_str(icon);
                        started = true;
                    }
                }
                _ => {}
            },
            ' ' | '\t' if !quoted => {
                if started {
                    arguments.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            other => {
                current.push(other);
                started = true;
            }
        }
    }
    if started {
        arguments.push(current);
    }
    (!quoted && !arguments.is_empty()).then_some(arguments)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(body: &str) -> Option<DesktopEntry> {
        parse(
            Path::new("/apps/a.desktop"),
            &format!("[Desktop Entry]\nType=Application\nName=A\n{body}\n"),
            "Hyprland",
        )
    }

    #[test]
    fn exec_is_split_with_quotes_and_without_file_codes() {
        let entry = entry(r#"Exec=env X=1 "/opt/a b/run" --name=%c %U 100%%"#).unwrap();
        assert_eq!(
            entry.command,
            ["env", "X=1", "/opt/a b/run", "--name=A", "100%"]
        );
    }

    #[test]
    fn hidden_and_foreign_desktop_entries_are_not_shown() {
        assert!(entry("Exec=a\nNoDisplay=true").is_none());
        assert!(entry("Exec=a\nOnlyShowIn=GNOME;").is_none());
        assert!(entry("Exec=a\nNotShowIn=Hyprland;").is_none());
        assert!(entry("Exec=a\nTryExec=/no/such/program").is_none());
        assert!(entry("Exec=a\nOnlyShowIn=Hyprland;").is_some());
    }

    #[test]
    fn keys_outside_the_main_group_are_ignored() {
        let entry = entry("Exec=a\n[Desktop Action new]\nExec=b\nName=New").unwrap();
        assert_eq!(
            (entry.name.as_str(), entry.command.as_slice()),
            ("A", &["a".to_string()][..])
        );
    }

    #[test]
    fn an_icon_is_found_by_name_in_a_theme() {
        let base = env::temp_dir().join(format!("manifold-icons-{}", std::process::id()));
        let apps = base.join("hicolor/48x48/apps");
        fs::create_dir_all(&apps).unwrap();
        fs::write(apps.join("thing.png"), b"png").unwrap();
        let icons = Icons::new(vec![base.clone()], None, Vec::new());

        assert_eq!(icons.find("thing"), Some(apps.join("thing.png")));
        assert_eq!(icons.find("other"), None);
        assert_eq!(icons.find("../thing"), None);
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn an_entry_offers_the_actions_it_can_describe() {
        let entry = parse(
            Path::new("/x/editor.desktop"),
            "[Desktop Entry]\nType=Application\nName=Editor\nExec=editor %F\n\
             Actions=new;broken;absent;\n\
             [Desktop Action new]\nName=New Window\nExec=editor --new-window\n\
             [Desktop Action broken]\nName=No command\n",
            "",
        )
        .unwrap();
        assert_eq!(entry.command, ["editor"]);
        assert_eq!(
            entry.actions,
            [DesktopAction {
                id: "new".into(),
                name: "New Window".into(),
                command: vec!["editor".into(), "--new-window".into()],
            }]
        );
    }
}
