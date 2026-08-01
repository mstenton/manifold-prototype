//! Interaction (§2, §4) exercised through a real Frontend rather than by
//! reading `Cursor`/`Selection` directly, using the recording harness
//! (`manifold-frontend-recording`) as the one place that can see both
//! Core and a Frontend implementation. Every assertion here is about what
//! a Frontend was *told*, which is the thing §4 actually promises — the
//! `interaction` module's own tests already cover the state machine in
//! isolation.
//!
//! `Core::handle_intent` now runs the whole query lifecycle itself (§7,
//! §9.1) and hands the Frontend a render, so every test here calls
//! `core.render()` once up front — the first frame, the same call a real
//! Frontend makes before its event loop starts reading input — and then
//! drives everything else through `handle_intent` alone.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use manifold_adapter::Adapter;
use manifold_adapter_container::ContainerAdapter;
use manifold_adapter_file::FileAdapter;
use manifold_core::{Core, Intent, IntentOutcome, LayerKind};
use manifold_frontend::PresentedCard;
use manifold_frontend_recording::RecordingFrontend;
use manifold_provider::{Provider, SearchResult};
use manifold_vocab::{
    Action, ActionId, Facet, ItemId, Item, PresentationHints, Performer, RegistryError, Unavailable,
};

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

/// A Provider whose result set for each query text is scripted exactly,
/// including order — used where a test needs to control not just which
/// items match but the position they come back in (§7.1's reanchoring
/// only shows something real when a position actually changes). Counts
/// its own calls behind a shared handle, so a test can assert a Layer's
/// stored result set was reused rather than re-fetched.
struct ScriptedProvider {
    responses: HashMap<String, Vec<Item>>,
    calls: Rc<RefCell<usize>>,
}

impl Provider for ScriptedProvider {
    fn search(&self, query: &str) -> SearchResult {
        *self.calls.borrow_mut() += 1;
        SearchResult {
            items: self.responses.get(query).cloned().unwrap_or_default(),
            reason: None,
        }
    }
}

fn item(name: &str) -> Item {
    Item {
        identity: ItemId::from_str(name),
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

fn items(names: &[&str]) -> Vec<Item> {
    names.iter().map(|name| item(name)).collect()
}

/// An item carrying the `path` facet, so `FileAdapter` bids on it (§4.3)
/// — used by every test below that activates an item and needs real bid
/// cards, rather than an empty action Layer.
fn item_with_path(name: &str) -> Item {
    Item {
        facets: [Facet("path".to_string())].into_iter().collect(),
        ..item(name)
    }
}

fn items_with_path(names: &[&str]) -> Vec<Item> {
    names.iter().map(|name| item_with_path(name)).collect()
}

/// An item carrying `path` and `container` and kind `"Directory"` — the
/// files Provider's own shape for a directory (§4.3's default-action
/// resolution keys on this exact kind, via `ContainerAdapter`).
fn directory_item(name: &str) -> Item {
    Item {
        kind: "Directory".to_string(),
        facets: [Facet("path".to_string()), Facet("container".to_string())]
            .into_iter()
            .collect(),
        ..item(name)
    }
}

/// An item carrying `path` (only) and kind `"File"` — the files
/// Provider's own shape for a plain file, and the counterpart to
/// `directory_item`: `FileAdapter` bids on it but neither Adapter claims
/// a default for `"File"`, so it has none.
fn file_item(name: &str) -> Item {
    Item {
        kind: "File".to_string(),
        ..item_with_path(name)
    }
}

/// Builds a Core with both `FileAdapter` and `ContainerAdapter` — the
/// combination the default-action tests need, since a `Directory` item's
/// default (`open`) comes from `ContainerAdapter` while a plain `File`
/// item still has no default at all.
fn core_with_both_default_capabilities(items: Vec<Item>) -> (Core, RecordingFrontend) {
    let frontend = RecordingFrontend::new();
    let core = Core::new(
        vec![Box::new(FixedProvider { items })],
        vec![Box::new(FileAdapter), Box::new(ContainerAdapter)],
        Box::new(frontend.clone()),
    )
    .expect("the files capabilities must construct without conflict");
    (core, frontend)
}

/// An Adapter whose only purpose is claiming a default action for a kind
/// — used to exercise the load-time conflict two Adapters produce when
/// they claim different defaults for the same kind.
struct ClaimsDefault {
    kind: &'static str,
    action: &'static str,
}

impl Adapter for ClaimsDefault {
    fn actions(&self, _subject: &[Item]) -> Vec<Action> {
        Vec::new()
    }

    fn default_for_kinds(&self) -> Vec<(String, ActionId)> {
        vec![(self.kind.to_string(), ActionId::from_str(self.action))]
    }
}

/// Builds a Core over a fixed, substring-matching item set, wired to a
/// `RecordingFrontend` the test keeps its own handle to. Core takes
/// ownership of the Frontend it is constructed with and never hands it
/// back (§4 gives it no reason to), so the test clones the handle first —
/// `RecordingFrontend::clone` shares the same underlying transcript
/// (see its doc comment), it does not fork a second, empty recording.
fn core_with_items(names: &[&str]) -> (Core, RecordingFrontend) {
    let frontend = RecordingFrontend::new();
    let core = Core::new(
        vec![Box::new(FixedProvider { items: items(names) })],
        Vec::new(),
        Box::new(frontend.clone()),
    )
    .expect("a single, non-conflicting Provider must construct");
    (core, frontend)
}

/// Same as `core_with_items`, but every item carries the `path` facet and
/// `FileAdapter` is registered, so `Activate` has real bid actions to
/// push an action Layer with.
fn core_with_activatable_items(names: &[&str]) -> (Core, RecordingFrontend) {
    let frontend = RecordingFrontend::new();
    let core = Core::new(
        vec![Box::new(FixedProvider {
            items: items_with_path(names),
        })],
        vec![Box::new(FileAdapter)],
        Box::new(frontend.clone()),
    )
    .expect("a files Provider and the file capability must construct without conflict");
    (core, frontend)
}

fn cursor_card<'a>(cards: &'a [PresentedCard]) -> Option<&'a PresentedCard> {
    cards.iter().find(|card| card.cursor)
}

#[test]
fn down_down_up_leaves_the_cursor_on_the_expected_item_and_the_transcript_shows_each_move() {
    let (mut core, frontend) = core_with_items(&["a", "b", "c"]);
    core.render(); // the first frame, before anything has moved

    core.handle_intent(Intent::CursorDown);
    core.handle_intent(Intent::CursorDown);
    core.handle_intent(Intent::CursorUp);

    let transcript = frontend.transcript();
    assert_eq!(transcript.len(), 4, "the initial frame plus one render per intent");

    let primary_at = |index: usize| cursor_card(&transcript[index]).unwrap().spec.primary.clone();
    assert_eq!(primary_at(1), "a");
    assert_eq!(primary_at(2), "b");
    // Up from "b" returns to "a" — visible as a fourth, distinct render.
    assert_eq!(primary_at(3), "a");
}

#[test]
fn the_cursor_stops_at_the_ends_rather_than_wrapping() {
    let (mut core, frontend) = core_with_items(&["a", "b", "c"]);
    core.render();

    for _ in 0..5 {
        core.handle_intent(Intent::CursorDown);
    }

    let transcript = frontend.transcript();
    let last = cursor_card(transcript.last().unwrap()).unwrap();
    assert_eq!(last.spec.primary, "c", "extra CursorDown past the end must not wrap");

    for _ in 0..5 {
        core.handle_intent(Intent::CursorUp);
    }

    let transcript = frontend.transcript();
    let last = cursor_card(transcript.last().unwrap()).unwrap();
    assert_eq!(last.spec.primary, "a", "extra CursorUp past the start must not wrap");
}

#[test]
fn toggling_selection_on_two_items_shows_both_as_selected_in_the_transcript() {
    let (mut core, frontend) = core_with_items(&["a", "b", "c"]);
    core.render();

    core.handle_intent(Intent::CursorDown); // cursor -> a
    core.handle_intent(Intent::ToggleSelection); // select a
    core.handle_intent(Intent::CursorDown); // cursor -> b
    core.handle_intent(Intent::ToggleSelection); // select b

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
    core.render();

    core.handle_intent(Intent::CursorDown); // cursor -> a
    core.handle_intent(Intent::ToggleSelection); // select a
    core.handle_intent(Intent::CursorDown); // cursor -> b (a stays selected)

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

    core.render(); // everything matches an empty query
    core.handle_intent(Intent::Insert('b'));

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

#[test]
fn activating_an_item_pushes_an_action_layer_whose_cards_are_its_bid_actions() {
    let (mut core, frontend) = core_with_activatable_items(&["a", "b"]);
    core.render();

    core.handle_intent(Intent::CursorDown); // scope cursor -> a
    core.handle_intent(Intent::Activate);

    let transcript = frontend.transcript();
    let last = transcript.last().unwrap();
    let mut labels: Vec<&str> = last.iter().map(|card| card.spec.primary.as_str()).collect();
    labels.sort();
    assert_eq!(labels, ["Copy", "Delete"], "the action Layer's cards must be the item's bid actions");
}

#[test]
fn back_pops_and_the_scope_layers_cursor_is_where_it_was_before_activating() {
    let (mut core, frontend) = core_with_activatable_items(&["a", "b", "c"]);
    core.render();

    core.handle_intent(Intent::CursorDown); // scope cursor -> a
    core.handle_intent(Intent::CursorDown); // scope cursor -> b
    core.handle_intent(Intent::Activate); // push an action Layer

    let outcome = core.handle_intent(Intent::Back);
    assert_eq!(outcome, IntentOutcome::Continue, "popping a non-root Layer must not signal exit");

    let transcript = frontend.transcript();
    let last = cursor_card(transcript.last().unwrap()).unwrap();
    assert_eq!(last.spec.primary, "b", "the scope Layer's cursor must be exactly where it was left");
}

#[test]
fn back_at_the_root_signals_exit_rather_than_popping_into_nothing() {
    let (mut core, _frontend) = core_with_items(&["a"]);

    let outcome = core.handle_intent(Intent::Back);
    assert_eq!(outcome, IntentOutcome::Exited);
}

#[test]
fn moving_in_an_action_layer_does_not_move_the_scope_layers_cursor() {
    let (mut core, frontend) = core_with_activatable_items(&["a", "b"]);
    core.render();

    core.handle_intent(Intent::CursorDown); // scope cursor -> a
    core.handle_intent(Intent::Activate); // push an action Layer for "a"
    core.handle_intent(Intent::CursorDown); // moves the action Layer's own cursor only

    core.handle_intent(Intent::Back);

    let transcript = frontend.transcript();
    let last = cursor_card(transcript.last().unwrap()).unwrap();
    assert_eq!(
        last.spec.primary, "a",
        "the scope Layer's cursor must be untouched by movement in the Layer above it"
    );
}

#[test]
fn an_action_layers_subject_is_the_activated_item_not_the_action_layers_own_cursor() {
    let (mut core, _frontend) = core_with_activatable_items(&["a", "b"]);
    core.render();

    core.handle_intent(Intent::CursorDown); // scope cursor -> a
    core.handle_intent(Intent::Activate); // subject fixed at "a"

    let LayerKind::Action { subject, .. } = core.top_layer().kind() else {
        panic!("expected an action Layer");
    };
    assert_eq!(subject, &vec![ItemId::from_str("a")]);

    // The action Layer's own Cursor/Selection — over its action cards,
    // nothing has moved it yet — is a different thing from the fixed
    // subject above (§5.13) and must not be confused for it.
    assert!(core.subject().is_empty());
}

#[test]
fn with_a_selection_of_two_items_the_action_layers_subject_is_both() {
    let (mut core, _frontend) = core_with_activatable_items(&["a", "b", "c"]);
    core.render();

    core.handle_intent(Intent::CursorDown); // scope cursor -> a
    core.handle_intent(Intent::ToggleSelection); // select a
    core.handle_intent(Intent::CursorDown); // scope cursor -> b
    core.handle_intent(Intent::ToggleSelection); // select b
    core.handle_intent(Intent::Activate); // subject fixed at {a, b}

    let LayerKind::Action { subject, .. } = core.top_layer().kind() else {
        panic!("expected an action Layer");
    };
    let mut got = subject.clone();
    got.sort();
    let mut want = vec![ItemId::from_str("a"), ItemId::from_str("b")];
    want.sort();
    assert_eq!(got, want);
}

#[test]
fn an_action_layers_bid_cards_do_not_change_when_its_own_cursor_moves() {
    let (mut core, frontend) = core_with_activatable_items(&["a", "b"]);
    core.render();

    core.handle_intent(Intent::CursorDown); // scope cursor -> a
    core.handle_intent(Intent::Activate); // push the action Layer for "a"
    let before = frontend.transcript().last().unwrap().clone();

    core.handle_intent(Intent::CursorDown); // moves only the action Layer's own cursor
    let after = frontend.transcript().last().unwrap().clone();

    fn labels(cards: &[PresentedCard]) -> Vec<&str> {
        cards.iter().map(|c| c.spec.primary.as_str()).collect()
    }
    assert_eq!(labels(&before), labels(&after), "the bid cards themselves must not change");

    let LayerKind::Action { subject, .. } = core.top_layer().kind() else {
        panic!("expected an action Layer");
    };
    assert_eq!(subject, &vec![ItemId::from_str("a")], "the fixed subject must not change either");
}

/// §7.1: "If the item under the Cursor is gone, the Cursor takes the
/// nearest survivor by prior position" — reanchoring's other half, the
/// case where the item is *not* gone, just moved.
#[test]
fn a_re_query_that_reorders_the_result_set_leaves_the_cursor_on_the_same_item() {
    let mut responses = HashMap::new();
    responses.insert(String::new(), items(&["a", "b", "c"]));
    responses.insert("x".to_string(), items(&["b", "a", "c"]));
    let calls = Rc::new(RefCell::new(0));
    let frontend = RecordingFrontend::new();
    let mut core = Core::new(
        vec![Box::new(ScriptedProvider {
            responses,
            calls: calls.clone(),
        })],
        Vec::new(),
        Box::new(frontend.clone()),
    )
    .expect("a single Provider must construct");

    core.render(); // searches "" -> [a, b, c]
    core.handle_intent(Intent::CursorDown); // cursor -> a
    core.handle_intent(Intent::CursorDown); // cursor -> b

    core.handle_intent(Intent::Insert('x')); // buffer "x" -> re-query to [b, a, c]

    let transcript = frontend.transcript();
    let last = cursor_card(transcript.last().unwrap()).unwrap();
    assert_eq!(last.spec.primary, "b", "the cursor must follow \"b\" by identity, not by row");
}

/// §7.1: the item the Cursor was on disappeared, so it falls back to the
/// nearest survivor measured against its prior position.
#[test]
fn a_re_query_that_drops_the_cursors_item_lands_on_the_nearest_survivor() {
    let mut responses = HashMap::new();
    responses.insert(String::new(), items(&["a", "b", "c", "d", "e"]));
    responses.insert("y".to_string(), items(&["a", "b", "e"]));
    let calls = Rc::new(RefCell::new(0));
    let frontend = RecordingFrontend::new();
    let mut core = Core::new(
        vec![Box::new(ScriptedProvider {
            responses,
            calls: calls.clone(),
        })],
        Vec::new(),
        Box::new(frontend.clone()),
    )
    .expect("a single Provider must construct");

    core.render(); // "" -> [a, b, c, d, e]
    core.handle_intent(Intent::CursorDown); // a
    core.handle_intent(Intent::CursorDown); // b
    core.handle_intent(Intent::CursorDown); // c

    core.handle_intent(Intent::Insert('y')); // buffer "y" -> [a, b, e], "c" is gone

    let transcript = frontend.transcript();
    let last = cursor_card(transcript.last().unwrap()).unwrap();
    assert_eq!(last.spec.primary, "b", "\"b\" is the nearest survivor to \"c\"'s prior position");
}

/// §7.1: "A Selection shrinks silently as members disappear."
#[test]
fn a_re_query_that_drops_a_selected_item_shrinks_the_selection_silently() {
    let mut responses = HashMap::new();
    responses.insert(String::new(), items(&["a", "b", "c"]));
    responses.insert("z".to_string(), items(&["a", "b"]));
    let calls = Rc::new(RefCell::new(0));
    let frontend = RecordingFrontend::new();
    let mut core = Core::new(
        vec![Box::new(ScriptedProvider {
            responses,
            calls: calls.clone(),
        })],
        Vec::new(),
        Box::new(frontend.clone()),
    )
    .expect("a single Provider must construct");

    core.render(); // "" -> [a, b, c]
    core.handle_intent(Intent::CursorDown); // a
    core.handle_intent(Intent::ToggleSelection); // select a
    core.handle_intent(Intent::CursorDown); // b
    core.handle_intent(Intent::CursorDown); // c
    core.handle_intent(Intent::ToggleSelection); // select c

    core.handle_intent(Intent::Insert('z')); // buffer "z" -> [a, b], "c" is gone

    let remaining: Vec<_> = core.selection().members().cloned().collect();
    assert_eq!(
        remaining,
        vec![manifold_vocab::CardKey::Item(ItemId::from_str("a"))],
        "\"c\" must have dropped out of the selection silently"
    );
}

/// §9.1: a Layer's result set dies with the Layer, but the Layer beneath
/// keeps its own — popping back to it must not re-run the search that
/// produced it.
#[test]
fn popping_an_action_layer_exposes_the_scope_layers_previous_set_without_re_searching() {
    let calls = Rc::new(RefCell::new(0));
    let frontend = RecordingFrontend::new();
    let mut core = Core::new(
        vec![Box::new(ScriptedProvider {
            responses: [(String::new(), items_with_path(&["a", "b"]))].into_iter().collect(),
            calls: calls.clone(),
        })],
        vec![Box::new(FileAdapter)],
        Box::new(frontend.clone()),
    )
    .expect("a Provider and the file capability must construct without conflict");

    core.render(); // the only search this test expects
    assert_eq!(*calls.borrow(), 1);

    core.handle_intent(Intent::CursorDown); // scope cursor -> a
    core.handle_intent(Intent::Activate); // push an action Layer; no search
    core.handle_intent(Intent::Back); // pop back to the scope Layer; no search

    assert_eq!(
        *calls.borrow(),
        1,
        "the Provider must not be consulted again to redisplay a set the scope Layer already held"
    );

    let transcript = frontend.transcript();
    let last = transcript.last().unwrap();
    let mut labels: Vec<&str> = last.iter().map(|c| c.spec.primary.as_str()).collect();
    labels.sort();
    assert_eq!(labels, ["a", "b"], "the scope Layer's own set must still be exactly what it was searched for");
}

/// §4.3, §4.4: an item whose kind resolves to a default action does not
/// open the action Layer — Core resolves the default instead.
#[test]
fn activating_a_directory_resolves_its_default_action_instead_of_opening_the_action_layer() {
    let (mut core, _frontend) = core_with_both_default_capabilities(vec![directory_item("a")]);
    core.render();

    core.handle_intent(Intent::CursorDown); // scope cursor -> a
    core.handle_intent(Intent::Activate);

    assert!(
        matches!(core.top_layer().kind(), LayerKind::Scope { .. }),
        "a resolved default must not push an action Layer"
    );
}

/// §11.5: an action Core resolves but cannot yet carry out — nothing
/// implements Core-performed actions or Integrators in this slice —
/// reports unavailability rather than doing nothing silently.
#[test]
fn resolving_a_default_action_core_cannot_perform_reports_unavailability() {
    let (mut core, _frontend) = core_with_both_default_capabilities(vec![directory_item("a")]);
    core.render();

    assert_eq!(core.last_unavailable(), None, "nothing has resolved a default yet");

    core.handle_intent(Intent::CursorDown); // scope cursor -> a
    core.handle_intent(Intent::Activate);

    assert_eq!(core.last_unavailable(), Some(&Unavailable::NotApplicable));
}

/// §4.3: `ContainerAdapter` claims `open` as the default for `Directory`;
/// this is what `Core` reads to carry it out itself, once drill-in
/// exists (§4).
#[test]
fn the_directorys_default_action_is_declared_core_performed() {
    let (core, _frontend) = core_with_both_default_capabilities(Vec::new());
    let subject = vec![directory_item("a")];

    let actions = core.actions_for(&subject);
    let open = actions
        .iter()
        .find(|action| action.id == ActionId::from_str("open"))
        .expect("the container capability must bid \"open\" on a Directory item");

    assert_eq!(open.performer, Performer::Core);
}

/// §4.4: a `File` item has no Adapter claiming a default for its kind, so
/// `Activate` falls back to the action Layer exactly as it did before any
/// kind had a default.
#[test]
fn activating_a_file_with_no_default_still_opens_the_action_layer() {
    let (mut core, frontend) = core_with_both_default_capabilities(vec![file_item("a")]);
    core.render();

    core.handle_intent(Intent::CursorDown); // scope cursor -> a
    core.handle_intent(Intent::Activate);

    assert!(
        matches!(core.top_layer().kind(), LayerKind::Action { .. }),
        "a kind with no default must still open the action Layer"
    );
    assert_eq!(core.last_unavailable(), None, "nothing was resolved, so nothing is unavailable");

    let transcript = frontend.transcript();
    let last = transcript.last().unwrap();
    let mut labels: Vec<&str> = last.iter().map(|card| card.spec.primary.as_str()).collect();
    labels.sort();
    assert_eq!(labels, ["Copy", "Delete"]);
}

/// §3.2, §4.3: two Adapters claiming different default actions for the
/// same kind is the same shape of disagreement a conflicting facet
/// registration already fails on — checked at load, naming the kind and
/// both claimants, not resolved by iteration order.
#[test]
fn two_adapters_claiming_the_default_for_one_kind_fails_at_load() {
    let result = Core::new(
        Vec::new(),
        vec![
            Box::new(ClaimsDefault { kind: "Directory", action: "open" }),
            Box::new(ClaimsDefault { kind: "Directory", action: "enter" }),
        ],
        Box::new(RecordingFrontend::new()),
    );

    match result {
        Err(RegistryError::ConflictingDefaultAction { kind, existing, attempted }) => {
            assert_eq!(kind, "Directory");
            assert_eq!(existing, ActionId::from_str("open"));
            assert_eq!(attempted, ActionId::from_str("enter"));
        }
        Err(other) => panic!("expected a conflicting default action error, got {other:?}"),
        Ok(_) => panic!("expected a conflicting default action error, got Ok"),
    }
}

/// §7.2: the non-interactive path must produce the same render as typing
/// the same text one character at a time through the interactive path.
#[test]
fn setting_the_buffer_wholesale_renders_the_same_as_typing_it_one_character_at_a_time() {
    let (mut typed_core, typed_frontend) = core_with_items(&["apple", "banana", "cherry"]);
    typed_core.render();
    for c in "ban".chars() {
        typed_core.handle_intent(Intent::Insert(c));
    }

    let (mut set_core, set_frontend) = core_with_items(&["apple", "banana", "cherry"]);
    set_core.set_buffer("ban");

    assert_eq!(
        typed_frontend.transcript().last(),
        set_frontend.transcript().last(),
        "typing \"ban\" and setting the buffer to \"ban\" must render identically"
    );
}
