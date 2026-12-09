//! Installed games, in domain terms (§4.2).

use std::path::PathBuf;

#[derive(Debug, Clone, Copy)]
pub struct GameListRequest;

#[derive(Debug, Clone, PartialEq, Eq)]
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
    pub running: bool,
    pub size_bytes: Option<u64>,
    /// Seconds since the epoch.
    pub last_played: Option<i64>,
    pub playtime_minutes: Option<u64>,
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
