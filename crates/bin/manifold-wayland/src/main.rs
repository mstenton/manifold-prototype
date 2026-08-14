//! Wiring only (§4). Wayland types stay in `manifold-frontend-wayland`.

use manifold_adapter::Adapter;
use manifold_adapter_container::ContainerAdapter;
use manifold_adapter_file::FileAdapter;
use manifold_adapter_repository::RepositoryAdapter;
use manifold_core::Core;
use manifold_integrator::Integrator;
use manifold_integrator_filesystem::FilesystemIntegrator;
use manifold_integrator_git::GitIntegrator;
use manifold_provider::Provider;
use manifold_provider_files::FilesProvider;
use manifold_provider_repository::RepositoryProvider;
use manifold_provider_stdin::StdinProvider;

fn main() {
    let provider: Box<dyn Provider> = match std::env::var("MANIFOLD_PROVIDER").as_deref() {
        Ok("files") => Box::new(FilesProvider::from_home().unwrap_or_else(|err| {
            eprintln!("failed to read home directory: {err}");
            std::process::exit(1);
        })),
        Ok("repository") => Box::new(RepositoryProvider::from_environment()),
        _ => Box::new(StdinProvider::from_stdin().unwrap_or_else(|err| {
            eprintln!("failed to read standard input: {err}");
            std::process::exit(1);
        })),
    };

    let adapters: Vec<Box<dyn Adapter>> = vec![
        Box::new(FileAdapter),
        Box::new(ContainerAdapter),
        Box::new(RepositoryAdapter),
    ];
    let integrators: Vec<Box<dyn Integrator>> =
        vec![Box::new(GitIntegrator), Box::new(FilesystemIntegrator)];
    let core = Core::new(vec![provider], adapters, integrators).unwrap_or_else(|conflict| {
        eprintln!("registration conflict at startup: {conflict:?}");
        std::process::exit(1);
    });

    if let Err(err) = manifold_frontend_wayland::run(core) {
        eprintln!("Wayland frontend exited with an error: {err}");
        std::process::exit(1);
    }
}
