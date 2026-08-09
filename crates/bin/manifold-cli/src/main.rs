//! The first end-to-end slice (§7.2, §10.2): lines arrive on standard
//! input, are filtered by an optional query, and are printed. Wiring
//! only — it constructs the concrete stdin Provider and CLI Frontend and
//! hands them to Core; Core does the rest.

use std::time::Instant;

use manifold_adapter::Adapter;
use manifold_adapter_container::ContainerAdapter;
use manifold_adapter_file::FileAdapter;
use manifold_core::{Core, QueryTimings};
use manifold_frontend::Frontend;
use manifold_frontend_cli::CliFrontend;
use manifold_integrator::Integrator;
use manifold_integrator_filesystem::FilesystemIntegrator;
use manifold_provider::Provider;
use manifold_provider_files::FilesProvider;
use manifold_provider_stdin::StdinProvider;

fn main() {
    // Process start, as early as this function can record it (§1.2).
    let process_start = Instant::now();

    // Crude provider selection, not a configuration system: MANIFOLD_PROVIDER=files
    // lists $HOME instead of reading stdin. Core never sees this choice —
    // it only ever holds a Box<dyn Provider>.
    let provider: Box<dyn Provider> =
        if std::env::var("MANIFOLD_PROVIDER").as_deref() == Ok("files") {
            Box::new(FilesProvider::from_home().unwrap_or_else(|err| {
                eprintln!("failed to read home directory: {err}");
                std::process::exit(1);
            }))
        } else {
            Box::new(StdinProvider::from_stdin().unwrap_or_else(|err| {
                eprintln!("failed to read standard input: {err}");
                std::process::exit(1);
            }))
        };

    let adapters: Vec<Box<dyn Adapter>> = vec![Box::new(FileAdapter), Box::new(ContainerAdapter)];

    let integrators: Vec<Box<dyn Integrator>> = vec![Box::new(FilesystemIntegrator)];
    let mut core = Core::new(vec![provider], adapters, integrators).unwrap_or_else(|conflict| {
        eprintln!("registration conflict at startup: {conflict:?}");
        std::process::exit(1);
    });
    let core_constructed = core.constructed_at();

    let mut args = std::env::args().skip(1);
    let first_arg = args.next();

    // No argument means match everything: an empty string, which each
    // Provider's own matching treats as matching unconditionally.
    let query = first_arg.unwrap_or_default();

    // The non-interactive path (§7.2): setting the whole buffer at once
    // and taking the one render that produces, rather than sending one
    // `Insert` per character of `query`.
    let presentation = core.set_buffer(&query);
    let frontend_render_started = Instant::now();
    let mut frontend = CliFrontend;
    frontend.present(presentation.entry, presentation.cards);
    let frontend_finished = Instant::now();

    // Collected always, reported only when asked (§1.2): the four
    // Instant::now() calls above always run — they cost nanoseconds
    // against a hundred-millisecond budget — only printing them is
    // conditional. Core never sees this environment variable; reporting
    // policy lives in the binary, same as the registration-conflict
    // report above.
    if std::env::var_os("MANIFOLD_TIMING").is_some() {
        report_timing(
            process_start,
            core_constructed,
            presentation.timings,
            frontend_render_started,
            frontend_finished,
        );
    }
}

/// One line to stderr: stable field names, microseconds as plain
/// integers, no unit suffixes inside a value. No human-readable form —
/// nothing reads this but a script yet, and a second format is a second
/// thing to keep in sync with the first for no reader.
fn report_timing(
    process_start: Instant,
    core_constructed: Instant,
    timings: QueryTimings,
    frontend_render_started: Instant,
    frontend_finished: Instant,
) {
    let core_construct_us = core_constructed.duration_since(process_start).as_micros();
    let provider_search_us = timings
        .providers_searched
        .duration_since(core_constructed)
        .as_micros();
    let cardspec_build_us = timings
        .cardspecs_built
        .duration_since(timings.providers_searched)
        .as_micros();
    let frontend_render_us = frontend_finished
        .duration_since(frontend_render_started)
        .as_micros();
    let total_us = frontend_finished.duration_since(process_start).as_micros();

    eprintln!(
        "manifold_timing core_construct_us={core_construct_us} provider_search_us={provider_search_us} cardspec_build_us={cardspec_build_us} frontend_render_us={frontend_render_us} total_us={total_us}"
    );
}

#[cfg(test)]
mod tests {
    use manifold_core::Core;
    use manifold_provider::Provider;
    use manifold_provider_files::FilesProvider;
    use manifold_provider_stdin::StdinProvider;

    /// The files Provider is the first to register anything; the stdin
    /// Provider registers nothing. Constructing Core with both present at
    /// once is the actual claim this task makes ("both Providers
    /// registering into the same registry must not conflict") — checked
    /// directly, not just asserted in prose.
    #[test]
    fn stdin_and_files_providers_register_without_conflict() {
        let stdin = StdinProvider::from_reader(&b""[..]).unwrap();

        let dir = std::env::temp_dir().join(format!(
            "manifold-cli-registration-check-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let files = FilesProvider::from_dir(&dir).unwrap();
        let _ = std::fs::remove_dir_all(&dir);

        let providers: Vec<Box<dyn Provider>> = vec![Box::new(stdin), Box::new(files)];
        let result = Core::new(providers, Vec::new(), Vec::new());

        assert!(
            result.is_ok(),
            "expected no registration conflict, got {:?}",
            result.err()
        );
    }
}
