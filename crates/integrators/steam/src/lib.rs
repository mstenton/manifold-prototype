//! Steam (§4, §5.1). The only place that knows how Steam lays out a library on
//! disk, or how to ask it to do something.

mod appinfo;
mod vdf;

use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
};

use manifold_integrator::Integrator;
use manifold_integrator::PerLaunch;
use manifold_protocols::{
    Contact, ContactListRequest, ContactOperation, ContactRequest, Game, GameCatalog,
    GameCatalogRequest, GameClient, GameClientRequest, GameCollection, GameCollectionsRequest,
    GameListRequest, GamePage, GamePlace, InstallGameRequest, LaunchGameRequest,
    OpenGamePlaceRequest, ShowGameRequest, UninstallGameRequest,
};
use manifold_vocab::{
    InvocationRequest, Outcome, RequestKind, SourceRequest, SourceResponse, Unavailable,
};

const SOURCE: &str = "steam";
/// `StateFlags` bit for a game that is fully there.
const INSTALLED: u64 = 4;
/// Shared libraries Steam installs as though they were a game.
const REDISTRIBUTABLES: &str = "228980";
const ART: [&str; 2] = ["header.jpg", "library_header.jpg"];
const COVER: [&str; 2] = ["library_600x900.jpg", "library_capsule.jpg"];
/// A 64-bit Steam id is this plus the account number used on disk.
const ID_BASE: u64 = 76_561_197_960_265_728;

pub struct SteamIntegrator {
    root: Option<PathBuf>,
    program: Vec<String>,
    /// Read once a launch.
    games: PerLaunch<Vec<Game>>,
    contacts: PerLaunch<Vec<Contact>>,
    /// What costs more to read than the list, and is read only if asked for.
    catalog: PerLaunch<GameCatalog>,
    /// Groups are cheap and asked for on the home screen.
    collections: PerLaunch<(Vec<GameCollection>, BTreeSet<String>)>,
    /// Where running processes are listed.
    processes: PathBuf,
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
            games: PerLaunch::default(),
            contacts: PerLaunch::default(),
            catalog: PerLaunch::default(),
            collections: PerLaunch::default(),
            processes: PathBuf::from("/proc"),
        }
    }

    /// Reads running processes from `processes` and not `/proc`, so that
    /// whether the client is up does not depend on the machine.
    pub fn with_processes(mut self, processes: PathBuf) -> Self {
        self.processes = processes;
        self
    }

    fn games(&self) -> Result<Arc<Vec<Game>>, Unavailable> {
        let root = self.root.as_deref().ok_or(Unavailable::NotInstalled)?;
        Ok(self.games.get_or_read(|| {
            let running = running(&self.processes);
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_secs() as i64);
            let mut games = read_games(root);
            for game in &mut games {
                if let Some(elapsed) = running.get(&game.id) {
                    game.running = true;
                    game.running_since = elapsed.map(|seconds| now - seconds as i64);
                }
            }
            games
        }))
    }

    fn catalog(&self) -> Result<Arc<GameCatalog>, Unavailable> {
        let root = self.root.as_deref().ok_or(Unavailable::NotInstalled)?;
        Ok(self
            .catalog
            .get_or_read(|| read_catalog(root, &self.collections_and_hidden(root))))
    }

    fn collections_and_hidden(&self, root: &Path) -> Arc<(Vec<GameCollection>, BTreeSet<String>)> {
        self.collections.get_or_read(|| read_collections(root))
    }

    fn contacts(&self) -> Result<Arc<Vec<Contact>>, Unavailable> {
        let root = self.root.as_deref().ok_or(Unavailable::NotInstalled)?;
        Ok(self.contacts.get_or_read(|| read_contacts(root)))
    }

    /// Hands Steam one of its own links. It starts itself if need be.
    fn open(&self, link: &str) -> Result<Outcome, Unavailable> {
        let (program, arguments) = self.program.split_first().ok_or(Unavailable::Failed)?;
        manifold_integrator::environment::command(program)
            .args(arguments)
            .arg(link)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .map(|child| {
                manifold_integrator::environment::detached(child);
                Outcome::Succeeded
            })
            .map_err(|error| match error.kind() {
                std::io::ErrorKind::NotFound => Unavailable::NotInstalled,
                _ => Unavailable::Failed,
            })
    }

    /// Asked again at invocation: it may have gone since listing (§6.1).
    fn still_installed(&self, id: &str) -> Result<(), Unavailable> {
        let root = self.root.as_deref().ok_or(Unavailable::NotInstalled)?;
        let manifest = format!("appmanifest_{id}.acf");
        libraries(root)
            .iter()
            .any(|library| library.join(&manifest).is_file())
            .then_some(())
            .ok_or(Unavailable::NotInstalled)
    }

    /// The id, if it is one of Steam's and so safe to put in a link.
    fn own<'a>(&self, source: &str, id: &'a str) -> Result<&'a str, Unavailable> {
        (source == SOURCE && !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()))
            .then_some(id)
            .ok_or(Unavailable::NotApplicable)
    }
}

impl Integrator for SteamIntegrator {
    fn end_launch(&self) {
        self.games.forget();
        self.contacts.forget();
        self.catalog.forget();
        self.collections.forget();
    }

    fn serves(&self) -> Vec<RequestKind> {
        [
            "game-list",
            "game-catalog",
            "game-collections",
            "game-client",
            "game-install",
            "game-launch",
            "game-show",
            "game-uninstall",
            "game-place",
            "contact-list",
            "contact-open",
        ]
        .map(|kind| RequestKind(kind.into()))
        .to_vec()
    }

    fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        let payload = &request.payload;
        if payload.downcast_ref::<GameListRequest>().is_some() {
            return Ok(SourceResponse {
                payload: Box::new(self.games()?.to_vec()),
            });
        }
        if payload.downcast_ref::<GameCatalogRequest>().is_some() {
            return Ok(SourceResponse {
                payload: Box::new(self.catalog()?.clone()),
            });
        }
        if payload.downcast_ref::<GameCollectionsRequest>().is_some() {
            let root = self.root.as_deref().ok_or(Unavailable::NotInstalled)?;
            return Ok(SourceResponse {
                payload: Box::new(self.collections_and_hidden(root).0.clone()),
            });
        }
        if payload.downcast_ref::<GameClientRequest>().is_some() {
            return Ok(SourceResponse {
                payload: Box::new(GameClient {
                    name: "Steam".to_string(),
                    running: client_running(&self.processes),
                }),
            });
        }
        if payload.downcast_ref::<ContactListRequest>().is_some() {
            return Ok(SourceResponse {
                payload: Box::new(self.contacts()?.to_vec()),
            });
        }
        Err(Unavailable::Failed)
    }

    fn invoke(&self, request: &InvocationRequest) -> Result<Outcome, Unavailable> {
        let payload = &request.payload;
        if let Some(request) = payload.downcast_ref::<LaunchGameRequest>() {
            let id = self.own(&request.source, &request.id)?;
            self.still_installed(id)?;
            return self.open(&launch_link(id));
        }
        if let Some(request) = payload.downcast_ref::<InstallGameRequest>() {
            let id = self.own(&request.source, &request.id)?;
            // Steam asks where to put it, and starts itself if it is not up.
            return self.open(&format!("steam://install/{id}"));
        }
        if let Some(request) = payload.downcast_ref::<UninstallGameRequest>() {
            let id = self.own(&request.source, &request.id)?;
            self.still_installed(id)?;
            // Steam asks again before removing anything.
            return self.open(&format!("steam://uninstall/{id}"));
        }
        if let Some(request) = payload.downcast_ref::<ShowGameRequest>() {
            let id = self.own(&request.source, &request.id)?;
            return self.open(&match request.page {
                GamePage::Library => format!("steam://nav/games/details/{id}"),
                GamePage::Store => format!("steam://store/{id}"),
                GamePage::Community => format!("steam://url/GameHub/{id}"),
                GamePage::News => format!("steam://appnews/{id}"),
                GamePage::Properties => format!("steam://gameproperties/{id}"),
            });
        }
        if let Some(request) = payload.downcast_ref::<ContactRequest>() {
            let id = self.own(&request.source, &request.id)?;
            return self.open(&match request.operation {
                ContactOperation::Message => format!("steam://friends/message/{id}"),
                ContactOperation::Profile => format!("steam://url/SteamIDPage/{id}"),
            });
        }
        let Some(request) = payload.downcast_ref::<OpenGamePlaceRequest>() else {
            return Err(Unavailable::Failed);
        };
        self.open(match request.place {
            GamePlace::Store => "steam://store",
            GamePlace::Library => "steam://nav/games",
            GamePlace::Downloads => "steam://nav/downloads",
            GamePlace::Chat => "steam://open/friends",
            GamePlace::Community => "steam://url/CommunityHome",
            GamePlace::Screenshots => "steam://open/screenshots",
            GamePlace::Settings => "steam://open/settings",
        })
    }
}

/// The games Steam's launcher processes say they are running: each names its
/// game as `AppId=` after `SteamLaunch`. Each comes with how long its oldest
/// launcher has been alive, which is how long the session has lasted, when the
/// kernel says.
fn running(processes: &Path) -> BTreeMap<String, Option<u64>> {
    let Ok(entries) = fs::read_dir(processes) else {
        return BTreeMap::new();
    };
    let uptime = fs::read_to_string(processes.join("uptime"))
        .ok()
        .and_then(|text| text.split_whitespace().next()?.parse::<f64>().ok());
    let mut games = BTreeMap::<String, Option<u64>>::new();
    for entry in entries.flatten() {
        let Ok(command) = fs::read(entry.path().join("cmdline")) else {
            continue;
        };
        let mut words = command.split(|byte| *byte == 0);
        if words.find(|word| *word == b"SteamLaunch").is_none() {
            continue;
        }
        let Some(id) = words
            .find_map(|word| word.strip_prefix(b"AppId="))
            .and_then(|id| String::from_utf8(id.to_vec()).ok())
        else {
            continue;
        };
        let elapsed = uptime.and_then(|uptime| alive_for(&entry.path(), uptime));
        let held = games.entry(id).or_insert(elapsed);
        *held = (*held).max(elapsed);
    }
    games
}

/// Seconds since a process began. `stat` counts its start in clock ticks since
/// boot as the 22nd field, after a command name that may itself hold spaces and
/// brackets, so the fields are counted from its last `)`. Ticks are
/// `USER_HZ`, which Linux fixes at 100 for user space.
fn alive_for(process: &Path, uptime: f64) -> Option<u64> {
    const USER_HZ: f64 = 100.0;
    let stat = fs::read_to_string(process.join("stat")).ok()?;
    let started: f64 = stat
        .rsplit_once(')')?
        .1
        .split_whitespace()
        .nth(19)?
        .parse()
        .ok()?;
    Some((uptime - started / USER_HZ).max(0.0) as u64)
}

/// Whether Steam's own client is up: a process by that name. A game's
/// launcher is a different process and says nothing of it.
fn client_running(processes: &Path) -> bool {
    let Ok(entries) = fs::read_dir(processes) else {
        return false;
    };
    entries
        .flatten()
        .filter_map(|entry| fs::read(entry.path().join("comm")).ok())
        .any(|name| name.trim_ascii() == b"steam")
}

/// The groups a person made, and the ones Steam keeps for itself. `hidden` is
/// the games they chose not to see, returned apart: it is not a group to list.
fn read_collections(root: &Path) -> (Vec<GameCollection>, BTreeSet<String>) {
    let mut named = BTreeMap::<String, (bool, BTreeSet<String>)>::new();
    let mut hidden = BTreeSet::new();
    for account in fs::read_dir(root.join("userdata"))
        .into_iter()
        .flatten()
        .flatten()
    {
        let path = account
            .path()
            .join("config/cloudstorage/cloud-storage-namespace-1.json");
        let Some(entries) = fs::read(path).ok().and_then(|bytes| {
            serde_json::from_slice::<Vec<(String, serde_json::Value)>>(&bytes).ok()
        }) else {
            continue;
        };
        for (key, entry) in entries {
            let Some(which) = key.strip_prefix("user-collections.") else {
                continue;
            };
            // A removed group stays in the file, marked.
            if entry["is_deleted"].as_bool() == Some(true) {
                continue;
            }
            let Some(collection) = entry["value"]
                .as_str()
                .and_then(|value| serde_json::from_str::<serde_json::Value>(value).ok())
            else {
                continue;
            };
            // A group defined by a rule, not a list, has nothing to read here.
            if !collection["filterSpec"].is_null() {
                continue;
            }
            let ids: Vec<String> = collection["added"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|id| id.as_u64().map(|id| id.to_string()))
                .collect();
            match which {
                "hidden" => hidden.extend(ids),
                other => {
                    let name = match other {
                        "favorite" => "Favourites",
                        _ => collection["name"].as_str().unwrap_or_default(),
                    };
                    if !name.is_empty() {
                        let group = named.entry(name.to_string()).or_default();
                        group.0 |= other == "favorite";
                        group.1.extend(ids);
                    }
                }
            }
        }
    }
    let collections = named
        .into_iter()
        .map(|(name, (favourite, ids))| GameCollection {
            favourite,
            name,
            ids: ids.into_iter().collect(),
        })
        .collect();
    (collections, hidden)
}

/// What the library holds beyond what is installed. Steam does not list what
/// a person owns anywhere that can be read, so owned means: an app of type
/// game that this account's client keeps state for (played, grouped or
/// opened), and not hidden.
fn read_catalog(root: &Path, groups: &(Vec<GameCollection>, BTreeSet<String>)) -> GameCatalog {
    let installed: BTreeSet<String> = read_games(root).into_iter().map(|game| game.id).collect();
    let history = history(root);
    let (collections, hidden) = (groups.0.clone(), &groups.1);
    let wanted: BTreeSet<u32> = history
        .keys()
        .chain(installed.iter())
        .filter_map(|id| id.parse().ok())
        .collect();
    let apps = appinfo::read(&root.join("appcache/appinfo.vdf"), &wanted);

    let genres = apps
        .iter()
        .filter_map(|(id, app)| {
            let names: Vec<String> = app
                .genres
                .iter()
                .filter_map(|genre| appinfo::genre(*genre))
                .map(str::to_string)
                .collect();
            (!names.is_empty()).then(|| (id.to_string(), names))
        })
        .collect();
    let uninstalled = history
        .iter()
        .filter(|(id, _)| {
            !installed.contains(*id) && !hidden.contains(*id) && id.as_str() != REDISTRIBUTABLES
        })
        .filter_map(|(id, seen)| {
            let app = apps.get(&id.parse().ok()?)?;
            (app.kind.as_deref() == Some("game")).then_some(())?;
            Some(Game {
                source: SOURCE.to_string(),
                id: id.clone(),
                name: app.name.clone().filter(|name| !name.is_empty())?,
                // The wide picture only: nothing lists an uninstalled game by
                // its cover, and each lookup is a directory read.
                art: art(root, id, ART),
                installed: false,
                last_played: seen.last_played.filter(|time| *time > 0),
                playtime_minutes: seen.minutes.filter(|minutes| *minutes > 0),
                ..Game::default()
            })
        })
        .collect();
    GameCatalog {
        uninstalled,
        genres,
        collections,
    }
}

/// The people each local account's client has cached, other than itself.
/// Nothing on disk says whether they are online, and games and groups that are
/// followed are cached beside them and are not people.
fn read_contacts(root: &Path) -> Vec<Contact> {
    let mut contacts = BTreeMap::new();
    let mut own = BTreeSet::new();
    for account in fs::read_dir(root.join("userdata"))
        .into_iter()
        .flatten()
        .flatten()
    {
        own.insert(account.file_name().to_string_lossy().into_owned());
        let Some(config) = read(&account.path().join("config/localconfig.vdf")) else {
            continue;
        };
        let friends = config
            .block("UserLocalConfigStore")
            .and_then(|store| store.block("friends"));
        for (number, person) in friends.into_iter().flat_map(vdf::Block::blocks) {
            // A person is keyed by their 32-bit account number. The cache also
            // holds the community pages of games and groups that are followed,
            // keyed by their full 64-bit ids, which are not people and have no
            // account number to add to `ID_BASE`: `u32` is what tells them
            // apart, and a key that does not fit is left out.
            let (Ok(number_value), Some(name)) = (number.parse::<u32>(), person.text("name"))
            else {
                continue;
            };
            let id = (ID_BASE + u64::from(number_value)).to_string();
            let picture = root.join(format!("config/avatarcache/{id}.png"));
            contacts.insert(
                number.to_string(),
                Contact {
                    source: SOURCE.to_string(),
                    name: name.to_string(),
                    picture: picture.is_file().then_some(picture),
                    id,
                },
            );
        }
    }
    contacts.retain(|number, contact| !own.contains(number) && !contact.name.is_empty());
    contacts.into_values().collect()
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
fn art(root: &Path, id: &str, names: [&str; 2]) -> Option<PathBuf> {
    let cache = root.join("appcache/librarycache");
    let own = cache.join(id);
    let direct = names
        .iter()
        .map(|name| own.join(name))
        .chain(names.map(|name| cache.join(format!("{id}_{name}"))));
    let nested = fs::read_dir(&own)
        .into_iter()
        .flatten()
        .flatten()
        .flat_map(|entry| names.map(|name| entry.path().join(name)));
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
        art: art(root, id, ART),
        cover: art(root, id, COVER),
        running: false,
        directory,
        launch_link: Some(launch_link(id)),
        installed: true,
        size_bytes: number("SizeOnDisk"),
        // Zero is Steam's "never".
        last_played: played.last_played.max(on_manifest).filter(|time| *time > 0),
        playtime_minutes: played.minutes.filter(|minutes| *minutes > 0),
        running_since: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalog_lists_owned_games_that_are_not_installed_and_the_groups() {
        let root = env::temp_dir().join(format!("manifold-catalog-{}", std::process::id()));
        write(
            root.join("steamapps/appmanifest_10.acf"),
            &manifest("10", "Installed", 4),
        );
        write(
            root.join("userdata/7/config/localconfig.vdf"),
            "\"UserLocalConfigStore\" { \"Software\" { \"Valve\" { \"Steam\" { \"apps\" { \
             \"10\" { \"LastPlayed\" \"5\" } \"20\" { \"LastPlayed\" \"9\" \"Playtime\" \"90\" } \
             \"30\" { } \"40\" { } \"50\" { } } } } } }",
        );
        fs::create_dir_all(root.join("appcache")).unwrap();
        fs::write(
            root.join("appcache/appinfo.vdf"),
            appinfo::tests::file(&[
                (10, "Installed", "game", &[1]),
                (20, "Owned", "game", &[3, 23]),
                (30, "Add-on", "DLC", &[]),
                (40, "Hidden", "game", &[2]),
                (50, "", "game", &[]),
            ]),
        )
        .unwrap();
        let collections = [
            (
                "user-collections.favorite",
                r#"{"id":"favorite","name":"favorite","added":[20],"removed":[]}"#,
            ),
            (
                "user-collections.hidden",
                r#"{"id":"hidden","name":"hidden","added":[40],"removed":[]}"#,
            ),
            (
                "user-collections.uc-a",
                r#"{"id":"uc-a","name":"Co-op","added":[10,20],"removed":[]}"#,
            ),
            (
                "user-collections.uc-rule",
                r#"{"id":"uc-rule","name":"Rule","filterSpec":{"x":1},"added":[10]}"#,
            ),
            (
                "user-collections.uc-empty",
                r#"{"id":"uc-empty","name":"","added":[10]}"#,
            ),
        ];
        let mut listed: Vec<serde_json::Value> = collections
            .iter()
            .map(|(key, value)| serde_json::json!([key, {"key": key, "value": value}]))
            .collect();
        listed.push(serde_json::json!(["user-collections.uc-gone", {"is_deleted": true}]));
        listed.push(serde_json::json!(["showcases", {"value": "{}"}]));
        write(
            root.join("userdata/7/config/cloudstorage/cloud-storage-namespace-1.json"),
            &serde_json::to_string(&listed).unwrap(),
        );

        let catalog = read_catalog(&root, &read_collections(&root));

        let names: Vec<&str> = catalog
            .uninstalled
            .iter()
            .map(|game| game.name.as_str())
            .collect();
        // Not the installed one, the add-on, the hidden or the unnamed.
        assert_eq!(names, ["Owned"]);
        let owned = &catalog.uninstalled[0];
        assert!(!owned.installed);
        assert_eq!(
            (owned.last_played, owned.playtime_minutes),
            (Some(9), Some(90))
        );
        assert_eq!(catalog.genres["20"], ["RPG", "Indie"]);
        assert_eq!(catalog.genres["10"], ["Action"]);
        let groups: Vec<(&str, &[String])> = catalog
            .collections
            .iter()
            .map(|collection| (collection.name.as_str(), collection.ids.as_slice()))
            .collect();
        assert_eq!(
            groups,
            [
                ("Co-op", ["10".into(), "20".into()].as_slice()),
                ("Favourites", ["20".into()].as_slice())
            ]
        );
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_client_is_running_only_if_a_process_is_called_steam() {
        let proc = env::temp_dir().join(format!("manifold-client-{}", std::process::id()));
        write(proc.join("1/comm"), "bash\n");
        write(proc.join("2/comm"), "steamwebhelper\n");
        assert!(!client_running(&proc));
        write(proc.join("3/comm"), "steam\n");
        assert!(client_running(&proc));
        fs::remove_dir_all(&proc).unwrap();
    }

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

    #[test]
    fn running_games_are_read_from_their_launcher_processes() {
        let processes = env::temp_dir().join(format!("manifold-proc-{}", std::process::id()));
        write(
            processes.join("12/cmdline"),
            "reaper\0SteamLaunch\0AppId=620\0--\0game\0",
        );
        write(processes.join("13/cmdline"), "editor\0AppId=999\0");
        // Started 100 s after boot, with a command name that holds a bracket.
        write(
            processes.join("12/stat"),
            "12 (rea) per) S 1 12 12 0 -1 4194560 0 0 0 0 0 0 0 0 20 0 1 0 10000 0 0",
        );
        write(processes.join("uptime"), "400.50 1000.00");

        assert_eq!(
            running(&processes),
            BTreeMap::from([("620".to_string(), Some(300))])
        );
        fs::remove_dir_all(&processes).unwrap();
    }

    #[test]
    fn contacts_are_the_cached_people_other_than_the_account_itself() {
        let root = env::temp_dir().join(format!("manifold-people-{}", std::process::id()));
        write(
            root.join("userdata/7/config/localconfig.vdf"),
            "\"UserLocalConfigStore\" { \"friends\" { \"PersonaName\" \"me\" \
             \"7\" { \"name\" \"Me\" } \"8\" { \"name\" \"Other\" } } }",
        );

        let contacts = read_contacts(&root);

        assert_eq!(contacts.len(), 1);
        assert_eq!(contacts[0].name, "Other");
        assert_eq!(contacts[0].id, (ID_BASE + 8).to_string());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_followed_game_or_group_is_cached_beside_friends_and_is_not_one() {
        let root = env::temp_dir().join(format!("manifold-follows-{}", std::process::id()));
        // 103582791471086789 is a community page's id: type 7 in the 64-bit form.
        write(
            root.join("userdata/7/config/localconfig.vdf"),
            "\"UserLocalConfigStore\" { \"friends\" { \"7\" { \"name\" \"Me\" } \
             \"8\" { \"name\" \"Pal\" } \
             \"103582791471086789\" { \"name\" \"Some Game\" } } }",
        );

        let names: Vec<_> = read_contacts(&root)
            .into_iter()
            .map(|contact| contact.name)
            .collect();

        assert_eq!(names, ["Pal"]);
        fs::remove_dir_all(&root).unwrap();
    }

    /// The catalog on the machine's own Steam: counts and timings only, never
    /// a name. `cargo test --release -p manifold-integrator-steam real_library -- --ignored --nocapture`
    #[test]
    #[ignore = "reads the real library"]
    fn real_library_catalog_counts_and_cost() {
        let integrator = SteamIntegrator::from_environment();
        let Some(root) = integrator.root.as_deref() else {
            return;
        };
        let started = std::time::Instant::now();
        let installed = read_games(root).len();
        let listed = started.elapsed();
        let started = std::time::Instant::now();
        let catalog = read_catalog(root, &read_collections(root));
        let cost = started.elapsed();
        println!(
            "installed={installed} ({}us)  catalog: uninstalled={} genres_for={} collections={} ({}us)  with_art={}",
            listed.as_micros(),
            catalog.uninstalled.len(),
            catalog.genres.len(),
            catalog.collections.len(),
            cost.as_micros(),
            catalog
                .uninstalled
                .iter()
                .filter(|game| game.art.is_some())
                .count(),
        );
        let time = |what: &str, work: &mut dyn FnMut()| {
            let started = std::time::Instant::now();
            work();
            println!("  {what}: {}us", started.elapsed().as_micros());
        };
        let wanted: BTreeSet<u32> = history(root)
            .keys()
            .filter_map(|id| id.parse().ok())
            .collect();
        time("history (localconfig)", &mut || {
            history(root);
        });
        time("collections", &mut || {
            read_collections(root);
        });
        time("appinfo (250 wanted)", &mut || {
            appinfo::read(&root.join("appcache/appinfo.vdf"), &wanted);
        });
        time("art x2 for 250 ids", &mut || {
            for id in &wanted {
                art(root, &id.to_string(), ART);
                art(root, &id.to_string(), COVER);
            }
        });
        println!(
            "collection sizes: {:?}",
            catalog
                .collections
                .iter()
                .map(|c| c.ids.len())
                .collect::<Vec<_>>()
        );
    }
}
