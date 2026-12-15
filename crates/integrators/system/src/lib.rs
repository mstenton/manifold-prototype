//! Live readings of this machine: processor, memory, load, network and
//! temperature, from `/proc` and `/sys`. The operating system is not an
//! external program (§5.1), but a reading that changes is live state, and
//! live state is an Integrator's (§6.2).
//!
//! Nothing runs until a card with a bound value is on screen: the first lease
//! starts one sampling thread, and it ends when the last lease is released
//! (§6.2). Each sample is turned into display-ready strings (§10.5), so no
//! other role learns what a reading means.

mod dynamic;
mod format;
mod sample;

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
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
/// These are the same on every machine; what there is one of per thing the
/// machine has (each sensor, fan, GPU, disk, interface and battery) is named
/// `system.<kind>/<which>` and found by `SystemIntegrator::at`.
pub const CPU: &str = "system.cpu";
pub const MEMORY: &str = "system.memory";
pub const SWAP: &str = "system.swap";
pub const LOAD: &str = "system.load";
pub const NETWORK: &str = "system.network";
pub use dynamic::FREQUENCY;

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

pub struct SystemIntegrator {
    shared: Arc<Shared>,
    sender: Mutex<Option<Sender<IntegratorEvent>>>,
    /// Where `proc/` and `sys/` are.
    root: PathBuf,
    /// Everything this serves, found once: Core asks on every lease change,
    /// and a sysfs walk is not something to repeat for that.
    names: Vec<SubscriptionName>,
}

impl SystemIntegrator {
    pub fn new() -> Self {
        Self::at(Path::new("/"))
    }

    /// An Integrator for the machine whose `proc/` and `sys/` are under
    /// `root`: `/`, except under test. What it has is looked at here, once.
    pub fn at(root: &Path) -> Self {
        let fixed = [CPU, MEMORY, SWAP, LOAD, NETWORK].map(String::from);
        let names = fixed
            .into_iter()
            .chain(dynamic::discover(&root.join("sys")))
            .map(SubscriptionName)
            .collect();
        Self {
            shared: Arc::default(),
            sender: Mutex::default(),
            root: root.to_path_buf(),
            names,
        }
    }
}

impl Default for SystemIntegrator {
    fn default() -> Self {
        Self::new()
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
        self.names.clone()
    }

    /// A thing that was plugged in after this started is served as soon as it
    /// is there: the names above are what was found at the start, and are only
    /// what Core is told when it loads.
    fn serves_subscription(&self, name: &SubscriptionName) -> bool {
        self.names.contains(name) || dynamic::serves(&self.root.join("sys"), name)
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
        let root = self.root.clone();
        thread::spawn(move || sampling(&shared, &sender, root));
    }

    fn release_lease(&self, lease: &Lease) {
        self.shared.leases.lock().unwrap().remove(lease);
    }
}

/// Reads and reports until no lease is held.
fn sampling(shared: &Shared, sender: &Sender<IntegratorEvent>, root: PathBuf) {
    let mut sampler = Sampler::at(root);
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
        // Each subscription is read once however many leases hold it: a graph
        // keeps its history as it is read, and two cards on one reading
        // would otherwise draw it twice as fast.
        let subscriptions: BTreeSet<&SubscriptionName> =
            leases.iter().map(|lease| &lease.subscription).collect();
        let readings: Vec<_> = subscriptions
            .into_iter()
            .map(|name| (name, fields(&name.0, &mut sampler)))
            .collect();
        for lease in &leases {
            let Some((_, said)) = readings
                .iter()
                .find(|(name, _)| **name == lease.subscription)
            else {
                continue;
            };
            for (field, value) in said {
                let event = IntegratorEvent::BindValue(BindValue {
                    lease: lease.clone(),
                    field: field.to_string(),
                    value: value.clone(),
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

#[cfg(test)]
mod baseline {
    use super::*;
    use std::{hint::black_box, time::Instant};

    #[test]
    #[ignore = "release sampling benchmark on the local machine"]
    fn tick_cost() {
        let names = SystemIntegrator::new().subscriptions();
        for count in [1, 10, 40] {
            let active: BTreeSet<_> = names.iter().cycle().take(count).collect();
            let mut sampler = Sampler::new();
            let mut times = Vec::new();
            for _ in 0..101 {
                let start = Instant::now();
                sampler.read();
                for name in &active {
                    black_box(fields(&name.0, &mut sampler));
                }
                times.push(start.elapsed());
            }
            times.sort();
            eprintln!(
                "{count} leases, {} sources, median {:?}, p95 {:?}",
                active.len(),
                times[50],
                times[95]
            );
        }
    }
}
