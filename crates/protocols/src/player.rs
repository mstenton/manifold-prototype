//! Media players running now, each addressed by its own name: what one is
//! doing, and telling that one and no other to do something else.

/// Answered with `Vec<Player>`.
pub struct PlayerListRequest;

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Player {
    pub desktop: String,
    pub album: String,
    pub artwork: Option<std::path::PathBuf>,
    pub art_url: String,
    pub position_us: Option<u64>,
    pub duration_us: Option<u64>,
    pub rate_milli: u32,
    pub volume: Option<u32>,
    pub last_started: bool,
    /// What names this player until it goes. A command says it back.
    pub id: String,
    /// Session-only incarnation. Never a persistent selector.
    pub owner: String,
    /// What it calls itself.
    pub name: String,
    pub playing: bool,
    pub title: String,
    pub artist: String,
    pub can_play_pause: bool,
    pub can_next: bool,
    pub can_previous: bool,
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerCommand {
    PlayPause,
    Next,
    Previous,
    AdjustVolume(i32),
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PlayerCommandRequest {
    pub id: String,
    /// Session-only incarnation. Never a persistent selector.
    pub owner: String,
    pub command: PlayerCommand,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct PlayerAssociation {
    pub id: String,
    pub owner: String,
    pub desktop: String,
}
impl PlayerAssociation {
    pub fn holds(&self, players: &[Player]) -> bool {
        let mut matching = players
            .iter()
            .filter(|p| !self.desktop.is_empty() && p.desktop == self.desktop);
        matching
            .next()
            .is_some_and(|p| p.id == self.id && p.owner == self.owner)
            && matching.next().is_none()
    }
}
