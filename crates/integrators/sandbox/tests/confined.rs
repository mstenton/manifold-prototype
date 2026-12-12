//! A worker really is confined, and an Integrator behind it really works.
//! Nothing here reads the user's files: the "secret" is a file in a temp dir.

use std::{
    any::Any, net::TcpListener, path::PathBuf, process::Command, sync::mpsc::channel,
    time::Duration,
};

use manifold_integrator::Integrator;
use manifold_integrator_sandbox::{Codec, Remote};
use manifold_vocab::{
    IntegratorEvent, Lease, LeaseElement, RequestKind, SourceRequest, SubscriptionName,
};

struct Dirs {
    allowed: PathBuf,
    secret: PathBuf,
    elsewhere: PathBuf,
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
    }
}

fn worker(dirs: &Dirs, port: u16) -> Result<Remote, String> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_sandbox-test-worker"));
    command
        .env("ALLOWED_DIR", &dirs.allowed)
        .env("SECRET_FILE", &dirs.secret)
        .env("WRITE_ELSEWHERE", &dirs.elsewhere)
        .env("REFUSED_PORT", port.to_string());
    Remote::start(command, vec![Codec::new::<String, String>("echo")])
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

    let remote = worker(&dirs, port).expect("worker starts and confines");
    let said = ask(&remote, "hi").unwrap();
    assert_eq!(
        said,
        "hi! read_secret=false write_elsewhere=false write_allowed=true connect=false"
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
fn a_program_that_never_says_hello_is_not_an_integrator() {
    // A worker that cannot confine itself exits before saying anything (see
    // `serve`), which from here looks like any program that is not a worker.
    let started = Remote::start(Command::new("true"), vec![]);
    assert!(started.is_err(), "no hello, no Integrator");
}

#[test]
fn workers_come_and_go_without_leaving_the_next_one_unable_to_start() {
    let dirs = dirs("again");
    drop(worker(&dirs, 1).unwrap());
    assert!(worker(&dirs, 1).is_ok());
}
