//! A Core in the daemon, as a [`Session`](crate::Session).

use std::io::BufReader;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;
use std::time::Instant;

use manifold_core::{Intent, IntentOutcome, Key, VisibilityReport};
use manifold_vocab::CardKey;

use crate::{Frame, Hello, Reply, Request, Session, VERSION, socket, wire};

/// Why a session could not begin. There is no fallback to a Core in this
/// process: a Frontend that cannot reach its Core says so (§15).
#[derive(Debug)]
pub enum Connect {
    /// Nobody is listening.
    Unreachable(std::io::Error),
    /// Someone is, and it is not this user's.
    NotMine,
    /// The daemon said no, and why.
    Refused(String),
    /// The conversation broke down.
    Broken(String),
}

impl std::fmt::Display for Connect {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unreachable(error) => write!(f, "the daemon is not reachable: {error}"),
            Self::NotMine => write!(f, "the daemon's socket belongs to another user"),
            Self::Refused(why) => write!(f, "the daemon refused: {why}"),
            Self::Broken(why) => write!(f, "the daemon stopped answering: {why}"),
        }
    }
}

impl std::error::Error for Connect {}

/// How long the daemon may take to answer. A healthy one takes milliseconds;
/// this is for one that is stuck, whose watchdog then restarts it.
const ANSWER_WITHIN: Duration = Duration::from_secs(5);

pub struct RemoteSession {
    stream: UnixStream,
    replies: Receiver<Reply>,
    changed: Arc<AtomicBool>,
    wake: Option<Receiver<()>>,
    shown: Frame,
    empty: bool,
    cursor: Option<CardKey>,
    /// Set once the conversation broke: every later call answers as an
    /// ended session and a Frontend leaves, rather than hanging.
    broken: bool,
}

impl RemoteSession {
    pub fn connect(socket_path: &Path, hello: Hello) -> Result<Self, Connect> {
        let stream = UnixStream::connect(socket_path).map_err(Connect::Unreachable)?;
        // The daemon is checked as it checks us: it is this user's or it is not
        // spoken to, so a planted socket collects nothing typed here.
        match socket::is_me(&stream) {
            Ok(true) => {}
            Ok(false) => return Err(Connect::NotMine),
            Err(error) => return Err(Connect::Unreachable(error)),
        }
        let mut writing = stream
            .try_clone()
            .map_err(|error| Connect::Broken(error.to_string()))?;
        let reading = stream
            .try_clone()
            .map_err(|error| Connect::Broken(error.to_string()))?;
        let (replies, inbox) = channel();
        let (wake_sender, wake) = channel();
        let changed = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&changed);
        std::thread::spawn(move || read_replies(reading, replies, flag, wake_sender));

        let hello = Hello {
            version: VERSION,
            ..hello
        };
        let answer = wire::write(&mut writing, &Request::Hello(hello))
            .map_err(|error| Connect::Broken(error.to_string()))
            .map(|()| inbox.recv_timeout(ANSWER_WITHIN));
        // A connection that did not begin leaves no reader waiting on it.
        if !matches!(answer, Ok(Ok(Reply::Welcome(_)))) {
            let _ = writing.shutdown(std::net::Shutdown::Both);
        }
        match answer? {
            Ok(Reply::Welcome(first)) => Ok(Self {
                cursor: first.cursor.clone(),
                empty: first.tail.is_empty(),
                shown: first,
                stream: writing,
                replies: inbox,
                changed,
                wake: Some(wake),
                broken: false,
            }),
            Ok(Reply::Refused(why)) => Err(Connect::Refused(why)),
            Ok(other) => Err(Connect::Broken(format!("unexpected {other:?}"))),
            Err(RecvTimeoutError::Timeout) => {
                Err(Connect::Broken("it did not answer in time".into()))
            }
            Err(_) => Err(Connect::Broken("the connection closed".into())),
        }
    }

    /// Sends and waits for the answer, which is the next reply that is not a
    /// `Changed` (those are taken aside by the reader).
    fn ask(&mut self, request: &Request) -> Option<Reply> {
        if self.broken {
            return None;
        }
        if wire::write(&mut self.stream, request).is_err() {
            self.broken = true;
            return None;
        }
        match self.replies.recv_timeout(ANSWER_WITHIN) {
            // A late answer would be taken for the next question's, so one
            // that does not come in time ends the session.
            Ok(Reply::Refused(_)) | Err(_) => {
                let _ = self.stream.shutdown(std::net::Shutdown::Both);
                self.broken = true;
                None
            }
            Ok(reply) => Some(reply),
        }
    }
}

/// The reader thread holds the socket too, so letting go of this is not enough
/// to close it: the daemon is told, and holds nothing for a session that is over.
impl Drop for RemoteSession {
    fn drop(&mut self) {
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }
}

fn read_replies(
    stream: UnixStream,
    replies: Sender<Reply>,
    changed: Arc<AtomicBool>,
    wake: Sender<()>,
) {
    let mut from = BufReader::new(stream);
    while let Ok(Some(reply)) = wire::read::<Reply>(&mut from) {
        match reply {
            Reply::Changed => {
                changed.store(true, Ordering::SeqCst);
                if wake.send(()).is_err() {
                    break;
                }
            }
            other => {
                if replies.send(other).is_err() {
                    break;
                }
            }
        }
    }
    // Wake a loop that is asleep, so it finds the session ended. `ask` reads the
    // closed channel the same way.
    changed.store(true, Ordering::SeqCst);
    let _ = wake.send(());
}

impl Session for RemoteSession {
    fn resolve_key(&mut self, key: Key) -> Option<Intent> {
        match self.ask(&Request::Resolve(key))? {
            Reply::Resolved(intent) => intent,
            _ => {
                self.broken = true;
                None
            }
        }
    }

    fn handle_intent(&mut self, intent: Intent) -> IntentOutcome {
        match self.ask(&Request::Intent(intent)) {
            Some(Reply::Ack {
                exited,
                buffer_empty,
                cursor,
            }) => {
                self.empty = buffer_empty;
                self.cursor = cursor;
                if exited {
                    IntentOutcome::Exited
                } else {
                    IntentOutcome::Continue
                }
            }
            _ => {
                self.broken = true;
                IntentOutcome::Exited
            }
        }
    }

    fn frame(&mut self) -> &Frame {
        if let Some(Reply::Frame(frame)) = self.ask(&Request::Render) {
            self.empty = frame.tail.is_empty();
            self.cursor = frame.cursor.clone();
            self.shown = frame;
        } else {
            self.broken = true;
        }
        &self.shown
    }

    fn buffer_is_empty(&self) -> bool {
        self.empty
    }

    fn cursor(&self) -> Option<&CardKey> {
        self.cursor.as_ref()
    }

    fn report_visibility(&mut self, report: VisibilityReport) {
        if !self.broken && wire::write(&mut self.stream, &Request::Visibility(report)).is_err() {
            self.broken = true;
        }
    }

    fn changed(&mut self) -> bool {
        self.changed.swap(false, Ordering::SeqCst)
    }

    fn next_wakeup(&self) -> Option<Instant> {
        // The daemon runs the timers and says when something is owed.
        None
    }

    fn waker(&mut self) -> Option<Receiver<()>> {
        self.wake.take()
    }

    fn ended(&self) -> bool {
        self.broken
    }
}
