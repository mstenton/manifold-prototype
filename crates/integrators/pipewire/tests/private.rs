use manifold_integrator::Integrator;
use manifold_integrator_sandbox::{Codec, Remote};
use manifold_protocols::*;
use manifold_vocab::{
    InvocationRequest, Lease, LeaseElement, Outcome, RequestKind, SourceRequest, SubscriptionName,
};
use std::{
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    process::{Child, Command},
    time::{Duration, Instant},
};

struct Service(Child);
impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn until(mut check: impl FnMut() -> bool) {
    let start = Instant::now();
    while !check() {
        assert!(
            start.elapsed() < Duration::from_secs(4),
            "private service timed out"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn observed_mute() -> Option<bool> {
    let read = Command::new("timeout")
        .args(["2", "wpctl", "get-volume", "@DEFAULT_AUDIO_SINK@"])
        .output()
        .unwrap();
    let text = String::from_utf8(read.stdout).ok()?;
    (read.status.success() && text.starts_with("Volume:")).then(|| text.contains("[MUTED]"))
}

fn backend(runtime: &Path) -> (Service, Service) {
    let server = Service(Command::new("pipewire").spawn().unwrap());
    until(|| UnixStream::connect(runtime.join("pipewire-0")).is_ok());

    let policy = policy();
    until(|| observed_mute() == Some(false));
    (policy, server)
}

fn policy() -> Service {
    let policy = Service(
        Command::new("wireplumber")
            .args(["-p", "private"])
            .spawn()
            .unwrap(),
    );
    until(|| {
        Command::new("timeout")
            .args(["2", "wpctl"])
            .args(["settings", "node.stream.restore-props"])
            .output()
            .unwrap()
            .stdout
            .starts_with(b"Value:")
    });
    policy
}

fn inventory(remote: &Remote) -> Option<AudioGraph> {
    Some(
        *remote
            .source(&SourceRequest {
                kind: RequestKind(AUDIO_GRAPH.into()),
                payload: Box::new(AudioInventory),
            })
            .ok()?
            .payload
            .downcast::<AudioGraph>()
            .unwrap(),
    )
}
fn output(remote: &Remote) -> Option<AudioNode> {
    let mut outputs = inventory(remote)?
        .nodes
        .into_iter()
        .filter(|n| n.class == NodeClass::Output);
    let node = outputs.next()?;
    assert!(outputs.next().is_none());
    assert_eq!(node.target.key.0, "manifold_fixture");
    Some(node)
}

#[test]
#[ignore = "scripts/audio-private --confinement only"]
fn native_controls_live_changes_and_stale_rejection() {
    let runtime = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap());
    assert!(runtime.to_str().unwrap().starts_with("/tmp/mf-audio-"));
    assert_eq!(
        runtime,
        PathBuf::from(std::env::var_os("HOME").unwrap()).join("run")
    );
    let remote = Remote::start(
        {
            let runtime = runtime.clone();
            move || {
                let mut command = Command::new(env!("CARGO_BIN_EXE_manifold-pipewire-worker"));
                command.env_clear().env("XDG_RUNTIME_DIR", &runtime);
                command
            }
        },
        vec![
            Codec::new::<AudioInventory, AudioGraph>(AUDIO_GRAPH),
            Codec::new::<AudioSettingsInventory, AudioGraph>(AUDIO_SETTINGS),
            Codec::invoke::<AudioRequest>(AUDIO_COMMAND),
            Codec::invoke::<SceneRequest>(AUDIO_SCENE),
        ],
    )
    .unwrap();
    assert!(output(&remote).is_none());
    let (tx, rx) = std::sync::mpsc::channel();
    remote.set_event_sender(tx);
    let lease = Lease {
        element: LeaseElement::SelectionView,
        subscription: SubscriptionName(OUTPUTS_CHANGED.into()),
    };
    remote.grant_lease(&lease);
    let mut services = backend(&runtime);
    until(|| output(&remote).is_some());
    let node = output(&remote).unwrap();
    assert_eq!(node.milli_percent, Some(FULL_LEVEL));
    let run = |command| {
        remote.invoke(&InvocationRequest {
            kind: RequestKind(AUDIO_COMMAND.into()),
            payload: Box::new(AudioRequest {
                associated_application: None,
                group: None,
                target: node.target.clone(),
                command,
            }),
        })
    };
    assert_eq!(node.capabilities.stereo_levels, Some([100000, 100000]));
    assert_eq!(run(AudioCommand::SetLeft(37500)), Ok(Outcome::Succeeded));
    until(|| {
        output(&remote).is_some_and(|n| n.capabilities.stereo_levels == Some([37500, 100000]))
    });
    assert_eq!(
        run(AudioCommand::StereoBalance(-100000)),
        Ok(Outcome::Succeeded)
    );
    until(|| output(&remote).is_some_and(|n| n.capabilities.stereo_levels == Some([100000, 0])));
    assert_eq!(run(AudioCommand::StereoBalance(0)), Ok(Outcome::Succeeded));
    until(|| {
        output(&remote).is_some_and(|n| n.capabilities.stereo_levels == Some([100000, 100000]))
    });
    assert_eq!(run(AudioCommand::StepLevel(-5000)), Ok(Outcome::Succeeded));
    until(|| output(&remote).is_some_and(|n| n.milli_percent == Some(95000)));
    assert_eq!(run(AudioCommand::ToggleMute), Ok(Outcome::Succeeded));
    until(|| observed_mute() == Some(true));
    assert_eq!(output(&remote).unwrap().milli_percent, Some(95000));
    assert_eq!(run(AudioCommand::SetMute(false)), Ok(Outcome::Succeeded));
    until(|| observed_mute() == Some(false));
    assert_eq!(run(AudioCommand::MakeDefault), Ok(Outcome::Succeeded));
    until(|| {
        remote
            .source(&SourceRequest {
                kind: RequestKind(AUDIO_GRAPH.into()),
                payload: Box::new(AudioInventory),
            })
            .unwrap()
            .payload
            .downcast::<AudioGraph>()
            .unwrap()
            .configured_default
            .as_ref()
            == Some(&node.target.key)
    });
    while rx.recv_timeout(Duration::from_millis(60)).is_ok() {}
    assert!(
        Command::new("wpctl")
            .args(["set-volume", "@DEFAULT_AUDIO_SINK@", "0.42"])
            .status()
            .unwrap()
            .success()
    );
    assert!(rx.recv_timeout(Duration::from_secs(2)).is_ok());
    assert_eq!(output(&remote).unwrap().milli_percent, Some(42000));
    preferences(&remote, &mut services.0);
    streams(&remote, node.target.live);
    drop(services);
    until(|| output(&remote).is_none());
    let _replacement = backend(&runtime);
    until(|| output(&remote).is_some());
    assert_ne!(node.target.live, output(&remote).unwrap().target.live);
    assert_eq!(run(AudioCommand::ToggleMute), Ok(Outcome::SubjectGone));
    assert_eq!(observed_mute(), Some(false));
    let watching = || {
        let dump = Command::new("pw-dump").output().unwrap();
        assert!(dump.status.success());
        String::from_utf8_lossy(&dump.stdout).contains("manifold-pipewire-worker")
    };
    until(watching);
    remote.release_lease(&lease);
    until(|| !watching());
}

fn streams(remote: &Remote, original: LiveObject) {
    use std::process::Stdio;
    for (name, class) in [("mic", "Audio/Source/Virtual"), ("other", "Audio/Sink")] {
        assert!(Command::new("pw-cli").args(["create-node","adapter",&format!("{{ factory.name=support.null-audio-sink node.name={name} media.class={class} object.linger=true audio.position=[ FL FR ] }}")]).status().unwrap().success());
    }
    let play = || {
        Service(
            Command::new("pw-cat")
                .args([
                    "-p",
                    "--raw",
                    "--properties",
                    "{ application.id=org.manifold.fixture }",
                    "-",
                ])
                .stdin(std::fs::File::open("/dev/zero").unwrap())
                .spawn()
                .unwrap(),
        )
    };
    let _play = play();
    let _record = Service(
        Command::new("pw-cat")
            .args(["-r", "--raw", "-"])
            .stdout(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let find = |class| {
        inventory(remote)?
            .nodes
            .into_iter()
            .find(|n| n.class == class)
    };
    until(|| find(NodeClass::Capture).is_some_and(|n| n.running && !n.sources.is_empty()));
    let input = find(NodeClass::Input).unwrap();
    assert!(input.virtual_node);
    assert_eq!(
        find(NodeClass::Capture).unwrap().sources,
        [input.target.live]
    );
    until(|| find(NodeClass::Playback).is_some_and(|n| n.downstream.contains(&original)));
    let stream = find(NodeClass::Playback).unwrap();
    assert!(stream.capabilities.movable);
    let other = inventory(remote)
        .unwrap()
        .nodes
        .into_iter()
        .find(|n| n.target.key.0 == "other")
        .unwrap();
    let apply = |changes| {
        remote.invoke(&InvocationRequest {
            kind: RequestKind(AUDIO_SCENE.into()),
            payload: Box::new(SceneRequest(changes)),
        })
    };
    let mut goals = vec![
        SceneChange {
            target: other.target.clone(),
            input: false,
            level: Some((other.milli_percent.unwrap(), 42000)),
            muted: None,
        },
        SceneChange {
            target: input.target.clone(),
            input: true,
            level: None,
            muted: Some((false, true)),
        },
    ];
    let read_other = || {
        inventory(remote)
            .unwrap()
            .nodes
            .into_iter()
            .find(|n| n.target == other.target)
            .unwrap()
    };
    goals[1].target.live.serial += 999;
    assert_ne!(apply(goals.clone()), Ok(Outcome::Succeeded));
    assert_eq!(read_other().milli_percent, other.milli_percent);
    goals[1].target = input.target.clone();
    assert_eq!(apply(goals.clone()), Ok(Outcome::Succeeded));
    assert_eq!(read_other().milli_percent, Some(42000));
    assert_eq!(find(NodeClass::Input).unwrap().muted, Some(true));
    assert_ne!(apply(goals.clone()), Ok(Outcome::Succeeded));
    goals[0].level = Some((42000, other.milli_percent.unwrap()));
    goals[1].muted = Some((true, false));
    assert_eq!(apply(goals), Ok(Outcome::Succeeded));
    let change = |target: AudioTarget, command| {
        remote.invoke(&InvocationRequest {
            kind: RequestKind(AUDIO_COMMAND.into()),
            payload: Box::new(AudioRequest {
                associated_application: None,
                group: None,
                target,
                command,
            }),
        })
    };
    assert_eq!(
        change(input.target.clone(), AudioCommand::SetMute(true)),
        Ok(Outcome::Succeeded)
    );
    until(|| find(NodeClass::Input).is_some_and(|n| n.muted == Some(true)));
    assert_eq!(
        change(stream.target.clone(), AudioCommand::SetLevel(36125)),
        Ok(Outcome::Succeeded)
    );
    until(|| find(NodeClass::Playback).is_some_and(|n| n.milli_percent == Some(36125)));
    assert_ne!(
        change(
            stream.target.clone(),
            AudioCommand::MoveTo(input.target.live)
        ),
        Ok(Outcome::Succeeded)
    );
    assert_eq!(
        change(
            stream.target.clone(),
            AudioCommand::MoveTo(other.target.live)
        ),
        Ok(Outcome::Succeeded)
    );
    until(|| find(NodeClass::Playback).is_some_and(|n| n.downstream == [other.target.live]));

    measure(remote, input.target.live, false);
    assert!(Command::new("pw-cli").args(["create-node","adapter",r#"{ factory.name=audiotestsrc node.name=mf_tone media.class=Audio/Source object.linger=true audio.position=[ MONO ] audio.channels=1 node.param.PortConfig={ direction=Output mode=dsp format={ mediaType=audio mediaSubtype=raw format=F32P rate=48000 channels=1 position=[ MONO ] } } }"#]).status().unwrap().success());
    let tone = || {
        inventory(remote)
            .unwrap()
            .nodes
            .into_iter()
            .find(|n| n.target.key.0 == "mf_tone")
    };
    until(|| tone().is_some());
    let tone = tone().unwrap();
    assert_eq!(
        change(tone.target.clone(), AudioCommand::SetLevel(100000)),
        Ok(Outcome::Succeeded)
    );
    measure(remote, tone.target.live, true);
    assert_eq!(
        change(tone.target.clone(), AudioCommand::SetMute(true)),
        Ok(Outcome::Succeeded)
    );
    measure(remote, tone.target.live, false);

    let second = play();
    let playback = || {
        inventory(remote)
            .unwrap()
            .nodes
            .into_iter()
            .filter(|n| n.class == NodeClass::Playback)
            .collect::<Vec<_>>()
    };
    until(|| playback().len() == 2);
    let application = stream.application_id.unwrap();
    let mut serials = playback()
        .iter()
        .map(|n| n.target.live.serial)
        .collect::<Vec<_>>();
    serials.sort();
    let group = |mute| {
        remote.invoke(&InvocationRequest {
            kind: RequestKind(AUDIO_COMMAND.into()),
            payload: Box::new(AudioRequest {
                associated_application: None,
                target: stream.target.clone(),
                command: AudioCommand::SetMute(mute),
                group: Some(AudioGroup {
                    application: application.clone(),
                    serials: serials.clone(),
                }),
            }),
        })
    };
    assert_eq!(group(true), Ok(Outcome::Succeeded));
    until(|| playback().iter().all(|n| n.muted == Some(true)));
    drop(second);
    until(|| playback().len() == 1);
    assert_ne!(group(false), Ok(Outcome::Succeeded));
    assert_eq!(playback()[0].muted, Some(true));
}

fn measure(remote: &Remote, live: LiveObject, tone: bool) {
    use manifold_vocab::IntegratorEvent;
    let holder = remote.another();
    let (tx, rx) = std::sync::mpsc::channel();
    holder.set_event_sender(tx);
    let lease = Lease {
        element: LeaseElement::SelectionView,
        subscription: SubscriptionName(live.meter_key()),
    };
    holder.grant_lease(&lease);
    let expiry = Instant::now() + Duration::from_secs(3);
    loop {
        let event = rx
            .recv_timeout(expiry.saturating_duration_since(Instant::now()))
            .expect("no sample");
        if let IntegratorEvent::Latest(batch) = event {
            let samples = batch.drain().collect::<Vec<_>>();
            if samples.iter().any(|s| {
                s.field == "signal"
                    && s.value.as_ref().is_ok_and(|v| {
                        eprintln!("signal {v}");
                        v.contains("peak ") && v.contains("peak 0.000") != tone
                    })
            }) {
                break;
            }
        }
    }
    let watching = || {
        String::from_utf8_lossy(&Command::new("pw-dump").output().unwrap().stdout)
            .contains("manifold-meter-")
    };
    assert!(watching());
    let other = remote.another();
    other.grant_lease(&lease);
    holder.release_lease(&lease);
    assert!(watching());
    other.release_lease(&lease);
    until(|| !watching());
}

fn preferences(remote: &Remote, service: &mut Service) {
    let setting = |key: &str| {
        remote
            .source(&SourceRequest {
                kind: RequestKind(AUDIO_SETTINGS.into()),
                payload: Box::new(AudioSettingsInventory),
            })
            .unwrap()
            .payload
            .downcast::<AudioGraph>()
            .unwrap()
            .settings
            .into_iter()
            .find(|s| s.target.key.0 == key)
            .unwrap()
    };
    let read = || setting("linking.pause-playback");
    let initial = read();
    assert!(initial.writable && initial.persistent && initial.boolean);
    assert_eq!(initial.saved, None);
    let apply = |target: &AudioTarget, command| {
        remote.invoke(&InvocationRequest {
            kind: RequestKind(AUDIO_COMMAND.into()),
            payload: Box::new(AudioRequest {
                target: target.clone(),
                group: None,
                associated_application: None,
                command,
            }),
        })
    };
    let duck = || setting("linking.role-based.duck-level");
    let level = duck();
    assert!(level.writable && !level.boolean);
    assert_ne!(
        apply(&level.target, AudioCommand::SetDuckLevel(FULL_LEVEL + 1)),
        Ok(Outcome::Succeeded)
    );
    assert_eq!(
        apply(&level.target, AudioCommand::SetDuckLevel(FULL_LEVEL / 2)),
        Ok(Outcome::Succeeded)
    );
    until(|| duck().current.parse::<f64>() == Ok(0.5));
    assert_eq!(
        apply(&level.target, AudioCommand::ResetPreference),
        Ok(Outcome::Succeeded)
    );
    until(|| duck().current == level.default_value);
    let run = |cmd| apply(&initial.target, cmd);
    assert_ne!(
        run(AudioCommand::SetDuckLevel(20000)),
        Ok(Outcome::Succeeded)
    );
    assert_eq!(
        run(AudioCommand::SetPreference(false)),
        Ok(Outcome::Succeeded)
    );
    until(|| read().current == "false");
    assert_eq!(run(AudioCommand::SavePreference), Ok(Outcome::Succeeded));
    until(|| read().saved.as_deref() == Some("false"));
    assert_eq!(run(AudioCommand::ResetPreference), Ok(Outcome::Succeeded));
    until(|| read().current == initial.default_value);
    let independent = Command::new("wpctl")
        .args(["settings", "linking.pause-playback"])
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&independent.stdout).contains("true (Saved: false)"));
    // Allow the private policy service's delayed state write, then replace
    // only that child. Retired metadata handles must not authorize changes.
    std::thread::sleep(Duration::from_millis(1500));
    service.0.kill().unwrap();
    service.0.wait().unwrap();
    *service = policy();
    until(|| read().current == "false");
    assert_ne!(run(AudioCommand::ForgetPreference), Ok(Outcome::Succeeded));
    assert_eq!(
        remote.invoke(&InvocationRequest {
            kind: RequestKind(AUDIO_COMMAND.into()),
            payload: Box::new(AudioRequest {
                target: read().target,
                command: AudioCommand::ForgetPreference,
                associated_application: None,
                group: None
            })
        }),
        Ok(Outcome::Succeeded)
    );
    until(|| read().saved.is_none());
}
