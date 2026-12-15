//! An Integrator that runs in its own confined process (§4, §5.1, §15).
//!
//! The Integrators are the one role that touches the outside world, so they are
//! the role worth confining. This crate is the two ends of that:
//!
//! - [`Remote`] is an `Integrator` Core can hold like any other. It starts a
//!   worker process, restarts it if it dies, and each call is a line over a pipe.
//! - [`serve`] is what the worker runs: it confines the process, then answers.
//!
//! What crosses is JSON, so a payload that crosses must be a type with a
//! [`Codec`]: the erased `dyn Any` boxes of the in-process role cannot leave the
//! process.

mod absent;
mod confine;
mod hosted;
mod proxy;
mod remote;
mod wire;
mod worker;

use std::{any::Any, time::Duration};

use manifold_vocab::{PremiseFailure, PremiseRequest, RequestKind};
use serde::{Serialize, de::DeserializeOwned};

pub use absent::Absent;
pub use confine::{Manifest, confine};
pub use hosted::{CREDENTIAL_FILE_VARIABLE, SharedWorker, Worker, credential_file};
pub use proxy::{Allowed, PROXY_VARIABLE, Proxy, proxy_port};
pub use remote::Remote;
pub use worker::{serve, serve_reader};

type Erased = Box<dyn Any + Send + Sync>;
type Json = serde_json::Value;
type Premise = fn(RequestKind, PremiseFailure, Json) -> Option<PremiseRequest>;

/// Which call a codec is for. A kind is served by one operation, but the same
/// name may be one thing to `source` and another to `invoke`.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub enum Op {
    Source,
    Invoke,
    Probe,
}

/// How one request kind and its answer become JSON and back, on both ends. The
/// only place a concrete type is named on either side of the pipe, so a kind that
/// has no codec cannot be asked of a worker at all.
pub struct Codec {
    pub op: Op,
    pub kind: &'static str,
    /// Host: the erased request out of a Core request, as JSON.
    encode_request: fn(&(dyn Any + Send + Sync)) -> Option<Json>,
    /// Host: the answer's JSON as the erased value the caller downcasts. Used
    /// for `source` only; the others have fixed answer types.
    decode_response: fn(Json) -> Option<Erased>,
    /// Worker: the request's JSON as the erased value the Integrator downcasts.
    decode_request: fn(Json) -> Option<Erased>,
    /// Worker: the answer as JSON.
    encode_response: fn(&(dyn Any + Send + Sync)) -> Option<Json>,
    /// Worker: how a probe's premise is rebuilt (the cache key needs the type).
    premise: Option<Premise>,
    /// How long a probe's answer may be reused.
    pub freshness: Duration,
}

fn enc<T: Any + Serialize>(value: &(dyn Any + Send + Sync)) -> Option<Json> {
    serde_json::to_value(value.downcast_ref::<T>()?).ok()
}

fn dec<T: Any + Send + Sync + DeserializeOwned>(value: Json) -> Option<Erased> {
    Some(Box::new(serde_json::from_value::<T>(value).ok()?))
}

fn never(_: Json) -> Option<Erased> {
    None
}

fn nothing(_: &(dyn Any + Send + Sync)) -> Option<Json> {
    None
}

impl Codec {
    /// `source`: a request type and the answer type.
    pub fn new<Req, Resp>(kind: &'static str) -> Self
    where
        Req: Any + Send + Sync + Serialize + DeserializeOwned,
        Resp: Any + Send + Sync + Serialize + DeserializeOwned,
    {
        Self {
            op: Op::Source,
            kind,
            encode_request: enc::<Req>,
            decode_response: dec::<Resp>,
            decode_request: dec::<Req>,
            encode_response: enc::<Resp>,
            premise: None,
            freshness: Duration::ZERO,
        }
    }

    /// `invoke`: only a request type; the answer is an `Outcome`.
    pub fn invoke<Req>(kind: &'static str) -> Self
    where
        Req: Any + Send + Sync + Serialize + DeserializeOwned,
    {
        Self {
            op: Op::Invoke,
            kind,
            encode_request: enc::<Req>,
            decode_response: never,
            decode_request: dec::<Req>,
            encode_response: nothing,
            premise: None,
            freshness: Duration::ZERO,
        }
    }

    /// `probe`: a premise type, answered true or false.
    pub fn probe<Req>(kind: &'static str, freshness: Duration) -> Self
    where
        Req: Any + Send + Sync + Serialize + DeserializeOwned + Clone + Ord,
    {
        fn premise<Req>(
            kind: RequestKind,
            failure: PremiseFailure,
            value: Json,
        ) -> Option<PremiseRequest>
        where
            Req: Any + Send + Sync + DeserializeOwned + Clone + Ord,
        {
            Some(PremiseRequest::new(
                kind,
                failure,
                serde_json::from_value::<Req>(value).ok()?,
            ))
        }
        Self {
            op: Op::Probe,
            kind,
            encode_request: enc::<Req>,
            decode_response: never,
            decode_request: dec::<Req>,
            encode_response: nothing,
            premise: Some(premise::<Req>),
            freshness,
        }
    }
}
