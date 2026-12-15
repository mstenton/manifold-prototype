//! Daemon-side handle. A global search for players must not even start the
//! output worker. Each Core holds its own leases on one supervised process.
mod balance;
use manifold_integrator::Integrator;
use manifold_integrator_sandbox::{Codec, SharedWorker, Worker};
use manifold_protocols::{
    AUDIO_COMMAND, AUDIO_GRAPH, AUDIO_SCENE, AUDIO_SETTINGS, AudioGraph, AudioInventory,
    AudioRequest, AudioSettingsInventory, OUTPUTS_CHANGED, SETTINGS_CHANGED, SceneRequest,
};
use manifold_protocols::{
    BALANCE_CHANGED, BALANCE_COMMAND, BALANCE_LIST, BALANCE_WRITE, BalanceRequest, BalanceWrite,
};
use manifold_vocab::{
    IntegratorEvent, InvocationRequest, Lease, Outcome, RequestKind, SourceRequest, SourceResponse,
    SubscriptionName, Unavailable,
};
use std::sync::{OnceLock, mpsc::Sender};

#[derive(Default)]
pub struct Outputs {
    pairs: balance::Pairs,
    holder: std::sync::Arc<balance::Holder>,
    remote: OnceLock<Box<dyn Integrator>>,
    events: OnceLock<Sender<IntegratorEvent>>,
}

pub fn codecs() -> Vec<Codec> {
    vec![
        Codec::new::<AudioInventory, AudioGraph>(AUDIO_GRAPH),
        Codec::new::<AudioSettingsInventory, AudioGraph>(AUDIO_SETTINGS),
        Codec::invoke::<AudioRequest>(AUDIO_COMMAND),
        Codec::invoke::<BalanceWrite>(BALANCE_WRITE),
        Codec::invoke::<SceneRequest>(AUDIO_SCENE),
    ]
}

impl Outputs {
    pub fn with_pairs(pairs: balance::Pairs) -> Self {
        Self {
            pairs,
            ..Self::default()
        }
    }
    fn worker(&self) -> &dyn Integrator {
        static ONE: SharedWorker = SharedWorker::new();
        self.remote
            .get_or_init(|| {
                let remote = ONE.integrator(Worker {
                    binary: "manifold-pipewire-worker",
                    codecs: codecs(),
                    allowed: vec![],
                    kinds: &[
                        AUDIO_GRAPH,
                        AUDIO_SETTINGS,
                        AUDIO_COMMAND,
                        AUDIO_SCENE,
                        BALANCE_WRITE,
                    ],
                    subscriptions: &[OUTPUTS_CHANGED, SETTINGS_CHANGED],
                    session_environment: false,
                    credential_file: None,
                });
                if let Some(events) = self.events.get() {
                    remote.set_event_sender(events.clone());
                }
                remote
            })
            .as_ref()
    }
}

impl Integrator for Outputs {
    fn serves(&self) -> Vec<RequestKind> {
        [
            AUDIO_GRAPH,
            AUDIO_SETTINGS,
            AUDIO_COMMAND,
            AUDIO_SCENE,
            BALANCE_LIST,
            BALANCE_COMMAND,
        ]
        .map(|name| RequestKind(name.into()))
        .into()
    }
    fn serves_subscription(&self, name: &SubscriptionName) -> bool {
        name.0 == BALANCE_CHANGED
            || name.0 == OUTPUTS_CHANGED
            || name.0 == SETTINGS_CHANGED
            || meter_target(name).is_some()
    }
    fn subscriptions(&self) -> Vec<SubscriptionName> {
        vec![
            SubscriptionName(BALANCE_CHANGED.into()),
            SubscriptionName(OUTPUTS_CHANGED.into()),
            SubscriptionName(SETTINGS_CHANGED.into()),
        ]
    }
    fn set_event_sender(&self, sender: Sender<IntegratorEvent>) {
        if let Some(remote) = self.remote.get() {
            remote.set_event_sender(sender.clone())
        }
        let _ = self.events.set(sender);
    }
    fn grant_lease(&self, lease: &Lease) {
        if lease.subscription.0 == BALANCE_CHANGED {
            if let Some(tx) = self.events.get() {
                self.holder.grant(lease, tx)
            }
            return;
        }
        self.worker().grant_lease(lease)
    }
    fn release_lease(&self, lease: &Lease) {
        if lease.subscription.0 == BALANCE_CHANGED {
            self.holder.release();
            return;
        }
        if let Some(remote) = self.remote.get() {
            remote.release_lease(lease)
        }
    }
    fn source(&self, r: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        if r.kind.0 == BALANCE_LIST {
            return balance::list(self);
        }
        self.worker().source(r)
    }
    fn invoke(&self, r: &InvocationRequest) -> Result<Outcome, Unavailable> {
        if r.kind.0 == BALANCE_COMMAND {
            return balance::invoke(
                self,
                r.payload
                    .downcast_ref::<BalanceRequest>()
                    .ok_or(Unavailable::NotApplicable)?,
            );
        }
        self.worker().invoke(r)
    }
}

pub fn meter_target(name: &SubscriptionName) -> Option<manifold_protocols::LiveObject> {
    if name.family() != manifold_protocols::AUDIO_METER {
        return None;
    }
    let mut parts = name.members();
    let live = manifold_protocols::LiveObject {
        generation: parts.next()?.parse().ok()?,
        serial: parts.next()?.parse().ok()?,
    };
    (name.0 == live.meter_key()).then_some(live)
}
