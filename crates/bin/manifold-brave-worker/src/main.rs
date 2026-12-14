//! The Brave Integrator in its own confined process (§4, §15). Started by
//! the daemon, which speaks to it on standard input and output; it is not run by
//! hand. If the process cannot be confined it says nothing and exits, and the
//! daemon runs without it.

fn main() {
    let (Some(proxy), Some(credential)) = (
        manifold_integrator_sandbox::proxy_port(),
        manifold_integrator_sandbox::credential_file(),
    ) else {
        eprintln!("manifold-brave-worker: proxy or credential path missing");
        std::process::exit(1);
    };
    let directory = manifold_integrator_brave::asset_directory();
    let directory = match manifold_integrator_brave::prepare_assets(&directory) {
        Ok(()) => Some(directory),
        Err(error) => {
            eprintln!("manifold-brave-worker: images unavailable: {error}");
            None
        }
    };
    let manifest = manifold_integrator_brave::manifest(proxy, directory.clone());
    let result = manifold_integrator_sandbox::serve(
        Box::new(manifold_integrator_brave::BraveIntegrator::new(
            proxy,
            &credential,
            directory,
        )),
        manifold_integrator_brave::codecs(),
        &manifest,
    );
    if let Err(error) = result {
        eprintln!("manifold-brave-worker: not confined: {error}");
        std::process::exit(1);
    }
}
