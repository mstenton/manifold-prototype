use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex, mpsc::Sender},
    thread,
    time::Duration,
};

use manifold_integrator::Integrator;
use manifold_vocab::{
    BindValue, IntegratorEvent, InvocationRequest, Lease, LeaseElement, Outcome, RequestKind,
    SubscriptionName, Unavailable,
};

pub struct CounterIntegrator {
    leases: Arc<Mutex<BTreeSet<Lease>>>,
    sender: Mutex<Option<Sender<IntegratorEvent>>>,
}

impl CounterIntegrator {
    pub fn new() -> Self {
        Self {
            leases: Arc::new(Mutex::new(BTreeSet::new())),
            sender: Mutex::new(None),
        }
    }
}

impl Default for CounterIntegrator {
    fn default() -> Self {
        Self::new()
    }
}

impl Integrator for CounterIntegrator {
    fn serves(&self) -> Vec<RequestKind> {
        Vec::new()
    }

    fn invoke(&self, _: &InvocationRequest) -> Result<Outcome, Unavailable> {
        Err(Unavailable::NotApplicable)
    }

    fn subscriptions(&self) -> Vec<SubscriptionName> {
        vec![SubscriptionName("system.counter".to_string())]
    }

    fn set_event_sender(&self, sender: Sender<IntegratorEvent>) {
        *self.sender.lock().unwrap() = Some(sender);
    }

    fn grant_lease(&self, lease: &Lease) {
        if !self.leases.lock().unwrap().insert(lease.clone()) {
            return;
        }
        let Some(sender) = self.sender.lock().unwrap().clone() else {
            return;
        };
        let lease = lease.clone();
        let leases = Arc::clone(&self.leases);
        thread::spawn(move || {
            for value in 0_u64.. {
                if !leases.lock().unwrap().contains(&lease) {
                    break;
                }
                let event = match &lease.element {
                    LeaseElement::Section(_) | LeaseElement::SelectionView => {
                        IntegratorEvent::Invalidate(lease.clone())
                    }
                    LeaseElement::Card(_) | LeaseElement::ContextPanel => {
                        IntegratorEvent::BindValue(BindValue {
                            lease: lease.clone(),
                            field: "count".to_string(),
                            value: Ok(value.to_string()),
                        })
                    }
                };
                if sender.send(event).is_err() {
                    break;
                }
                thread::sleep(Duration::from_secs(1));
            }
        });
    }

    fn release_lease(&self, lease: &Lease) {
        self.leases.lock().unwrap().remove(lease);
    }
}
