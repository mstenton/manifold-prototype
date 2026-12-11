//! Games, in domain terms (§4.2).

use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy)]
pub struct GameListRequest;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Game {
    /// Which library this came from, and its name for it. Together they name
    /// the game; neither means anything outside the Integrator that wrote them.
    pub source: String,
    pub id: String,
    pub name: String,
    pub directory: PathBuf,
    /// The link that starts it, as a shortcut elsewhere would write it.
    pub launch_link: Option<String>,
    /// A wide picture, where one is already on disk.
    pub art: Option<PathBuf>,
    /// An upright picture, likewise.
    pub cover: Option<PathBuf>,
    /// On disk and playable. A game that is only owned is listed by the
    /// catalog, never by the plain list.
    pub installed: bool,
    pub running: bool,
    pub size_bytes: Option<u64>,
    /// Seconds since the epoch.
    pub last_played: Option<i64>,
    pub playtime_minutes: Option<u64>,
    /// When the running session began, in seconds since the epoch. Only for a
    /// game that is running, and only when the library can tell.
    pub running_since: Option<i64>,
}

/// What a library knows beyond what is installed: games owned and not
/// installed, what kind each game is, and the groups a person has made. Asked
/// for only when something needs it, since it costs more than the list.
#[derive(Debug, Clone, Copy)]
pub struct GameCatalogRequest;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameCatalog {
    /// Owned and not installed, leaving out any the person has hidden.
    pub uninstalled: Vec<Game>,
    /// The genres of each game, installed or not, by id.
    pub genres: BTreeMap<String, Vec<String>>,
    pub collections: Vec<GameCollection>,
}

/// The person's groups of games and the library's own favourites. Cheap, and
/// asked for on the home screen, which the catalog is not.
#[derive(Debug, Clone, Copy)]
pub struct GameCollectionsRequest;

/// A group of games a person made, or a library's own, like favourites.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameCollection {
    pub name: String,
    /// The library's own starred group, which has a place of its own.
    pub favourite: bool,
    /// Game ids, as `Game::id`.
    pub ids: Vec<String>,
}

/// Whether the library's own client is running, which decides whether a
/// request that needs it will start it first.
#[derive(Debug, Clone, Copy)]
pub struct GameClientRequest;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameClient {
    /// What the library's client is called, as a person says it.
    pub name: String,
    pub running: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallGameRequest {
    pub source: String,
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchGameRequest {
    pub source: String,
    pub id: String,
}

/// A page about the game, shown by whatever holds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GamePage {
    Library,
    Store,
    Community,
    News,
    Properties,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShowGameRequest {
    pub source: String,
    pub id: String,
    pub page: GamePage,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UninstallGameRequest {
    pub source: String,
    pub id: String,
}

/// A part of a game library's own client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GamePlace {
    Store,
    Library,
    Downloads,
    Chat,
    Community,
    Screenshots,
    Settings,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenGamePlaceRequest {
    pub place: GamePlace,
}

#[derive(Debug, Clone, Copy)]
pub struct ContactListRequest;

/// Someone known to a game library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contact {
    pub source: String,
    pub id: String,
    pub name: String,
    pub picture: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContactOperation {
    Message,
    Profile,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactRequest {
    pub source: String,
    pub id: String,
    pub operation: ContactOperation,
}
