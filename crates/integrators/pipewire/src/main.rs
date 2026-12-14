//! Native output worker (§5.1, §6.2, §15). No session environment or D-Bus.
mod gain;
mod graph;

use manifold_integrator::Integrator;
use manifold_integrator_sandbox::{Codec, Manifest, serve};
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
    stop: Mutex<Option<pipewire::channel::Sender<()>>>,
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
        [AUDIO_GRAPH, AUDIO_COMMAND]
            .map(|s| RequestKind(s.into()))
            .into()
    }
    fn source(&self, req: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        if !req.payload.is::<AudioInventory>() {
            return Err(Unavailable::NotApplicable);
        }
        self.check()?;
        Ok(SourceResponse {
            payload: Box::new(graph::observe(self.generation, None, None)?),
        })
    }
    fn invoke(&self, req: &InvocationRequest) -> Result<Outcome, Unavailable> {
        let request = req
            .payload
            .downcast_ref::<AudioRequest>()
            .ok_or(Unavailable::Failed)?;
        self.check()?;
        if request.target.live.generation != self.generation {
            return Ok(Outcome::SubjectGone);
        }
        graph::observe(self.generation, Some(request), None)?;
        Ok(Outcome::Succeeded)
    }
    fn subscriptions(&self) -> Vec<SubscriptionName> {
        vec![SubscriptionName(OUTPUTS_CHANGED.into())]
    }
    fn set_event_sender(&self, sender: Sender<IntegratorEvent>) {
        *self.events.lock().unwrap() = Some(sender)
    }
    fn grant_lease(&self, lease: &Lease) {
        if lease.subscription.0 != OUTPUTS_CHANGED {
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
        *self.stop.lock().unwrap() = Some(tx);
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
            if graph::observe(generation, None, Some((rx, &notify))).is_err() {
                notify();
                std::process::exit(1)
            }
        });
    }
    fn release_lease(&self, _: &Lease) {
        if let Some(stop) = self.stop.lock().unwrap().take() {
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
    };
    let codecs = vec![
        Codec::new::<AudioInventory, AudioGraph>(AUDIO_GRAPH),
        Codec::invoke::<AudioRequest>(AUDIO_COMMAND),
    ];
    if let Err(error) = serve(Box::new(worker), codecs, &manifest) {
        eprintln!("manifold-pipewire-worker: {error}");
        std::process::exit(1)
    }
}
