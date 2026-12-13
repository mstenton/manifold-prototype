//! Places sound can go, each addressed by its own name.

/// Answered with `Vec<AudioOutput>`.
pub struct AudioOutputListRequest;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioOutput {
    /// What names it to whatever controls it. A command says it back.
    pub id: String,
    pub description: String,
    pub default: bool,
    pub muted: bool,
    /// Of full, in hundredths.
    pub volume: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioOutputCommand {
    MakeDefault,
    ToggleMute,
    Louder,
    Quieter,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioOutputRequest {
    pub id: String,
    pub command: AudioOutputCommand,
}
