//! An Integrator that runs in its own confined process (§4, §5.1, §15).
//!
//! The Integrators are the one role that touches the outside world, so they are
//! the role worth confining. This crate is the two ends of that:
//!
//! - [`Remote`] is an `Integrator` Core can hold like any other. It starts a
//!   worker process, and each `source` call is a line over a pipe.
//! - [`serve`] is what the worker runs: it confines the process, then answers.
//!
//! What crosses is JSON, so a payload that crosses must be a type with a
//! [`Codec`]: the erased `dyn Any` boxes of the in-process role cannot leave
//! the process. Only `source` and subscriptions cross so far; an Integrator that
//! needs `invoke` or `probe` gets them when one does.

mod absent;
mod confine;
mod remote;
mod wire;
mod worker;

use std::any::Any;

use serde::{Serialize, de::DeserializeOwned};

pub use absent::Absent;
pub use confine::{Manifest, confine};
pub use remote::Remote;
pub use worker::serve;

/// How one request kind and its answer become JSON and back. The only place a
/// concrete type is named on either side of the pipe, so a kind that has no
/// codec cannot be asked of a worker at all.
pub struct Codec {
    pub kind: &'static str,
    encode: fn(&(dyn Any + Send + Sync)) -> Option<serde_json::Value>,
    decode: fn(serde_json::Value) -> Option<Box<dyn Any + Send + Sync>>,
    // The worker's side of the same kind: JSON in, the typed request out, and
    // the typed answer back to JSON.
    decode_request: fn(serde_json::Value) -> Option<Box<dyn Any + Send + Sync>>,
    encode_response: fn(&(dyn Any + Send + Sync)) -> Option<serde_json::Value>,
}

impl Codec {
    pub fn new<Req, Resp>(kind: &'static str) -> Self
    where
        Req: Any + Send + Sync + Serialize + DeserializeOwned,
        Resp: Any + Send + Sync + Serialize + DeserializeOwned,
    {
        fn enc<T: Any + Serialize>(value: &(dyn Any + Send + Sync)) -> Option<serde_json::Value> {
            serde_json::to_value(value.downcast_ref::<T>()?).ok()
        }
        fn dec<T: Any + Send + Sync + DeserializeOwned>(
            value: serde_json::Value,
        ) -> Option<Box<dyn Any + Send + Sync>> {
            Some(Box::new(serde_json::from_value::<T>(value).ok()?))
        }
        Self {
            kind,
            encode: enc::<Req>,
            decode: dec::<Resp>,
            decode_request: dec::<Req>,
            encode_response: enc::<Resp>,
        }
    }
}
