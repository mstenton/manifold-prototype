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
        Self::start_with(name, &[])
    }

    fn start_with(name: &str, extra: &[(&str, &std::ffi::OsStr)]) -> Self {
        let runtime =
            std::env::temp_dir().join(format!("manifold-bin-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&runtime);
        std::fs::create_dir_all(&runtime).unwrap();
        let child = Command::new(env!("CARGO_BIN_EXE_manifold-daemon"))
            .env("XDG_RUNTIME_DIR", &runtime)
            // The config is the user's, and this test is not about it.
            .env("XDG_CONFIG_HOME", runtime.join("config"))
            .envs(extra.iter().copied())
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
fn a_provider_named_twice_is_served_once_and_does_not_end_the_daemon() {
    let daemon = Running::start("twice");
    let mut session = daemon.connect("system,counter,system").unwrap();
    for character in "#cpu ".chars() {
        session.handle_intent(Intent::Insert(character));
    }
    assert_eq!(session.frame().tokens.len(), 1);
    assert!(!session.ended());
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

/// The default session's Providers are the config's to say, so the first launch
/// after an edit must not be completed from the file as it was (§14).
#[test]
fn the_first_default_launch_after_an_edit_uses_the_edited_file() {
    use std::os::unix::fs::PermissionsExt;
    let daemon = Running::start("redefault");
    let file = daemon.runtime.join("config/manifold/config.toml");
    // `#cpu` commits to a chip only where the system Provider is there.
    let knows_cpu = || {
        let mut session = RemoteSession::connect(
            &daemon.socket(),
            Hello {
                version: VERSION,
                providers: None,
                ..Hello::default()
            },
        )
        .unwrap();
        for character in "#cpu ".chars() {
            session.handle_intent(Intent::Insert(character));
        }
        !session.frame().tokens.is_empty()
    };
    assert!(
        knows_cpu(),
        "the system Provider is part of the default session"
    );

    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "[providers]\ndisable = [\"system\"]\n").unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();

    assert!(!knows_cpu(), "and is gone on the very next launch");
}

#[test]
fn a_program_is_started_in_the_launchers_environment_and_not_the_daemons() {
    use std::os::unix::fs::PermissionsExt;
    let daemon = Running::start("environment");
    let ran = daemon.runtime.join("ran");
    std::fs::create_dir_all(&ran).unwrap();
    let file = daemon.runtime.join("config/manifold/config.toml");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(
        &file,
        format!(
            "[[command]]\nname = \"Show env\"\nfor = {{ kind = \"Counter\" }}\n\
             argv = [\"sh\", \"-c\", \"echo [$MANIFOLD_MARK][$XDG_CONFIG_HOME] > {}/out\"]\n",
            ran.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();

    // What the launcher had: its own variables and none of the daemon's
    // (XDG_CONFIG_HOME is set for the daemon above, and not here).
    let mut variables = vec![
        (b"MANIFOLD_MARK".to_vec(), b"from-the-launcher".to_vec()),
        (
            b"PATH".to_vec(),
            std::env::var_os("PATH")
                .unwrap()
                .as_encoded_bytes()
                .to_vec(),
        ),
    ];
    variables.sort();
    let mut session = RemoteSession::connect(
        &daemon.socket(),
        Hello {
            version: VERSION,
            providers: Some("counter".into()),
            environment: Some(manifold_session::Environment(variables)),
            ..Hello::default()
        },
    )
    .unwrap();
    // A persistent client may provide a stale environment. It must not
    // overwrite the one the foreground launcher just supplied (§15).
    let mut standing = RemoteSession::connect(
        &daemon.socket(),
        Hello {
            version: VERSION,
            providers: Some("counter".into()),
            role: manifold_session::Role::Standing,
            environment: Some(manifold_session::Environment(vec![(
                b"MANIFOLD_MARK".to_vec(),
                b"stale".to_vec(),
            )])),
            ..Hello::default()
        },
    )
    .unwrap();
    assert!(!standing.frame().cards.is_empty());
    session.frame();
    session.handle_intent(Intent::ShowActions);
    let offered: Vec<_> = session
        .frame()
        .cards
        .iter()
        .map(|c| c.spec.primary.clone())
        .collect();
    for _ in 0..offered
        .iter()
        .position(|name| name == "Show env")
        .expect("offered")
    {
        session.handle_intent(Intent::CursorDown);
    }
    session.frame();
    session.handle_intent(Intent::Activate);

    let out = ran.join("out");
    let began = Instant::now();
    while !out.exists() || std::fs::metadata(&out).unwrap().len() == 0 {
        assert!(
            began.elapsed() < Duration::from_secs(5),
            "the program never ran"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        std::fs::read_to_string(&out).unwrap().trim(),
        "[from-the-launcher][]"
    );
}

/// A private session bus, so this never touches the user's own, and its notifications.
struct Bus {
    child: Child,
    address: String,
}

impl Bus {
    fn start() -> Self {
        use std::io::BufRead;
        let mut child = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("dbus-daemon");
        let mut address = String::new();
        std::io::BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        Self {
            child,
            address: address.trim().to_string(),
        }
    }

    fn busctl(&self, args: &[&str]) -> Option<String> {
        let out = Command::new("busctl")
            .arg("--user")
            .args(args)
            .env("DBUS_SESSION_BUS_ADDRESS", &self.address)
            .output()
            .ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    }

    fn notify(&self, summary: &str, body: &str) -> bool {
        self.busctl(&[
            "call",
            "org.freedesktop.Notifications",
            "/org/freedesktop/Notifications",
            "org.freedesktop.Notifications",
            "Notify",
            "susssasa{sv}i",
            "mail",
            "0",
            "",
            summary,
            body,
            "2",
            "reply",
            "Reply",
            "0",
            "5000",
        ])
        .is_some()
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn find(session: &mut RemoteSession, text: &str, name: &str) -> bool {
    for _ in 0..text.len() {
        session.handle_intent(Intent::DeleteBackward);
    }
    for character in text.chars() {
        session.handle_intent(Intent::Insert(character));
    }
    std::thread::sleep(Duration::from_millis(100));
    session
        .frame()
        .cards
        .iter()
        .any(|card| card.spec.primary == name)
}

#[test]
fn a_notification_sent_on_the_bus_is_kept_sealed_and_found_in_the_launcher() {
    let bus = Bus::start();
    let state = std::env::temp_dir().join(format!("manifold-state-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&state);
    let daemon = Running::start_with(
        "notifications",
        &[
            ("DBUS_SESSION_BUS_ADDRESS", bus.address.as_ref()),
            ("XDG_STATE_HOME", state.as_ref()),
        ],
    );

    // The daemon takes the name shortly after it starts; nothing is waited on
    // but the name itself.
    let began = Instant::now();
    while !bus.notify("Your code is 481516", "do not share") {
        assert!(
            began.elapsed() < Duration::from_secs(10),
            "no notification server on the bus"
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    let mut session = daemon.connect("notifications").unwrap();
    assert!(
        find(&mut session, "481516", "Your code is 481516"),
        "it is in the history"
    );
    // Not offered to a search that did not address it (§8.5).
    let mut global = daemon.connect("notifications,system").unwrap();
    assert!(
        !find(&mut global, "481516", "Your code is 481516"),
        "addressed only"
    );

    // On disk it is sealed.
    let file = state.join("manifold/notifications");
    let began = Instant::now();
    while !file.exists() {
        assert!(began.elapsed() < Duration::from_secs(5), "never saved");
        std::thread::sleep(Duration::from_millis(20));
    }
    let bytes = std::fs::read(&file).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(
        !text.contains("481516") && !text.contains("do not share"),
        "readable on disk"
    );
    let _ = std::fs::remove_dir_all(&state);
}

#[test]
fn the_history_survives_a_restart_and_a_dismissed_notification_does_not() {
    let bus = Bus::start();
    let state = std::env::temp_dir().join(format!("manifold-state-r-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&state);
    let extra: [(&str, &std::ffi::OsStr); 2] = [
        ("DBUS_SESSION_BUS_ADDRESS", bus.address.as_ref()),
        ("XDG_STATE_HOME", state.as_ref()),
    ];
    {
        let daemon = Running::start_with("restart-a", &extra);
        let began = Instant::now();
        while !bus.notify("First thing", "") {
            assert!(began.elapsed() < Duration::from_secs(10), "no server");
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(bus.notify("Second thing", ""));
        let mut session = daemon.connect("notifications").unwrap();
        assert!(find(&mut session, "thing", "Second thing"));
        // Dismiss the Second (it is first in the list: newest).
        session.handle_intent(Intent::ShowActions);
        let offered: Vec<_> = session
            .frame()
            .cards
            .iter()
            .map(|c| c.spec.primary.clone())
            .collect();
        for _ in 0..offered
            .iter()
            .position(|name| name == "Dismiss")
            .expect("dismiss offered")
        {
            session.handle_intent(Intent::CursorDown);
        }
        session.frame();
        session.handle_intent(Intent::Activate);
        std::thread::sleep(Duration::from_millis(200));
    }
    // A new daemon, the same login: what was kept is there, what was dismissed is not.
    let daemon = Running::start_with("restart-b", &extra);
    let mut session = daemon.connect("notifications").unwrap();
    let began = Instant::now();
    while !find(&mut session, "thing", "First thing") {
        assert!(
            began.elapsed() < Duration::from_secs(5),
            "the history did not come back"
        );
    }
    assert!(
        !find(&mut session, "thing", "Second thing"),
        "a dismissed one came back"
    );
    let _ = std::fs::remove_dir_all(&state);
}

#[test]
fn a_session_that_names_no_providers_is_the_default_session() {
    // A frontend that is not this project's Rust one (the shell) cannot compute
    // which Providers the config turned off, so it asks for the default and the
    // daemon says what that is.
    let daemon = Running::start("default");
    let mut session = RemoteSession::connect(
        &daemon.socket(),
        Hello {
            version: VERSION,
            providers: None,
            ..Hello::default()
        },
    )
    .expect("the default session is served");
    // Typing reaches the global session's Providers, so it answers.
    for character in "cou".chars() {
        session.handle_intent(Intent::Insert(character));
    }
    assert!(!session.frame().cards.is_empty());
}

#[test]
fn the_ways_in_are_the_defaults_and_what_the_config_adds() {
    use manifold_session::{Reply, Request, wire};
    use std::io::BufReader;
    use std::os::unix::fs::PermissionsExt;
    let daemon = Running::start("presets");
    let file = daemon.runtime.join("config/manifold/config.toml");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(
        &file,
        "[[preset]]\nname = \"folders\"\nkey = \"p\"\nproviders = \"files\"\nstart = \"#dir\"\n\
         [[preset]]\nname = \"nowhere\"\nproviders = \"nonesuch\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();

    let mut stream = std::os::unix::net::UnixStream::connect(daemon.socket()).unwrap();
    let mut replies = BufReader::new(stream.try_clone().unwrap());
    let hello = Request::Hello(Hello {
        version: VERSION,
        providers: Some("counter".into()),
        ..Hello::default()
    });
    wire::write(&mut stream, &hello).unwrap();
    wire::read::<Reply>(&mut replies).unwrap();
    wire::write(&mut stream, &Request::Presets).unwrap();
    // A value pushed meanwhile is not the answer.
    let presets = loop {
        match wire::read::<Reply>(&mut replies).unwrap() {
            Some(Reply::Presets(presets)) => break presets,
            Some(Reply::Changed) => {}
            other => panic!("no presets: {other:?}"),
        }
    };
    let named = |name: &str| presets.iter().find(|preset| preset.name == name);
    assert_eq!(named("folders").unwrap().key.as_deref(), Some("p"));
    assert_eq!(named("pass").unwrap().key, None, "its key was taken");
    assert!(named("windows").unwrap().step);
    assert!(named("nowhere").is_none());
}
