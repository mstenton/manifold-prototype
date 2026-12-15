//! The worker's end: confine, say what is served, answer.

use std::{
    collections::BTreeMap,
    io::BufReader,
    sync::{Arc, Mutex, mpsc},
};

use manifold_integrator::Integrator;
use manifold_vocab::{
    BindValue, IntegratorEvent, InvocationRequest, Lease, LeaseElement, Outcome, RequestKind,
    SectionId, SourceRequest, SubscriptionName, Unavailable,
};

use crate::{
    Codec, Manifest, Op, confine,
    wire::{self, FromWorker, OutcomeWire, ToWorker},
};

/// Runs `integrator` as a worker on standard input and output until the host
/// closes them. Anything that needs the filesystem as it is (making a directory)
/// is done by the caller before this, which is the last thing the worker does
/// unconfined.
///
/// Returns an error, and answers nothing, if the process cannot be confined.
pub fn serve(
    integrator: Box<dyn Integrator>,
    codecs: Vec<Codec>,
    manifest: &Manifest,
) -> Result<(), String> {
    confine(manifest)?;
    run(integrator, codecs)
}

/// File readers perform discovery only after the read-only sandbox is active.
pub fn serve_reader(
    open: impl FnOnce() -> Box<dyn Integrator>,
    read: Vec<std::path::PathBuf>,
) -> Result<(), String> {
    crate::confine::restrict(
        &Manifest {
            read,
            ..Default::default()
        },
        false,
    )?;
    run(open(), vec![])
}

fn run(integrator: Box<dyn Integrator>, codecs: Vec<Codec>) -> Result<(), String> {
    let out = Arc::new(Mutex::new(std::io::stdout()));
    let say = {
        let out = Arc::clone(&out);
        move |message: &FromWorker| {
            if let Ok(mut out) = out.lock() {
                let _ = wire::write(&mut *out, message);
            }
        }
    };

    // Events the Integrator raises are for leases it was given; it is given one
    // for each subscription asked about, and says which when it announces.
    let (events, raised) = mpsc::channel();
    integrator.set_event_sender(events);
    {
        let say = say.clone();
        std::thread::spawn(move || {
            let send_value = |bound: BindValue| {
                // A generation is echoed only from the lease that produced it.
                if let LeaseElement::Section(id) = bound.lease.element
                    && let Ok(generation) = id.0.parse()
                {
                    say(&FromWorker::Value {
                        name: bound.lease.subscription.0,
                        generation,
                        field: bound.field,
                        value: bound.value,
                    });
                }
            };
            for event in raised {
                match event {
                    IntegratorEvent::Invalidate(lease) => {
                        say(&FromWorker::Announce(lease.subscription.0))
                    }
                    IntegratorEvent::BindValue(value) => send_value(value),
                    IntegratorEvent::Latest(batch) => batch.drain().for_each(&send_value),
                }
            }
        });
    }

    say(&FromWorker::Hello {
        generations: true,
        serves: integrator.serves().into_iter().map(|kind| kind.0).collect(),
        probes: integrator.probes().into_iter().map(|kind| kind.0).collect(),
        subscriptions: integrator
            .subscriptions()
            .into_iter()
            .map(|name| name.0)
            .collect(),
    });

    let mut watches = BTreeMap::new();
    let lease_of = |name: String| Lease {
        element: LeaseElement::SelectionView,
        subscription: SubscriptionName(name),
    };
    let codecs: BTreeMap<(Op, &str), &Codec> = codecs.iter().map(|c| ((c.op, c.kind), c)).collect();
    let mut stdin = BufReader::new(std::io::stdin());
    while let Some(message) = wire::read::<ToWorker>(&mut stdin) {
        match message {
            ToWorker::Environment(variables) => {
                use std::os::unix::ffi::OsStringExt;
                manifold_integrator::environment::set(variables.map(|all| {
                    all.into_iter()
                        .map(|(k, v)| {
                            (
                                std::ffi::OsString::from_vec(k),
                                std::ffi::OsString::from_vec(v),
                            )
                        })
                        .collect()
                }));
            }
            ToWorker::Grant(name) => integrator.grant_lease(&lease_of(name)),
            ToWorker::Watch { name, generation } => {
                let lease = Lease {
                    element: LeaseElement::Section(SectionId(generation.to_string())),
                    subscription: SubscriptionName(name.clone()),
                };
                integrator.grant_lease(&lease);
                watches.insert(name, lease);
            }
            ToWorker::Release(name) => {
                let lease = watches.remove(&name).unwrap_or_else(|| lease_of(name));
                integrator.release_lease(&lease);
            }
            ToWorker::Call {
                id,
                op,
                kind,
                failure,
                payload,
            } => {
                let result = match codecs.get(&(op, kind.as_str())) {
                    Some(codec) => answer(integrator.as_ref(), codec, kind, failure, payload),
                    None => Err(Unavailable::Failed),
                };
                say(&FromWorker::Reply { id, result });
            }
        }
    }
    Ok(())
}

fn answer(
    integrator: &dyn Integrator,
    codec: &Codec,
    kind: String,
    failure: Option<wire::Failure>,
    payload: serde_json::Value,
) -> Result<serde_json::Value, Unavailable> {
    let kind = RequestKind(kind);
    match codec.op {
        Op::Source => {
            let payload = (codec.decode_request)(payload).ok_or(Unavailable::Failed)?;
            let response = integrator.source(&SourceRequest { kind, payload })?;
            (codec.encode_response)(response.payload.as_ref()).ok_or(Unavailable::Failed)
        }
        Op::Invoke => {
            let payload = (codec.decode_request)(payload).ok_or(Unavailable::Failed)?;
            let outcome = integrator.invoke(&InvocationRequest { kind, payload })?;
            let wire = match outcome {
                Outcome::Succeeded => OutcomeWire::Succeeded,
                Outcome::SubjectGone => OutcomeWire::SubjectGone,
                Outcome::NeedsSecret(prompt) => OutcomeWire::NeedsSecret {
                    purpose: prompt.purpose.to_string(),
                    secret: prompt.secret.to_string(),
                },
                Outcome::ShownIn(applications) => OutcomeWire::ShownIn(applications),
                Outcome::Copy(text) => OutcomeWire::Copy(text),
                Outcome::OpenUrl(url) => OutcomeWire::OpenUrl(url),
            };
            serde_json::to_value(wire).map_err(|_| Unavailable::Failed)
        }
        Op::Probe => {
            let premise = codec.premise.ok_or(Unavailable::Failed)?;
            let request = premise(kind, failure.ok_or(Unavailable::Failed)?.into(), payload)
                .ok_or(Unavailable::Failed)?;
            let holds = integrator.probe(&request)?;
            Ok(serde_json::Value::Bool(holds))
        }
    }
}
