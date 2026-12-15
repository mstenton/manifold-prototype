//! The daemon (§15): Cores that stay warm, behind a socket only this user can
//! reach. Wiring only; the protocol is in `manifold-session`.

mod surfaces;
use std::collections::HashMap;
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::unix::net::UnixListener;
use std::sync::mpsc::channel;

use manifold_core::Core;
use manifold_session::server::{Host, serve};
use manifold_session::{Hello, Preset, SessionKey, socket};

/// The Core a session is on: its Providers and its role.
fn key_of(hello: &Hello) -> SessionKey {
    SessionKey {
        providers: hello.providers.clone(),
        role: hello.role,
    }
}

/// One Core per session key, built the first time it is asked for and kept.
#[derive(Default)]
struct Cores {
    by_key: HashMap<SessionKey, (u64, Core)>,
    /// Which reading of the config file is current. A Core built from an older
    /// one serves the session it has and is built again for the next.
    config: u64,
}

impl Host for Cores {
    fn raster(&self, path: &std::path::Path) -> Option<Vec<u8>> {
        manifold_wiring::surface_raster(path)
    }
    fn surface(&self, name: &str) -> Option<manifold_session::surface::Domain> {
        surfaces::domain(name)
    }
    fn open(&mut self, hello: &Hello) -> Result<&mut Core, String> {
        // Piped content belongs to the process that was given it and is never
        // served from here, so a session with no Providers is not one.
        let names = hello
            .providers
            .as_deref()
            .ok_or("a session names its Providers")?;
        let key = key_of(hello);
        if self
            .by_key
            .get(&key)
            .is_none_or(|(config, _)| *config != self.config)
        {
            manifold_wiring::check_providers(names)?;
            self.by_key
                .insert(key.clone(), (self.config, manifold_wiring::core_for(names)));
        }
        Ok(&mut self.by_key.get_mut(&key).expect("just built").1)
    }

    /// Read once for the whole Hello, so the Providers it defaults to and the
    /// Core built for them come from the same file (§14).
    fn complete(&mut self, hello: &mut Hello) {
        if manifold_wiring::reload_config() {
            self.config += 1;
        }
        let named = hello
            .providers
            .take()
            .unwrap_or_else(manifold_wiring::default_session);
        hello.providers = Some(manifold_wiring::each_once(&named));
    }

    fn presets(&self) -> Vec<Preset> {
        manifold_wiring::presets()
            .into_iter()
            .map(|preset| Preset {
                name: preset.name,
                key: preset.key.map(String::from),
                providers: preset.providers,
                start: preset.start,
                step: preset.step,
                attach: preset.attach,
                bar: preset.bar,
            })
            .collect()
    }

    fn begin(&mut self, hello: &Hello) {
        let Some((_, core)) = self.by_key.get_mut(&key_of(hello)) else {
            return;
        };
        // Programs started for this session start in the launcher's environment.
        // Only a surface the user types into starts programs; one that stays up
        // since login would otherwise leave its stale environment for the next.
        if hello.role == manifold_session::Role::Launcher {
            manifold_integrator::environment::set(hello.environment.clone().map(|e| e.into_os()));
        }
        // About the window the person was in when they asked (§8.3).
        if hello.attach {
            core.attach();
        }
        manifold_wiring::begin_with(core, hello.providers.as_deref(), hello.start.as_deref());
        if let Some(query) = &hello.initial_query {
            let _ = core.set_buffer(query);
        }
    }

    fn core(&mut self, key: &SessionKey) -> Option<&mut Core> {
        self.by_key.get_mut(key).map(|(_, core)| core)
    }
}

/// The socket systemd opened for us, if it did (`LISTEN_FDS`, sd_listen_fds(3)),
/// else one bound here. Either way it is the user's own and closed to others:
/// the unit says 0600 in a 0700 directory, and every connection is checked.
fn listener() -> std::io::Result<UnixListener> {
    let pid = std::env::var("LISTEN_PID").ok();
    let fds = std::env::var("LISTEN_FDS").ok();
    let mine = pid.as_deref() == Some(&std::process::id().to_string());
    if mine && fds.as_deref() == Some("1") {
        // systemd creates the directory 0700 only if it makes it; one that was
        // there already keeps whatever it had. Refuse that, rather than serve
        // from a directory others can enter.
        socket::prepare(&socket::path()?)?;
        // SAFETY: systemd's contract is that, when LISTEN_PID is this process,
        // descriptor 3 is open, ours alone, and the one socket it was asked to
        // pass. Nothing else in this process has taken it, and it is wrapped
        // once. Without that contract (the check above) it is never touched.
        let owned = unsafe { OwnedFd::from_raw_fd(3) };
        // Is it a listening Unix stream socket, and not some descriptor that
        // happens to be 3? `from_raw_fd` would accept anything.
        let kind = rustix::net::sockopt::socket_type(&owned).map_err(std::io::Error::from)?;
        if kind != rustix::net::SocketType::STREAM {
            return Err(std::io::Error::other("descriptor 3 is not a stream socket"));
        }
        return Ok(UnixListener::from(owned));
    }
    socket::listen(&socket::path()?)
}

fn main() {
    // What this process holds (clipboard history, tabs, what was typed) is not
    // readable by another process of the same user through ptrace or /proc/mem,
    // and a crash leaves no core file of it. Not a setting.
    if let Err(error) =
        rustix::process::set_dumpable_behavior(rustix::process::DumpableBehavior::NotDumpable)
    {
        eprintln!("manifold-daemon: cannot make itself undumpable: {error}");
        std::process::exit(1);
    }
    let listener = match listener() {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("manifold-daemon: cannot listen: {error}");
            std::process::exit(1);
        }
    };
    // The notification server is up whether or not anyone has a window open: a
    // notification arrives when it arrives. If the bus or the keyring is not
    // there, the daemon still serves everything else, and says why.
    match manifold_wiring::notifications_file() {
        Some(file) => {
            if let Err(error) = manifold_integrator_notifications::start(file) {
                eprintln!("manifold-daemon: no notification server: {error}");
            }
        }
        None => eprintln!("manifold-daemon: no state directory, so no notification server"),
    }
    let (_stop, stopped) = channel();
    let mut cores = Cores::default();
    // The Cores the keys ask for most are built before the first key: the bar's
    // two, the toasts', and the default session's. Connections made while this
    // runs wait in the socket's backlog, which is where they would wait anyway.
    // `open` is what a Hello calls, so what is built here is what it would find.
    for (role, providers) in [
        (manifold_session::Role::Launcher, "notifications"),
        (manifold_session::Role::Pinned, "pins"),
        (manifold_session::Role::Toasts, "notifications"),
    ]
    .into_iter()
    .map(|(role, providers)| (role, Some(providers.to_string())))
    .chain([(manifold_session::Role::Launcher, None)])
    {
        let mut hello = Hello {
            version: manifold_session::VERSION,
            role,
            providers,
            start: None,
            attach: false,
            initial_query: None,
            environment: None,
        };
        cores.complete(&mut hello);
        let _ = cores.open(&hello);
    }
    if let Err(error) = serve(listener, &mut cores, &stopped) {
        eprintln!("manifold-daemon: {error}");
        std::process::exit(1);
    }
}
