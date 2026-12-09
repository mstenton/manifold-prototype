//! The machine's own cards, end to end (§10.5): the Provider declares them,
//! a card on screen holds a lease, the Integrator reads the machine, and the
//! values arrive in the card's slots in the forms a Frontend can draw.

use std::{
    collections::BTreeSet,
    time::{Duration, Instant},
};

use manifold_core::{Core, VisibilityReport};
use manifold_integrator_system::SystemIntegrator;
use manifold_provider_system::SystemProvider;
use manifold_vocab::{CardKey, CardSpec, StatusLevel};

fn core() -> Core {
    Core::new(
        vec![Box::new(SystemProvider)],
        Vec::new(),
        vec![Box::new(SystemIntegrator::new())],
    )
    .unwrap()
}

fn cards(core: &mut Core) -> Vec<(CardKey, CardSpec)> {
    core.render()
        .cards
        .iter()
        .map(|card| (card.key.clone(), card.spec.clone()))
        .collect()
}

fn spec<'a>(cards: &'a [(CardKey, CardSpec)], name: &str) -> &'a CardSpec {
    &cards
        .iter()
        .find(|(_, spec)| spec.primary == name)
        .unwrap_or_else(|| panic!("no {name} card"))
        .1
}

#[test]
fn a_card_with_nothing_read_shows_its_fallback_in_every_slot() {
    let mut core = core();
    let cards = cards(&mut core);
    assert_eq!(cards.len(), 5);
    let cpu = spec(&cards, "CPU");
    assert_eq!(cpu.markers, ["–"]);
    assert!(cpu.gauges.series.as_ref().unwrap().samples.is_empty());
    assert_eq!(
        cpu.gauges.status.as_ref().unwrap().level,
        StatusLevel::Inactive
    );
    // The bar's card has a bar at nothing, not a graph.
    let memory = spec(&cards, "Memory");
    assert_eq!(memory.gauges.meter.as_ref().unwrap().permille, 0);
    assert!(memory.gauges.series.is_none());
}

#[test]
fn what_the_machine_reports_reaches_the_cards_on_screen() {
    let mut core = core();
    let events = core.take_event_receiver().expect("one receiver");
    let shown: BTreeSet<CardKey> = cards(&mut core).into_iter().map(|(key, _)| key).collect();
    core.report_visibility(VisibilityReport {
        cards: shown,
        context_panel: false,
    });

    // A rate needs two readings, so give it a few seconds of them.
    let until = Instant::now() + Duration::from_millis(2500);
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        if let Ok(event) = events.recv_timeout(left) {
            core.handle_event(event);
        }
    }
    let cards = cards(&mut core);

    let cpu = spec(&cards, "CPU");
    assert!(cpu.markers[0].ends_with('%'), "{:?}", cpu.markers);
    assert!(cpu.gauges.series.as_ref().unwrap().samples.len() >= 2);
    assert_ne!(
        cpu.gauges.status.as_ref().unwrap().level,
        StatusLevel::Inactive
    );

    let memory = spec(&cards, "Memory");
    assert!(memory.markers[0].ends_with('%'));
    assert!(memory.gauges.meter.as_ref().unwrap().permille > 0);
    assert!(
        memory.supporting[0].contains(" of "),
        "{:?}",
        memory.supporting
    );

    let network = spec(&cards, "Network");
    assert!(network.markers[0].starts_with('↓'));
    assert!(network.supporting[0].starts_with('↑'));

    // Whatever the machine has, the card says something true about it: a
    // temperature, or that there is none to read.
    let temperature = spec(&cards, "Temperature");
    let read = temperature.markers[0].ends_with("°C");
    let absent = !temperature.bound_unavailable.is_empty();
    assert!(read || absent, "{temperature:?}");
}

#[test]
fn nothing_is_read_for_cards_that_are_not_on_screen() {
    let mut core = core();
    let events = core.take_event_receiver().expect("one receiver");
    let _ = cards(&mut core);
    // No visibility was reported, so no lease was granted.
    assert!(events.recv_timeout(Duration::from_millis(1200)).is_err());
}
