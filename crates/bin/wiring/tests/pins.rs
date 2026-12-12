//! §9.1, `docs/decisions/2026-12-12-live-and-pinned.md`: a live Item pinned in
//! one session is shown by another, and can be let go of. Config, wiring, Core,
//! the system Provider (it reads only /proc, so this never looks at anything of
//! the user's), the keeping Adapter and the pins Provider are all real.

use manifold_core::{Core, Intent};

fn cards(core: &mut Core) -> Vec<(manifold_vocab::CardKey, String)> {
    core.render()
        .cards
        .iter()
        .map(|card| (card.key.clone(), card.spec.primary.clone()))
        .collect()
}

/// What the bar's pinned lines are: the session on the pins Provider alone.
fn bar_core() -> Core {
    let mut bar = manifold_wiring::core_for("pins");
    manifold_wiring::begin_with(&mut bar, Some("pins"), None);
    bar
}

fn type_text(core: &mut Core, text: &str) {
    for character in text.chars() {
        core.handle_intent(Intent::Insert(character));
        core.render();
    }
    std::thread::sleep(std::time::Duration::from_millis(200));
    core.render();
}

/// Runs the action called `label` on the Item under the Cursor.
fn run(core: &mut Core, label: &str) -> bool {
    core.handle_intent(Intent::Complete);
    core.render();
    let Some((key, _)) = cards(core)
        .into_iter()
        .find(|(_, primary)| primary == label)
    else {
        return false;
    };
    core.handle_intent(Intent::PointAt(key));
    core.render();
    core.handle_intent(Intent::Activate);
    core.render();
    true
}

#[test]
fn a_live_reading_pinned_in_one_session_is_shown_by_another_and_let_go() {
    // The pins session also asks the player what is standing. This must never
    // read the user's own player, so it is pointed at a port nothing serves.
    // SAFETY: the only test in this binary, and no thread has started yet.
    unsafe {
        std::env::set_var("MPD_HOST", "127.0.0.1");
        std::env::set_var("MPD_PORT", "9");
    }
    let mut finding = manifold_wiring::core_for("system");
    manifold_wiring::begin_with(&mut finding, Some("system"), None);
    type_text(&mut finding, "#cpu");
    // Tab commits the `#cpu` Modifier; the readings it names are then listed.
    finding.handle_intent(Intent::Complete);
    finding.render();
    let name = "CPU usage".to_string();
    let (key, _) = cards(&mut finding)
        .into_iter()
        .find(|(_, primary)| *primary == name)
        .expect("a CPU usage reading");
    finding.handle_intent(Intent::PointAt(key));
    finding.render();

    let mut bar = bar_core();
    assert!(cards(&mut bar).is_empty(), "nothing is pinned yet");

    assert!(run(&mut finding, "Pin"), "a reading offers Pin");
    let panel_fields = |core: &mut Core| {
        core.render()
            .panel
            .map_or(0, |panel| panel.spec.fields.len())
    };
    let facts = panel_fields(&mut finding);
    assert!(facts > 0, "a reading says what it is");
    // What was done is seen: the action that did it is replaced by its opposite.
    let offered: Vec<String> = cards(&mut finding).into_iter().map(|(_, l)| l).collect();
    assert!(offered.iter().any(|label| label == "Unpin"), "Unpin now");
    assert!(!offered.iter().any(|label| label == "Pin"), "Pin gone");

    // Another session, a fresh one, as the bar opens on each Super tap.
    let mut bar = bar_core();
    let pinned = cards(&mut bar);
    assert_eq!(pinned.len(), 1, "one pin is shown");
    assert_eq!(pinned[0].1, name);

    // A pinned Item is offered letting go and not keeping again.
    bar.handle_intent(Intent::Complete);
    bar.render();
    assert_eq!(
        panel_fields(&mut bar),
        facts,
        "a pinned reading says what any reading says"
    );
    let actions: Vec<String> = cards(&mut bar)
        .into_iter()
        .map(|(_, label)| label)
        .collect();
    assert!(
        actions.iter().any(|label| label == "Unpin"),
        "offered Unpin"
    );
    assert!(
        !actions.iter().any(|label| label == "Pin"),
        "not offered Pin"
    );

    assert!(run_on_layer(&mut bar, "Unpin"));
    let mut bar = bar_core();
    assert!(cards(&mut bar).is_empty(), "unpinned, it is gone");
}

/// Like `run`, for a Core already on the Item's actions.
fn run_on_layer(core: &mut Core, label: &str) -> bool {
    let Some((key, _)) = cards(core)
        .into_iter()
        .find(|(_, primary)| primary == label)
    else {
        return false;
    };
    core.handle_intent(Intent::PointAt(key));
    core.render();
    core.handle_intent(Intent::Activate);
    core.render();
    true
}
