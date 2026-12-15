//! §1.2 daemon-to-Frame baseline. Run only under scripts/audio-private.
use manifold_core::Intent;
use manifold_session::{Hello, RemoteSession, Session, VERSION};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

struct Daemon(Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn counters(pid: u32) -> (u64, u64, u64) {
    let root = format!("/proc/{pid}");
    let stat = std::fs::read_to_string(format!("{root}/stat")).unwrap();
    let ticks = stat
        .split_whitespace()
        .skip(13)
        .take(2)
        .map(|n| n.parse::<u64>().unwrap())
        .sum();
    let status = std::fs::read_to_string(format!("{root}/status")).unwrap();
    let rss = status
        .lines()
        .find(|s| s.starts_with("VmRSS:"))
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    let switches = std::fs::read_dir(format!("{root}/task"))
        .unwrap()
        .flatten()
        .filter_map(|t| std::fs::read_to_string(t.path().join("status")).ok())
        .flat_map(|s| {
            s.lines()
                .filter(|l| l.starts_with("voluntary_ctxt_switches:"))
                .map(|l| l.split_whitespace().nth(1).unwrap().parse::<u64>().unwrap())
                .collect::<Vec<_>>()
        })
        .sum();
    (ticks, rss, switches)
}

#[test]
#[ignore = "needs private services and synthetic player"]
fn audio_baseline() {
    assert!(std::env::var("HOME").unwrap().starts_with("/tmp/mf-audio-"));
    let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap());
    assert_eq!(
        std::env::var("PULSE_SERVER").unwrap(),
        format!("unix:{}/run/pulse/native", home.display())
    );
    for sample in 0..11 {
        let runtime = home.join(format!("daemon-{sample}"));
        std::fs::create_dir(&runtime).unwrap();
        std::fs::hard_link(home.join("run/pipewire-0"), runtime.join("pipewire-0")).unwrap();
        let socket = runtime.join("manifold/daemon.sock");
        let cold = Instant::now();
        let daemon = Daemon(
            Command::new(env!("CARGO_BIN_EXE_manifold-daemon"))
                .env("XDG_RUNTIME_DIR", runtime)
                .spawn()
                .unwrap(),
        );
        while !socket.exists() {
            assert!(cold.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_micros(100));
        }
        for (label, provider, expected) in [
            ("cold", "outputs", "Manifold Fixture"),
            ("warm", "outputs", "Manifold Fixture"),
            ("players", "players", "Fixture track"),
        ] {
            let start = if label == "cold" {
                cold
            } else {
                Instant::now()
            };
            let mut session = RemoteSession::connect(
                &socket,
                Hello {
                    version: VERSION,
                    providers: Some(provider.into()),
                    ..Hello::default()
                },
            )
            .unwrap();
            let frame = session.frame();
            let first = start.elapsed().as_micros();
            assert!(
                frame
                    .cards
                    .iter()
                    .any(|c| c.spec.primary.contains(expected)),
                "{label}: {:?}",
                frame
                    .cards
                    .iter()
                    .map(|c| &c.spec.primary)
                    .collect::<Vec<_>>()
            );
            let key = Instant::now();
            session.handle_intent(Intent::Insert('f'));
            let _ = session.frame();
            println!("{label} {first} {}", key.elapsed().as_micros());
            if label == "warm" {
                let output = session
                    .frame()
                    .cards
                    .iter()
                    .find(|card| card.spec.primary.contains(expected))
                    .unwrap()
                    .key
                    .clone();
                session.handle_intent(Intent::On {
                    card: output,
                    then: Box::new(Intent::ShowActions),
                });
                let action = if sample % 2 == 0 { "Mute" } else { "Unmute" };
                let mute = session
                    .frame()
                    .cards
                    .iter()
                    .find(|card| card.spec.primary == action)
                    .unwrap()
                    .key
                    .clone();
                let invoke = Instant::now();
                session.handle_intent(Intent::On {
                    card: mute,
                    then: Box::new(Intent::Activate),
                });
                println!("toggle {}", invoke.elapsed().as_micros());
                let result = Command::new("pactl")
                    .args(["get-sink-mute", "manifold_fixture"])
                    .output()
                    .unwrap();
                assert!(result.status.success());
                assert_eq!(
                    String::from_utf8(result.stdout).unwrap().trim(),
                    if sample % 2 == 0 {
                        "Mute: yes"
                    } else {
                        "Mute: no"
                    }
                );
            }
        }
        if sample == 0 {
            for (providers, start, output, player) in [
                ("audio,system", "@audio", true, true),
                ("audio,system", "@audio #outputs", true, false),
                ("audio,system", "@audio #players", false, true),
                ("audio,system", "@audio #playing", false, false),
                ("audio,system", "@system #audio", true, false),
                ("system", "#audio", true, false),
                ("audio,system", "@players", false, true),
                ("audio,system", "", false, true),
            ] {
                let mut session = RemoteSession::connect(
                    &socket,
                    Hello {
                        version: VERSION,
                        providers: Some(providers.into()),
                        start: Some(start.into()),
                        initial_query: Some("fixture".into()),
                        ..Hello::default()
                    },
                )
                .unwrap();
                let cards = session
                    .frame()
                    .cards
                    .iter()
                    .map(|c| c.spec.primary.clone())
                    .collect::<Vec<_>>();
                let has = |text: &str| cards.iter().any(|s| s.contains(text));
                assert_eq!(
                    (has("Manifold Fixture"), has("Fixture track")),
                    (output, player),
                    "{providers} {start} {cards:?}"
                );
            }
        }
        if sample == 0 {
            for (start, query, detail) in [
                ("#settings", "linking.pause-playback", "Default"),
                ("#paths", "manifold_fixture", "Output"),
            ] {
                let mut session = RemoteSession::connect(
                    &socket,
                    Hello {
                        version: VERSION,
                        providers: Some("audio".into()),
                        start: Some(start.into()),
                        initial_query: Some(query.into()),
                        ..Default::default()
                    },
                )
                .unwrap();
                assert!(
                    session.frame().cards.iter().any(|c| c
                        .spec
                        .supporting
                        .iter()
                        .any(|s| s.contains(detail))),
                    "{start} {query}"
                );
            }
            visible_meter(&socket);
        }
        if sample == 10 {
            std::thread::sleep(Duration::from_millis(500));
            for task in std::fs::read_dir(format!("/proc/{}/task", daemon.0.id()))
                .unwrap()
                .flatten()
            {
                for pid in std::fs::read_to_string(task.path().join("children"))
                    .unwrap_or_default()
                    .split_whitespace()
                {
                    if std::fs::read(format!("/proc/{pid}/cmdline"))
                        .unwrap_or_default()
                        .ends_with(b"subscribe\0")
                    {
                        println!("idle subscriber {pid}");
                    }
                }
            }
            let before = counters(daemon.0.id());
            std::thread::sleep(Duration::from_secs(5));
            let after = counters(daemon.0.id());
            println!("idle {before:?} {after:?}");
        }
    }
}

fn visible_meter(socket: &std::path::Path) {
    use manifold_core::VisibilityReport;
    let watching = || {
        String::from_utf8_lossy(&Command::new("pw-dump").output().unwrap().stdout)
            .contains("manifold-meter-")
    };
    assert!(!watching());
    {
        let mut audio = RemoteSession::connect(
            socket,
            Hello {
                version: VERSION,
                providers: Some("audio,system".into()),
                start: Some("@audio".into()),
                ..Default::default()
            },
        )
        .unwrap();
        let output = audio
            .frame()
            .cards
            .iter()
            .find(|c| c.spec.primary.contains("Manifold Fixture"))
            .unwrap();
        assert!(output.spec.gauges.series.is_some() && output.spec.gauges.meter.is_some());
        let visible = [output.key.clone()].into();
        assert!(!watching());
        audio.report_visibility(VisibilityReport {
            cards: visible,
            context_panel: false,
        });
        let deadline = Instant::now() + Duration::from_secs(4);
        while !audio.frame().cards.iter().any(|c| {
            c.spec
                .gauges
                .series
                .as_ref()
                .is_some_and(|s| s.samples.len() == 24)
        }) {
            assert!(Instant::now() < deadline, "no output history");
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(watching());
        // Only the isolated null sink is addressed. Exercise a signal
        // transition as well as an idle graph.
        let mut tone = Daemon(
            Command::new("pw-cat")
                .args([
                    "-p",
                    "--raw",
                    "--target",
                    "manifold_fixture",
                    "--format",
                    "f32",
                    "--rate",
                    "48000",
                    "--channels",
                    "2",
                    "-",
                ])
                .stdin(std::process::Stdio::piped())
                .spawn()
                .unwrap(),
        );
        let mut pipe = tone.0.stdin.take().unwrap();
        let writer = std::thread::spawn(move || {
            use std::io::Write;
            let samples = [0.3f32, 0.3, -0.3, -0.3]
                .map(f32::to_le_bytes)
                .concat()
                .repeat(240);
            for _ in 0..200 {
                if pipe.write_all(&samples).is_err() {
                    break;
                }
            }
        });
        while !audio.frame().cards.iter().any(|c| {
            c.spec
                .gauges
                .series
                .as_ref()
                .is_some_and(|s| s.samples.iter().any(|v| *v > 0))
        }) {
            assert!(
                Instant::now() < deadline,
                "no active signal in output history"
            );
            std::thread::sleep(Duration::from_millis(25));
        }
        drop(tone);
        writer.join().unwrap();
        audio.report_visibility(VisibilityReport::default());
        while watching() {
            assert!(Instant::now() < deadline, "hidden graph retained a tap");
            std::thread::sleep(Duration::from_millis(25));
        }
    }
    assert!(Command::new("pw-cli").args(["create-node","adapter","{ factory.name=support.null-audio-sink node.name=mf_mic media.class=Audio/Source/Virtual object.linger=true audio.position=[ FL FR ] }"]).status().unwrap().success());
    // A visible search result alone must never activate a microphone.
    for query in ["", "mf_mi"] {
        let mut search = RemoteSession::connect(
            socket,
            Hello {
                version: VERSION,
                providers: Some("audio".into()),
                start: Some("#meters #inputs".into()),
                initial_query: Some(query.into()),
                ..Default::default()
            },
        )
        .unwrap();
        let cards = search
            .frame()
            .cards
            .iter()
            .filter(|c| c.spec.supporting.iter().any(|s| s == "mf_mic"))
            .map(|c| c.key.clone())
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(cards.len(), 1);
        search.report_visibility(VisibilityReport {
            cards,
            context_panel: false,
        });
        std::thread::sleep(Duration::from_millis(150));
        assert!(!watching());
    }
    let mut session = RemoteSession::connect(
        socket,
        Hello {
            version: VERSION,
            providers: Some("audio".into()),
            start: Some("#meters #inputs".into()),
            initial_query: Some("mf_mic".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let cards = session
        .frame()
        .cards
        .iter()
        .filter(|c| c.spec.supporting.iter().any(|s| s == "mf_mic"))
        .map(|c| c.key.clone())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(cards.len(), 1);
    assert!(!watching());
    session.report_visibility(VisibilityReport {
        cards,
        context_panel: false,
    });
    let start = Instant::now();
    while !session
        .frame()
        .cards
        .iter()
        .any(|c| c.spec.markers.iter().any(|m| m.contains("RMS")))
    {
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "meter never updated"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(watching());
    session.report_visibility(VisibilityReport::default());
    while watching() {
        assert!(
            start.elapsed() < Duration::from_secs(4),
            "meter still active"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}
