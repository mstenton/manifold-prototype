//! The daemon's side: one thread owns every Core, and what arrives on sockets
//! reaches it through a channel.
//!
//! Core is single-threaded by design (§9.1) and nothing here changes that: a
//! reader thread per connection only turns bytes into [`Request`]s and sends
//! them in. All answers are written from the owning thread, with a timeout, so
//! a client that stops reading is dropped and never stalls anyone else.

use std::collections::HashMap;
use std::io::BufReader;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use manifold_core::{Core, IntentOutcome};
use manifold_vocab::IntegratorEvent;

use crate::{Frame, Hello, Reply, Request, Role, SessionKey, VERSION, socket, wire};

/// How long a client may take to accept a reply before it is dropped.
const WRITE_TIMEOUT: Duration = Duration::from_secs(2);

/// How long a connection may take to say Hello. It is checked to be this user's
/// before it is listened to at all, so this is for a stuck client, not a hostile one.
const HELLO_TIMEOUT: Duration = Duration::from_secs(5);

/// Where Cores come from. The daemon binary implements it with the wiring; the
/// tests with a Provider of their own, so this crate depends on neither.
pub trait Host {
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

    /// Starts the session on that Core, after the reset: attach it to the
    /// window, commit what `hello.start` names, type any initial query.
    fn begin(&mut self, hello: &Hello);

    /// The Core that session key `key` has, if it has one.
    fn core(&mut self, key: &SessionKey) -> Option<&mut Core>;
}

enum Message {
    Connected(u64, UnixStream),
    Request(u64, Request),
    Gone(u64),
    Event(SessionKey, IntegratorEvent),
}

struct Connection {
    stream: UnixStream,
    /// The session key once it has said Hello.
    session: Option<SessionKey>,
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
        let message = match inbox.recv_timeout(wait) {
            Ok(message) => Some(message),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        };
        match message {
            None => {}
            Some(Message::Connected(id, stream)) => {
                connections.insert(
                    id,
                    Connection {
                        stream,
                        session: None,
                    },
                );
            }
            Some(Message::Gone(id)) => {
                connections.remove(&id);
                active.clear(id);
            }
            Some(Message::Event(key, event)) => {
                stage(1);
                let moved = host.core(&key).is_some_and(|core| core.handle_event(event));
                // Only the session on that Core is owed a frame.
                if moved
                    && let Some(id) = active.of(key.role)
                    && connections.get(&id).and_then(|c| c.session.as_ref()) == Some(&key)
                {
                    send(&mut connections, id, &Reply::Changed, &mut active);
                }
            }
            Some(Message::Request(id, request)) => {
                stage(5);
                handle(id, request, host, &mut connections, &mut active, &messages);
            }
        }
        // Live re-runs of every session that has a screen.
        stage(6);
        let ids: Vec<u64> = active.ids().collect();
        for id in ids {
            if let Some(key) = connections.get(&id).and_then(|c| c.session.clone())
                && let Some(core) = host.core(&key)
                && core.run_due_live_reruns()
            {
                send(&mut connections, id, &Reply::Changed, &mut active);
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
        if messages.send(Message::Connected(id, stream)).is_err() {
            return;
        }
        let messages = messages.clone();
        std::thread::spawn(move || read_loop(id, reading, messages));
    }
}

fn read_loop(id: u64, stream: UnixStream, messages: Sender<Message>) {
    let mut from = BufReader::new(stream.try_clone().expect("clone"));
    let mut said_hello = false;
    loop {
        match wire::read::<Request>(&mut from) {
            Ok(Some(request)) => {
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

fn send(connections: &mut HashMap<u64, Connection>, id: u64, reply: &Reply, active: &mut Active) {
    let Some(connection) = connections.get_mut(&id) else {
        return;
    };
    if wire::write(&mut connection.stream, reply).is_err() {
        let _ = connection.stream.shutdown(std::net::Shutdown::Both);
        connections.remove(&id);
        active.clear(id);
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
) {
    let session = connections.get(&id).and_then(|c| c.session.clone());
    let reply = match (request, session) {
        (Request::Hello(mut hello), None) => {
            host.complete(&mut hello);
            if hello.version != VERSION {
                let reply = Reply::Refused(format!(
                    "this is protocol version {VERSION}; the client speaks {}",
                    hello.version
                ));
                send(connections, id, &reply, active);
                if let Some(connection) = connections.remove(&id) {
                    let _ = connection.stream.shutdown(std::net::Shutdown::Both);
                }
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
                        std::thread::spawn(move || {
                            for event in events {
                                if messages.send(Message::Event(key.clone(), event)).is_err() {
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
                    {
                        let _ = old.stream.shutdown(std::net::Shutdown::Both);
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
                    Request::Hello(_) => unreachable!("matched above"),
                }
            } else {
                Reply::Refused("the session has no Core".into())
            }
        }
    };
    send(connections, id, &reply, active);
}
