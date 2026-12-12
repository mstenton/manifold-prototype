//! The worker's end: confine, say what is served, answer.

use std::{
    collections::BTreeMap,
    io::{BufReader, Write},
    sync::{Arc, Mutex, mpsc},
};

use manifold_integrator::Integrator;
use manifold_vocab::{
    IntegratorEvent, Lease, LeaseElement, RequestKind, SourceRequest, SubscriptionName, Unavailable,
};

use crate::{
    Codec, Manifest, confine,
    wire::{self, FromWorker, ToWorker},
};

/// Runs `integrator` as a worker on standard input and output until the host
/// closes them. The Integrator is built by the caller before this, which is the
/// last thing the worker does unconfined; `before` runs then too, for what
/// needs the filesystem as it is (making a directory).
///
/// Returns an error, and answers nothing, if the process cannot be confined.
pub fn serve(
    integrator: Box<dyn Integrator>,
    codecs: Vec<Codec>,
    manifest: &Manifest,
) -> Result<(), String> {
    confine(manifest)?;
    let out = Arc::new(Mutex::new(std::io::stdout()));
    let say = {
        let out = Arc::clone(&out);
        move |message: &FromWorker| {
            if let Ok(mut out) = out.lock() {
                let _ = wire::write(&mut *out, message);
            }
        }
    };

    // Events the Integrator raises are for leases it was given; it was given one
    // for each subscription asked about, and says which when it announces.
    let (events, raised) = mpsc::channel();
    integrator.set_event_sender(events);
    {
        let say = say.clone();
        std::thread::spawn(move || {
            for event in raised {
                if let IntegratorEvent::Invalidate(lease) = event {
                    say(&FromWorker::Announce(lease.subscription.0));
                }
            }
        });
    }

    say(&FromWorker::Hello {
        serves: integrator.serves().into_iter().map(|kind| kind.0).collect(),
        subscriptions: integrator
            .subscriptions()
            .into_iter()
            .map(|name| name.0)
            .collect(),
    });

    let lease_of = |name: String| Lease {
        element: LeaseElement::SelectionView,
        subscription: SubscriptionName(name),
    };
    let codecs: BTreeMap<&str, &Codec> = codecs.iter().map(|c| (c.kind, c)).collect();
    let mut stdin = BufReader::new(std::io::stdin());
    while let Some(message) = wire::read::<ToWorker>(&mut stdin) {
        match message {
            ToWorker::Grant(name) => integrator.grant_lease(&lease_of(name)),
            ToWorker::Release(name) => integrator.release_lease(&lease_of(name)),
            ToWorker::Call { id, kind, payload } => {
                let result = codecs
                    .get(kind.as_str())
                    .and_then(|codec| (codec.decode_request)(payload).map(|r| (codec, r)))
                    .ok_or(Unavailable::Failed)
                    .and_then(|(codec, payload)| {
                        let response = integrator.source(&SourceRequest {
                            kind: RequestKind(kind.clone()),
                            payload,
                        })?;
                        (codec.encode_response)(response.payload.as_ref())
                            .ok_or(Unavailable::Failed)
                    });
                say(&FromWorker::Reply { id, result });
            }
        }
    }
    let _ = std::io::stdout().flush();
    Ok(())
}
