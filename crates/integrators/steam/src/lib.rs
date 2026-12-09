//! Steam (§4, §5.1). The only place that knows how Steam lays out a library on
//! disk, or how to ask it to do something.

mod vdf;

use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::OnceLock,
};

use manifold_integrator::Integrator;
use manifold_protocols::{Game, GameListRequest, GamePage, LaunchGameRequest, ShowGameRequest};
use manifold_vocab::{
    InvocationRequest, Outcome, RequestKind, SourceRequest, SourceResponse, Unavailable,
};

const SOURCE: &str = "steam";
/// `StateFlags` bit for a game that is fully there.
const INSTALLED: u64 = 4;
/// Shared libraries Steam installs as though they were a game.
const REDISTRIBUTABLES: &str = "228980";
const ART: [&str; 2] = ["header.jpg", "library_header.jpg"];

pub struct SteamIntegrator {
    root: Option<PathBuf>,
    program: Vec<String>,
    /// Read once: the process lives for one session.
    games: OnceLock<Vec<Game>>,
}

impl SteamIntegrator {
    pub fn from_environment() -> Self {
        let home = env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        let native = [".local/share/Steam", ".steam/steam"]
            .map(|dir| home.join(dir))
            .into_iter()
            .find(|dir| dir.join("steamapps").is_dir());
        match native {
            Some(root) => Self::new(Some(root), vec!["steam".to_string()]),
            None => {
                let sandboxed = home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam");
                Self::new(
                    sandboxed.join("steamapps").is_dir().then_some(sandboxed),
                    ["flatpak", "run", "com.valvesoftware.Steam"]
                        .map(str::to_string)
                        .to_vec(),
                )
            }
        }
    }

    pub fn new(root: Option<PathBuf>, program: Vec<String>) -> Self {
        Self {
            root,
            program,
            games: OnceLock::new(),
        }
    }

    fn games(&self) -> Result<&[Game], Unavailable> {
        let root = self.root.as_deref().ok_or(Unavailable::NotInstalled)?;
        Ok(self.games.get_or_init(|| read_games(root)))
    }

    /// Hands Steam one of its own links. It starts itself if need be.
    fn open(&self, link: &str) -> Result<Outcome, Unavailable> {
        let (program, arguments) = self.program.split_first().ok_or(Unavailable::Failed)?;
        Command::new(program)
            .args(arguments)
            .arg(link)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .map(|_| Outcome::Succeeded)
            .map_err(|error| match error.kind() {
                std::io::ErrorKind::NotFound => Unavailable::NotInstalled,
                _ => Unavailable::Failed,
            })
    }

    /// The id, if it is one of Steam's and so safe to put in a link.
    fn own<'a>(&self, source: &str, id: &'a str) -> Result<&'a str, Unavailable> {
        (source == SOURCE && !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()))
            .then_some(id)
            .ok_or(Unavailable::NotApplicable)
    }
}

impl Integrator for SteamIntegrator {
    fn serves(&self) -> Vec<RequestKind> {
        ["game-list", "game-launch", "game-show"]
            .map(|kind| RequestKind(kind.into()))
            .to_vec()
    }

    fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        if request.payload.downcast_ref::<GameListRequest>().is_none() {
            return Err(Unavailable::Failed);
        }
        Ok(SourceResponse {
            payload: Box::new(self.games()?.to_vec()),
        })
    }

    fn invoke(&self, request: &InvocationRequest) -> Result<Outcome, Unavailable> {
        if let Some(request) = request.payload.downcast_ref::<LaunchGameRequest>() {
            let id = self.own(&request.source, &request.id)?;
            // Asked again now: it may have been removed since listing (§6.1).
            let root = self.root.as_deref().ok_or(Unavailable::NotInstalled)?;
            let manifest = format!("appmanifest_{id}.acf");
            if !libraries(root)
                .iter()
                .any(|library| library.join(&manifest).is_file())
            {
                return Err(Unavailable::NotInstalled);
            }
            return self.open(&launch_link(id));
        }
        let Some(request) = request.payload.downcast_ref::<ShowGameRequest>() else {
            return Err(Unavailable::Failed);
        };
        let id = self.own(&request.source, &request.id)?;
        self.open(&match request.page {
            GamePage::Library => format!("steam://nav/games/details/{id}"),
            GamePage::Store => format!("steam://store/{id}"),
        })
    }
}

fn launch_link(id: &str) -> String {
    format!("steam://rungameid/{id}")
}

fn read(path: &Path) -> Option<vdf::Block> {
    Some(vdf::parse(&String::from_utf8_lossy(&fs::read(path).ok()?)))
}

/// Every `steamapps` directory: the root's and any added drive's.
fn libraries(root: &Path) -> BTreeSet<PathBuf> {
    let home = root.join("steamapps");
    let listed = read(&home.join("libraryfolders.vdf")).unwrap_or_default();
    let added: Vec<PathBuf> = listed
        .block("libraryfolders")
        .into_iter()
        .flat_map(vdf::Block::blocks)
        .filter_map(|(_, folder)| folder.text("path"))
        .map(|path| Path::new(path).join("steamapps"))
        .collect();
    // Compared resolved, so the root listed again under a link counts once.
    std::iter::once(home)
        .chain(added)
        .filter_map(|library| fs::canonicalize(library).ok())
        .collect()
}

#[derive(Default, Clone, Copy)]
struct History {
    last_played: Option<i64>,
    minutes: Option<u64>,
}

/// What each local account has played. The most recent and the longest win.
fn history(root: &Path) -> BTreeMap<String, History> {
    let mut history = BTreeMap::<String, History>::new();
    let Ok(accounts) = fs::read_dir(root.join("userdata")) else {
        return history;
    };
    for account in accounts.flatten() {
        let Some(config) = read(&account.path().join("config/localconfig.vdf")) else {
            continue;
        };
        let apps = ["UserLocalConfigStore", "Software", "Valve", "Steam", "apps"]
            .iter()
            .try_fold(&config, |block, name| block.block(name));
        for (id, app) in apps.into_iter().flat_map(vdf::Block::blocks) {
            let seen = history.entry(id.to_string()).or_default();
            let number = |name| app.text(name).and_then(|value| value.parse().ok());
            seen.last_played = seen.last_played.max(number("LastPlayed"));
            seen.minutes = seen
                .minutes
                .max(app.text("Playtime").and_then(|value| value.parse().ok()));
        }
    }
    history
}

/// Steam has kept art flat, per game, and per game under a hashed directory.
fn art(root: &Path, id: &str) -> Option<PathBuf> {
    let cache = root.join("appcache/librarycache");
    let own = cache.join(id);
    let direct = ART
        .iter()
        .map(|name| own.join(name))
        .chain([cache.join(format!("{id}_header.jpg"))]);
    let nested = fs::read_dir(&own)
        .into_iter()
        .flatten()
        .flatten()
        .flat_map(|entry| ART.map(|name| entry.path().join(name)));
    direct.chain(nested).find(|path| path.is_file())
}

fn read_games(root: &Path) -> Vec<Game> {
    let history = history(root);
    let mut games = Vec::new();
    for library in libraries(root) {
        let Ok(entries) = fs::read_dir(&library) else {
            continue;
        };
        for path in entries.flatten().map(|entry| entry.path()) {
            let manifest = path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("appmanifest_") && name.ends_with(".acf"));
            if manifest && let Some(game) = game(root, &library, &path, &history) {
                games.push(game);
            }
        }
    }
    games
}

fn game(
    root: &Path,
    library: &Path,
    manifest: &Path,
    history: &BTreeMap<String, History>,
) -> Option<Game> {
    let file = read(manifest)?;
    let state = file.block("AppState")?;
    let number = |name| state.text(name).and_then(|value| value.parse::<u64>().ok());
    let id = state.text("appid")?;
    let directory = library.join("common").join(state.text("installdir")?);
    // Compatibility layers and runtimes carry a tool manifest; games do not.
    if number("StateFlags")? & INSTALLED == 0
        || id == REDISTRIBUTABLES
        || directory.join("toolmanifest.vdf").is_file()
    {
        return None;
    }
    let played = history.get(id).copied().unwrap_or_default();
    let on_manifest = state
        .text("LastPlayed")
        .and_then(|value| value.parse().ok());
    Some(Game {
        source: SOURCE.to_string(),
        id: id.to_string(),
        name: state.text("name")?.to_string(),
        art: art(root, id),
        directory,
        launch_link: Some(launch_link(id)),
        size_bytes: number("SizeOnDisk"),
        // Zero is Steam's "never".
        last_played: played.last_played.max(on_manifest).filter(|time| *time > 0),
        playtime_minutes: played.minutes.filter(|minutes| *minutes > 0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: PathBuf, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn manifest(id: &str, name: &str, flags: u8) -> String {
        format!(
            "\"AppState\"\n{{\n \"appid\" \"{id}\"\n \"name\" \"{name}\"\n \
             \"StateFlags\" \"{flags}\"\n \"installdir\" \"{name}\"\n \
             \"SizeOnDisk\" \"2048\"\n \"LastPlayed\" \"100\"\n}}\n"
        )
    }

    #[test]
    fn a_library_lists_installed_games_and_not_tools() {
        let root = env::temp_dir().join(format!("manifold-steam-{}", std::process::id()));
        let other = root.join("drive");
        write(
            root.join("steamapps/libraryfolders.vdf"),
            &format!(
                "\"libraryfolders\" {{ \"0\" {{ \"path\" \"{}\" }} \"1\" {{ \"path\" \"{}\" }} }}",
                root.display(),
                other.display()
            ),
        );
        let apps = root.join("steamapps");
        write(apps.join("appmanifest_1.acf"), &manifest("1", "One", 4));
        write(apps.join("appmanifest_2.acf"), &manifest("2", "Halfway", 2));
        write(apps.join("appmanifest_3.acf"), &manifest("3", "Tool", 4));
        write(apps.join("common/Tool/toolmanifest.vdf"), "");
        write(
            other.join("steamapps/appmanifest_4.acf"),
            &manifest("4", "Four", 4),
        );
        write(
            root.join("userdata/7/config/localconfig.vdf"),
            "\"UserLocalConfigStore\" { \"Software\" { \"Valve\" { \"Steam\" { \
             \"Apps\" { \"1\" { \"LastPlayed\" \"500\" \"Playtime\" \"90\" } } } } } }",
        );
        write(
            root.join("appcache/librarycache/1/abc/library_header.jpg"),
            "",
        );

        let mut games = read_games(&root);
        games.sort_by(|a, b| a.id.cmp(&b.id));

        assert_eq!(
            games.iter().map(|game| &*game.name).collect::<Vec<_>>(),
            ["One", "Four"]
        );
        assert_eq!(games[0].last_played, Some(500));
        assert_eq!(games[0].playtime_minutes, Some(90));
        assert!(games[0].art.is_some());
        assert_eq!(games[1].last_played, Some(100));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn only_its_own_numbered_games_are_acted_on() {
        let steam = SteamIntegrator::new(None, Vec::new());
        assert_eq!(steam.own("steam", "620"), Ok("620"));
        assert!(steam.own("steam", "620/../x").is_err());
        assert!(steam.own("other", "620").is_err());
    }
}
