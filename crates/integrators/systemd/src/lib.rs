//! Read-only failed-unit counts. Each manager connection exists only while watched (§6.2).
use futures_lite::{StreamExt, future};
use manifold_integrator::Integrator;
use manifold_vocab::{
    BindValue, IntegratorEvent, InvocationRequest, Lease, Outcome, RequestKind, SubscriptionName,
    Unavailable,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex, mpsc::Sender},
    time::Duration,
};
use zbus::{Connection, Proxy};

const USER: &str = "system.failed_user";
const SYSTEM: &str = "system.failed_system";

#[derive(Default)]
struct Targets {
    leases: BTreeSet<Lease>,
    latest: Option<Option<u32>>,
}
struct Watch {
    targets: Arc<Mutex<Targets>>,
    _cancel: async_channel::Sender<()>,
}

#[derive(Default)]
pub struct Managers {
    events: Mutex<Option<Sender<IntegratorEvent>>>,
    watches: Mutex<BTreeMap<SubscriptionName, Watch>>,
}

fn send(events: &Sender<IntegratorEvent>, lease: &Lease, value: Option<u32>) {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let mut sample = match value {
        Some(n) => serde_json::json!({"status":"ok","value":n,"unit":"failed","timestamp":stamp}),
        None => serde_json::json!({"status":"unavailable"}),
    };
    sample["source"] = serde_json::json!(lease.subscription.0);
    for (field, value) in [
        ("text", value.map(|n| format!("{n} failed"))),
        (
            "level",
            value.map(|n| if n == 0 { "good" } else { "warning" }.into()),
        ),
        (
            "history",
            value.map(|n| if n == 0 { "0" } else { "1000" }.into()),
        ),
        ("measure", Some(sample.to_string())),
    ] {
        let _ = events.send(IntegratorEvent::BindValue(BindValue {
            lease: lease.clone(),
            field: field.into(),
            value: value.ok_or(Unavailable::NotRunning),
        }));
    }
}

async fn observe(user: bool, publish: &impl Fn(Option<u32>)) -> zbus::Result<()> {
    let bus = if user {
        Connection::session().await?
    } else {
        Connection::system().await?
    };
    let manager = Proxy::new(
        &bus,
        "org.freedesktop.systemd1",
        "/org/freedesktop/systemd1",
        "org.freedesktop.systemd1.Manager",
    )
    .await?;
    let mut changes = manager
        .receive_property_changed::<u32>("NFailedUnits")
        .await;
    manager.call::<_, _, ()>("Subscribe", &()).await?;
    publish(Some(manager.get_property("NFailedUnits").await?));
    while let Some(change) = changes.next().await {
        publish(Some(change.get().await?));
    }
    Ok(())
}

impl Integrator for Managers {
    fn serves(&self) -> Vec<RequestKind> {
        vec![]
    }
    fn invoke(&self, _: &InvocationRequest) -> Result<Outcome, Unavailable> {
        Err(Unavailable::NotApplicable)
    }
    fn subscriptions(&self) -> Vec<SubscriptionName> {
        [USER, SYSTEM].map(|s| SubscriptionName(s.into())).into()
    }
    fn set_event_sender(&self, s: Sender<IntegratorEvent>) {
        *self.events.lock().unwrap() = Some(s);
    }
    fn grant_lease(&self, lease: &Lease) {
        let Some(events) = self.events.lock().unwrap().clone() else {
            return;
        };
        if !self.serves_subscription(&lease.subscription) {
            return;
        }
        let mut watches = self.watches.lock().unwrap();
        let watch = watches
            .entry(lease.subscription.clone())
            .or_insert_with(|| {
                let (tx, rx) = async_channel::bounded::<()>(1);
                let targets = Arc::new(Mutex::new(Targets::default()));
                let shared = targets.clone();
                let events = events.clone();
                let user = lease.subscription.0 == USER;
                std::thread::spawn(move || {
                    let publish = |value| {
                        let mut targets = shared.lock().unwrap();
                        targets.latest = Some(value);
                        for lease in &targets.leases {
                            send(&events, lease, value);
                        }
                    };
                    async_io::block_on(future::race(
                        async {
                            let _ = rx.recv().await;
                        },
                        async {
                            loop {
                                let _ = observe(user, &publish).await;
                                publish(None);
                                async_io::Timer::after(Duration::from_secs(30)).await;
                            }
                        },
                    ));
                });
                Watch {
                    targets,
                    _cancel: tx,
                }
            });
        let mut targets = watch.targets.lock().unwrap();
        if targets.leases.insert(lease.clone())
            && let Some(value) = targets.latest
        {
            send(&events, lease, value);
        }
    }
    fn release_lease(&self, lease: &Lease) {
        let mut watches = self.watches.lock().unwrap();
        if let Some(watch) = watches.get(&lease.subscription) {
            let mut targets = watch.targets.lock().unwrap();
            targets.leases.remove(lease);
            if targets.leases.is_empty() {
                drop(targets);
                watches.remove(&lease.subscription);
            }
        }
    }
}
