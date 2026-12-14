//! The lines the two ends say to each other. A line is one JSON value; a line
//! over `LIMIT` is not read, and ends the conversation.

use std::io::{BufRead, Read, Write};

use manifold_vocab::{PremiseFailure, Unavailable};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::Op;

/// The most a line may be. A pipe a confined process writes to is still input
/// from something that may be compromised, so it is bounded like the socket's.
pub const LIMIT: u64 = 8 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
pub enum Failure {
    NotRelevant,
    Unavailable,
}

impl From<PremiseFailure> for Failure {
    fn from(value: PremiseFailure) -> Self {
        match value {
            PremiseFailure::NotRelevant => Self::NotRelevant,
            PremiseFailure::Unavailable => Self::Unavailable,
        }
    }
}

impl From<Failure> for PremiseFailure {
    fn from(value: Failure) -> Self {
        match value {
            Failure::NotRelevant => Self::NotRelevant,
            Failure::Unavailable => Self::Unavailable,
        }
    }
}

/// `Outcome` without its `'static` strings, which cannot be read back.
#[derive(Serialize, Deserialize)]
pub enum OutcomeWire {
    Succeeded,
    SubjectGone,
    NeedsSecret { purpose: String, secret: String },
    ShownIn(Vec<String>),
    Copy(String),
    OpenUrl(String),
}

#[derive(Serialize, Deserialize)]
pub enum ToWorker {
    Call {
        id: u64,
        op: Op,
        kind: String,
        failure: Option<Failure>,
        payload: serde_json::Value,
    },
    /// The session's environment, for a worker that asked for it: the bytes of
    /// each name and value, or none to go back to its own.
    Environment(Option<Vec<(Vec<u8>, Vec<u8>)>>),
    /// Somebody wants to hear about this subscription.
    Grant(String),
    Watch {
        name: String,
        generation: u64,
    },
    Release(String),
}

#[derive(Serialize, Deserialize)]
pub enum FromWorker {
    /// First, and once: what this Integrator serves.
    Hello {
        serves: Vec<String>,
        probes: Vec<String>,
        subscriptions: Vec<String>,
        #[serde(default)]
        generations: bool,
    },
    Reply {
        id: u64,
        result: Result<serde_json::Value, Unavailable>,
    },
    /// Everyone holding a lease on this subscription should look again.
    Announce(String),
    Value {
        name: String,
        generation: u64,
        field: String,
        value: Result<String, Unavailable>,
    },
}

pub fn write<T: Serialize>(to: &mut impl Write, message: &T) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(message).map_err(std::io::Error::other)?;
    line.push(b'\n');
    to.write_all(&line)?;
    to.flush()
}

/// The next message; `None` at the end of the stream, or for a line that is too
/// long or not a message, since neither can be answered.
pub fn read<T: DeserializeOwned>(from: &mut impl BufRead) -> Option<T> {
    let mut line = Vec::new();
    let n = from
        .by_ref()
        .take(LIMIT)
        .read_until(b'\n', &mut line)
        .ok()?;
    if n == 0 || line.last() != Some(&b'\n') {
        return None;
    }
    serde_json::from_slice(&line).ok()
}
