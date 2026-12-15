//! The daemon's side: one thread owns every Core, and what arrives on sockets
//! reaches it through a channel.
//!
//! Core is single-threaded by design (§9.1) and nothing here changes that: a
//! reader thread per connection only turns bytes into [`Request`]s and sends
//! them in, and a writer thread per connection only sends replies out. The
//! owning thread never waits on a client: one that stops reading fills its own
//! queue and is dropped.

use std::collections::HashMap;
use std::io::BufReader;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, channel, sync_channel};
use std::time::{Duration, Instant};

use manifold_core::{Core, IntentOutcome};
use manifold_vocab::IntegratorEvent;

use crate::{Frame, Hello, Preset, Reply, Request, Role, SessionKey, VERSION, socket, wire};

/// How many replies may wait for a client before it is taken to have stopped
/// reading. A client has one question outstanding at a time, and `Changed` is
/// not queued twice, so a healthy one is never near it.
const OUTBOX: usize = 32;

/// How long a client may take to accept a reply before it is dropped.
const WRITE_TIMEOUT: Duration = Duration::from_secs(2);

/// How long a connection may take to say Hello. It is checked to be this user's
/// before it is listened to at all, so this is for a stuck client, not a hostile one.
const HELLO_TIMEOUT: Duration = Duration::from_secs(5);

/// Where Cores come from. The daemon binary implements it with the wiring; the
/// tests with a Provider of their own, so this crate depends on neither.
pub trait Host {
    fn raster(&self, _path: &std::path::Path) -> Option<Vec<u8>> {
        None
    }
    fn surface(&self, _domain: &str) -> Option<crate::surface::Domain> {
        None
    }

    /// The Core for the session `hello` asks for, built the first time and
    /// kept (until the Host decides what it was built from has changed, when it
    /// is built again; the server takes a new Core's events as it finds one). It is as the last session left it: the server resets it, and a Host
    /// cannot forget to, because that is not its part.
    fn open(&mut self, hello: &Hello) -> Result<&mut Core, String>;

    /// Says in full what `hello` leaves to the host: a session that names no
    /// Providers is the default one, whose Providers are the host's to know (the
    /// config can turn some off). Called first, so everything after sees names.
    fn complete(&mut self, hello: &mut Hello) {
        let _ = hello;
    }

    /// The ways a session can be opened by name (§14).
    fn presets(&self) -> Vec<Preset> {
        Vec::new()
    }

    /// Starts the session on that Core, after the reset: attach it to the
    /// window, commit what `hello.start` names, type any initial query.
    fn begin(&mut self, hello: &Hello);

    /// The Core that session key `key` has, if it has one.
    fn core(&mut self, key: &SessionKey) -> Option<&mut Core>;
}

enum Message {
    Connected(u64, UnixStream, Arc<AtomicUsize>),
    Request(u64, Request),
    Gone(u64),
    /// From the Core that was the `u64`th to be built for that key.
    Event(SessionKey, u64, IntegratorEvent),
}

/// How many Cores each key has had. A replaced Core's backends can still be
/// talking, and a lease is named by what it is on and not by which Core holds
/// it, so what they say would land on the successor.
type Generations = HashMap<SessionKey, u64>;

/// The sending half of one client's connection. Writing is its own thread's
/// work: a client that does not read must not hold up the Core thread, which
/// every other session waits on (§1.2). Dropping this lets that thread send
/// what is queued and then close.
struct Connection {
    stream: UnixStream,
    outbox: SyncSender<Reply>,
    /// A `Changed` is queued and not yet written; another would say the same.
    changed: Arc<AtomicBool>,
    /// The session key once it has said Hello.
    session: Option<SessionKey>,
    surface: Option<crate::surface::Surface>,
    samples: Arc<std::sync::Mutex<Option<serde_json::Value>>>,
    pending: Arc<std::sync::Mutex<std::collections::BTreeSet<(u16, u64)>>>,
}

/// What the Core thread is doing, for the watchdog: a number into `STAGES`,
/// written at each step and read by another thread. Core thread work is meant
/// to take milliseconds; one that does not is a bug, and this says where.
static STAGE: AtomicUsize = AtomicUsize::new(0);
/// Turns of the Core thread's loop, so the watchdog can tell that it is turning.
static TURNS: AtomicU64 = AtomicU64::new(0);
const STAGES: [&str; 9] = [
    "waiting",
    "an event",
    "hello: opening the Core",
    "hello: beginning the session",
    "hello: the first frame",
    "a request",
    "live re-runs",
    "sending",
    "config reload",
];
fn stage(at: usize) {
    STAGE.store(at, Ordering::Relaxed);
}

/// A Core thread that does not come back is not left to eat the machine: after
/// `STALLED` it says where it is (a name from `STAGES`, nothing of what was in
/// it) and the process ends, to be started again by its socket unit. What it
/// held is lost; a daemon that spins without end holds nothing worth keeping.
fn watch_the_core_thread() {
    const CHECK: Duration = Duration::from_millis(500);
    const STALLED: u32 = 20;
    std::thread::spawn(move || {
        let mut last = u64::MAX;
        let mut still = 0;
        loop {
            std::thread::sleep(CHECK);
            let now = TURNS.load(Ordering::Relaxed);
            if now != last {
                last = now;
                still = 0;
                continue;
            }
            still += 1;
            let at = STAGES[STAGE.load(Ordering::Relaxed).min(STAGES.len() - 1)];
            if still == 4 {
                eprintln!("manifold-daemon: the Core thread has been in `{at}` for 2 s");
            }
            if still >= STALLED {
                eprintln!(
                    "manifold-daemon: the Core thread is stuck in `{at}`; ending, to be started again"
                );
                std::process::exit(70);
            }
        }
    });
}

/// Serves until `stop` says so (or the listener fails). Blocks, owning the
/// calling thread as the Core thread.
pub fn serve(
    listener: UnixListener,
    host: &mut dyn Host,
    stop: &Receiver<()>,
) -> std::io::Result<()> {
    let (messages, inbox) = channel();
    let accept = listener.try_clone()?;
    let accepting = messages.clone();
    std::thread::spawn(move || accept_loop(accept, accepting));

    let mut connections: HashMap<u64, Connection> = HashMap::new();
    // The connection that has each role's screen; a new Hello of that role takes it over.
    let mut active = Active::default();
    let mut generations = Generations::new();
    watch_the_core_thread();

    loop {
        TURNS.fetch_add(1, Ordering::Relaxed);
        stage(0);
        if stop.try_recv().is_ok() {
            return Ok(());
        }
        let wait = active
            .ids()
            .filter_map(|id| connections.get(&id)?.session.clone())
            .filter_map(|key| host.core(&key)?.next_live_rerun())
            .min()
            .map_or(Duration::from_millis(200), |due| {
                due.saturating_duration_since(Instant::now())
                    .min(Duration::from_millis(200))
            });
        let wait = if connections
            .values()
            .any(|c| c.surface.as_ref().is_some_and(|s| s.sampling()))
        {
            wait.min(Duration::from_millis(40))
        } else {
            wait
        };
        let message = match inbox.recv_timeout(wait) {
            Ok(message) => Some(message),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        };
        match message {
            None => {}
            Some(Message::Connected(id, stream, credits)) => {
                if let Some(connection) = Connection::new(id, stream, &messages, credits) {
                    connections.insert(id, connection);
                }
            }
            Some(Message::Gone(id)) => {
                end(id, host, &mut connections, &mut active);
            }
            Some(Message::Event(key, generation, event)) => {
                stage(1);
                let current = generations.get(&key) == Some(&generation);
                let moved = current && host.core(&key).is_some_and(|core| core.handle_event(event));
                // Only the session on that Core is owed a frame.
                if moved
                    && let Some(id) = active.of(key.role)
                    && connections.get(&id).and_then(|c| c.session.as_ref()) == Some(&key)
                {
                    send(id, Reply::Changed, host, &mut connections, &mut active);
                }
            }
            Some(Message::Request(id, request)) => {
                stage(5);
                handle(
                    id,
                    request,
                    host,
                    &mut connections,
                    &mut active,
                    &messages,
                    &mut generations,
                );
            }
        }
        let mut events = vec![];
        for (&id, c) in connections.iter_mut() {
            if let Some(surface) = &mut c.surface {
                let changes = surface.changes();
                if let Some(frame) = surface.samples() {
                    let mut latest = c.samples.lock().unwrap();
                    if latest.replace(frame).is_none()
                        && c.outbox
                            .try_send(Reply::Surface(serde_json::Value::Null))
                            .is_err()
                    {
                        latest.take();
                    }
                }
                if !changes.is_empty() {
                    let mut pending = c.pending.lock().unwrap();
                    let fresh: Vec<_> = changes
                        .into_iter()
                        .filter(|pair| pending.insert(*pair))
                        .collect();
                    if !fresh.is_empty() {
                        events.push((id, Reply::Surface(serde_json::json!({"changed":fresh}))));
                    }
                }
            }
        }
        for (id, event) in events {
            send(id, event, host, &mut connections, &mut active);
        }
        // Live re-runs of every session that has a screen.
        stage(6);
        let ids: Vec<u64> = active.ids().collect();
        for id in ids {
            if let Some(key) = connections.get(&id).and_then(|c| c.session.clone())
                && let Some(core) = host.core(&key)
                && core.run_due_live_reruns()
            {
                send(id, Reply::Changed, host, &mut connections, &mut active);
            }
        }
    }
}

fn accept_loop(listener: UnixListener, messages: Sender<Message>) {
    let mut next = 0u64;
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        // Before anything is read from it: is this the user running us?
        match socket::is_me(&stream) {
            Ok(true) => {}
            _ => continue,
        }
        next += 1;
        let id = next;
        let Ok(reading) = stream.try_clone() else {
            continue;
        };
        let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
        let _ = reading.set_read_timeout(Some(HELLO_TIMEOUT));
        let credits = Arc::new(AtomicUsize::new(0));
        if messages
            .send(Message::Connected(id, stream, credits.clone()))
            .is_err()
        {
            return;
        }
        let messages = messages.clone();
        std::thread::spawn(move || read_loop(id, reading, messages, credits));
    }
}

fn read_loop(id: u64, stream: UnixStream, messages: Sender<Message>, credits: Arc<AtomicUsize>) {
    let mut from = BufReader::new(stream.try_clone().expect("clone"));
    let mut said_hello = false;
    let mut hardware = false;
    loop {
        let limit = if !said_hello {
            0
        } else if hardware {
            crate::surface::LIMIT
        } else {
            wire::LARGEST
        };
        match wire::read_limited::<Request>(&mut from, limit) {
            Ok(Some(request)) => {
                let is_surface = matches!(request, Request::Surface(_));
                if (said_hello && hardware != is_surface)
                    || (is_surface && credits.fetch_add(1, Ordering::Relaxed) >= 16)
                {
                    let _ = messages.send(Message::Gone(id));
                    return;
                }
                hardware = is_surface;
                if !said_hello {
                    said_hello = true;
                    // Past the hello the client may think as long as it likes.
                    let _ = stream.set_read_timeout(None);
                }
                if messages.send(Message::Request(id, request)).is_err() {
                    return;
                }
            }
            _ => {
                let _ = messages.send(Message::Gone(id));
                return;
            }
        }
    }
}

impl Connection {
    fn new(
        id: u64,
        stream: UnixStream,
        messages: &Sender<Message>,
        credits: Arc<AtomicUsize>,
    ) -> Option<Self> {
        let mut writing = stream.try_clone().ok()?;
        let (outbox, queued) = sync_channel::<Reply>(OUTBOX);
        let changed = Arc::new(AtomicBool::new(false));
        let written = Arc::clone(&changed);
        let pending = Arc::new(std::sync::Mutex::new(std::collections::BTreeSet::new()));
        let notified = Arc::clone(&pending);
        let samples = Arc::new(std::sync::Mutex::new(None));
        let frames = Arc::clone(&samples);
        let messages = messages.clone();
        std::thread::spawn(move || {
            for mut reply in queued {
                if matches!(&reply,Reply::Surface(v) if v.is_null()) {
                    let Some(frame) = frames.lock().unwrap().take() else {
                        continue;
                    };
                    reply = Reply::Surface(frame);
                }
                // Cleared before writing, so a change made while this one is
                // on its way is said again.
                if matches!(reply, Reply::Changed) {
                    written.store(false, Ordering::SeqCst);
                }
                if let Reply::Surface(v) = &reply {
                    if let Some(pairs) = v["changed"].as_array() {
                        let mut set = notified.lock().unwrap();
                        for pair in pairs {
                            set.remove(&(
                                pair[0].as_u64().unwrap() as u16,
                                pair[1].as_u64().unwrap(),
                            ));
                        }
                    } else if v.get("meters").is_none() {
                        credits.fetch_sub(1, Ordering::Relaxed);
                    }
                    if serde_json::to_vec(&reply).map_or(true, |b| b.len() >= crate::surface::LIMIT)
                    {
                        let _ = messages.send(Message::Gone(id));
                        break;
                    }
                }
                if wire::write(&mut writing, &reply).is_err() {
                    let _ = messages.send(Message::Gone(id));
                    break;
                }
            }
            let _ = writing.shutdown(std::net::Shutdown::Both);
        });
        Some(Self {
            stream,
            outbox,
            changed,
            session: None,
            surface: None,
            samples,
            pending,
        })
    }
}

fn send(
    id: u64,
    reply: Reply,
    host: &mut dyn Host,
    connections: &mut HashMap<u64, Connection>,
    active: &mut Active,
) {
    let Some(connection) = connections.get(&id) else {
        return;
    };
    if matches!(reply, Reply::Changed) && connection.changed.swap(true, Ordering::SeqCst) {
        return;
    }
    if connection.outbox.try_send(reply).is_err() {
        // It has stopped reading: closed now, which also ends its writer.
        let _ = connection.stream.shutdown(std::net::Shutdown::Both);
        end(id, host, connections, active);
    }
}

/// A connection is over. If it had a screen, what its Core held live for that
/// screen is let go (§6.2, §9.1); what the Core has learned is kept.
fn end(
    id: u64,
    host: &mut dyn Host,
    connections: &mut HashMap<u64, Connection>,
    active: &mut Active,
) {
    let Some(connection) = connections.remove(&id) else {
        return;
    };
    let Some(key) = connection.session else {
        return;
    };
    // A replaced connection no longer has the screen: its Core, if it is the
    // same one, now belongs to the newer session.
    if active.is(key.role, id) {
        active.clear(id);
        if let Some(core) = host.core(&key) {
            core.reset_session();
        }
    }
}

/// Which connection has the screen, for each role.
#[derive(Default)]
struct Active(HashMap<Role, u64>);

impl Active {
    fn of(&self, role: Role) -> Option<u64> {
        self.0.get(&role).copied()
    }

    fn ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.0.values().copied()
    }

    fn is(&self, role: Role, id: u64) -> bool {
        self.of(role) == Some(id)
    }

    /// Takes the screen for `role`, returning the connection that had it.
    fn take(&mut self, role: Role, id: u64) -> Option<u64> {
        self.0.insert(role, id)
    }

    fn clear(&mut self, id: u64) {
        self.0.retain(|_, held| *held != id);
    }
}

fn frame_of(core: &mut Core) -> Frame {
    let mut frame = Frame::of(&core.render(), None);
    frame.cursor = core.cursor().current().cloned();
    frame
}

fn handle(
    id: u64,
    request: Request,
    host: &mut dyn Host,
    connections: &mut HashMap<u64, Connection>,
    active: &mut Active,
    messages: &Sender<Message>,
    generations: &mut Generations,
) {
    if let Request::Surface(call) = request {
        let count = connections.values().filter(|c| c.surface.is_some()).count();
        let Some(c) = connections.get_mut(&id) else {
            return;
        };
        let (reply, close) = if c.surface.is_none() && count >= 8 {
            (serde_json::json!({"id":call.id,"error":"Busy"}), true)
        } else {
            c.surface
                .get_or_insert_with(|| {
                    crate::surface::Surface::new(getrandom::u64().expect("system randomness"))
                })
                .call(host, call)
        };
        send(id, Reply::Surface(reply), host, connections, active);
        if close {
            end(id, host, connections, active)
        }
        return;
    }
    let session = connections.get(&id).and_then(|c| c.session.clone());
    let reply = match (request, session) {
        (Request::Hello(mut hello), None) => {
            host.complete(&mut hello);
            if hello.version != VERSION {
                let reply = Reply::Refused(format!(
                    "this is protocol version {VERSION}; the client speaks {}",
                    hello.version
                ));
                send(id, reply, host, connections, active);
                // Dropped, its writer sends the refusal and closes.
                connections.remove(&id);
                return;
            }
            stage(2);
            let opened = host.open(&hello).map(Core::reset_session);
            if opened.is_ok() {
                stage(3);
                host.begin(&hello);
            }
            stage(4);
            match opened.and_then(|()| {
                host.core(&SessionKey {
                    providers: hello.providers.clone(),
                    role: hello.role,
                })
                .ok_or_else(|| "the session has no Core".to_string())
            }) {
                Ok(core) => {
                    let key = SessionKey {
                        providers: hello.providers.clone(),
                        role: hello.role,
                    };
                    // Only a Core never seen before has its receiver still to
                    // take, so this finds each Core exactly once, including one
                    // built again after the config changed.
                    if let Some(events) = core.take_event_receiver() {
                        let messages = messages.clone();
                        let key = key.clone();
                        let generation = generations.entry(key.clone()).or_default();
                        *generation += 1;
                        let generation = *generation;
                        std::thread::spawn(move || {
                            for event in events {
                                let message = Message::Event(key.clone(), generation, event);
                                if messages.send(message).is_err() {
                                    break;
                                }
                            }
                        });
                    }
                    let welcome = Reply::Welcome(frame_of(core));
                    // The newest session of a role has that role's screen: a
                    // second press of the key replaces the first, as the
                    // launcher always did.
                    if let Some(previous) = active.take(hello.role, id)
                        && previous != id
                        && let Some(old) = connections.remove(&previous)
                        && let Some(theirs) = old.session.clone()
                        && theirs != key
                        && let Some(core) = host.core(&theirs)
                    {
                        // A different Core: nothing else will reset it until
                        // it is asked for again.
                        core.reset_session();
                    }
                    if let Some(connection) = connections.get_mut(&id) {
                        connection.session = Some(key);
                    }
                    welcome
                }
                Err(why) => Reply::Refused(why),
            }
        }
        (Request::Hello(_), Some(_)) => Reply::Refused("already begun".into()),
        (_, None) => Reply::Refused("say Hello first".into()),
        (Request::Presets, Some(_)) => Reply::Presets(host.presets()),
        (request, Some(key)) => {
            if !active.is(key.role, id) {
                Reply::Refused("this session was replaced by a newer one".into())
            } else if let Some(core) = host.core(&key) {
                match request {
                    Request::Intent(intent) => {
                        let outcome = core.handle_intent(intent);
                        Reply::Ack {
                            exited: outcome == IntentOutcome::Exited,
                            buffer_empty: core.entry().buffer().is_empty(),
                            cursor: core.cursor().current().cloned(),
                        }
                    }
                    Request::Resolve(key) => Reply::Resolved(core.resolve_key(key)),
                    Request::Render => Reply::Frame(frame_of(core)),
                    Request::Visibility(report) => {
                        core.report_visibility(report);
                        return;
                    }
                    Request::Hello(_) | Request::Surface(_) | Request::Presets => {
                        unreachable!("matched above")
                    }
                }
            } else {
                Reply::Refused("the session has no Core".into())
            }
        }
    };
    send(id, reply, host, connections, active);
}
