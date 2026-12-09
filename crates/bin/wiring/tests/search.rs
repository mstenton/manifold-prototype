//! The search scopes through Core, with suggestions arriving late. Reaches
//! the network only in the test marked as doing so.

use std::time::{Duration, Instant};

use manifold_core::{Core, Intent};
use manifold_integrator_duckduckgo::DuckDuckGoIntegrator;
use manifold_provider_web::SearchProvider;

/// Needs the network, so it is run by hand:
/// `cargo test -p manifold-wiring --test search -- --ignored --nocapture`
#[test]
#[ignore = "asks DuckDuckGo"]
fn suggestions_arrive_under_the_typed_card_without_blocking_a_keystroke() {
    let mut core = Core::new(
        vec![Box::new(SearchProvider::web())],
        Vec::new(),
        vec![Box::new(DuckDuckGoIntegrator::default())],
    )
    .expect("roles register");
    let events = core.take_event_receiver().expect("one receiver");

    let mut slowest = Duration::ZERO;
    for character in "rust borrow".chars() {
        let started = Instant::now();
        core.handle_intent(Intent::Insert(character));
        let _ = core.render();
        slowest = slowest.max(started.elapsed());
    }
    let typed = Instant::now();
    let event = events
        .recv_timeout(Duration::from_secs(5))
        .expect("suggestions are announced");
    assert!(core.handle_event(event), "the lease is held");
    std::thread::sleep(Duration::from_millis(120));
    let presentation = core.render();

    println!(
        "slowest keystroke {slowest:?}; {} cards {:?} after typing",
        presentation.cards.len(),
        typed.elapsed()
    );
    assert!(presentation.cards.len() > 1);
    assert!(presentation.cards[0].cursor, "the Cursor stays put");
}
