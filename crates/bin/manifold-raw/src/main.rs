//! Wiring only, same shape as `manifold-cli`'s: constructs Providers and
//! the two shape capabilities, builds Core around the raw Frontend, and
//! hands control to its interactive loop. `crossterm` never appears
//! here — `manifold-frontend-raw` is the only crate that takes it on
//! (`docs/notes/repository-layout.md`), and this binary only ever calls
//! its `run` function.

use manifold_adapter::Adapter;
use manifold_adapter_container::ContainerAdapter;
use manifold_adapter_file::FileAdapter;
use manifold_adapter_media::{MediaAdapter, MusicLibraryAdapter};
use manifold_adapter_repository::RepositoryAdapter;
use manifold_core::Core;
use manifold_integrator::Integrator;
use manifold_integrator_counter::CounterIntegrator;
use manifold_integrator_filesystem::FilesystemIntegrator;
use manifold_integrator_git::GitIntegrator;
use manifold_integrator_mpd::MpdIntegrator;
use manifold_provider::Provider;
use manifold_provider_counter::CounterProvider;
use manifold_provider_files::FilesProvider;
use manifold_provider_music::MusicProvider;
use manifold_provider_repository::RepositoryProvider;
use manifold_provider_stdin::StdinProvider;

fn main() {
    // Crude provider selection, not a configuration system — the same
    // one `manifold-cli` uses. Core never sees this choice.
    let providers: Vec<Box<dyn Provider>> = match std::env::var("MANIFOLD_PROVIDER") {
        Ok(names) => names
            .split(',')
            .map(|name| match name {
                "files" => Box::new(FilesProvider::from_home().unwrap_or_else(|err| {
                    eprintln!("failed to read home directory: {err}");
                    std::process::exit(1);
                })) as Box<dyn Provider>,
                "repository" => Box::new(RepositoryProvider::from_environment()),
                "counter" => Box::new(CounterProvider::new()),
                "music" => Box::new(MusicProvider::new()),
                _ => {
                    eprintln!("unrecognised provider: {name}");
                    std::process::exit(1);
                }
            })
            .collect(),
        Err(_) => vec![Box::new(StdinProvider::from_stdin().unwrap_or_else(
            |err| {
                eprintln!("failed to read standard input: {err}");
                std::process::exit(1);
            },
        ))],
    };

    let adapters: Vec<Box<dyn Adapter>> = vec![
        Box::new(FileAdapter),
        Box::new(ContainerAdapter),
        Box::new(RepositoryAdapter),
        Box::new(MediaAdapter),
        Box::new(MusicLibraryAdapter),
    ];
    let integrators: Vec<Box<dyn Integrator>> = vec![
        Box::new(GitIntegrator),
        Box::new(FilesystemIntegrator),
        Box::new(CounterIntegrator::new()),
        Box::new(MpdIntegrator::new()),
    ];

    let mut core = Core::new(providers, adapters, integrators).unwrap_or_else(|conflict| {
        eprintln!("registration conflict at startup: {conflict:?}");
        std::process::exit(1);
    });
    // Benchmark-only prefill: process startup remains in the measured interval,
    // while the first presented raw frame exercises an actual query.
    if let Some(query) = std::env::var_os("MANIFOLD_INITIAL_QUERY") {
        let _ = core.set_buffer(&query.to_string_lossy());
    }

    if let Err(err) = manifold_frontend_raw::run(core) {
        eprintln!("raw frontend exited with an error: {err}");
        std::process::exit(1);
    }
}
