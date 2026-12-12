//! The host's end: an `Integrator` whose work is done in a worker process.

use std::{
    collections::{BTreeSet, HashMap},
    io::BufReader,
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc::{Sender, SyncSender, sync_channel},
    },
    time::Duration,
};

use manifold_integrator::Integrator;
use manifold_vocab::{
    IntegratorEvent, InvocationRequest, Lease, Outcome, RequestKind, SourceRequest, SourceResponse,
    SubscriptionName, Unavailable,
};

use crate::{
    Codec,
    wire::{self, FromWorker, ToWorker},
};

/// How long a worker has to say hello, and to answer. An answer that is late is
/// a timeout to the caller: the keystroke path never waits longer (§1.2).
const HELLO_WITHIN: Duration = Duration::from_secs(2);
const ANSWER_WITHIN: Duration = Duration::from_millis(500);

type Pending = Mutex<HashMap<u64, SyncSender<Result<serde_json::Value, Unavailable>>>>;

#[derive(Default)]
struct Shared {
    pending: Pending,
    leases: Mutex<BTreeSet<Lease>>,
    sender: Mutex<Option<Sender<IntegratorEvent>>>,
    /// Set when the worker's output ends: it died or was stopped.
    gone: std::sync::atomic::AtomicBool,
}

pub struct Remote {
    serves: Vec<String>,
    subscriptions: Vec<String>,
    codecs: Vec<Codec>,
    to: Mutex<ChildStdin>,
    next: AtomicU64,
    shared: Arc<Shared>,
    child: Mutex<Child>,
}

impl Remote {
    /// Starts `command` as a worker. It must be built by the caller with the
    /// worker's own program and environment; this takes its pipes.
    pub fn start(mut command: Command, codecs: Vec<Codec>) -> Result<Self, String> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| format!("start worker: {e}"))?;
        let to = child.stdin.take().ok_or("worker has no input")?;
        let mut from = BufReader::new(child.stdout.take().ok_or("worker has no output")?);
        let shared = Arc::new(Shared::default());

        // The hello is read here, on the way in, so that a worker that cannot
        // confine itself (and so says nothing) is an error now.
        let (hello_in, hello_out) = sync_channel(1);
        let reading = Arc::clone(&shared);
        std::thread::spawn(move || {
            match wire::read::<FromWorker>(&mut from) {
                Some(FromWorker::Hello {
                    serves,
                    subscriptions,
                }) => {
                    let _ = hello_in.send((serves, subscriptions));
                }
                _ => {
                    reading.gone.store(true, Ordering::SeqCst);
                    return;
                }
            }
            while let Some(message) = wire::read::<FromWorker>(&mut from) {
                match message {
                    FromWorker::Reply { id, result } => {
                        if let Ok(mut pending) = reading.pending.lock()
                            && let Some(waiting) = pending.remove(&id)
                        {
                            let _ = waiting.send(result);
                        }
                    }
                    FromWorker::Announce(name) => announce(&reading, &name),
                    FromWorker::Hello { .. } => break,
                }
            }
            reading.gone.store(true, Ordering::SeqCst);
        });
        let (serves, subscriptions) = match hello_out.recv_timeout(HELLO_WITHIN) {
            Ok(hello) => hello,
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("the worker did not start (it could not be confined?)".into());
            }
        };
        Ok(Self {
            serves,
            subscriptions,
            codecs,
            to: Mutex::new(to),
            next: AtomicU64::new(1),
            shared,
            child: Mutex::new(child),
        })
    }

    fn say(&self, message: &ToWorker) -> bool {
        self.to
            .lock()
            .is_ok_and(|mut to| wire::write(&mut *to, message).is_ok())
    }
}

fn announce(shared: &Shared, name: &str) {
    let (Ok(leases), Ok(sender)) = (shared.leases.lock(), shared.sender.lock()) else {
        return;
    };
    if let Some(sender) = sender.as_ref() {
        for lease in leases.iter().filter(|lease| lease.subscription.0 == name) {
            let _ = sender.send(IntegratorEvent::Invalidate(lease.clone()));
        }
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        // Closing its input is how it is told to finish; killing is for one
        // that does not.
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Integrator for Remote {
    fn serves(&self) -> Vec<RequestKind> {
        self.serves.iter().cloned().map(RequestKind).collect()
    }

    fn invoke(&self, _: &InvocationRequest) -> Result<Outcome, Unavailable> {
        Err(Unavailable::NotApplicable)
    }

    fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        if self.shared.gone.load(Ordering::SeqCst) {
            return Err(Unavailable::Failed);
        }
        let codec = self
            .codecs
            .iter()
            .find(|codec| codec.kind == request.kind.0)
            .ok_or(Unavailable::Failed)?;
        let payload = (codec.encode)(request.payload.as_ref()).ok_or(Unavailable::Failed)?;
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (answer, waiting) = sync_channel(1);
        self.shared
            .pending
            .lock()
            .map_err(|_| Unavailable::Failed)?
            .insert(id, answer);
        let sent = self.say(&ToWorker::Call {
            id,
            kind: request.kind.0.clone(),
            payload,
        });
        let result = if sent {
            waiting
                .recv_timeout(ANSWER_WITHIN)
                .map_err(|_| Unavailable::TimedOut)
        } else {
            Err(Unavailable::Failed)
        };
        if let Ok(mut pending) = self.shared.pending.lock() {
            pending.remove(&id);
        }
        let value = result??;
        Ok(SourceResponse {
            payload: (codec.decode)(value).ok_or(Unavailable::Failed)?,
        })
    }

    fn subscriptions(&self) -> Vec<SubscriptionName> {
        self.subscriptions
            .iter()
            .cloned()
            .map(SubscriptionName)
            .collect()
    }

    fn set_event_sender(&self, sender: Sender<IntegratorEvent>) {
        if let Ok(mut slot) = self.shared.sender.lock() {
            *slot = Some(sender);
        }
    }

    fn grant_lease(&self, lease: &Lease) {
        // The worker holds one lease for each subscription, so it is told when
        // the first is wanted and when the last is let go; two cards on one
        // subscription are not two leases there.
        let first = self.shared.leases.lock().is_ok_and(|mut leases| {
            let first = !leases.iter().any(|l| l.subscription == lease.subscription);
            leases.insert(lease.clone());
            first
        });
        if first {
            self.say(&ToWorker::Grant(lease.subscription.0.clone()));
        }
    }

    fn release_lease(&self, lease: &Lease) {
        let last = self.shared.leases.lock().is_ok_and(|mut leases| {
            leases.remove(lease);
            !leases.iter().any(|l| l.subscription == lease.subscription)
        });
        if last {
            self.say(&ToWorker::Release(lease.subscription.0.clone()));
        }
    }
}
