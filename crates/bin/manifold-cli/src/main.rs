//! The first end-to-end slice (§7.2, §10.2): lines arrive on standard
//! input, are filtered by an optional query, and are printed. Wiring
//! only — it constructs the concrete stdin Provider and CLI Frontend and
//! hands them to Core; Core does the rest.

use std::time::Instant;

use manifold_adapter::Adapter;
use manifold_adapter_container::ContainerAdapter;
use manifold_adapter_file::FileAdapter;
use manifold_core::{Core, QueryTimings};
use manifold_frontend::{Frontend, PresentedCard};
use manifold_frontend_cli::CliFrontend;
use manifold_provider::Provider;
use manifold_provider_files::FilesProvider;
use manifold_provider_stdin::StdinProvider;
use manifold_vocab::CardSpec;

fn main() {
    // Process start, as early as this function can record it (§1.2).
    let process_start = Instant::now();

    // Crude provider selection, not a configuration system: MANIFOLD_PROVIDER=files
    // lists $HOME instead of reading stdin. Core never sees this choice —
    // it only ever holds a Box<dyn Provider>.
    let provider: Box<dyn Provider> = if std::env::var("MANIFOLD_PROVIDER").as_deref() == Ok("files")
    {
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

    let core = Core::new(vec![provider], adapters, Box::new(CliFrontend)).unwrap_or_else(
        |conflict| {
            eprintln!("registration conflict at startup: {conflict:?}");
            std::process::exit(1);
        },
    );
    let core_constructed = core.constructed_at();

    let mut args = std::env::args().skip(1);
    let first_arg = args.next();

    // Scaffolding only (§11.2, §12): this flag exists to make §4.3's
    // bidding observable, not as the real way actions are meant to be
    // reached. The CLI prints and exits — it has no selection and no
    // action Layer, so there is nowhere else for "show me what's
    // offered" to live yet. The real answer is §11.2's exposure model,
    // surfaced through the action Layer, and neither exists here.
    if first_arg.as_deref() == Some("--actions") {
        let name = args.next().unwrap_or_else(|| {
            eprintln!("--actions requires an item name");
            std::process::exit(1);
        });
        run_actions_scaffold(&core, &name);
        return;
    }

    // No argument means match everything: an empty string, which each
    // Provider's own matching treats as matching unconditionally.
    let query = first_arg.unwrap_or_default();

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

/// Finds one item by exact primary-name match (from an unfiltered
/// search across whichever Provider is active) and prints the actions
/// offered on it. Actions reach the Frontend through the same path
/// Items do: each becomes a CardSpec — glyph and label, matching
/// CardSpec's existing two fields exactly — and no separate rendering
/// path exists or was needed for this (§3.3).
fn run_actions_scaffold(core: &Core, name: &str) {
    let items = core.find_items("");
    let Some(item) = items
        .into_iter()
        .find(|item| item.presentation_hints.primary == name)
    else {
        eprintln!("no item named {name:?}");
        std::process::exit(1);
    };

    let actions = core.actions_for(&item);
    // Neither the Cursor nor the Selection has any meaning over an action
    // list built outside `Core::query` (§4.4, §9.5) — this scaffold has no
    // Selection View to place either in, so both flags are honestly false
    // rather than guessed.
    let specs: Vec<PresentedCard> = actions
        .iter()
        .map(|action| PresentedCard {
            spec: CardSpec {
                glyph: action.glyph.clone(),
                primary: action.label.clone(),
            },
            cursor: false,
            selected: false,
        })
        .collect();

    CliFrontend.present(&specs);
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

#[cfg(test)]
mod tests {
    use manifold_core::Core;
    use manifold_frontend_cli::CliFrontend;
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
        let result = Core::new(providers, Vec::new(), Box::new(CliFrontend));

        assert!(
            result.is_ok(),
            "expected no registration conflict, got {:?}",
            result.err()
        );
    }
}
