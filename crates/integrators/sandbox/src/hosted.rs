//! Starting a worker the way the daemon does, so each Integrator that has one
//! is started the same way and none by hand.

use std::{path::PathBuf, process::Command, sync::Arc};

use manifold_integrator::Integrator;

use crate::{Absent, Allowed, Codec, PROXY_VARIABLE, Proxy, Remote};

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
}

impl Worker {
    /// The Integrator, in its worker process. The worker is the binary beside
    /// this one, never found on `PATH`: a program named in an environment the user
    /// may not control is not one to run as a worker. If it is not there, or will
    /// not confine itself, the Integrator is `Absent` and says it failed; there is
    /// no in-process copy to fall back to, since that would be the unconfined path
    /// this exists to remove.
    pub fn host(self) -> Box<dyn Integrator> {
        let absent = |why: String| {
            eprintln!("manifold: {} is unavailable: {why}", self.binary);
            Box::new(Absent::new(self.kinds, self.subscriptions)) as Box<dyn Integrator>
        };
        let Some(program) = std::env::current_exe()
            .ok()
            .map(|exe| exe.with_file_name(self.binary))
            .filter(|program| program.is_file())
        else {
            return absent("not installed beside this program".into());
        };
        let proxy = if self.allowed.is_empty() {
            None
        } else {
            match Proxy::start(self.allowed.clone()) {
                Ok(proxy) => Some(Arc::new(proxy)),
                Err(error) => return absent(format!("its proxy: {error}")),
            }
        };
        let spec = move || worker_command(&program, proxy.as_deref());
        match Remote::start(spec, self.codecs) {
            Ok(remote) if self.session_environment => {
                Box::new(remote.forwarding_the_session_environment())
            }
            Ok(remote) => Box::new(remote),
            Err(error) => absent(error),
        }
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
