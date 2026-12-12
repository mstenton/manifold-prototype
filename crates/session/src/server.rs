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
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use manifold_core::{Core, IntentOutcome};
use manifold_vocab::IntegratorEvent;

use crate::{Frame, Hello, Reply, Request, VERSION, socket, wire};

/// How long a client may take to accept a reply before it is dropped.
const WRITE_TIMEOUT: Duration = Duration::from_secs(2);

/// How long a connection may take to say Hello. It is checked to be this user's
/// before it is listened to at all, so this is for a stuck client, not a hostile one.
const HELLO_TIMEOUT: Duration = Duration::from_secs(5);

/// Where Cores come from. The daemon binary implements it with the wiring; the
/// tests with a Provider of their own, so this crate depends on neither.
pub trait Host {
    /// The Core for the session `hello` asks for, built the first time and
    /// kept. It is as the last session left it: the server resets it, and a Host
    /// cannot forget to, because that is not its part.
    fn open(&mut self, hello: &Hello) -> Result<&mut Core, String>;

    /// Starts the session on that Core, after the reset: attach it to the
    /// window, commit what `hello.start` names, type any initial query.
    fn begin(&mut self, hello: &Hello);

    /// The Core that session key `key` has, if it has one.
    fn core(&mut self, key: &Option<String>) -> Option<&mut Core>;
}

enum Message {
    Connected(u64, UnixStream),
    Request(u64, Request),
    Gone(u64),
    Event(Option<String>, IntegratorEvent),
}

struct Connection {
    stream: UnixStream,
    /// The session key once it has said Hello.
    session: Option<Option<String>>,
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
    // Which session key's events a forwarder already exists for.
    let mut forwarding: Vec<Option<String>> = Vec::new();
    // The connection that has the Core now; a new Hello takes it over.
    let mut active: Option<u64> = None;

    loop {
        if stop.try_recv().is_ok() {
            return Ok(());
        }
        let wait = active
            .and_then(|id| connections.get(&id)?.session.as_ref())
            .and_then(|key| host.core(key)?.next_live_rerun())
            .map_or(Duration::from_millis(200), |due| {
                due.saturating_duration_since(Instant::now())
                    .min(Duration::from_millis(200))
            });
        let message = match inbox.recv_timeout(wait) {
            Ok(message) => Some(message),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        };
        let mut changed = false;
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
                if active == Some(id) {
                    active = None;
                }
            }
            Some(Message::Event(key, event)) => {
                if let Some(core) = host.core(&key) {
                    changed |= core.handle_event(event);
                }
                changed &= active
                    .and_then(|id| connections.get(&id)?.session.as_ref())
                    .is_some_and(|session| *session == key);
            }
            Some(Message::Request(id, request)) => {
                handle(
                    id,
                    request,
                    host,
                    &mut connections,
                    &mut active,
                    &mut forwarding,
                    &messages,
                );
            }
        }
        // Live re-runs of the session that has the screen.
        if let Some(id) = active {
            if let Some(key) = connections.get(&id).and_then(|c| c.session.clone())
                && let Some(core) = host.core(&key)
            {
                changed |= core.run_due_live_reruns();
            }
            if changed {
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

fn send(
    connections: &mut HashMap<u64, Connection>,
    id: u64,
    reply: &Reply,
    active: &mut Option<u64>,
) {
    let Some(connection) = connections.get_mut(&id) else {
        return;
    };
    if wire::write(&mut connection.stream, reply).is_err() {
        let _ = connection.stream.shutdown(std::net::Shutdown::Both);
        connections.remove(&id);
        if *active == Some(id) {
            *active = None;
        }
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
    active: &mut Option<u64>,
    forwarding: &mut Vec<Option<String>>,
    messages: &Sender<Message>,
) {
    let session = connections.get(&id).and_then(|c| c.session.clone());
    let reply = match (request, session) {
        (Request::Hello(hello), None) => {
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
            let opened = host.open(&hello).map(Core::reset_session);
            if opened.is_ok() {
                host.begin(&hello);
            }
            match opened.and_then(|()| {
                host.core(&hello.providers)
                    .ok_or_else(|| "the session has no Core".to_string())
            }) {
                Ok(core) => {
                    let key = hello.providers.clone();
                    if !forwarding.contains(&key)
                        && let Some(events) = core.take_event_receiver()
                    {
                        forwarding.push(key.clone());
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
                    // The newest session has the screen: a second press of the
                    // key replaces the first, as the launcher always did.
                    if let Some(previous) = active.replace(id)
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
            if *active != Some(id) {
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
