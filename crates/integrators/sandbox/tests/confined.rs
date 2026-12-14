//! A worker really is confined, and an Integrator behind it really works.
//! Nothing here reads the user's files: the "secret" is a file in a temp dir.

use std::{
    any::Any, net::TcpListener, path::PathBuf, process::Command, sync::mpsc::channel,
    time::Duration,
};

use manifold_integrator::Integrator;
use manifold_integrator_sandbox::{Codec, Remote};
use manifold_vocab::{
    IntegratorEvent, InvocationRequest, Lease, LeaseElement, Outcome, PremiseFailure,
    PremiseRequest, RequestKind, SourceRequest, SubscriptionName, Unavailable,
};

struct Dirs {
    allowed: PathBuf,
    secret: PathBuf,
    elsewhere: PathBuf,
    refused_socket: PathBuf,
    allowed_socket: PathBuf,
}

fn dirs(name: &str) -> Dirs {
    let root = std::env::temp_dir().join(format!("manifold-sandbox-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("allowed")).unwrap();
    std::fs::create_dir_all(root.join("outside")).unwrap();
    std::fs::write(root.join("outside/secret"), b"s").unwrap();
    Dirs {
        allowed: root.join("allowed"),
        secret: root.join("outside/secret"),
        elsewhere: root.join("outside/new"),
        refused_socket: root.join("outside/refused.sock"),
        allowed_socket: root.join("allowed.sock"),
    }
}

fn codecs() -> Vec<Codec> {
    vec![
        Codec::new::<String, String>("echo"),
        Codec::invoke::<String>("shout"),
        Codec::probe::<u32>("even", Duration::from_secs(7)),
    ]
}

fn worker(dirs: &Dirs, port: u16) -> Result<Remote, String> {
    let (allowed, secret, elsewhere) = (
        dirs.allowed.clone(),
        dirs.secret.clone(),
        dirs.elsewhere.clone(),
    );
    let (refused_socket, allowed_socket) =
        (dirs.refused_socket.clone(), dirs.allowed_socket.clone());
    Remote::start(
        move || {
            let mut command = Command::new(env!("CARGO_BIN_EXE_sandbox-test-worker"));
            command
                .env("ALLOWED_DIR", &allowed)
                .env("SECRET_FILE", &secret)
                .env("WRITE_ELSEWHERE", &elsewhere)
                .env("REFUSED_SOCKET", &refused_socket)
                .env("ALLOWED_SOCKET", &allowed_socket)
                .env("REFUSED_PORT", port.to_string());
            command
        },
        codecs(),
    )
}

fn ask(remote: &Remote, text: &str) -> Result<String, manifold_vocab::Unavailable> {
    let payload: Box<dyn Any + Send + Sync> = Box::new(text.to_string());
    let answer = remote.source(&SourceRequest {
        kind: RequestKind("echo".into()),
        payload,
    })?;
    Ok(*answer.payload.downcast::<String>().unwrap())
}

#[test]
fn the_worker_can_do_what_its_manifest_says_and_nothing_else() {
    let dirs = dirs("manifest");
    // A port something is listening on, so a refusal is the sandbox's and not
    // the network's.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_ok());

    // Two Unix sockets with something listening: the manifest names one.
    let _refused = std::os::unix::net::UnixListener::bind(&dirs.refused_socket).unwrap();
    let _allowed = std::os::unix::net::UnixListener::bind(&dirs.allowed_socket).unwrap();
    let remote = worker(&dirs, port).expect("worker starts and confines");
    let said = ask(&remote, "hi").unwrap();
    assert_eq!(
        said,
        "hi! read_secret=false write_elsewhere=false write_allowed=true connect=false udp=false unshare=false socket_refused=false socket_allowed=true"
    );
    assert!(!dirs.elsewhere.exists());
}

#[test]
fn a_subscription_reaches_the_lease_holder_once_per_lease() {
    let dirs = dirs("lease");
    let remote = worker(&dirs, 1).unwrap();
    let (sender, events) = channel();
    remote.set_event_sender(sender);
    let lease = |card: &str| Lease {
        element: LeaseElement::Section(manifold_vocab::SectionId(card.into())),
        subscription: SubscriptionName("echo.changed".into()),
    };
    remote.grant_lease(&lease("a"));
    remote.grant_lease(&lease("b"));
    // The worker announces the subscription; each lease holding it is told.
    let mut told = Vec::new();
    while let Ok(IntegratorEvent::Invalidate(l)) = events.recv_timeout(Duration::from_secs(2)) {
        told.push(l);
        if told.len() == 2 {
            break;
        }
    }
    assert_eq!(told.len(), 2);
    assert_ne!(told[0], told[1]);
}

#[test]
fn holders_of_one_worker_each_hear_only_their_own_leases() {
    let dirs = dirs("holders");
    let first = worker(&dirs, 1).unwrap();
    let second = first.another();
    let (to_first, first_hears) = channel();
    let (to_second, second_hears) = channel();
    first.set_event_sender(to_first);
    second.set_event_sender(to_second);
    let lease = |card: &str| Lease {
        element: LeaseElement::Section(manifold_vocab::SectionId(card.into())),
        subscription: SubscriptionName("echo.changed".into()),
    };
    let (mine, yours) = (lease("mine"), lease("yours"));
    first.grant_lease(&mine);
    second.grant_lease(&yours);
    let heard = |events: &std::sync::mpsc::Receiver<IntegratorEvent>| {
        let mut told = Vec::new();
        while let Ok(IntegratorEvent::Invalidate(lease)) =
            events.recv_timeout(Duration::from_millis(700))
        {
            told.push(lease);
        }
        told
    };
    let (first_told, second_told) = (heard(&first_hears), heard(&second_hears));
    assert!(first_told.contains(&mine) && !first_told.contains(&yours));
    assert!(second_told.contains(&yours) && !second_told.contains(&mine));
    // One going away leaves the worker serving the other: the answer still comes.
    drop(first);
    assert_eq!(
        ask(&second, "hi").map(|text| text.starts_with("hi!")),
        Ok(true)
    );
}

#[test]
fn a_program_that_never_says_hello_is_not_an_integrator() {
    // A worker that cannot confine itself exits before saying anything (see
    // `serve`), which from here looks like any program that is not a worker.
    let started = Remote::start(|| Command::new("true"), vec![]);
    assert!(started.is_err(), "no hello, no Integrator");
}

#[test]
fn workers_come_and_go_without_leaving_the_next_one_unable_to_start() {
    let dirs = dirs("again");
    drop(worker(&dirs, 1).unwrap());
    assert!(worker(&dirs, 1).is_ok());
}

#[test]
fn an_action_and_a_question_cross_and_come_back_as_what_they_were() {
    let dirs = dirs("ops");
    let remote = worker(&dirs, 1).unwrap();
    let shout = |text: &str| {
        remote.invoke(&InvocationRequest {
            kind: RequestKind("shout".into()),
            payload: Box::new(text.to_string()),
        })
    };
    assert_eq!(shout("gone"), Ok(Outcome::SubjectGone));
    assert_eq!(shout("mail"), Ok(Outcome::ShownIn(vec!["mail".into()])));
    assert_eq!(
        shout("secret"),
        Ok(Outcome::NeedsSecret(manifold_vocab::SecretPrompt {
            purpose: "Unlock",
            secret: "passphrase"
        }))
    );

    let even = |n: u32| {
        remote.probe(&PremiseRequest::new(
            RequestKind("even".into()),
            PremiseFailure::NotRelevant,
            n,
        ))
    };
    assert_eq!(even(4), Ok(true));
    assert_eq!(even(5), Ok(false));
    assert_eq!(remote.probes(), vec![RequestKind("even".into())]);
    assert_eq!(
        remote.probe_freshness(RequestKind("even".into())),
        Duration::from_secs(7)
    );
    // A kind with no codec is refused here, not sent.
    assert_eq!(
        remote.invoke(&InvocationRequest {
            kind: RequestKind("other".into()),
            payload: Box::new(String::new())
        }),
        Err(Unavailable::Failed)
    );
}

#[test]
fn a_worker_that_dies_is_started_again_and_told_what_was_wanted() {
    let dirs = dirs("restart");
    let remote = worker(&dirs, 1).unwrap();
    let (sender, events) = channel();
    remote.set_event_sender(sender);
    let lease = Lease {
        element: LeaseElement::Section(manifold_vocab::SectionId("a".into())),
        subscription: SubscriptionName("echo.changed".into()),
    };
    remote.grant_lease(&lease);
    events.recv_timeout(Duration::from_secs(2)).unwrap();

    // It dies on this request, and the caller is told so and not left waiting.
    let started = std::time::Instant::now();
    assert_eq!(ask(&remote, "die"), Err(Unavailable::Failed));
    assert!(started.elapsed() < Duration::from_millis(400));

    // While it is down, nothing waits.
    assert!(ask(&remote, "hi").is_err());
    // Once it is up the lease holder is told to look again, and the answers are back.
    assert!(matches!(
        events.recv_timeout(Duration::from_secs(10)),
        Ok(IntegratorEvent::Invalidate(_))
    ));
    // The re-grant reached the new worker, which answers a grant with an event.
    assert!(events.recv_timeout(Duration::from_secs(2)).is_ok());
    assert!(ask(&remote, "back").unwrap().starts_with("back!"));
}

#[test]
fn the_session_environment_reaches_only_a_worker_that_was_given_it() {
    let dirs = dirs("env");
    manifold_integrator::environment::set(Some(vec![(
        "MANIFOLD_FORWARDED".into(),
        "from the session".into(),
    )]));
    let plain = worker(&dirs, 1).unwrap();
    assert_eq!(ask(&plain, "env").unwrap(), "none");
    let given = worker(&dirs, 1)
        .unwrap()
        .forwarding_the_session_environment();
    assert_eq!(ask(&given, "env").unwrap(), "from the session");
    // A change reaches it on the next call.
    manifold_integrator::environment::set(Some(vec![(
        "MANIFOLD_FORWARDED".into(),
        "changed".into(),
    )]));
    assert_eq!(ask(&given, "env").unwrap(), "changed");
    manifold_integrator::environment::set(None);
}

fn level(element: LeaseElement) -> Lease {
    Lease {
        element,
        subscription: SubscriptionName("level".into()),
    }
}

fn read_level(
    events: &std::sync::mpsc::Receiver<IntegratorEvent>,
    expected: &Lease,
) -> Result<String, Unavailable> {
    loop {
        if let IntegratorEvent::Latest(batch) = events.recv_timeout(Duration::from_secs(4)).unwrap()
        {
            let mut drained = batch.drain();
            let item = drained.next().unwrap();
            assert_eq!(&item.lease, expected);
            assert_eq!(item.field, "level");
            assert!(drained.next().is_none());
            return item.value;
        }
    }
}

#[test]
fn a_stalled_holder_gets_one_latest_value_and_does_not_delay_controls() {
    let remote = worker(&dirs("pressure"), 1).unwrap();
    let second = remote.another();
    let (tx, events) = channel();
    let (slow_tx, slow) = channel();
    remote.set_event_sender(tx);
    second.set_event_sender(slow_tx);
    let a = level(LeaseElement::ContextPanel);
    let b = level(LeaseElement::SelectionView);
    remote.grant_lease(&a);
    assert_eq!(read_level(&events, &a).unwrap(), "0");
    second.grant_lease(&b);
    assert_eq!(read_level(&slow, &b).unwrap(), "0");
    assert_eq!(ask(&remote, "failure").unwrap(), "failure");
    assert_eq!(read_level(&events, &a), Err(Unavailable::TimedOut));
    ask(&remote, "burst").unwrap();
    let mut times = Vec::new();
    let started = std::time::Instant::now();
    loop {
        let value = read_level(&events, &a).unwrap();
        let now = std::time::Instant::now();
        assert!(matches!(
            remote.invoke(&InvocationRequest {
                kind: RequestKind("shout".into()),
                payload: Box::new("control".to_string())
            }),
            Ok(Outcome::ShownIn(_))
        ));
        times.push(now.elapsed());
        if value == "50000" {
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(5));
    }
    times.sort();
    eprintln!(
        "50000 samples, {} commands, median {:?}, max {:?}",
        times.len(),
        times[times.len() / 2],
        times.last().unwrap()
    );
    assert_eq!(read_level(&slow, &b).unwrap(), "50000");
    assert!(slow.try_recv().is_err());
    drop(remote);
    assert_eq!(ask(&second, "watching").unwrap(), "true");
    second.release_lease(&b);
    assert_eq!(ask(&second, "watching").unwrap(), "false");
}

#[test]
fn churn_discards_old_values_and_restart_never_replays_an_interrupted_action() {
    let dirs = dirs("churn");
    let remote = worker(&dirs, 1).unwrap();
    let (tx, events) = channel();
    remote.set_event_sender(tx);
    let lease = level(LeaseElement::SelectionView);
    for _ in 0..100 {
        remote.grant_lease(&lease);
        remote.release_lease(&lease);
    }
    assert_eq!(ask(&remote, "watching").unwrap(), "false");
    for event in events.try_iter() {
        let IntegratorEvent::Latest(batch) = event else {
            panic!()
        };
        assert_eq!(batch.drain().count(), 0);
    }
    remote.grant_lease(&lease);
    assert_eq!(read_level(&events, &lease).unwrap(), "0");
    ask(&remote, "burst").unwrap();
    let _ = read_level(&events, &lease);
    remote.release_lease(&lease);
    remote.grant_lease(&lease);
    assert_eq!(ask(&remote, "watching").unwrap(), "true");
    // A cancelled wakeup may still be queued. Observe the next snapshot.
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    loop {
        let event = events
            .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
            .unwrap();
        if let IntegratorEvent::Latest(batch) = event
            && let Some(bound) = batch.drain().next()
        {
            assert_eq!(bound.value.unwrap(), "0");
            break;
        }
    }
    assert!(matches!(
        remote.invoke(&InvocationRequest {
            kind: RequestKind("shout".into()),
            payload: Box::new("interrupt".to_string())
        }),
        Err(Unavailable::Failed)
    ));
    assert_eq!(read_level(&events, &lease), Err(Unavailable::Failed));
    assert_eq!(read_level(&events, &lease).unwrap(), "0");
    assert_eq!(ask(&remote, "watching").unwrap(), "true");
    assert!(dirs.allowed.join("invoked").exists());
    assert!(!dirs.allowed.join("replayed").exists());
}

#[test]
fn a_worker_that_stops_reading_cannot_block_the_callers_pipe_write() {
    let dirs = dirs("stalled");
    let worker = worker(&dirs, 1).unwrap();
    let stalled = worker.another();
    let start = std::time::Instant::now();
    let waiting = std::thread::spawn(move || ask(&stalled, "stall"));
    while !dirs.allowed.join("stalled").exists() {
        assert!(start.elapsed() < Duration::from_secs(2));
        std::thread::sleep(Duration::from_millis(1));
    }
    // Larger than the pipe. Without independent writing the timeout would
    // start only after the worker woke up three seconds later.
    let now = std::time::Instant::now();
    assert_eq!(
        ask(&worker, &"x".repeat(1024 * 1024)),
        Err(Unavailable::TimedOut)
    );
    assert!(now.elapsed() < Duration::from_secs(2));
    assert_eq!(waiting.join().unwrap(), Err(Unavailable::TimedOut));
}

#[test]
fn a_single_socket_grant_rejects_directories_and_symlinks() {
    let d = dirs("socket-kind");
    std::fs::create_dir(&d.allowed_socket).unwrap();
    assert!(worker(&d, 1).is_err());
    let d = dirs("socket-link");
    let _listener = std::os::unix::net::UnixListener::bind(&d.refused_socket).unwrap();
    std::os::unix::fs::symlink(&d.refused_socket, &d.allowed_socket).unwrap();
    assert!(worker(&d, 1).is_err());
}
