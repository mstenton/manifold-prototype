//! What a connection's end lets go of, and what one client cannot do to another.

use std::collections::HashMap;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicIsize, Ordering},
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
    InvocationRequest, Item, ItemId, Lease, LiveOrdering, LiveResultSet, ModifierId, Outcome,
    PresentationHints, Registrations, RequestKind, SubscriptionName, Unavailable,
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
