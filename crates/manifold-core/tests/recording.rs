//! Interaction (§2, §4) exercised through a real Frontend rather than by
//! reading `Cursor`/`Selection` directly, using the recording harness
//! (`manifold-frontend-recording`) as the one place that can see both
//! Core and a Frontend implementation. Every assertion here is about what
//! a Frontend was *told*, which is the thing §4 actually promises — the
//! `interaction` module's own tests already cover the state machine in
//! isolation.

use manifold_core::{Core, Intent};
use manifold_frontend::PresentedCard;
use manifold_frontend_recording::RecordingFrontend;
use manifold_provider::{Provider, SearchResult};
use manifold_vocab::{Identity, Item, PresentationHints};

/// A Provider whose match quality (§10.6: "a Provider's own business") is
/// substring containment — just enough logic to make Test 4 below
/// (typing narrows what is rendered) demonstrate something real, rather
/// than a Provider that ignores its query entirely.
struct FixedProvider {
    items: Vec<Item>,
}

impl Provider for FixedProvider {
    fn search(&self, query: &str) -> SearchResult {
        SearchResult {
            items: self
                .items
                .iter()
                .filter(|item| item.presentation_hints.primary.contains(query))
                .cloned()
                .collect(),
            reason: None,
        }
    }
}

fn item(name: &str) -> Item {
    Item {
        identity: Identity::from_str(name),
        kind: "Line".to_string(),
        facets: Default::default(),
        attributes: Default::default(),
        provenance: "test".to_string(),
        presentation_hints: PresentationHints {
            glyph: ">".to_string(),
            primary: name.to_string(),
        },
    }
}

fn ids(names: &[&str]) -> Vec<Identity> {
    names.iter().map(|name| Identity::from_str(name)).collect()
}

/// Builds a Core over a fixed, substring-matching item set, wired to a
/// `RecordingFrontend` the test keeps its own handle to. Core takes
/// ownership of the Frontend it is constructed with and never hands it
/// back (§4 gives it no reason to), so the test clones the handle first —
/// `RecordingFrontend::clone` shares the same underlying transcript
/// (see its doc comment), it does not fork a second, empty recording.
fn core_with_items(names: &[&str]) -> (Core, RecordingFrontend) {
    let items: Vec<Item> = names.iter().map(|name| item(name)).collect();
    let frontend = RecordingFrontend::new();
    let core = Core::new(
        vec![Box::new(FixedProvider { items })],
        Vec::new(),
        Box::new(frontend.clone()),
    )
    .expect("a single, non-conflicting Provider must construct");
    (core, frontend)
}

fn cursor_card<'a>(cards: &'a [PresentedCard]) -> Option<&'a PresentedCard> {
    cards.iter().find(|card| card.cursor)
}

#[test]
fn down_down_up_leaves_the_cursor_on_the_expected_item_and_the_transcript_shows_each_move() {
    let (mut core, frontend) = core_with_items(&["a", "b", "c"]);
    let all = ids(&["a", "b", "c"]);

    core.handle_intent(Intent::CursorDown, &all);
    core.query("");
    core.handle_intent(Intent::CursorDown, &all);
    core.query("");
    core.handle_intent(Intent::CursorUp, &all);
    core.query("");

    let transcript = frontend.transcript();
    assert_eq!(transcript.len(), 3);

    let primary_at = |index: usize| cursor_card(&transcript[index]).unwrap().spec.primary.clone();
    assert_eq!(primary_at(0), "a");
    assert_eq!(primary_at(1), "b");
    // Up from "b" returns to "a" — visible as a third, distinct render.
    assert_eq!(primary_at(2), "a");
}

#[test]
fn the_cursor_stops_at_the_ends_rather_than_wrapping() {
    let (mut core, frontend) = core_with_items(&["a", "b", "c"]);
    let all = ids(&["a", "b", "c"]);

    for _ in 0..5 {
        core.handle_intent(Intent::CursorDown, &all);
        core.query("");
    }

    let transcript = frontend.transcript();
    let last = cursor_card(transcript.last().unwrap()).unwrap();
    assert_eq!(last.spec.primary, "c", "extra CursorDown past the end must not wrap");

    for _ in 0..5 {
        core.handle_intent(Intent::CursorUp, &all);
        core.query("");
    }

    let transcript = frontend.transcript();
    let last = cursor_card(transcript.last().unwrap()).unwrap();
    assert_eq!(last.spec.primary, "a", "extra CursorUp past the start must not wrap");
}

#[test]
fn toggling_selection_on_two_items_shows_both_as_selected_in_the_transcript() {
    let (mut core, frontend) = core_with_items(&["a", "b", "c"]);
    let all = ids(&["a", "b", "c"]);

    core.handle_intent(Intent::CursorDown, &all); // cursor -> a
    core.handle_intent(Intent::ToggleSelection, &all); // select a
    core.handle_intent(Intent::CursorDown, &all); // cursor -> b
    core.handle_intent(Intent::ToggleSelection, &all); // select b
    core.query("");

    let transcript = frontend.transcript();
    let last = transcript.last().unwrap();

    let selected_primaries: Vec<&str> = last
        .iter()
        .filter(|card| card.selected)
        .map(|card| card.spec.primary.as_str())
        .collect();
    assert_eq!(selected_primaries, vec!["a", "b"]);
}

#[test]
fn the_cursor_remains_distinct_from_the_selection_once_something_is_selected() {
    let (mut core, frontend) = core_with_items(&["a", "b", "c"]);
    let all = ids(&["a", "b", "c"]);

    core.handle_intent(Intent::CursorDown, &all); // cursor -> a
    core.handle_intent(Intent::ToggleSelection, &all); // select a
    core.handle_intent(Intent::CursorDown, &all); // cursor -> b (a stays selected)
    core.query("");

    let transcript = frontend.transcript();
    let last = transcript.last().unwrap();

    let a = last.iter().find(|card| card.spec.primary == "a").unwrap();
    let b = last.iter().find(|card| card.spec.primary == "b").unwrap();

    assert!(a.selected && !a.cursor, "a must be selected but not the cursor");
    assert!(b.cursor && !b.selected, "b must be the cursor but not selected");
}

#[test]
fn typing_a_character_is_visible_in_what_the_frontend_is_told_to_render() {
    let (mut core, frontend) = core_with_items(&["apple", "banana", "cherry"]);

    core.query(""); // everything matches an empty query
    core.handle_intent(Intent::Insert('b'), &[]);
    // `handle_intent` does not yet re-run the pipeline itself (a noted
    // gap in `Core::query`'s own doc comment) — the test drives that
    // wiring by hand, the same way a caller must until it is closed.
    core.query(core.entry().buffer());

    let transcript = frontend.transcript();
    let first = &transcript[0];
    let last = transcript.last().unwrap();

    assert_eq!(first.len(), 3, "the unfiltered query renders every item");
    assert_eq!(
        last.iter().map(|card| card.spec.primary.as_str()).collect::<Vec<_>>(),
        vec!["banana"],
        "typing 'b' narrows the render to the one item Core's typed buffer now selects"
    );
}
