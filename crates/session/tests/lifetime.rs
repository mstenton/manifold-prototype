//! What a connection's end lets go of, and what one client cannot do to another.

use std::collections::HashMap;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicIsize, AtomicUsize, Ordering},
    mpsc::{Sender, channel},
};
use std::time::{Duration, Instant};

use manifold_core::{Core, Intent, VisibilityReport};
use manifold_integrator::Integrator;
use manifold_provider::{Arranges, Provider, SearchResult, SourceAccess};
use manifold_session::server::{Host, serve};
use manifold_session::{
    Hello, RemoteSession, Request, Role, Session, SessionKey, VERSION, socket, wire,
};
use manifold_vocab::{
    IntegratorEvent, InvocationRequest, Item, ItemId, Lease, LeaseElement, LiveOrdering,
    LiveResultSet, ModifierId, Outcome, PresentationHints, Registrations, RequestKind,
    SubscriptionName, Unavailable,
};

struct Live;

impl Provider for Live {
    fn arranges(&self) -> Option<&dyn Arranges> {
        Some(self)
    }
    fn registrations(&self) -> Registrations {
        Registrations {
            ..Registrations::default()
        }
    }
    fn search(&self, _: &str, _: &[ModifierId], _: &dyn SourceAccess) -> SearchResult {
        SearchResult {
            items: (0..400)
                .map(|n| Item {
                    identity: ItemId::from_str(&format!("n{n}")),
                    kind: "Number".into(),
                    facets: Default::default(),
                    attributes: Default::default(),
                    provenance: "live".into(),
                    presentation_hints: PresentationHints {
                        primary: format!("number {n} {}", "padding ".repeat(20)),
                        ..Default::default()
                    },
                })
                .collect(),
            reason: None,
        }
    }
}

impl Arranges for Live {
    fn live_result_sets(&self) -> Vec<LiveResultSet> {
        vec![LiveResultSet {
            section: None,
            subscription: SubscriptionName("ticks".into()),
            ordering: LiveOrdering::Stable,
        }]
    }
}

/// Counts the leases it holds.
struct Ticks(Arc<AtomicIsize>);

impl Integrator for Ticks {
    fn serves(&self) -> Vec<RequestKind> {
        Vec::new()
    }
    fn invoke(&self, _: &InvocationRequest) -> Result<Outcome, Unavailable> {
        Err(Unavailable::NotApplicable)
    }
    fn subscriptions(&self) -> Vec<SubscriptionName> {
        vec![SubscriptionName("ticks".into())]
    }
    fn grant_lease(&self, _: &Lease) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
    fn release_lease(&self, _: &Lease) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

struct Cores {
    by_key: HashMap<SessionKey, Core>,
    leases: Arc<AtomicIsize>,
}

impl Host for Cores {
    fn open(&mut self, hello: &Hello) -> Result<&mut Core, String> {
        let key = SessionKey {
            providers: hello.providers.clone(),
            role: hello.role,
        };
        let leases = Arc::clone(&self.leases);
        Ok(self.by_key.entry(key).or_insert_with(|| {
            Core::new(
                vec![Box::new(Live)],
                Vec::new(),
                vec![Box::new(Ticks(leases))],
            )
            .unwrap()
        }))
    }
    fn begin(&mut self, _: &Hello) {}
    fn core(&mut self, key: &SessionKey) -> Option<&mut Core> {
        self.by_key.get_mut(key)
    }
}

struct Daemon {
    socket: PathBuf,
    leases: Arc<AtomicIsize>,
    _stop: Sender<()>,
}

fn start(name: &str) -> Daemon {
    let dir = std::env::temp_dir().join(format!("manifold-life-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let socket = dir.join("manifold/daemon.sock");
    let listener = socket::listen(&socket).unwrap();
    let (stop, stopped) = channel();
    let leases = Arc::new(AtomicIsize::new(0));
    let held = Arc::clone(&leases);
    std::thread::spawn(move || {
        let mut cores = Cores {
            by_key: HashMap::new(),
            leases: held,
        };
        serve(listener, &mut cores, &stopped).unwrap();
    });
    Daemon {
        socket,
        leases,
        _stop: stop,
    }
}

fn hello(role: Role) -> Hello {
    Hello {
        version: VERSION,
        role,
        ..Hello::default()
    }
}

fn wait_until(what: &str, holds: impl Fn() -> bool) {
    let began = Instant::now();
    while !holds() {
        assert!(began.elapsed() < Duration::from_secs(5), "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_screen_that_goes_away_holds_nothing_live() {
    let daemon = start("leases");
    let mut session = RemoteSession::connect(&daemon.socket, hello(Role::Launcher)).unwrap();
    let first = session.frame().cards[0].key.clone();
    session.report_visibility(VisibilityReport {
        cards: [first].into(),
        context_panel: false,
    });
    session.handle_intent(Intent::CursorDown);
    wait_until("the listing is live", || {
        daemon.leases.load(Ordering::SeqCst) > 0
    });

    drop(session);

    wait_until("and then let go", || {
        daemon.leases.load(Ordering::SeqCst) == 0
    });
}

#[test]
fn a_client_that_does_not_read_delays_nobody_else() {
    let daemon = start("stalled");
    // Asks for frame after frame and reads none of them.
    let mut stalled = UnixStream::connect(&daemon.socket).unwrap();
    wire::write(&mut stalled, &Request::Hello(hello(Role::Toasts))).unwrap();
    for _ in 0..12 {
        wire::write(&mut stalled, &Request::Render).unwrap();
    }
    std::thread::sleep(Duration::from_millis(100));

    let began = Instant::now();
    let mut other = RemoteSession::connect(&daemon.socket, hello(Role::Launcher)).unwrap();
    other.handle_intent(Intent::CursorDown);
    assert!(!other.frame().cards.is_empty());
    assert!(
        began.elapsed() < Duration::from_millis(1000),
        "{:?}",
        began.elapsed()
    );
}

type Senders = Arc<Mutex<Vec<Sender<IntegratorEvent>>>>;

/// [`Live`], counting how often it is asked.
struct Counted(Arc<AtomicUsize>);

impl Provider for Counted {
    fn arranges(&self) -> Option<&dyn Arranges> {
        Some(&Live)
    }
    fn search(&self, q: &str, m: &[ModifierId], source: &dyn SourceAccess) -> SearchResult {
        self.0.fetch_add(1, Ordering::SeqCst);
        Live.search(q, m, source)
    }
}

/// Keeps what it is given to speak with.
struct Talks(Senders);

impl Integrator for Talks {
    fn serves(&self) -> Vec<RequestKind> {
        Vec::new()
    }
    fn invoke(&self, _: &InvocationRequest) -> Result<Outcome, Unavailable> {
        Err(Unavailable::NotApplicable)
    }
    fn subscriptions(&self) -> Vec<SubscriptionName> {
        vec![SubscriptionName("ticks".into())]
    }
    fn set_event_sender(&self, sender: Sender<IntegratorEvent>) {
        self.0.lock().unwrap().push(sender);
    }
}

/// Builds the Core again when told the config moved, as the daemon does.
struct Replacing {
    by_key: HashMap<SessionKey, Core>,
    searches: Arc<AtomicUsize>,
    senders: Senders,
    replace: Arc<AtomicBool>,
}

impl Host for Replacing {
    fn open(&mut self, hello: &Hello) -> Result<&mut Core, String> {
        let key = SessionKey {
            providers: hello.providers.clone(),
            role: hello.role,
        };
        if self.replace.swap(false, Ordering::SeqCst) {
            self.by_key.remove(&key);
        }
        Ok(self.by_key.entry(key).or_insert_with(|| {
            Core::new(
                vec![Box::new(Counted(self.searches.clone()))],
                Vec::new(),
                vec![Box::new(Talks(self.senders.clone()))],
            )
            .unwrap()
        }))
    }
    fn begin(&mut self, _: &Hello) {}
    fn core(&mut self, key: &SessionKey) -> Option<&mut Core> {
        self.by_key.get_mut(key)
    }
}

/// A Core's backends outlive it for a while. What they still say is not said
/// to the Core that took its place, though its leases have the same names.
#[test]
fn a_replaced_cores_backends_are_not_heard() {
    let searches = Arc::new(AtomicUsize::new(0));
    let senders = Senders::default();
    let replace = Arc::new(AtomicBool::new(false));

    let dir = std::env::temp_dir().join(format!("manifold-life-replaced-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let socket = dir.join("manifold/daemon.sock");
    let listener = socket::listen(&socket).unwrap();
    let (_stop, stopped) = channel();
    let (counted, kept, stale) = (searches.clone(), senders.clone(), replace.clone());
    std::thread::spawn(move || {
        let mut cores = Replacing {
            by_key: HashMap::new(),
            searches: counted,
            senders: kept,
            replace: stale,
        };
        serve(listener, &mut cores, &stopped).unwrap();
    });

    let connect = || {
        let mut session = RemoteSession::connect(&socket, hello(Role::Launcher)).unwrap();
        let first = session.frame().cards[0].key.clone();
        session.report_visibility(VisibilityReport {
            cards: [first].into(),
            context_panel: false,
        });
        session.handle_intent(Intent::CursorDown);
        session
    };
    let first = connect();
    drop(first);
    replace.store(true, Ordering::SeqCst);
    let mut second = connect();
    wait_until("both Cores were built", || {
        senders.lock().unwrap().len() == 2
    });
    second.frame();
    let before = searches.load(Ordering::SeqCst);
    let tick = |generation: usize| {
        let lease = Lease {
            element: LeaseElement::SelectionView,
            subscription: SubscriptionName("ticks".into()),
        };
        let _ = senders.lock().unwrap()[generation].send(IntegratorEvent::Invalidate(lease));
    };

    // A re-run happens at the next frame, so one is asked for.
    tick(0);
    std::thread::sleep(Duration::from_millis(600));
    second.frame();
    assert_eq!(
        searches.load(Ordering::SeqCst),
        before,
        "the old one was heard"
    );

    // The same words from the present one are.
    tick(1);
    std::thread::sleep(Duration::from_millis(600));
    second.frame();
    assert!(
        searches.load(Ordering::SeqCst) > before,
        "the listing was not run again"
    );
}

/// §15. A persistent client can retain its cursor and lease across repeated
/// launcher replacements, even when both ask for the same Providers.
#[test]
fn standing_and_launcher_have_separate_cursors_resets_and_leases() {
    let daemon = start("simultaneous");
    let open = |role| RemoteSession::connect(&daemon.socket, hello(role)).unwrap();
    let show = |session: &mut RemoteSession| {
        let card = session.frame().cards[0].key.clone();
        session.report_visibility(VisibilityReport {
            cards: [card].into(),
            context_panel: false,
        });
        session.handle_intent(Intent::CursorDown);
    };
    let mut standing = open(Role::Standing);
    standing.handle_intent(Intent::Insert('7'));
    show(&mut standing);
    let anchor = standing.frame().cursor.clone().unwrap();
    for _ in 0..25 {
        let mut launcher = open(Role::Launcher);
        assert_eq!(launcher.frame().tail, "");
        launcher.handle_intent(Intent::Insert('3'));
        show(&mut launcher);
        wait_until("both visible", || daemon.leases.load(Ordering::SeqCst) == 2);
        let mut replacement = open(Role::Launcher);
        assert_eq!(replacement.frame().tail, "");
        drop(launcher);
        assert_eq!(daemon.leases.load(Ordering::SeqCst), 2);
        drop(replacement);
        wait_until("only standing remains visible", || {
            daemon.leases.load(Ordering::SeqCst) == 1
        });
        assert_eq!(standing.frame().tail, "7");
        assert_eq!(standing.frame().cursor.as_ref(), Some(&anchor));
    }
    drop(standing);
    wait_until("last lease released", || {
        daemon.leases.load(Ordering::SeqCst) == 0
    });
}
