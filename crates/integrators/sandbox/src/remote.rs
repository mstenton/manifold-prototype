//! The host's end: an `Integrator` whose work is done in a worker process.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    io::BufReader,
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Arc, Mutex, OnceLock, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{Sender, SyncSender, sync_channel},
    },
    time::Duration,
};

use manifold_integrator::Integrator;
use manifold_vocab::{
    IntegratorEvent, InvocationRequest, Lease, Outcome, PremiseRequest, RequestKind, SecretPrompt,
    SourceRequest, SourceResponse, SubscriptionName, Unavailable,
};

use crate::{
    Codec, Op,
    wire::{self, FromWorker, OutcomeWire, ToWorker},
};

/// How long a worker has to say hello, and to answer. An answer that is late is
/// a timeout to the caller: the keystroke path never waits longer (§1.2).
const HELLO_WITHIN: Duration = Duration::from_secs(2);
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
    sender: Mutex<Option<Sender<IntegratorEvent>>>,
}

/// One worker process.
struct Live {
    to: Mutex<ChildStdin>,
    child: Mutex<Child>,
    pending: Pending,
    gone: AtomicBool,
    /// Which environment this worker has been given.
    environment_sent: AtomicU64,
}

impl Drop for Live {
    fn drop(&mut self) {
        // Closing its input is how it is told to finish; killing is for one that
        // does not.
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
    let to = child.stdin.take().ok_or("worker has no input")?;
    let mut from = BufReader::new(child.stdout.take().ok_or("worker has no output")?);
    let live = Arc::new(Live {
        to: Mutex::new(to),
        child: Mutex::new(child),
        pending: Mutex::new(HashMap::new()),
        gone: AtomicBool::new(false),
        environment_sent: AtomicU64::new(u64::MAX),
    });

    let (hello_in, hello_out) = sync_channel(1);
    let reading = Arc::clone(&live);
    std::thread::spawn(move || {
        match wire::read::<FromWorker>(&mut from) {
            Some(FromWorker::Hello {
                serves,
                probes,
                subscriptions,
            }) => {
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
            Inner::restart(&inner);
        }
    });
    match hello_out.recv_timeout(HELLO_WITHIN) {
        Ok(hello) => Ok((live, hello)),
        Err(_) => Err("the worker did not start (it could not be confined?)".into()),
    }
}

impl Inner {
    fn say(live: &Live, message: &ToWorker) -> bool {
        live.to
            .lock()
            .is_ok_and(|mut to| wire::write(&mut *to, message).is_ok())
    }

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
                        let held: BTreeSet<String> = inner.held_subscriptions();
                        for name in &held {
                            Inner::say(&live, &ToWorker::Grant(name.clone()));
                        }
                        if let Ok(mut slot) = inner.live.lock() {
                            *slot = live;
                        }
                        inner.restarting.store(false, Ordering::SeqCst);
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
        self.send_environment(&live);
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (answer, waiting) = sync_channel(1);
        live.pending
            .lock()
            .map_err(|_| Unavailable::Failed)?
            .insert(id, answer);
        let sent = Inner::say(
            &live,
            &ToWorker::Call {
                id,
                op,
                kind: kind.0.clone(),
                failure,
                payload,
            },
        );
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
        Inner::say(live, &ToWorker::Environment(variables));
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
        let mine: BTreeSet<String> = self
            .mine
            .leases
            .lock()
            .map(|leases| leases.iter().map(|l| l.subscription.0.clone()).collect())
            .unwrap_or_default();
        if let Ok(mut leases) = self.mine.leases.lock() {
            leases.clear();
        }
        let still = self.inner.held_subscriptions();
        if let Ok(live) = self.inner.live.lock() {
            for name in mine.difference(&still) {
                Inner::say(&live, &ToWorker::Release(name.clone()));
            }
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
        // The worker holds one lease for each subscription, so it is told when
        // the first is wanted and when the last is let go; two cards on one
        // subscription are not two leases there.
        // Across every holder: the worker keeps one lease per subscription.
        let first = !self
            .inner
            .held_subscriptions()
            .contains(&lease.subscription.0);
        if let Ok(mut leases) = self.mine.leases.lock() {
            leases.insert(lease.clone());
        }
        if first && let Ok(live) = self.inner.live.lock() {
            Inner::say(&live, &ToWorker::Grant(lease.subscription.0.clone()));
        }
    }

    fn release_lease(&self, lease: &Lease) {
        if let Ok(mut leases) = self.mine.leases.lock() {
            leases.remove(lease);
        }
        let last = !self
            .inner
            .held_subscriptions()
            .contains(&lease.subscription.0);
        if last && let Ok(live) = self.inner.live.lock() {
            Inner::say(&live, &ToWorker::Release(lease.subscription.0.clone()));
        }
    }
}
