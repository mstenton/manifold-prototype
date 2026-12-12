//! The DuckDuckGo Integrator in its own confined process (§4, §15). Started by
//! the daemon, which speaks to it on standard input and output; it is not run by
//! hand. If the process cannot be confined it says nothing and exits, and the
//! daemon runs without it.

fn main() {
    let Some(manifest) = manifold_integrator_duckduckgo::manifest() else {
        eprintln!("manifold-duckduckgo-worker: no proxy was given");
        std::process::exit(1);
    };
    let result = manifold_integrator_sandbox::serve(
        Box::new(manifold_integrator_duckduckgo::DuckDuckGoIntegrator::default()),
        manifold_integrator_duckduckgo::codecs(),
        &manifest,
    );
    if let Err(error) = result {
        eprintln!("manifold-duckduckgo-worker: not confined: {error}");
        std::process::exit(1);
    }
}
