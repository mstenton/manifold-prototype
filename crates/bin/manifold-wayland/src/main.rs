//! Wiring only (§4). Wayland types stay in `manifold-frontend-wayland`.

fn main() {
    let mut core = manifold_wiring::core();
    // A key binding that means "about the window I am in" says so (§8.3).
    if std::env::var_os("MANIFOLD_ATTACH").is_some() {
        core.attach();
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
