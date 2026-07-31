//! The first end-to-end slice (§7.2, §10.2): lines arrive on standard
//! input, are filtered by an optional query, and are printed. Wiring
//! only — it constructs the concrete stdin Provider and CLI Frontend and
//! hands them to Core; Core does the rest.

use std::time::Instant;

use manifold_core::{Core, QueryTimings};
use manifold_frontend_cli::CliFrontend;
use manifold_provider_stdin::StdinProvider;

fn main() {
    // Process start, as early as this function can record it (§1.2).
    let process_start = Instant::now();

    let provider = StdinProvider::from_stdin().unwrap_or_else(|err| {
        eprintln!("failed to read standard input: {err}");
        std::process::exit(1);
    });

    // No argument means match everything: an empty string, which the
    // stdin Provider's own matching treats as matching unconditionally.
    let query = std::env::args().nth(1).unwrap_or_default();

    let core = Core::new(vec![Box::new(provider)], Vec::new(), Box::new(CliFrontend))
        .unwrap_or_else(|conflict| {
            eprintln!("registration conflict at startup: {conflict:?}");
            std::process::exit(1);
        });
    let core_constructed = core.constructed_at();

    let timings = core.query(&query);

    // Collected always, reported only when asked (§1.2): the four
    // Instant::now() calls above always run — they cost nanoseconds
    // against a hundred-millisecond budget — only printing them is
    // conditional. Core never sees this environment variable; reporting
    // policy lives in the binary, same as the registration-conflict
    // report above.
    if std::env::var_os("MANIFOLD_TIMING").is_some() {
        report_timing(process_start, core_constructed, timings);
    }
}

/// One line to stderr: stable field names, microseconds as plain
/// integers, no unit suffixes inside a value. No human-readable form —
/// nothing reads this but a script yet, and a second format is a second
/// thing to keep in sync with the first for no reader.
fn report_timing(process_start: Instant, core_constructed: Instant, timings: QueryTimings) {
    let core_construct_us = core_constructed.duration_since(process_start).as_micros();
    let provider_search_us = timings
        .providers_searched
        .duration_since(core_constructed)
        .as_micros();
    let cardspec_build_us = timings
        .cardspecs_built
        .duration_since(timings.providers_searched)
        .as_micros();
    let frontend_render_us = timings
        .frontend_finished
        .duration_since(timings.cardspecs_built)
        .as_micros();
    let total_us = timings
        .frontend_finished
        .duration_since(process_start)
        .as_micros();

    eprintln!(
        "manifold_timing core_construct_us={core_construct_us} provider_search_us={provider_search_us} cardspec_build_us={cardspec_build_us} frontend_render_us={frontend_render_us} total_us={total_us}"
    );
}
