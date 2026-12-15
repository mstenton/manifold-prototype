//! Places sound can go, each addressed by its own name.
use serde::{Deserialize, Serialize};

pub const AUDIO_SETTINGS: &str = "audio-settings";
pub const SETTINGS_CHANGED: &str = "audio.settings.changed";
pub const AUDIO_GRAPH: &str = "audio-output-list";
pub const AUDIO_COMMAND: &str = "audio-output-command";
pub const OUTPUTS_CHANGED: &str = "audio.outputs.changed";
pub const AUDIO_METER: &str = "audio.meter";
pub const FULL_LEVEL: u32 = 100_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioInventory;
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioSettingsInventory;
impl LiveObject {
    pub fn meter_key(self) -> String {
        format!("{AUDIO_METER}/{}/{}", self.generation, self.serial)
    }
}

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
    SetPreference(bool),
    ResetPreference,
    SavePreference,
    ForgetPreference,
    SetDuckLevel(u32),
    SetLevel(u32),
    SetLeft(u32),
    SetRight(u32),
    StereoBalance(i32),
    StepLevel(i32),
    SetMute(bool),
    ToggleMute,
    MakeDefault,
    MoveTo(LiveObject),
    SetProfile(i32),
    SetPort { index: i32, device: i32 },
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioGroup {
    pub application: String,
    pub serials: Vec<u64>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioRequest {
    pub associated_application: Option<String>,
    pub group: Option<AudioGroup>,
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
    pub stereo_levels: Option<[u32; 2]>,
    pub write_level: bool,
    pub write_mute: bool,
    pub make_default: bool,
    pub movable: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioChannel {
    pub position: u32,
    /// Linear gain relative to the loudest channel, in millionths.
    pub ratio: u32,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioNode {
    /// Digest of the complete supported legacy property tuple, when present.
    #[serde(default)]
    pub binding_digest: Option<String>,
    pub gain: Option<u32>,
    pub cyclic: bool,
    pub channels: Vec<AudioChannel>,
    pub target: AudioTarget,
    pub description: String,
    pub class: NodeClass,
    pub device: Option<LiveObject>,
    pub virtual_node: bool,
    pub running: bool,
    pub monitor: bool,
    pub application: Option<String>,
    pub application_id: Option<String>,
    pub sources: Vec<LiveObject>,
    pub milli_percent: Option<u32>,
    pub muted: Option<bool>,
    pub capabilities: AudioCapabilities,
    pub downstream: Vec<LiveObject>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceChoice {
    pub key: String,
    pub description: String,
    pub index: i32,
    pub port: bool,
    pub device: Option<i32>,
    pub selected: bool,
    pub writable: bool,
}
impl DeviceChoice {
    pub fn command(&self) -> Option<AudioCommand> {
        if !self.writable {
            return None;
        }
        Some(if self.port {
            AudioCommand::SetPort {
                index: self.index,
                device: self.device?,
            }
        } else {
            AudioCommand::SetProfile(self.index)
        })
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioDevice {
    pub choices: Vec<DeviceChoice>,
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
    pub settings: Vec<AudioSetting>,
    pub devices: Vec<AudioDevice>,
    pub nodes: Vec<AudioNode>,
    pub links: Vec<AudioLink>,
    pub configured_input: Option<NodeKey>,
    pub effective_input: Option<NodeKey>,
    pub configured_default: Option<NodeKey>,
    pub effective_default: Option<NodeKey>,
}

/// The independent volume subjects associated with a declared application.
/// A shared virtual bus is eligible only when every stream has the same
/// unambiguous first destination. No names, process IDs or defaults.
impl AudioGraph {
    pub fn volume_targets(&self, application: &str) -> Vec<&AudioNode> {
        if application.is_empty() {
            return vec![];
        }
        let streams = self
            .nodes
            .iter()
            .filter(|n| {
                n.class == NodeClass::Playback
                    && !n.monitor
                    && n.application_id.as_deref() == Some(application)
            })
            .collect::<Vec<_>>();
        let mut targets = vec![];
        if let [stream] = streams.as_slice() {
            targets.push(*stream);
        }
        if let Some(first) = streams.first()
            && let [destination] = first.downstream.as_slice()
            && streams.iter().all(|s| s.downstream == [*destination])
            && let Some(bus) = self.nodes.iter().find(|n| {
                n.target.live == *destination && n.class == NodeClass::Output && n.virtual_node
            })
            && self
                .nodes
                .iter()
                .filter(|n| n.class == NodeClass::Output && n.target.key == bus.target.key)
                .count()
                == 1
        {
            targets.push(bus);
        }
        targets
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioSetting {
    pub target: AudioTarget,
    pub name: String,
    pub description: String,
    pub current: String,
    pub default_value: String,
    pub saved: Option<String>,
    pub writable: bool,
    pub persistent: bool,
    pub boolean: bool,
}

pub const AUDIO_SCENE: &str = "audio-scene-apply";

/// Only absolute, individually included controls. Before values are frozen
/// when the preview is constructed so confirmation cannot erase a later edit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneChange {
    pub target: AudioTarget,
    pub input: bool,
    pub level: Option<(u32, u32)>,
    pub muted: Option<(bool, bool)>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneRequest(pub Vec<SceneChange>);
