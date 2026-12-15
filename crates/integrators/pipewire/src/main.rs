//! Native output worker (§5.1, §6.2, §15). No session environment or D-Bus.
mod device;
mod gain;
mod graph;
mod meter;

use manifold_integrator::Integrator;
use manifold_integrator_sandbox::{Manifest, serve};
use manifold_protocols::*;
use manifold_vocab::{
    IntegratorEvent, InvocationRequest, Lease, Outcome, RequestKind, SourceRequest, SourceResponse,
    SubscriptionName, Unavailable,
};
use std::{
    hash::{BuildHasher, RandomState},
    os::unix::fs::{FileTypeExt, MetadataExt},
    path::{Path, PathBuf},
    sync::{Mutex, mpsc::Sender},
    time::Duration,
};

fn identity(path: &Path) -> Option<(u64, u64, i64, i64)> {
    let m = path.symlink_metadata().ok()?;
    m.file_type()
        .is_socket()
        .then_some((m.dev(), m.ino(), m.ctime(), m.ctime_nsec()))
}

struct Worker {
    path: PathBuf,
    socket: Option<(u64, u64, i64, i64)>,
    generation: u64,
    events: Mutex<Option<Sender<IntegratorEvent>>>,
    taps: Mutex<std::collections::BTreeMap<String, pipewire::channel::Sender<()>>>,
    stop: Mutex<std::collections::BTreeMap<String, pipewire::channel::Sender<()>>>,
}

impl Worker {
    fn check(&self) -> Result<(), Unavailable> {
        // Landlock grants the original inode. Only a new confined worker
        // may reconnect, and its generation invalidates every old target.
        if identity(&self.path) != self.socket {
            std::process::exit(1)
        }
        self.socket.ok_or(Unavailable::NotRunning).map(|_| ())
    }
}

impl Integrator for Worker {
    fn serves(&self) -> Vec<RequestKind> {
        [
            AUDIO_GRAPH,
            AUDIO_SETTINGS,
            AUDIO_COMMAND,
            AUDIO_SCENE,
            BALANCE_WRITE,
        ]
        .map(|s| RequestKind(s.into()))
        .into()
    }
    fn source(&self, req: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        let settings = req.payload.is::<AudioSettingsInventory>();
        if !settings && !req.payload.is::<AudioInventory>() {
            return Err(Unavailable::NotApplicable);
        }
        self.check()?;
        Ok(SourceResponse {
            payload: Box::new(graph::observe(self.generation, settings, None, None)?),
        })
    }
    fn invoke(&self, req: &InvocationRequest) -> Result<Outcome, Unavailable> {
        if let Some(pair) = req.payload.downcast_ref::<BalanceWrite>() {
            self.check()?;
            let after = graph::observe(
                self.generation,
                false,
                Some(graph::Change::Balance(pair)),
                None,
            )?;
            return if pair.matches(&after) {
                Ok(Outcome::Succeeded)
            } else {
                Err(Unavailable::Failed)
            };
        }
        if let Some(scene) = req.payload.downcast_ref::<SceneRequest>() {
            self.check()?;
            let after = graph::observe(
                self.generation,
                false,
                Some(graph::Change::Scene(scene)),
                None,
            )?;
            if !graph::matches_scene(&after, scene) {
                return Err(Unavailable::Failed);
            }
            return Ok(Outcome::Succeeded);
        }
        let request = req
            .payload
            .downcast_ref::<AudioRequest>()
            .ok_or(Unavailable::Failed)?;
        self.check()?;
        if request.target.live.generation != self.generation {
            return Ok(Outcome::SubjectGone);
        }
        graph::observe(
            self.generation,
            graph::settings_command(request),
            Some(graph::Change::One(request)),
            None,
        )?;
        Ok(Outcome::Succeeded)
    }
    fn subscriptions(&self) -> Vec<SubscriptionName> {
        vec![
            SubscriptionName(OUTPUTS_CHANGED.into()),
            SubscriptionName(SETTINGS_CHANGED.into()),
        ]
    }
    fn set_event_sender(&self, sender: Sender<IntegratorEvent>) {
        *self.events.lock().unwrap() = Some(sender)
    }
    fn grant_lease(&self, lease: &Lease) {
        if let Some(LiveObject { generation, serial }) =
            manifold_integrator_pipewire::meter_target(&lease.subscription)
        {
            let Some(events) = self.events.lock().unwrap().clone() else {
                return;
            };
            let mut taps = self.taps.lock().unwrap();
            if generation != self.generation || self.check().is_err() || taps.len() >= 32 {
                let _ = events.send(IntegratorEvent::BindValue(manifold_vocab::BindValue {
                    lease: lease.clone(),
                    field: "signal".into(),
                    value: Err(Unavailable::NotApplicable),
                }));
                return;
            }
            let (stop, rx) = pipewire::channel::channel();
            if let Some(old) = taps.insert(lease.subscription.0.clone(), stop) {
                let _ = old.send(());
            }
            let lease = lease.clone();
            std::thread::spawn(move || {
                meter::run(LiveObject { generation, serial }, lease, rx, events)
            });
            return;
        }
        if !matches!(
            lease.subscription.0.as_str(),
            OUTPUTS_CHANGED | SETTINGS_CHANGED
        ) {
            return;
        }
        let Some(events) = self.events.lock().unwrap().clone() else {
            return;
        };
        let lease = lease.clone();
        let generation = self.generation;
        let path = self.path.clone();
        let original = self.socket;
        let (tx, rx) = pipewire::channel::channel();
        self.stop
            .lock()
            .unwrap()
            .insert(lease.subscription.0.clone(), tx);
        std::thread::spawn(move || {
            // Only the missing-backend case needs a retry timer. There is
            // no permission to watch the containing directory.
            if original.is_none() {
                let Ok(main) = pipewire::main_loop::MainLoopRc::new(None) else {
                    return;
                };
                let quit = main.clone();
                let _stop = rx.attach(main.loop_(), move |_| quit.quit());
                let timer = main.loop_().add_timer(move |_| {
                    if identity(&path).is_some() {
                        std::process::exit(1)
                    }
                });
                let delay = Some(Duration::from_millis(250));
                timer.update_timer(delay, delay);
                main.run();
                return;
            }
            let notify = || {
                let _ = events.send(IntegratorEvent::Invalidate(lease.clone()));
            };
            if graph::observe(
                generation,
                lease.subscription.0 == SETTINGS_CHANGED,
                None,
                Some((rx, &notify)),
            )
            .is_err()
            {
                notify();
                std::process::exit(1)
            }
        });
    }
    fn release_lease(&self, lease: &Lease) {
        if !matches!(
            lease.subscription.0.as_str(),
            OUTPUTS_CHANGED | SETTINGS_CHANGED
        ) {
            if let Some(stop) = self.taps.lock().unwrap().remove(&lease.subscription.0) {
                let _ = stop.send(());
            }
            return;
        }
        if let Some(stop) = self.stop.lock().unwrap().remove(&lease.subscription.0) {
            let _ = stop.send(());
        }
    }
}

fn main() {
    let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    else {
        return;
    };
    let path = runtime.join("pipewire-0");
    let socket = identity(&path);
    let manifest = Manifest {
        read: [
            "/usr/share/pipewire/client.conf",
            "/usr/lib/pipewire-0.3/libpipewire-module-client-node.so",
            "/usr/lib/pipewire-0.3/libpipewire-module-adapter.so",
            "/usr/lib/spa-0.2/audioconvert/libspa-audioconvert.so",
            "/usr/lib/pipewire-0.3/libpipewire-module-protocol-native.so",
            "/usr/lib/pipewire-0.3/libpipewire-module-metadata.so",
            "/usr/lib/spa-0.2/support/libspa-support.so",
            "/usr/lib/libm.so.6",
        ]
        .map(PathBuf::from)
        .into(),
        sockets: socket.map(|_| path.clone()).into_iter().collect(),
        ..Default::default()
    };
    let worker = Worker {
        generation: RandomState::new().hash_one(socket),
        path,
        socket,
        events: Mutex::default(),
        stop: Mutex::default(),
        taps: Mutex::default(),
    };
    let codecs = manifold_integrator_pipewire::codecs();
    if let Err(error) = serve(Box::new(worker), codecs, &manifest) {
        eprintln!("manifold-pipewire-worker: {error}");
        std::process::exit(1)
    }
}
