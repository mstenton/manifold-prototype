//! Wiring only (§4). Wayland types stay in `manifold-frontend-wayland`.

mod instance;

use std::{fs::File, path::PathBuf};

use instance::Claim;

/// Makes this the only launcher on this display, or exits having closed the
/// one that was asked for again. Where that cannot be arranged, it opens
/// regardless: a second window beats none.
fn only_instance() -> Option<File> {
    let display = std::env::var("WAYLAND_DISPLAY").unwrap_or_default();
    let path = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?)
        .join(format!("manifold-{display}.lock"));
    match instance::claim(&path, manifold_wiring::invocation().as_deref()) {
        Ok(Claim::Ours(lock)) => Some(lock),
        Ok(Claim::Closed) => std::process::exit(0),
        Err(_) => None,
    }
}

/// `MANIFOLD_LINES`: the most cards to show, as `dmenu -l` (§9.3).
fn composition() -> manifold_frontend_wayland::Composition {
    manifold_frontend_wayland::Composition {
        surface: manifold_frontend_wayland::Surface::Launcher,
        lines: std::env::var("MANIFOLD_LINES")
            .ok()
            .and_then(|lines| lines.trim().parse().ok()),
    }
}

/// A session whose Core is in the daemon (§15). It fails closed: with no daemon
/// there is no launcher, and no Core is built here in its place, because a
/// fallback is a second way for the session to exist that nobody tests.
fn run_remote(providers: String) -> ! {
    let socket = match manifold_session::socket::path() {
        Ok(socket) => socket,
        Err(error) => fail(&error),
    };
    let hello = manifold_session::Hello {
        providers: Some(providers),
        start: manifold_wiring::requested_start(),
        // A key binding that means "about the window I am in" says so (§8.3).
        attach: std::env::var_os("MANIFOLD_ATTACH").is_some(),
        // Benchmark-only prefill: process startup remains in the measured
        // interval, while the first visible frame exercises an actual query.
        initial_query: std::env::var("MANIFOLD_INITIAL_QUERY").ok(),
        // Programs the daemon starts for this session run as this launcher did,
        // not in the daemon's own environment (§15).
        environment: Some(manifold_session::Environment::of_this_process()),
        ..manifold_session::Hello::default()
    };
    let mut session = match manifold_session::RemoteSession::connect(&socket, hello) {
        Ok(session) => session,
        Err(error) => fail(&error),
    };
    manifold_frontend_wayland::mark("begin");
    if let Err(err) = manifold_frontend_wayland::run_composed(&mut session, composition()) {
        fail(&format!("Wayland frontend exited with an error: {err}"));
    }
    std::process::exit(0);
}

/// The toast surface (`MANIFOLD_SURFACE=toasts`): what notifications are showing
/// now, in a corner, until the daemon goes away. It is not the launcher, so it
/// takes no instance lock: opening the launcher must not close it.
fn run_toasts() -> ! {
    let socket = match manifold_session::socket::path() {
        Ok(socket) => socket,
        Err(error) => fail(&error),
    };
    let hello = manifold_session::Hello {
        role: manifold_session::Role::Toasts,
        providers: Some("notifications".to_string()),
        // Only what is still being shown.
        start: Some("#toast".to_string()),
        ..manifold_session::Hello::default()
    };
    let mut session = match manifold_session::RemoteSession::connect(&socket, hello) {
        Ok(session) => session,
        Err(error) => fail(&error),
    };
    let composition = manifold_frontend_wayland::Composition {
        surface: manifold_frontend_wayland::Surface::Toasts,
        ..Default::default()
    };
    if let Err(err) = manifold_frontend_wayland::run_composed(&mut session, composition) {
        fail(&format!("Wayland frontend exited with an error: {err}"));
    }
    // The session ended: the daemon went away, or this was replaced. Exiting
    // non-zero lets the unit start it again against the next daemon.
    std::process::exit(1);
}

fn fail(error: &dyn std::fmt::Display) -> ! {
    eprintln!("manifold: {error}");
    std::process::exit(1);
}

fn main() {
    // Before Core, so closing costs nothing. Held until the process exits.
    manifold_frontend_wayland::mark("main");
    if std::env::var("MANIFOLD_SURFACE").as_deref() == Ok("toasts") {
        run_toasts();
    }
    let _lock = only_instance();
    // Anything that names its Providers is served by the daemon. Piped content
    // is the one thing that is not: it belongs to this process (§7.2).
    if let Some(providers) = manifold_wiring::requested_session() {
        run_remote(providers);
    }
    let mut core = manifold_wiring::core();
    manifold_frontend_wayland::mark("core");
    // A key binding that means "about the window I am in" says so (§8.3).
    if std::env::var_os("MANIFOLD_ATTACH").is_some() {
        core.attach();
    }
    // A start expression (`#running`) is committed before the first frame.
    manifold_wiring::begin(&mut core);
    // Benchmark-only prefill: process startup remains in the measured interval,
    // while the first visible frame exercises an actual query.
    if let Some(query) = std::env::var_os("MANIFOLD_INITIAL_QUERY") {
        let _ = core.set_buffer(&query.to_string_lossy());
    }

    manifold_frontend_wayland::mark("begin");
    if let Err(err) = manifold_frontend_wayland::run_composed(
        &mut manifold_session::LocalSession::new(&mut core),
        composition(),
    ) {
        eprintln!("Wayland frontend exited with an error: {err}");
        std::process::exit(1);
    }
    // Exit without dropping Core: freeing a home directory's worth of names
    // takes milliseconds with the surface still up, and the kernel reclaims it
    // all anyway (§1.2).
    std::process::exit(manifold_wiring::exit_status());
}
