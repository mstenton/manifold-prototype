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

use serde::{Deserialize, Serialize};

pub const AUDIO_GRAPH: &str = "audio-output-list";
pub const AUDIO_COMMAND: &str = "audio-output-command";
pub const OUTPUTS_CHANGED: &str = "audio.outputs.changed";
pub const FULL_LEVEL: u32 = 100_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioInventory;

/// A name can survive a reconnect. A live handle never does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeKey(pub String);
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveObject {
    pub generation: u64,
    pub serial: u64,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioTarget {
    pub key: NodeKey,
    pub live: LiveObject,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AudioCommand {
    SetLevel(u32),
    StepLevel(i32),
    SetMute(bool),
    ToggleMute,
    MakeDefault,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioRequest {
    pub target: AudioTarget,
    pub command: AudioCommand,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NodeClass {
    Output,
    Input,
    Playback,
    Capture,
    Processor,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioCapabilities {
    pub write_level: bool,
    pub write_mute: bool,
    pub make_default: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioNode {
    pub target: AudioTarget,
    pub description: String,
    pub class: NodeClass,
    pub device: Option<LiveObject>,
    pub virtual_node: bool,
    pub milli_percent: Option<u32>,
    pub muted: Option<bool>,
    pub capabilities: AudioCapabilities,
    pub downstream: Vec<LiveObject>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioDevice {
    pub live: LiveObject,
    pub description: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioLink {
    pub from: LiveObject,
    pub to: LiveObject,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioGraph {
    pub devices: Vec<AudioDevice>,
    pub nodes: Vec<AudioNode>,
    pub links: Vec<AudioLink>,
    pub configured_default: Option<NodeKey>,
    pub effective_default: Option<NodeKey>,
}
