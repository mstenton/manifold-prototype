//! What opening an item Layer costs (§1.2): the Tab that commits an Item, and
//! the render that draws its panel, actions and related cards. Measured and
//! not asserted against a budget here: the numbers go in
//! `docs/notes/item-layer-cost.md`.
//!
//!     cargo test --release -p manifold-core --test item_layer_cost \
//!         -- --ignored --nocapture

use std::{fs, path::Path, time::Instant};

use manifold_adapter_container::ContainerAdapter;
use manifold_adapter_file::FileAdapter;
use manifold_core::{Core, Intent};
use manifold_integrator_filesystem::FilesystemIntegrator;
use manifold_provider_files::FilesProvider;

const RUNS: usize = 200;

fn core(root: &Path) -> Core {
    Core::new(
        vec![Box::new(FilesProvider::from_dir(root).unwrap())],
        vec![Box::new(FileAdapter), Box::new(ContainerAdapter)],
        vec![Box::new(FilesystemIntegrator::default())],
    )
    .unwrap()
}

/// Microseconds to open (and close) the Layer of the one thing `query` finds.
fn open_cost(root: &Path, query: &str, open: Intent) -> (u128, u128) {
    let mut core = core(root);
    assert!(
        !core.set_buffer(query).cards.is_empty(),
        "{query} must be found"
    );
    let mut times = Vec::with_capacity(RUNS);
    for _ in 0..RUNS {
        let started = Instant::now();
        core.handle_intent(open.clone());
        let _ = core.render();
        times.push(started.elapsed().as_micros());
        core.handle_intent(Intent::DeleteBackward);
        let _ = core.render();
    }
    times.sort_unstable();
    (times[RUNS / 2], times[RUNS * 95 / 100])
}

#[test]
#[ignore = "a measurement, not a check"]
fn what_opening_an_item_layer_costs() {
    let root = std::env::temp_dir().join(format!("manifold-layer-cost-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("small")).unwrap();
    fs::create_dir_all(root.join("big")).unwrap();
    fs::create_dir_all(root.join("huge")).unwrap();
    for index in 0..10 {
        fs::write(root.join("small").join(format!("f{index}")), b"x").unwrap();
    }
    for index in 0..2_000 {
        fs::write(root.join("big").join(format!("f{index}")), b"x").unwrap();
    }
    for index in 0..10_500 {
        fs::write(root.join("huge").join(format!("f{index}")), b"").unwrap();
    }
    fs::write(root.join("tiny.txt"), "one\ntwo\n").unwrap();
    // A text file at the line-count limit.
    fs::write(
        root.join("large.txt"),
        "line of text\n".repeat((1 << 20) / 13),
    )
    .unwrap();
    // Past the limit, so its lines are not counted.
    fs::write(
        root.join("past.txt"),
        "line of text\n".repeat((3 << 20) / 13),
    )
    .unwrap();

    println!(
        "{:<34} {:>9} {:>9}",
        "item Layer opened on", "p50 µs", "p95 µs"
    );
    // Tab on a directory enters it, so its Layer is reached with ShowActions.
    for (label, query, open) in [
        ("a small text file", "tiny.txt", Intent::Complete),
        (
            "a text file at the 1 MiB limit",
            "large.txt",
            Intent::Complete,
        ),
        ("a text file past the limit", "past.txt", Intent::Complete),
        ("a directory of 10", "small", Intent::ShowActions),
        ("a directory of 2,000", "big", Intent::ShowActions),
        (
            "a directory of 10,500 (capped)",
            "huge",
            Intent::ShowActions,
        ),
    ] {
        let (p50, p95) = open_cost(&root, query, open);
        println!("{label:<34} {p50:>9} {p95:>9}");
    }
    fs::remove_dir_all(root).unwrap();
}

/// The catalog a game's Layer asks for its genres and collections: the first
/// read of the library's metadata, and a repeat. Prints times only.
#[test]
#[ignore = "a measurement, not a check; reads the real library if there is one"]
fn what_a_games_layer_asks_of_the_catalog_costs() {
    use manifold_integrator::Integrator;
    use manifold_integrator_steam::SteamIntegrator;
    use manifold_protocols::GameCatalogRequest;
    use manifold_vocab::{RequestKind, SourceRequest};

    let steam = SteamIntegrator::from_environment();
    let ask = || {
        let started = Instant::now();
        let answered = steam
            .source(&SourceRequest {
                kind: RequestKind("game-catalog".to_string()),
                payload: Box::new(GameCatalogRequest),
            })
            .is_ok();
        (started.elapsed().as_micros(), answered)
    };
    let (first, answered) = ask();
    let (repeat, _) = ask();
    println!("catalog answered: {answered}; first {first} µs, repeat {repeat} µs");
}
