//! The first end-to-end slice (§7.2, §10.2): lines arrive on standard
//! input, are filtered by an optional query, and are printed. Wiring
//! only — it constructs the concrete stdin Provider and CLI Frontend and
//! hands them to Core; Core does the rest.

use manifold_core::Core;
use manifold_frontend_cli::CliFrontend;
use manifold_provider_stdin::StdinProvider;

fn main() {
    let provider = StdinProvider::from_stdin().unwrap_or_else(|err| {
        eprintln!("failed to read standard input: {err}");
        std::process::exit(1);
    });

    // No argument means match everything: an empty string, which Core's
    // filter treats as matching unconditionally.
    let query = std::env::args().nth(1).unwrap_or_default();

    let core = Core::new(vec![Box::new(provider)], Vec::new(), Box::new(CliFrontend))
        .unwrap_or_else(|conflict| {
            eprintln!("registration conflict at startup: {conflict:?}");
            std::process::exit(1);
        });

    core.query(&query);
}
