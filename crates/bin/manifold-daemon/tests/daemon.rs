//! The real daemon binary, on a socket of its own, with the Providers that read
//! nothing of the user's (`counter`, `system`).

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use manifold_core::Intent;
use manifold_session::{Connect, Hello, RemoteSession, Session, VERSION};

struct Running {
    child: Child,
    runtime: PathBuf,
}

impl Running {
    fn start(name: &str) -> Self {
        let runtime =
            std::env::temp_dir().join(format!("manifold-bin-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&runtime);
        std::fs::create_dir_all(&runtime).unwrap();
        let child = Command::new(env!("CARGO_BIN_EXE_manifold-daemon"))
            .env("XDG_RUNTIME_DIR", &runtime)
            // The config is the user's, and this test is not about it.
            .env("XDG_CONFIG_HOME", runtime.join("config"))
            .env_remove("LISTEN_FDS")
            .env_remove("LISTEN_PID")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let running = Self { child, runtime };
        let socket = running.socket();
        let began = Instant::now();
        while !socket.exists() {
            assert!(
                began.elapsed() < Duration::from_secs(10),
                "the daemon never listened"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        running
    }

    fn socket(&self) -> PathBuf {
        self.runtime.join("manifold/daemon.sock")
    }

    fn connect(&self, providers: &str) -> Result<RemoteSession, Connect> {
        RemoteSession::connect(
            &self.socket(),
            Hello {
                version: VERSION,
                providers: Some(providers.into()),
                ..Hello::default()
            },
        )
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.runtime);
    }
}

#[test]
fn a_session_is_served_and_the_next_one_starts_empty() {
    let daemon = Running::start("serve");
    {
        let mut first = daemon.connect("counter").unwrap();
        for character in "cou".chars() {
            first.handle_intent(Intent::Insert(character));
        }
        let frame = first.frame();
        assert_eq!(frame.tail, "cou");
        assert!(!frame.cards.is_empty(), "something answers to cou");
    }
    let mut second = daemon.connect("counter").unwrap();
    assert_eq!(second.frame().tail, "");
}

#[test]
fn a_name_that_is_not_a_provider_is_refused_and_does_not_end_the_daemon() {
    let daemon = Running::start("refuse");
    for bad in ["nonesuch", "counter,nonesuch", ""] {
        match daemon.connect(bad) {
            Err(Connect::Refused(why)) => assert!(why.contains("unrecognised"), "{why}"),
            Err(other) => panic!("{other}"),
            Ok(_) => panic!("{bad:?} was served"),
        }
    }
    assert!(daemon.connect("counter").is_ok(), "it is still there");
}

#[test]
fn the_socket_and_its_directory_are_closed_to_everyone_else() {
    use std::os::unix::fs::PermissionsExt;
    let daemon = Running::start("modes");
    let socket = daemon.socket();
    let mode =
        |path: &std::path::Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&socket), 0o600);
    assert_eq!(mode(socket.parent().unwrap()), 0o700);
}

#[test]
fn two_kinds_of_session_are_two_cores() {
    let daemon = Running::start("kinds");
    let mut counter = daemon.connect("counter").unwrap();
    let mut system = daemon.connect("system").unwrap();
    // The newer session has the screen; the older one was cut off, not mixed in.
    counter.frame();
    assert!(counter.ended());
    system.handle_intent(Intent::Insert('x'));
    assert_eq!(system.frame().tail, "x");
}

#[test]
fn the_daemon_cannot_be_read_by_another_process_of_the_same_user() {
    use std::os::unix::fs::MetadataExt;
    let daemon = Running::start("dumpable");
    // A process that is not dumpable has its private /proc entries (environ, mem) owned by root, which
    // is what stops ptrace and /proc/<pid>/mem from another process of ours.
    let owner = std::fs::metadata(format!("/proc/{}/environ", daemon.child.id()))
        .unwrap()
        .uid();
    assert_eq!(owner, 0, "the daemon is dumpable");
}

#[test]
fn a_live_value_on_a_visible_card_is_pushed_without_being_asked() {
    let daemon = Running::start("push");
    let mut session = daemon.connect("system").unwrap();
    for character in "cpu".chars() {
        session.handle_intent(Intent::Insert(character));
    }
    let frame = session.frame().clone();
    assert!(
        frame
            .cards
            .iter()
            .any(|card| !card.spec.bound_slots.is_empty()),
        "something is live"
    );
    let wake = session.waker().unwrap();

    // Nothing is on screen yet, so nothing is owed.
    assert!(
        wake.recv_timeout(Duration::from_millis(1500)).is_err(),
        "pushed with no lease"
    );
    assert!(!session.changed());

    session.report_visibility(manifold_core::VisibilityReport {
        cards: frame.cards.iter().map(|card| card.key.clone()).collect(),
        context_panel: false,
    });
    wake.recv_timeout(Duration::from_secs(5))
        .expect("a value was pushed once it was visible");
    assert!(session.changed());
    assert!(!session.changed(), "and it is taken once");
}

fn has_card(session: &mut RemoteSession, text: &str, name: &str) -> bool {
    for character in text.chars() {
        session.handle_intent(Intent::Insert(character));
    }
    std::thread::sleep(Duration::from_millis(150));
    session
        .frame()
        .cards
        .iter()
        .any(|card| card.spec.primary == name)
}

#[test]
fn editing_the_config_applies_on_the_next_launch_with_nothing_to_restart() {
    use std::os::unix::fs::PermissionsExt;
    let daemon = Running::start("reload");
    let file = daemon.runtime.join("config/manifold/config.toml");
    let write = |text: &str| {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, text).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    };

    assert!(!has_card(
        &mut daemon.connect("system,saved").unwrap(),
        "busy",
        "Busy cores"
    ));

    write("[[search]]\nname = \"Busy cores\"\nquery = \"#cpu\"\n");
    assert!(
        has_card(
            &mut daemon.connect("system,saved").unwrap(),
            "busy",
            "Busy cores"
        ),
        "the saved search appeared without a restart"
    );

    write("[[search]]\nname = \"Quiet disks\"\nquery = \"#disk\"\n");
    let mut session = daemon.connect("system,saved").unwrap();
    assert!(
        !has_card(&mut session, "busy", "Busy cores"),
        "and the old one is gone"
    );
}
