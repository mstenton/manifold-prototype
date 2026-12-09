//! The sampler runs while a card holds a lease and not otherwise (§6.2).

use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

use manifold_integrator::Integrator;
use manifold_integrator_system::{CPU, MEMORY, SystemIntegrator};
use manifold_vocab::{
    BindValue, CardKey, IntegratorEvent, ItemId, Lease, LeaseElement, SubscriptionName,
};

fn lease(name: &str, subscription: &str) -> Lease {
    Lease {
        element: LeaseElement::Card(CardKey::Item(ItemId::from_str(name))),
        subscription: SubscriptionName(subscription.to_string()),
    }
}

/// Every bound value that arrives in the next `window`, however many.
fn values(events: &mpsc::Receiver<IntegratorEvent>, window: Duration) -> Vec<BindValue> {
    let until = Instant::now() + window;
    let mut found = Vec::new();
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        if let Ok(IntegratorEvent::BindValue(value)) = events.recv_timeout(left) {
            found.push(value);
        }
    }
    found
}

#[test]
fn a_held_lease_gets_live_readings_and_a_released_one_stops() {
    let integrator = SystemIntegrator::new();
    let (sender, events) = mpsc::channel();
    integrator.set_event_sender(sender);

    let memory = lease("memory", MEMORY);
    integrator.grant_lease(&memory);
    // The first reading comes within a second of the grant.
    let first = events
        .recv_timeout(Duration::from_secs(3))
        .expect("a reading arrives");
    let IntegratorEvent::BindValue(first) = first else {
        panic!("a bound value, not an invalidation");
    };
    assert_eq!(first.lease, memory);
    assert!(
        first.value.as_ref().is_ok(),
        "memory can always be read: {first:?}"
    );

    // A second lease on the same sampler is served too.
    let cpu = lease("cpu", CPU);
    integrator.grant_lease(&cpu);
    let seen = values(&events, Duration::from_millis(1500));
    assert!(
        seen.iter()
            .any(|value| value.lease == cpu && value.field == "text")
    );

    // Released, nothing more is sent once what was in flight is drained.
    integrator.release_lease(&memory);
    integrator.release_lease(&cpu);
    let _ = values(&events, Duration::from_millis(1200));
    assert!(values(&events, Duration::from_millis(1200)).is_empty());
}

#[test]
fn a_lease_granted_after_the_sampler_stopped_starts_it_again() {
    let integrator = SystemIntegrator::new();
    let (sender, events) = mpsc::channel();
    integrator.set_event_sender(sender);

    let load = lease("load", "system.load");
    integrator.grant_lease(&load);
    assert!(events.recv_timeout(Duration::from_secs(3)).is_ok());
    integrator.release_lease(&load);
    let _ = values(&events, Duration::from_millis(1200));

    integrator.grant_lease(&load);
    assert!(events.recv_timeout(Duration::from_secs(3)).is_ok());
}
