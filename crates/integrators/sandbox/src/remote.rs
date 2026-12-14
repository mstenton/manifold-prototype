//! The host's end: an `Integrator` whose work is done in a worker process.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    io::BufReader,
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex, OnceLock, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{Sender, SyncSender, sync_channel},
    },
    time::Duration,
};

use manifold_integrator::Integrator;
use manifold_vocab::{
    BindValue, IntegratorEvent, InvocationRequest, Lease, Outcome, PendingValues, PremiseRequest,
    RequestKind, SecretPrompt, SourceRequest, SourceResponse, SubscriptionName, Unavailable,
};

use crate::{
    Codec, Op,
    wire::{self, FromWorker, OutcomeWire, ToWorker},
};

/// How long a worker has to say hello, and to answer. An answer that is late is
/// a timeout to the caller: the keystroke path never waits longer (§1.2).
const HELLO_WITHIN: Duration = Duration::from_secs(2);
const MAX_PENDING: usize = 64;
const WRITE_QUEUE: usize = 256;
const ANSWER_WITHIN: Duration = Duration::from_millis(500);
/// Between attempts to start a worker that died, doubling to the longest.
const RETRY_FIRST: Duration = Duration::from_secs(1);
const RETRY_LONGEST: Duration = Duration::from_secs(60);

type Reply = Result<serde_json::Value, Unavailable>;
type Pending = Mutex<HashMap<u64, SyncSender<Reply>>>;
type Spec = dyn Fn() -> Command + Send + Sync;
/// Where a worker's reader finds the `Inner` it reports to. Set once the `Inner`
/// exists, which is after the first worker is already running.
type Home = Arc<OnceLock<Weak<Inner>>>;

struct Hello {
    serves: Vec<String>,
    probes: Vec<String>,
    subscriptions: Vec<String>,
}

/// What one holder of the worker has asked of it: the leases it holds and where
/// it hears events. Outlives any one worker process, and is one per Core, since
/// each Core is told only of its own leases.
#[derive(Default)]
struct Shared {
    leases: Mutex<BTreeSet<Lease>>,
    batch: PendingValues,
    sender: Mutex<Option<Sender<IntegratorEvent>>>,
}

struct Watch {
    generation: u64,
    fields: BTreeMap<String, Result<String, Unavailable>>,
}

/// One worker process.
struct Live {
    to: SyncSender<ToWorker>,
    order: Mutex<()>,
    child: Mutex<Child>,
    pending: Pending,
    watches: Mutex<BTreeMap<String, Watch>>,
    generations: AtomicBool,
    gone: AtomicBool,
    /// Which environment this worker has been given.
    environment_sent: AtomicU64,
}

impl Live {
    fn stop(&self) {
        self.gone.store(true, Ordering::SeqCst);
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
        }
    }

    fn enqueue(&self, message: ToWorker) -> bool {
        if self.gone.load(Ordering::SeqCst) {
            return false;
        }
        if self.to.try_send(message).is_ok() {
            return true;
        }
        // Losing a grant or release would leave two different lease sets.
        // Rebuild from current demand. Never resend queued commands.
        self.stop();
        false
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        // The reader owns another Arc<Live> until it sees EOF.
        if let Ok(live) = self.live.get_mut() {
            live.stop();
        }
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

struct Inner {
    spec: Box<Spec>,
    codecs: Vec<Codec>,
    hello: Hello,
    /// Every holder of this worker. One process serves all the Cores that use
    /// it; each has its own leases and its own channel for events.
    holders: Mutex<Vec<Weak<Shared>>>,
    next: AtomicU64,
    live: Mutex<Arc<Live>>,
    restarting: AtomicBool,
    home: Home,
    /// Whether this worker is given the session's environment, which a worker
    /// that reaches the session (a compositor's socket) needs and one that
    /// reads web pages does not.
    forward_environment: AtomicBool,
}

pub struct Remote {
    inner: Arc<Inner>,
    mine: Arc<Shared>,
}

/// Starts one worker and waits for it to say what it serves. A worker that
/// cannot confine itself says nothing, so that is an error here and not a worker
/// that runs unconfined.
fn spawn(spec: &Spec, home: Home) -> Result<(Arc<Live>, Hello), String> {
    let mut child = spec()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| format!("start worker: {e}"))?;
    let mut pipe = child.stdin.take().ok_or("worker has no input")?;
    let mut from = BufReader::new(child.stdout.take().ok_or("worker has no output")?);
    let (to, writes) = sync_channel(WRITE_QUEUE);
    let live = Arc::new(Live {
        to,
        order: Mutex::default(),
        child: Mutex::new(child),
        pending: Mutex::new(HashMap::new()),
        watches: Mutex::default(),
        generations: AtomicBool::new(false),
        gone: AtomicBool::new(false),
        environment_sent: AtomicU64::new(u64::MAX),
    });

    // A blocked write must not consume the caller's entire timeout before
    // it even gets to wait for a reply. This is the sole owner of stdin.
    let worker = Arc::downgrade(&live);
    std::thread::spawn(move || {
        for message in writes {
            let Some(live) = worker.upgrade() else { break };
            if live.gone.load(Ordering::SeqCst) {
                break;
            }
            if let ToWorker::Call { id, .. } = &message
                && !live.pending.lock().unwrap().contains_key(id)
            {
                continue;
            }
            if wire::write(&mut pipe, &message).is_err() {
                live.stop();
                break;
            }
        }
    });
    let (hello_in, hello_out) = sync_channel(1);
    let reading = Arc::clone(&live);
    std::thread::spawn(move || {
        match wire::read::<FromWorker>(&mut from) {
            Some(FromWorker::Hello {
                serves,
                probes,
                subscriptions,
                generations,
            }) => {
                reading.generations.store(generations, Ordering::SeqCst);
                let _ = hello_in.send(Hello {
                    serves,
                    probes,
                    subscriptions,
                });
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
                FromWorker::Value {
                    name,
                    generation,
                    field,
                    value,
                } => {
                    if let Some(inner) = home.get().and_then(Weak::upgrade) {
                        inner.value(&reading, &name, generation, field, value);
                    }
                }
                FromWorker::Announce(name) => {
                    if let Some(inner) = home.get().and_then(Weak::upgrade) {
                        announce_to_all(&inner, &name);
                    }
                }
                FromWorker::Hello { .. } => break,
            }
        }
        reading.gone.store(true, Ordering::SeqCst);
        // Whoever is waiting is told now, not after their timeout.
        if let Ok(mut pending) = reading.pending.lock() {
            pending.clear();
        }
        if let Some(inner) = home.get().and_then(Weak::upgrade) {
            // No stale display during the supervisor backoff.
            inner.disconnected(&reading);
            Inner::restart(&inner);
        }
    });
    match hello_out.recv_timeout(HELLO_WITHIN) {
        Ok(hello) => Ok((live, hello)),
        Err(_) => {
            live.stop();
            Err("the worker did not start (it could not be confined?)".into())
        }
    }
}

impl Inner {
    /// Starts a new worker in the background, until one runs. Callers have
    /// already been told `Failed`; this must not make them wait.
    fn restart(this: &Arc<Self>) {
        if this.restarting.swap(true, Ordering::SeqCst) {
            return;
        }
        let weak = Arc::downgrade(this);
        std::thread::spawn(move || {
            let mut wait = RETRY_FIRST;
            loop {
                std::thread::sleep(wait);
                let Some(inner) = weak.upgrade() else { return };
                match spawn(inner.spec.as_ref(), Arc::clone(&inner.home)) {
                    Ok((live, _)) => {
                        // It has to hear what is wanted again, and everyone
                        // holding it has to look again: what it knew is gone.
                        if let Ok(mut slot) = inner.live.lock() {
                            *slot = live;
                        }
                        inner.reconcile();
                        let held = inner.held_subscriptions();
                        inner.restarting.store(false, Ordering::SeqCst);
                        // EOF during re-grant could precede clearing restarting.
                        if inner.live.lock().unwrap().gone.load(Ordering::SeqCst) {
                            Inner::restart(&inner);
                            return;
                        }
                        for name in &held {
                            announce_to_all(&inner, name);
                        }
                        return;
                    }
                    Err(error) => {
                        eprintln!("manifold: worker restart failed: {error}");
                        wait = (wait * 2).min(RETRY_LONGEST);
                    }
                }
            }
        });
    }

    /// Serialize changes in pipe order. Snapshot the current demand *after*
    /// taking the order lock. Only the writer thread waits on transport.
    fn reconcile(&self) {
        let live = self.live.lock().unwrap().clone();
        let _order = live.order.lock().unwrap();
        let held = self.held_subscriptions();
        let mut messages = Vec::new();
        {
            let mut watches = live.watches.lock().unwrap();
            watches.retain(|name, _| {
                if held.contains(name) {
                    return true;
                }
                messages.push(ToWorker::Release(name.clone()));
                false
            });
            for name in held {
                if watches.contains_key(&name) {
                    continue;
                }
                let generation = self.next.fetch_add(1, Ordering::SeqCst);
                watches.insert(
                    name.clone(),
                    Watch {
                        generation,
                        fields: BTreeMap::new(),
                    },
                );
                messages.push(if live.generations.load(Ordering::SeqCst) {
                    ToWorker::Watch { name, generation }
                } else {
                    ToWorker::Grant(name)
                });
            }
        }
        for message in messages {
            if !live.enqueue(message) {
                break;
            }
        }
    }

    fn value(
        &self,
        live: &Live,
        name: &str,
        generation: u64,
        field: String,
        value: Result<String, Unavailable>,
    ) {
        // A compromised worker cannot grow the cache by inventing fields.
        if field.len() > 128 || value.as_ref().is_ok_and(|s| s.len() > 4096) {
            return;
        }
        let mut watches = live.watches.lock().unwrap();
        let Some(watch) = watches.get_mut(name) else {
            return;
        };
        if generation != watch.generation
            || watch.fields.get(&field) == Some(&value)
            || (watch.fields.len() >= 32 && !watch.fields.contains_key(&field))
        {
            return;
        }
        watch.fields.insert(field.clone(), value.clone());
        for holder in self.holders() {
            holder.deliver(name, &field, &value, None);
        }
    }

    fn disconnected(&self, live: &Live) {
        let mut watches = live.watches.lock().unwrap();
        for (name, watch) in watches.iter_mut() {
            for (field, value) in &mut watch.fields {
                *value = Err(Unavailable::Failed);
                for holder in self.holders() {
                    holder.deliver(name, field, value, None);
                }
            }
        }
    }

    fn call(
        &self,
        op: Op,
        kind: &RequestKind,
        failure: Option<wire::Failure>,
        payload: serde_json::Value,
    ) -> Reply {
        let live = self.live.lock().map_err(|_| Unavailable::Failed)?.clone();
        if live.gone.load(Ordering::SeqCst) {
            return Err(Unavailable::Failed);
        }
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (answer, waiting) = sync_channel(1);
        {
            let mut pending = live.pending.lock().map_err(|_| Unavailable::Failed)?;
            if pending.len() >= MAX_PENDING {
                return Err(Unavailable::Failed);
            }
            pending.insert(id, answer);
        }
        let sent = {
            let _order = live.order.lock().unwrap();
            self.send_environment(&live);
            live.enqueue(ToWorker::Call {
                id,
                op,
                kind: kind.0.clone(),
                failure,
                payload,
            })
        };
        let result = if sent {
            waiting.recv_timeout(ANSWER_WITHIN).map_err(|e| match e {
                std::sync::mpsc::RecvTimeoutError::Timeout => Unavailable::TimedOut,
                std::sync::mpsc::RecvTimeoutError::Disconnected => Unavailable::Failed,
            })
        } else {
            Err(Unavailable::Failed)
        };
        if let Ok(mut pending) = live.pending.lock() {
            pending.remove(&id);
        }
        result?
    }

    /// Gives the worker the session's environment if it has not had this one. The
    /// check is a counter, so a call that finds nothing changed costs nothing.
    fn send_environment(&self, live: &Live) {
        if !self.forward_environment.load(Ordering::SeqCst) {
            return;
        }
        use manifold_integrator::environment;
        use std::os::unix::ffi::OsStringExt;
        let generation = environment::generation();
        if live.environment_sent.swap(generation, Ordering::SeqCst) == generation {
            return;
        }
        let variables = environment::snapshot().map(|all| {
            all.into_iter()
                .map(|(k, v)| (k.into_vec(), v.into_vec()))
                .collect()
        });
        live.enqueue(ToWorker::Environment(variables));
    }

    /// The holders still there, dropping those that are not.
    fn holders(&self) -> Vec<Arc<Shared>> {
        let Ok(mut holders) = self.holders.lock() else {
            return Vec::new();
        };
        holders.retain(|holder| holder.strong_count() > 0);
        holders.iter().filter_map(Weak::upgrade).collect()
    }

    /// The subscriptions any holder has a lease on.
    fn held_subscriptions(&self) -> BTreeSet<String> {
        self.holders()
            .iter()
            .filter_map(|holder| holder.leases.lock().ok())
            .flat_map(|leases| {
                leases
                    .iter()
                    .map(|lease| lease.subscription.0.clone())
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    fn codec(&self, op: Op, kind: &RequestKind) -> Result<&Codec, Unavailable> {
        self.codecs
            .iter()
            .find(|codec| codec.op == op && codec.kind == kind.0)
            .ok_or(Unavailable::Failed)
    }
}

impl Remote {
    /// Starts the worker `spec` builds, and starts it again when it dies. `spec`
    /// gives the worker's own program and environment; this takes its pipes.
    pub fn start(
        spec: impl Fn() -> Command + Send + Sync + 'static,
        codecs: Vec<Codec>,
    ) -> Result<Self, String> {
        let home = Home::default();
        let (live, hello) = spawn(&spec, Arc::clone(&home))?;
        let mine = Arc::new(Shared::default());
        let inner = Arc::new(Inner {
            spec: Box::new(spec),
            codecs,
            hello,
            holders: Mutex::new(vec![Arc::downgrade(&mine)]),
            next: AtomicU64::new(0),
            live: Mutex::new(live),
            restarting: AtomicBool::new(false),
            home: Arc::clone(&home),
            forward_environment: AtomicBool::new(false),
        });
        let _ = home.set(Arc::downgrade(&inner));
        if inner.live.lock().unwrap().gone.load(Ordering::SeqCst) {
            Inner::restart(&inner);
        }
        Ok(Self { inner, mine })
    }

    /// Another holder of this same worker process: its own leases and its own
    /// events, none of the cost of starting one. One worker serves every Core
    /// that asks, which is what a daemon with a Core per kind of session needs;
    /// a worker per Core is a process (and a confinement, and a handshake) each.
    pub fn another(&self) -> Self {
        let mine = Arc::new(Shared::default());
        if let Ok(mut holders) = self.inner.holders.lock() {
            holders.push(Arc::downgrade(&mine));
        }
        Self {
            inner: Arc::clone(&self.inner),
            mine,
        }
    }

    /// Gives the worker the session's environment (`environment::set`) before
    /// each call that follows a change to it. For a worker that has to find
    /// the user's session: the compositor's socket, the display.
    pub fn forwarding_the_session_environment(self) -> Self {
        self.inner.forward_environment.store(true, Ordering::SeqCst);
        self
    }
}

impl Drop for Remote {
    /// A holder that goes (its Core was rebuilt) lets go of what only it held, so
    /// the worker is not left producing for no one.
    fn drop(&mut self) {
        let leases = std::mem::take(&mut *self.mine.leases.lock().unwrap());
        if !leases.is_empty() {
            for lease in leases {
                self.mine.batch.forget(&lease);
            }
            self.inner.reconcile();
        }
    }
}

impl Shared {
    fn deliver(
        &self,
        name: &str,
        field: &str,
        value: &Result<String, Unavailable>,
        only: Option<&Lease>,
    ) {
        let leases = self.leases.lock().unwrap();
        let sender = self.sender.lock().unwrap();
        let Some(sender) = sender.as_ref() else {
            return;
        };
        for lease in leases
            .iter()
            .filter(|l| l.subscription.0 == name && only.is_none_or(|wanted| wanted == *l))
        {
            self.batch.publish(
                sender,
                BindValue {
                    lease: lease.clone(),
                    field: field.into(),
                    value: value.clone(),
                },
            );
        }
    }
}

fn announce_to_all(inner: &Inner, name: &str) {
    for holder in inner.holders() {
        announce(&holder, name);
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

/// `SecretPrompt` holds `&'static str`, which a string read off a pipe is not.
/// A worker's prompts are few and fixed, so each distinct one is kept once, and
/// a worker that invents more than this many is lying about what it is.
fn interned(text: String) -> Option<&'static str> {
    static KEPT: Mutex<BTreeMap<String, &'static str>> = Mutex::new(BTreeMap::new());
    let mut kept = KEPT.lock().ok()?;
    if let Some(known) = kept.get(&text) {
        return Some(known);
    }
    if kept.len() >= 64 || text.len() > 200 {
        return None;
    }
    let leaked: &'static str = Box::leak(text.clone().into_boxed_str());
    kept.insert(text, leaked);
    Some(leaked)
}

impl Integrator for Remote {
    fn serves(&self) -> Vec<RequestKind> {
        self.inner
            .hello
            .serves
            .iter()
            .cloned()
            .map(RequestKind)
            .collect()
    }

    fn invoke(&self, request: &InvocationRequest) -> Result<Outcome, Unavailable> {
        let codec = self.inner.codec(Op::Invoke, &request.kind)?;
        let payload =
            (codec.encode_request)(request.payload.as_ref()).ok_or(Unavailable::Failed)?;
        let value = self.inner.call(Op::Invoke, &request.kind, None, payload)?;
        match serde_json::from_value::<OutcomeWire>(value).map_err(|_| Unavailable::Failed)? {
            OutcomeWire::Succeeded => Ok(Outcome::Succeeded),
            OutcomeWire::SubjectGone => Ok(Outcome::SubjectGone),
            OutcomeWire::ShownIn(applications) => Ok(Outcome::ShownIn(applications)),
            OutcomeWire::Copy(text) => Ok(Outcome::Copy(text)),
            OutcomeWire::OpenUrl(url) => Ok(Outcome::OpenUrl(url)),
            OutcomeWire::NeedsSecret { purpose, secret } => {
                Ok(Outcome::NeedsSecret(SecretPrompt {
                    purpose: interned(purpose).ok_or(Unavailable::Failed)?,
                    secret: interned(secret).ok_or(Unavailable::Failed)?,
                }))
            }
        }
    }

    fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        let codec = self.inner.codec(Op::Source, &request.kind)?;
        let payload =
            (codec.encode_request)(request.payload.as_ref()).ok_or(Unavailable::Failed)?;
        let value = self.inner.call(Op::Source, &request.kind, None, payload)?;
        Ok(SourceResponse {
            payload: (codec.decode_response)(value).ok_or(Unavailable::Failed)?,
        })
    }

    fn probes(&self) -> Vec<RequestKind> {
        self.inner
            .hello
            .probes
            .iter()
            .cloned()
            .map(RequestKind)
            .collect()
    }

    fn probe(&self, request: &PremiseRequest) -> Result<bool, Unavailable> {
        let codec = self.inner.codec(Op::Probe, &request.kind)?;
        let payload =
            (codec.encode_request)(request.payload.as_ref()).ok_or(Unavailable::Failed)?;
        let value = self.inner.call(
            Op::Probe,
            &request.kind,
            Some(request.failure.into()),
            payload,
        )?;
        value.as_bool().ok_or(Unavailable::Failed)
    }

    fn probe_freshness(&self, kind: RequestKind) -> Duration {
        self.inner
            .codec(Op::Probe, &kind)
            .map_or(Duration::ZERO, |codec| codec.freshness)
    }

    fn subscriptions(&self) -> Vec<SubscriptionName> {
        self.inner
            .hello
            .subscriptions
            .iter()
            .cloned()
            .map(SubscriptionName)
            .collect()
    }

    fn set_event_sender(&self, sender: Sender<IntegratorEvent>) {
        if let Ok(mut slot) = self.mine.sender.lock() {
            *slot = Some(sender);
        }
    }

    fn grant_lease(&self, lease: &Lease) {
        if !self.mine.leases.lock().unwrap().insert(lease.clone()) {
            return;
        }
        // A later holder gets the current state without a second backend tap.
        let live = self.inner.live.lock().unwrap().clone();
        if let Some(watch) = live.watches.lock().unwrap().get(&lease.subscription.0) {
            for (field, value) in &watch.fields {
                self.mine
                    .deliver(&lease.subscription.0, field, value, Some(lease));
            }
        }
        self.inner.reconcile();
    }

    fn release_lease(&self, lease: &Lease) {
        if self.mine.leases.lock().unwrap().remove(lease) {
            self.mine.batch.forget(lease);
            self.inner.reconcile();
        }
    }
}
