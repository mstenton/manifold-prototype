//! The daemon's server and a client over a real Unix socket, in one process.
//! The Provider is the test's own: nothing here reads the user's files.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;

use manifold_core::{Core, Intent};
use manifold_provider::{Completes, Provider, SearchResult, SigilCandidate, SourceAccess};
use manifold_session::server::{Host, serve};
use manifold_session::{
    Connect, Hello, LocalSession, RemoteSession, Role, Session, SessionKey, VERSION, socket,
};
use manifold_vocab::{
    Facet, FacetContract, Item, ItemId, Meaning, Modifier, ModifierId, PresentationHints,
    Registrations, ScopeName,
};

struct Letters;

impl Provider for Letters {
    fn completes(&self) -> Option<&dyn Completes> {
        Some(self)
    }
    fn registrations(&self) -> Registrations {
        Registrations {
            facets: vec![(Facet("vowel".into()), FacetContract::None)],
            scope: Some(ScopeName("letters".into())),
            ..Registrations::default()
        }
    }
    fn search(&self, query: &str, _: &[ModifierId], _: &dyn SourceAccess) -> SearchResult {
        SearchResult {
            items: ["alpha", "beta", "epsilon", "gamma"]
                .into_iter()
                .filter(|name| name.contains(query))
                .map(|name| Item {
                    identity: ItemId::from_str(name),
                    kind: "Letter".into(),
                    facets: name
                        .starts_with(['a', 'e'])
                        .then(|| Facet("vowel".into()))
                        .into_iter()
                        .collect(),
                    attributes: Default::default(),
                    provenance: "letters".into(),
                    presentation_hints: PresentationHints {
                        primary: name.into(),
                        ..Default::default()
                    },
                })
                .collect(),
            reason: None,
        }
    }
}

impl Completes for Letters {
    fn modifier_candidates(&self, partial: &str) -> Vec<SigilCandidate> {
        let vowel = Modifier::new(ModifierId::from_str("letters:vowel"), "#vowel", "#").meaning(
            Meaning::Facet {
                facet: Facet("vowel".into()),
                present: true,
            },
        );
        "vowel"
            .starts_with(partial)
            .then_some(SigilCandidate::Modifier(vowel))
            .into_iter()
            .collect()
    }
}

fn new_core() -> Core {
    Core::new(vec![Box::new(Letters)], Vec::new(), Vec::new()).unwrap()
}

fn key_of(hello: &Hello) -> SessionKey {
    SessionKey {
        providers: hello.providers.clone(),
        role: hello.role,
    }
}

#[derive(Default)]
struct Cores {
    by_key: HashMap<SessionKey, Core>,
    built: usize,
}

impl Host for Cores {
    fn open(&mut self, hello: &Hello) -> Result<&mut Core, String> {
        if hello.providers.as_deref() == Some("nonesuch") {
            return Err("no such Provider".into());
        }
        let key = key_of(hello);
        if !self.by_key.contains_key(&key) {
            self.built += 1;
            self.by_key.insert(key.clone(), new_core());
        }
        Ok(self.by_key.get_mut(&key).unwrap())
    }
    fn begin(&mut self, hello: &Hello) {
        if let Some(start) = &hello.start {
            self.by_key.get_mut(&key_of(hello)).unwrap().begin(start);
        }
    }
    fn core(&mut self, key: &SessionKey) -> Option<&mut Core> {
        self.by_key.get_mut(key)
    }
}

struct Daemon {
    socket: PathBuf,
    stop: Sender<()>,
    thread: Option<JoinHandle<usize>>,
    dir: PathBuf,
}

impl Daemon {
    fn start(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("manifold-daemon-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("manifold/daemon.sock");
        let listener = socket::listen(&socket).unwrap();
        let (stop, stopped) = channel();
        let thread = std::thread::spawn(move || {
            let mut cores = Cores::default();
            serve(listener, &mut cores, &stopped).unwrap();
            cores.built
        });
        Self {
            socket,
            stop,
            thread: Some(thread),
            dir,
        }
    }

    fn connect(&self, hello: Hello) -> Result<RemoteSession, Connect> {
        RemoteSession::connect(&self.socket, hello)
    }

    /// Stops, and says how many Cores were built.
    fn finish(mut self) -> usize {
        let _ = self.stop.send(());
        self.thread.take().unwrap().join().unwrap()
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn hello() -> Hello {
    Hello {
        version: VERSION,
        ..Hello::default()
    }
}

fn type_in(session: &mut impl Session, text: &str) {
    for character in text.chars() {
        session.handle_intent(Intent::Insert(character));
    }
}

#[test]
fn a_remote_session_shows_what_a_local_one_does() {
    let daemon = Daemon::start("same");
    let mut remote = daemon.connect(hello()).unwrap();
    type_in(&mut remote, "#vowel ");
    type_in(&mut remote, "ph");
    remote.handle_intent(Intent::CursorDown);
    let over_the_wire = remote.frame().clone();

    let mut core = new_core();
    let mut local = LocalSession::new(&mut core);
    type_in(&mut local, "#vowel ");
    type_in(&mut local, "ph");
    local.handle_intent(Intent::CursorDown);

    assert!(!over_the_wire.tokens.is_empty());
    assert_eq!(&over_the_wire, local.frame());
    assert_eq!(remote.cursor(), local.cursor());
    daemon.finish();
}

#[test]
fn what_the_loop_reads_between_keys_is_current_without_a_frame() {
    let daemon = Daemon::start("between");
    let mut remote = daemon.connect(hello()).unwrap();
    type_in(&mut remote, "ab");
    assert!(!remote.buffer_is_empty());
    remote.handle_intent(Intent::DeleteBackward);
    remote.handle_intent(Intent::DeleteBackward);
    assert!(remote.buffer_is_empty(), "no frame has been asked for");
    daemon.finish();
}

#[test]
fn a_key_means_what_it_means_to_core_now() {
    let daemon = Daemon::start("keys");
    let mut remote = daemon.connect(hello()).unwrap();
    let mut core = new_core();
    let mut local = LocalSession::new(&mut core);
    for key in [
        manifold_core::Key::char('a'),
        manifold_core::Key::named(manifold_core::NamedKey::Backspace),
        manifold_core::Key::named(manifold_core::NamedKey::Enter),
        manifold_core::Key::char('n').with_control(),
    ] {
        assert_eq!(remote.resolve_key(key), local.resolve_key(key), "{key:?}");
    }
    daemon.finish();
}

#[test]
fn the_next_person_gets_a_session_that_starts_empty() {
    let daemon = Daemon::start("reset");
    {
        let mut first = daemon.connect(hello()).unwrap();
        type_in(&mut first, "#vowel secret");
        assert!(!first.frame().tokens.is_empty());
    }
    let mut second = daemon.connect(hello()).unwrap();
    let frame = second.frame();
    assert!(frame.tokens.is_empty(), "the last person's chip is gone");
    assert_eq!(frame.tail, "");
    assert_eq!(daemon.finish(), 1, "and it is the same Core, not a new one");
}

#[test]
fn a_session_can_begin_somewhere() {
    let daemon = Daemon::start("start");
    let mut remote = daemon
        .connect(Hello {
            start: Some("#vowel".into()),
            ..hello()
        })
        .unwrap();
    assert_eq!(remote.frame().tokens.len(), 1);
    daemon.finish();
}

#[test]
fn a_newer_session_replaces_the_one_before_it() {
    let daemon = Daemon::start("replace");
    let mut first = daemon.connect(hello()).unwrap();
    let mut second = daemon.connect(hello()).unwrap();
    first.frame();
    assert!(
        first.ended(),
        "the replaced session is told by being cut off"
    );
    type_in(&mut second, "a");
    assert_eq!(second.frame().tail, "a");
    daemon.finish();
}

#[test]
fn a_client_of_another_version_is_refused_with_the_reason() {
    let daemon = Daemon::start("version");
    // `connect` stamps the version it speaks, so speak the wrong one by hand.
    use std::io::BufReader;
    let mut stream = std::os::unix::net::UnixStream::connect(&daemon.socket).unwrap();
    manifold_session::wire::write(
        &mut stream,
        &manifold_session::Request::Hello(Hello {
            version: VERSION + 1,
            ..Hello::default()
        }),
    )
    .unwrap();
    let reply: manifold_session::Reply = manifold_session::wire::read(&mut BufReader::new(&stream))
        .unwrap()
        .unwrap();
    match reply {
        manifold_session::Reply::Refused(why) => assert!(why.contains("version"), "{why}"),
        other => panic!("{other:?}"),
    }
    daemon.finish();
}

#[test]
fn nothing_is_done_before_hello() {
    let daemon = Daemon::start("before");
    use std::io::BufReader;
    let mut stream = std::os::unix::net::UnixStream::connect(&daemon.socket).unwrap();
    manifold_session::wire::write(
        &mut stream,
        &manifold_session::Request::Intent(Intent::Insert('x')),
    )
    .unwrap();
    let reply: manifold_session::Reply = manifold_session::wire::read(&mut BufReader::new(&stream))
        .unwrap()
        .unwrap();
    assert!(
        matches!(reply, manifold_session::Reply::Refused(_)),
        "{reply:?}"
    );
    daemon.finish();
}

#[test]
fn a_host_that_cannot_open_a_session_says_why() {
    let daemon = Daemon::start("refuse");
    let error = daemon
        .connect(Hello {
            providers: Some("nonesuch".into()),
            ..hello()
        })
        .err()
        .unwrap();
    assert!(
        matches!(&error, Connect::Refused(why) if why == "no such Provider"),
        "{error}"
    );
    daemon.finish();
}

#[test]
fn no_daemon_is_an_error_and_not_a_fallback() {
    let dir = std::env::temp_dir().join(format!("manifold-none-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let error = RemoteSession::connect(&dir.join("nothing.sock"), hello())
        .err()
        .unwrap();
    assert!(matches!(error, Connect::Unreachable(_)), "{error}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_daemon_that_goes_away_ends_the_session_and_does_not_hang_it() {
    let daemon = Daemon::start("gone");
    let mut remote = daemon.connect(hello()).unwrap();
    let socket = daemon.socket.clone();
    daemon.finish();
    // The server thread has returned, but its connections close with its Cores.
    let _ = socket;
    std::thread::sleep(std::time::Duration::from_millis(100));
    remote.handle_intent(Intent::Insert('x'));
    assert!(remote.ended());
}

#[test]
fn a_surface_that_stays_up_is_not_replaced_by_the_launcher_or_the_reverse() {
    let daemon = Daemon::start("roles");
    let mut toasts = daemon
        .connect(Hello {
            role: Role::Toasts,
            ..hello()
        })
        .unwrap();
    let mut launcher = daemon.connect(hello()).unwrap();
    type_in(&mut launcher, "a");
    type_in(&mut toasts, "z");
    // Each has its own Core, so neither sees the other's typing.
    assert_eq!(launcher.frame().tail, "a");
    assert_eq!(toasts.frame().tail, "z");
    assert!(!toasts.ended() && !launcher.ended());

    // A second launcher replaces the first launcher, and only that.
    let mut second = daemon.connect(hello()).unwrap();
    launcher.frame();
    assert!(launcher.ended());
    assert_eq!(second.frame().tail, "");
    assert_eq!(toasts.frame().tail, "z");
    assert!(!toasts.ended());
    assert_eq!(daemon.finish(), 2, "one Core for each role");
}
