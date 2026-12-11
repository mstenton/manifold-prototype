//! Wiring only (§4). `crossterm` never appears here:
//! `manifold-frontend-raw` is the only crate that takes it on
//! (`docs/notes/repository-layout.md`).

fn main() {
    let mut core = manifold_wiring::core();
    // A start expression, and the prompt that names piped content, are
    // committed before the first frame, as in the Wayland binary.
    manifold_wiring::begin(&mut core);
    // Benchmark-only prefill: process startup remains in the measured interval,
    // while the first presented raw frame exercises an actual query.
    if let Some(query) = std::env::var_os("MANIFOLD_INITIAL_QUERY") {
        let _ = core.set_buffer(&query.to_string_lossy());
    }

    if let Err(err) = manifold_frontend_raw::run(core) {
        eprintln!("raw frontend exited with an error: {err}");
        std::process::exit(1);
    }
    // 1 for leaving piped content without an answer (§7.2).
    std::process::exit(manifold_wiring::exit_status());
}
