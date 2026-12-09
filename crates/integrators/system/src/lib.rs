//! Live readings of this machine: processor, memory, load, network and
//! temperature, from `/proc` and `/sys`. The operating system is not an
//! external program (§5.1), but a reading that changes is live state, and
//! live state is an Integrator's (§6.2).
//!
//! Nothing runs until a card with a bound value is on screen: the first lease
//! starts one sampling thread, and it ends when the last lease is released
//! (§6.2). Each sample is turned into display-ready strings (§10.5), so no
//! other role learns what a reading means.

mod format;
mod sample;

use std::{
    collections::BTreeSet,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::Sender,
    },
    thread,
    time::Duration,
};

use manifold_integrator::Integrator;
use manifold_vocab::{
    BindValue, IntegratorEvent, InvocationRequest, Lease, LeaseElement, Outcome, RequestKind,
    SubscriptionName, Unavailable,
};

use sample::{Sampler, fields};

/// The subscriptions this serves, which Providers name in their bound slots.
pub const CPU: &str = "system.cpu";
pub const MEMORY: &str = "system.memory";
pub const LOAD: &str = "system.load";
pub const NETWORK: &str = "system.network";
pub const TEMPERATURE: &str = "system.temperature";

/// Between samples. A launcher is open for seconds, so this is short enough
/// to move a graph while it is looked at.
const TICK: Duration = Duration::from_millis(500);
/// The first sample comes sooner: rates need two readings, and waiting a
/// whole tick would show an empty card.
const FIRST: Duration = Duration::from_millis(200);

#[derive(Default)]
struct Shared {
    leases: Mutex<BTreeSet<Lease>>,
    /// A sampling thread exists, so another must not be started.
    sampling: AtomicBool,
}

#[derive(Default)]
pub struct SystemIntegrator {
    shared: Arc<Shared>,
    sender: Mutex<Option<Sender<IntegratorEvent>>>,
}

impl SystemIntegrator {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Integrator for SystemIntegrator {
    fn serves(&self) -> Vec<RequestKind> {
        Vec::new()
    }

    fn invoke(&self, _: &InvocationRequest) -> Result<Outcome, Unavailable> {
        Err(Unavailable::NotApplicable)
    }

    fn subscriptions(&self) -> Vec<SubscriptionName> {
        [CPU, MEMORY, LOAD, NETWORK, TEMPERATURE]
            .map(|name| SubscriptionName(name.to_string()))
            .into()
    }

    fn set_event_sender(&self, sender: Sender<IntegratorEvent>) {
        *self.sender.lock().unwrap() = Some(sender);
    }

    fn grant_lease(&self, lease: &Lease) {
        // Only a card or panel with a value to bind has any use for a reading.
        if matches!(lease.element, LeaseElement::Section(_)) {
            return;
        }
        self.shared.leases.lock().unwrap().insert(lease.clone());
        let Some(sender) = self.sender.lock().unwrap().clone() else {
            return;
        };
        if self.shared.sampling.swap(true, Ordering::SeqCst) {
            return;
        }
        let shared = Arc::clone(&self.shared);
        thread::spawn(move || sampling(&shared, &sender));
    }

    fn release_lease(&self, lease: &Lease) {
        self.shared.leases.lock().unwrap().remove(lease);
    }
}

/// Reads and reports until no lease is held.
fn sampling(shared: &Shared, sender: &Sender<IntegratorEvent>) {
    let mut sampler = Sampler::new();
    // A baseline for the rates, before the first real reading.
    sampler.read();
    thread::sleep(FIRST);
    loop {
        let leases: Vec<Lease> = shared.leases.lock().unwrap().iter().cloned().collect();
        if leases.is_empty() {
            // Cleared under the lock a grant takes, so a lease granted just
            // now either sees this thread still running or starts another.
            let held = shared.leases.lock().unwrap();
            if held.is_empty() {
                shared.sampling.store(false, Ordering::SeqCst);
                return;
            }
            continue;
        }
        sampler.read();
        for lease in leases {
            for (field, value) in fields(&lease.subscription.0, &mut sampler) {
                let event = IntegratorEvent::BindValue(BindValue {
                    lease: lease.clone(),
                    field: field.to_string(),
                    value,
                });
                if sender.send(event).is_err() {
                    shared.sampling.store(false, Ordering::SeqCst);
                    return;
                }
            }
        }
        thread::sleep(TICK);
    }
}
