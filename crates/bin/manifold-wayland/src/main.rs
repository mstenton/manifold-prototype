//! Wiring only (§4). Wayland types stay in `manifold-frontend-wayland`.

mod instance;

use std::{fs::File, path::PathBuf};

use instance::Claim;
use manifold_core::Intent;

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

fn main() {
    // Before Core, so closing costs nothing. Held until the process exits.
    let _lock = only_instance();
    let mut core = manifold_wiring::core();
    // A key binding that means "about the window I am in" says so (§8.3).
    if std::env::var_os("MANIFOLD_ATTACH").is_some() {
        core.attach();
    }
    // Switching starts on the window before this one, as alt-tab does: the
    // list is most recent first, so the first is the window already in use.
    if manifold_wiring::invocation().as_deref() == Some("windows") {
        let _ = core.render();
        core.handle_intent(Intent::CursorDown);
    }
    // Benchmark-only prefill: process startup remains in the measured interval,
    // while the first visible frame exercises an actual query.
    if let Some(query) = std::env::var_os("MANIFOLD_INITIAL_QUERY") {
        let _ = core.set_buffer(&query.to_string_lossy());
    }

    if let Err(err) = manifold_frontend_wayland::run(&mut core) {
        eprintln!("Wayland frontend exited with an error: {err}");
        std::process::exit(1);
    }
    // Exit without dropping Core: freeing a home directory's worth of names
    // takes milliseconds with the surface still up, and the kernel reclaims it
    // all anyway (§1.2).
    std::process::exit(0);
}
