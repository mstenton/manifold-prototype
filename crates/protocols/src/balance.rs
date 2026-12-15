//! Two independently selected subjects, each retaining its own linear base.
use super::*;
use serde::{Deserialize, Serialize};

pub const BALANCE_LIST: &str = "balance-list";
pub const BALANCE_COMMAND: &str = "balance-command";
pub const BALANCE_WRITE: &str = "balance-write";
pub const BALANCE_CHANGED: &str = "balance.changed";
pub const UNITY: u32 = 1_000_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BalanceBase {
    pub gain: u32,
    pub channels: Vec<AudioChannel>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BalanceRecord {
    pub keys: [String; 2],
    pub bases: [BalanceBase; 2],
    pub position: i32,
    pub revision: u64,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BalanceTarget {
    pub name: String,
    pub keys: [String; 2],
    pub live: Option<[LiveObject; 2]>,
    pub revision: u64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BalanceCommand {
    Capture,
    Position(i32),
    Adjust(i32),
    Base(usize, u32),
    Restore,
    Forget,
    /// Declare the pair and capture both bases in one step. The target names
    /// the pair; it has no live identity and no record yet.
    Declare,
}
pub struct BalanceRequest {
    pub target: BalanceTarget,
    pub command: BalanceCommand,
}
pub struct BalanceView {
    pub name: String,
    pub saved: Option<BalanceRecord>,
    pub target: Option<BalanceTarget>,
    pub status: String,
    pub levels: Option<[u32; 2]>,
    /// The left and right devices' names, once the pair resolves.
    pub names: Option<[String; 2]>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BalanceWrite {
    pub live: [LiveObject; 2],
    pub record: BalanceRecord,
}
impl BalanceRecord {
    pub fn desired(&self) -> Option<[u32; 2]> {
        if self.position.unsigned_abs() > FULL_LEVEL
            || self.keys[0] == self.keys[1]
            || self.bases.iter().any(|b| {
                b.gain > UNITY
                    || !(1..=64).contains(&b.channels.len())
                    || b.channels.iter().map(|c| c.ratio).max() != Some(UNITY)
            })
        {
            return None;
        }
        Some([0, 1].map(|i| {
            let cut = if i == 0 {
                self.position.max(0)
            } else {
                (-self.position).max(0)
            } as u32;
            ((u64::from(self.bases[i].gain) * u64::from(FULL_LEVEL - cut)
                + u64::from(FULL_LEVEL) / 2)
                / u64::from(FULL_LEVEL)) as u32
        }))
    }
}

impl AudioGraph {
    pub fn balance_pair(&self, keys: &[String; 2]) -> Result<[&AudioNode; 2], &'static str> {
        let find = |s: &String| {
            let (kind, key) = s.split_once(':').ok_or("Invalid key")?;
            let class = match kind {
                "input" => NodeClass::Input,
                "output" => NodeClass::Output,
                "playback" => NodeClass::Playback,
                "capture" => NodeClass::Capture,
                _ => return Err("Unsupported target"),
            };
            let mut found = self.nodes.iter().filter(|n| {
                n.class == class
                    && match class {
                        NodeClass::Input | NodeClass::Output => n.target.key.0 == key,
                        _ => n
                            .application_id
                            .as_ref()
                            .is_some_and(|app| format!("{app}/{}", n.target.key.0) == key),
                    }
            });
            let node = found.next().ok_or("Missing target")?;
            if found.next().is_some() {
                return Err("Ambiguous target");
            }
            if !node.capabilities.write_level || node.channels.is_empty() || node.gain.is_none() {
                return Err("Writable channel map required");
            }
            Ok(node)
        };
        let pair = [find(&keys[0])?, find(&keys[1])?];
        if pair[0].target.live == pair[1].target.live {
            return Err("Overlapping targets");
        }
        Ok(pair)
    }
}
impl BalanceWrite {
    pub fn validate<'a>(&self, graph: &'a AudioGraph) -> Result<[&'a AudioNode; 2], &'static str> {
        self.record.desired().ok_or("Invalid base or position")?;
        let pair = graph.balance_pair(&self.record.keys)?;
        for (i, n) in pair.iter().enumerate() {
            if n.target.live != self.live[i] {
                return Err("Target replaced");
            }
            if n.channels
                .iter()
                .map(|c| c.position)
                .ne(self.record.bases[i].channels.iter().map(|c| c.position))
            {
                return Err("Channel map changed");
            }
        }
        Ok(pair)
    }
    pub fn matches(&self, graph: &AudioGraph) -> bool {
        let Ok(nodes) = self.validate(graph) else {
            return false;
        };
        let Some(gains) = self.record.desired() else {
            return false;
        };
        nodes.iter().enumerate().all(|(i, n)| {
            n.gain.is_some_and(|g| g.abs_diff(gains[i]) <= 1)
                && (gains[i] == 0
                    || n.channels
                        .iter()
                        .zip(&self.record.bases[i].channels)
                        .all(|(a, b)| a.ratio.abs_diff(b.ratio) <= 2))
        })
    }
}
