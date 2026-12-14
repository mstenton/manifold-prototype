//! Starting a worker the way the daemon does, so each Integrator that has one
//! is started the same way and none by hand.

use std::{path::PathBuf, process::Command, sync::Arc};

use manifold_integrator::Integrator;

use crate::{Absent, Allowed, Codec, PROXY_VARIABLE, Proxy, Remote};

pub const CREDENTIAL_FILE_VARIABLE: &str = "MANIFOLD_WORKER_CREDENTIAL_FILE";

/// The file granted to this worker by its host. The variable holds the path,
/// never the contents of the credential.
pub fn credential_file() -> Option<PathBuf> {
    std::env::var_os(CREDENTIAL_FILE_VARIABLE).map(PathBuf::from)
}

/// What one worker is, as its host knows it.
pub struct Worker {
    /// The binary's file name, beside the running program.
    pub binary: &'static str,
    pub codecs: Vec<Codec>,
    /// The destinations its proxy allows. Empty means no proxy, and no network.
    pub allowed: Vec<Allowed>,
    /// What to serve, as unavailable, if the worker cannot be started.
    pub kinds: &'static [&'static str],
    pub subscriptions: &'static [&'static str],
    /// Whether the worker is given the session's environment. Only for one that
    /// has to find the user's session; it then has it, for what it starts.
    pub session_environment: bool,
    /// One explicit credential file for this worker (§15).
    pub credential_file: Option<PathBuf>,
}

impl Worker {
    /// The Integrator, in its worker process. The worker is the binary beside
    /// this one, never found on `PATH`: a program named in an environment the user
    /// may not control is not one to run as a worker. If it is not there, or will
    /// not confine itself, the Integrator is `Absent` and says it failed; there is
    /// no in-process copy to fall back to, since that would be the unconfined path
    /// this exists to remove.
    pub fn host(self) -> Box<dyn Integrator> {
        let (kinds, subscriptions, binary) = (self.kinds, self.subscriptions, self.binary);
        match self.start() {
            Ok(remote) => Box::new(remote),
            Err(why) => absent(kinds, subscriptions, binary, &why),
        }
    }

    /// Starts the worker process and the host's end of it.
    fn start(self) -> Result<Remote, String> {
        let Some(program) = std::env::current_exe()
            .ok()
            .map(|exe| exe.with_file_name(self.binary))
            .filter(|program| program.is_file())
        else {
            return Err("not installed beside this program".into());
        };
        let proxy = if self.allowed.is_empty() {
            None
        } else {
            match Proxy::start(self.allowed.clone()) {
                Ok(proxy) => Some(Arc::new(proxy)),
                Err(error) => return Err(format!("its proxy: {error}")),
            }
        };
        let credential_file = self.credential_file;
        let spec = move || {
            let mut command = worker_command(&program, proxy.as_deref());
            if let Some(file) = &credential_file {
                command.env(CREDENTIAL_FILE_VARIABLE, file);
            }
            command
        };
        let remote = Remote::start(spec, self.codecs)?;
        Ok(if self.session_environment {
            remote.forwarding_the_session_environment()
        } else {
            remote
        })
    }
}

fn absent(
    kinds: &'static [&'static str],
    subscriptions: &'static [&'static str],
    binary: &str,
    why: &str,
) -> Box<dyn Integrator> {
    eprintln!("manifold: {binary} is unavailable: {why}");
    Box::new(Absent::new(kinds, subscriptions))
}

/// One worker process for the whole program, started by the first Core that
/// wants it and held by every Core after, each through a handle of its own
/// (`Remote::another`). A daemon has a Core per kind of session, and a worker per
/// Core is a process, a confinement and a handshake each, most of them idle.
pub struct SharedWorker {
    started: std::sync::OnceLock<Result<Remote, String>>,
}

impl SharedWorker {
    pub const fn new() -> Self {
        Self {
            started: std::sync::OnceLock::new(),
        }
    }

    /// An Integrator on the one worker, starting it if no Core has yet.
    pub fn integrator(&self, worker: Worker) -> Box<dyn Integrator> {
        let (kinds, subscriptions, binary) = (worker.kinds, worker.subscriptions, worker.binary);
        match self.started.get_or_init(|| worker.start()) {
            Ok(remote) => Box::new(remote.another()),
            Err(why) => absent(kinds, subscriptions, binary, why),
        }
    }
}

impl Default for SharedWorker {
    fn default() -> Self {
        Self::new()
    }
}

/// A worker starts with almost nothing: its program's own environment is the
/// session's, which holds whatever the user's shell exported, and a worker
/// that reads web pages has no use for it. It gets where programs are, the
/// language, where the runtime directory is, and its proxy.
fn worker_command(program: &PathBuf, proxy: Option<&Proxy>) -> Command {
    let mut command = Command::new(program);
    command.env_clear();
    let path = manifold_integrator::environment::var("PATH")
        .or_else(|| std::env::var_os("PATH"))
        .unwrap_or_else(|| "/usr/local/bin:/usr/bin:/bin".into());
    command.env("PATH", path);
    for name in ["LANG", "LC_ALL", "XDG_RUNTIME_DIR"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    if let Some(proxy) = proxy {
        command.env(PROXY_VARIABLE, proxy.port().to_string());
    }
    command
}
