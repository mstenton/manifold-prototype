//! Media players running now, each addressed by its own name: what one is
//! doing, and telling that one and no other to do something else.

/// Answered with `Vec<Player>`.
pub struct PlayerListRequest;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Player {
    /// What names this player until it goes. A command says it back.
    pub id: String,
    /// What it calls itself.
    pub name: String,
    pub playing: bool,
    pub title: String,
    pub artist: String,
    pub can_next: bool,
    pub can_previous: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerCommand {
    PlayPause,
    Next,
    Previous,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerCommandRequest {
    pub id: String,
    pub command: PlayerCommand,
}
