//! Interaction (§2, §4) exercised through a real Frontend rather than by
//! reading `Cursor`/`Selection` directly, using the recording harness
//! (`manifold-frontend-recording`) as the one place that can see both
//! Core and a Frontend implementation. Every assertion here is about what
//! a Frontend was *told*, which is the thing §4 actually promises — the
//! `interaction` module's own tests already cover the state machine in
//! isolation.
//!
//! Each test drives the loop-owner sequence explicitly: render Core's
//! state, then give that frame to the recording Frontend (§4, §9.1).

use manifold_provider::Browses;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use manifold_adapter::Adapter;
use manifold_adapter_container::ContainerAdapter;
use manifold_adapter_file::FileAdapter;
use manifold_adapter_repository::RepositoryAdapter;
use manifold_core::{Core, Intent, IntentOutcome, LayerKind};
use manifold_frontend::Frontend;
use manifold_frontend_recording::RecordingFrontend;
use manifold_integrator_filesystem::FilesystemIntegrator;
use manifold_integrator_git::GitIntegrator;
use manifold_protocols::{
    RepositoryDescription, RepositoryDescriptionRequest, RepositoryStateRequest,
};
use manifold_provider::{Provider, SearchResult, SourceAccess};
use manifold_vocab::PresentedCard;
use manifold_vocab::{
    Action, ActionId, Attribute, AttributeName, CardKey, CommittedToken, CommittedTokenKind,
    ControlId, CoreEffect, Exposure, Facet, Item, ItemId, Modifier, ModifierId, Outcome, Performer,
    PremiseFailure, PremiseRequest, PresentationHints, RegistryError, RequestKind, Section,
    SectionId, SourceRequest, SourceResponse, Unavailable,
};

/// A Provider whose match quality (§10.6: "a Provider's own business") is
/// substring containment — just enough logic to make Test 4 below
/// (typing narrows what is rendered) demonstrate something real, rather
/// than a Provider that ignores its query entirely.
struct FixedProvider {
    items: Vec<Item>,
}

impl Provider for FixedProvider {
    fn search(
        &self,
        query: &str,
        _modifiers: &[manifold_vocab::ModifierId],
        _source: &dyn manifold_provider::SourceAccess,
    ) -> SearchResult {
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
    fn search(
        &self,
        query: &str,
        _modifiers: &[manifold_vocab::ModifierId],
        _source: &dyn manifold_provider::SourceAccess,
    ) -> SearchResult {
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
            found_in: None,
            gauges: Default::default(),
            glyph: ">".to_string(),
            primary: name.to_string(),
            supporting: Vec::new(),
            bound_slots: Vec::new(),
            trailing: Vec::new(),
            visual: None,
        },
    }
}

fn items(names: &[&str]) -> Vec<Item> {
    names.iter().map(|name| item(name)).collect()
}

struct SectionProvider {
    section: Section,
    items: Vec<Item>,
    assigned: Vec<ItemId>,
}

impl Provider for SectionProvider {
    fn arranges(&self) -> Option<&dyn manifold_provider::Arranges> {
        Some(self)
    }

    fn search(
        &self,
        _query: &str,
        _modifiers: &[manifold_vocab::ModifierId],
        _source: &dyn manifold_provider::SourceAccess,
    ) -> SearchResult {
        SearchResult {
            items: self.items.clone(),
            reason: None,
        }
    }
}

impl manifold_provider::Arranges for SectionProvider {
    fn sections(&self) -> Vec<Section> {
        vec![self.section.clone()]
    }
    fn section_for(&self, item: &Item) -> Option<SectionId> {
        self.assigned
            .contains(&item.identity)
            .then(|| self.section.id.clone())
    }
}

/// An item carrying the `path` facet, so `FileAdapter` bids on it (§4.3)
/// — used by every test below that activates an item and needs real bid
/// cards, rather than an empty action Layer.
fn item_with_path(name: &str) -> Item {
    let mut item = Item {
        facets: [Facet("path".to_string())].into_iter().collect(),
        ..item(name)
    };
    item.attributes.insert(
        AttributeName::new("path"),
        Attribute::Path(std::path::PathBuf::from(format!("/fixture/{name}"))),
    );
    item
}

struct ExistingPathIntegrator;

impl manifold_integrator::Integrator for ExistingPathIntegrator {
    fn serves(&self) -> Vec<manifold_vocab::RequestKind> {
        Vec::new()
    }

    fn invoke(&self, _request: &manifold_vocab::InvocationRequest) -> Result<Outcome, Unavailable> {
        Err(Unavailable::NotApplicable)
    }

    fn probes(&self) -> Vec<manifold_vocab::RequestKind> {
        vec![manifold_vocab::RequestKind("paths-exist".into())]
    }

    fn probe(&self, _request: &manifold_vocab::PremiseRequest) -> Result<bool, Unavailable> {
        Ok(true)
    }
}

fn items_with_path(names: &[&str]) -> Vec<Item> {
    names.iter().map(|name| item_with_path(name)).collect()
}

/// An item carrying `path` and `container` and kind `"Directory"` — the
/// files Provider's own shape for a directory (§4.3's default-action
/// resolution keys on this exact kind, via `ContainerAdapter`).
fn directory_item(name: &str) -> Item {
    let mut item = Item {
        kind: "Directory".to_string(),
        facets: [Facet("path".to_string()), Facet("container".to_string())]
            .into_iter()
            .collect(),
        ..item(name)
    };
    item.attributes.insert(
        AttributeName::new("path"),
        Attribute::Path(std::path::PathBuf::from(format!("/fixture/{name}"))),
    );
    item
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
        vec![Box::new(ExistingPathIntegrator)],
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
/// `RecordingFrontend` the test owns alongside Core, and presents each
/// returned frame to directly (§4, §9.1).
fn core_with_items(names: &[&str]) -> (Core, RecordingFrontend) {
    let frontend = RecordingFrontend::new();
    let core = Core::new(
        vec![Box::new(FixedProvider {
            items: items(names),
        })],
        Vec::new(),
        Vec::new(),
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
        vec![Box::new(ExistingPathIntegrator)],
    )
    .expect("a files Provider and the file capability must construct without conflict");
    (core, frontend)
}

fn cursor_card(cards: &[PresentedCard]) -> Option<&PresentedCard> {
    cards.iter().find(|card| card.cursor)
}

#[test]
fn providers_without_sections_keep_the_flat_card_presentation() {
    let (mut core, _) = core_with_items(&["a", "b"]);

    let presentation = core.render();

    assert!(presentation.sections.is_empty());
    assert_eq!(
        presentation
            .cards
            .iter()
            .map(|card| card.spec.primary.as_str())
            .collect::<Vec<_>>(),
        ["a", "b"],
        "the implicit default section must not add a heading or alter card order"
    );
}

#[test]
fn core_uses_provider_construction_order_for_cross_provider_sections() {
    let mut core = Core::new(
        vec![
            Box::new(SectionProvider {
                section: Section {
                    id: SectionId("z-last".to_string()),
                    heading: "Last".to_string(),
                    holds_in_search: true,
                },
                items: items(&["z-card"]),
                assigned: vec![ItemId::from_str("z-card")],
            }),
            Box::new(SectionProvider {
                section: Section {
                    id: SectionId("a-first".to_string()),
                    heading: "First".to_string(),
                    holds_in_search: true,
                },
                items: items(&["a-card"]),
                assigned: vec![ItemId::from_str("a-card")],
            }),
        ],
        Vec::new(),
        Vec::new(),
    )
    .expect("section declarations do not need registrations");

    // Commit 3: an unscoped, empty-query root shows no cards, so a
    // non-empty query is what still fans out to both Providers here —
    // `SectionProvider::search` ignores its `query` argument, so any
    // non-empty text reaches the same fixed cards.
    let presentation = core.set_buffer("x");
    assert_eq!(
        presentation
            .sections
            .iter()
            .map(|section| section.heading.as_deref())
            .collect::<Vec<_>>(),
        [Some("Last"), Some("First")]
    );
}

struct OrderedSectionsProvider;

impl Provider for OrderedSectionsProvider {
    fn arranges(&self) -> Option<&dyn manifold_provider::Arranges> {
        Some(self)
    }

    fn search(
        &self,
        _: &str,
        _: &[manifold_vocab::ModifierId],
        _: &dyn manifold_provider::SourceAccess,
    ) -> SearchResult {
        SearchResult {
            items: items(&["z-card", "a-card"]),
            reason: None,
        }
    }
}

impl manifold_provider::Arranges for OrderedSectionsProvider {
    fn sections(&self) -> Vec<Section> {
        vec![
            Section {
                id: SectionId("z-last".to_string()),
                heading: "Last".to_string(),
                holds_in_search: false,
            },
            Section {
                id: SectionId("a-first".to_string()),
                heading: "First".to_string(),
                holds_in_search: false,
            },
        ]
    }
    fn section_for(&self, item: &Item) -> Option<SectionId> {
        if item.identity == ItemId::from_str("z-card") {
            Some(SectionId("z-last".to_string()))
        } else if item.identity == ItemId::from_str("a-card") {
            Some(SectionId("a-first".to_string()))
        } else {
            None
        }
    }
}

#[test]
fn core_preserves_a_providers_section_declaration_order() {
    let mut core = Core::new(
        vec![Box::new(OrderedSectionsProvider)],
        Vec::new(),
        Vec::new(),
    )
    .expect("section declarations do not need registrations");

    let presentation = core.render();
    assert_eq!(
        presentation
            .sections
            .iter()
            .map(|section| section.heading.as_deref())
            .collect::<Vec<_>>(),
        [Some("Last"), Some("First")]
    );
}

#[test]
fn an_unassigned_card_lands_in_the_unheaded_default_section() {
    let mut core = Core::new(
        vec![Box::new(SectionProvider {
            section: Section {
                id: SectionId("declared".to_string()),
                heading: "Declared".to_string(),
                holds_in_search: false,
            },
            items: items(&["assigned", "default"]),
            assigned: vec![ItemId::from_str("assigned")],
        })],
        Vec::new(),
        Vec::new(),
    )
    .expect("section declarations do not need registrations");

    let presentation = core.render();
    assert_eq!(presentation.sections[0].heading, None);
    assert_eq!(presentation.sections[0].cards[0].spec.primary, "default");
    assert_eq!(
        presentation.sections[1].heading.as_deref(),
        Some("Declared")
    );
    assert_eq!(presentation.sections[1].cards[0].spec.primary, "assigned");
}

#[test]
fn down_down_up_leaves_the_cursor_on_the_expected_item_and_the_transcript_shows_each_move() {
    let (mut core, mut frontend) = core_with_items(&["a", "b", "c"]);
    let presentation = core.render(); // the first frame — the Cursor is already on "a" (§2, §7.1), before anything has moved
    frontend.present(presentation.entry, presentation.cards);

    core.handle_intent(Intent::CursorDown); // a -> b
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::CursorDown); // b -> c
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::CursorUp); // c -> b
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    let transcript = frontend.transcript();
    assert_eq!(
        transcript.len(),
        4,
        "the initial frame plus one render per intent"
    );

    let primary_at = |index: usize| {
        cursor_card(&transcript[index])
            .unwrap()
            .spec
            .primary
            .clone()
    };
    assert_eq!(
        primary_at(0),
        "a",
        "a populated Layer establishes its Cursor before any Intent is sent"
    );
    assert_eq!(primary_at(1), "b");
    // Up from "c" returns to "b" — visible as a fourth, distinct render.
    assert_eq!(primary_at(2), "c");
    assert_eq!(primary_at(3), "b");
}

#[test]
fn the_cursor_stops_at_the_ends_rather_than_wrapping() {
    let (mut core, mut frontend) = core_with_items(&["a", "b", "c"]);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    for _ in 0..5 {
        core.handle_intent(Intent::CursorDown);
        let presentation = core.render();
        frontend.present(presentation.entry, presentation.cards);
    }

    let transcript = frontend.transcript();
    let last = cursor_card(transcript.last().unwrap()).unwrap();
    assert_eq!(
        last.spec.primary, "c",
        "extra CursorDown past the end must not wrap"
    );

    for _ in 0..5 {
        core.handle_intent(Intent::CursorUp);
        let presentation = core.render();
        frontend.present(presentation.entry, presentation.cards);
    }

    let transcript = frontend.transcript();
    let last = cursor_card(transcript.last().unwrap()).unwrap();
    assert_eq!(
        last.spec.primary, "a",
        "extra CursorUp past the start must not wrap"
    );
}

#[test]
fn toggling_selection_on_two_items_shows_both_as_selected_in_the_transcript() {
    let (mut core, mut frontend) = core_with_items(&["a", "b", "c"]);
    let presentation = core.render(); // cursor already on "a" (§2, §7.1)
    frontend.present(presentation.entry, presentation.cards);

    core.handle_intent(Intent::ToggleSelection); // select a
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::CursorDown); // cursor -> b
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::ToggleSelection); // select b
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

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
    let (mut core, mut frontend) = core_with_items(&["a", "b", "c"]);
    let presentation = core.render(); // cursor already on "a" (§2, §7.1)
    frontend.present(presentation.entry, presentation.cards);

    core.handle_intent(Intent::ToggleSelection); // select a
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::CursorDown); // cursor -> b (a stays selected)
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    let transcript = frontend.transcript();
    let last = transcript.last().unwrap();

    let a = last.iter().find(|card| card.spec.primary == "a").unwrap();
    let b = last.iter().find(|card| card.spec.primary == "b").unwrap();

    assert!(
        a.selected && !a.cursor,
        "a must be selected but not the cursor"
    );
    assert!(
        b.cursor && !b.selected,
        "b must be the cursor but not selected"
    );
}

#[test]
fn typing_a_character_is_visible_in_what_the_frontend_is_told_to_render() {
    let (mut core, mut frontend) = core_with_items(&["apple", "banana", "cherry"]);

    let presentation = core.render(); // everything matches an empty query
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::Insert('b'));
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    let transcript = frontend.transcript();
    let first = &transcript[0];
    let last = transcript.last().unwrap();

    assert_eq!(first.len(), 3, "the unfiltered query renders every item");
    assert_eq!(
        last.iter()
            .map(|card| card.spec.primary.as_str())
            .collect::<Vec<_>>(),
        vec!["banana"],
        "typing 'b' narrows the render to the one item Core's typed buffer now selects"
    );
}

#[test]
fn colon_lists_the_sigil_addressable_control_and_a_partial_token_filters_it() {
    let (mut core, mut frontend) = core_with_items(&["ordinary"]);

    let presentation = core.set_buffer(":");
    frontend.present(presentation.entry, presentation.cards);
    assert_eq!(
        frontend.transcript().last().unwrap()[0].spec.primary,
        ":quit",
        "a lone colon lists the always-available control vocabulary"
    );

    let presentation = core.set_buffer(":q");
    frontend.present(presentation.entry, presentation.cards);
    assert_eq!(frontend.transcript().last().unwrap().len(), 1);
    assert_eq!(
        frontend.transcript().last().unwrap()[0].spec.primary,
        ":quit"
    );

    let presentation = core.set_buffer(":x");
    frontend.present(presentation.entry, presentation.cards);
    assert!(
        frontend.transcript().last().unwrap().is_empty(),
        "a non-matching partial must narrow the sigil candidates"
    );
}

#[test]
fn space_after_colon_leaves_the_text_as_a_literal_provider_query() {
    let (mut core, mut frontend) = core_with_items(&[": literal", "ordinary"]);

    let presentation = core.set_buffer(": ");
    frontend.present(presentation.entry, presentation.cards);

    assert_eq!(
        frontend
            .transcript()
            .last()
            .unwrap()
            .iter()
            .map(|card| card.spec.primary.as_str())
            .collect::<Vec<_>>(),
        vec![": literal"],
        "a space disables sigil parsing so the literal query reaches Providers"
    );
}

#[test]
fn back_is_not_part_of_the_colon_vocabulary() {
    let mut containers = BTreeMap::new();
    containers.insert(ItemId::from_str("dir-a"), Vec::new());
    let (mut core, mut frontend, _, _) = core_with_tree(vec![tree_dir("dir-a")], containers);

    let _ = core.render();
    core.handle_intent(Intent::Activate); // enter dir-a; Back is layer-authored
    let presentation = core.set_buffer(":");
    frontend.present(presentation.entry, presentation.cards);

    assert_eq!(
        frontend
            .transcript()
            .last()
            .unwrap()
            .iter()
            .map(|card| card.spec.primary.as_str())
            .collect::<Vec<_>>(),
        vec![":quit"],
        "spatial Back is not addressable through the Manifold vocabulary"
    );
}

#[test]
fn tab_on_quit_completes_and_dismisses_in_one_press() {
    let (mut core, _frontend) = core_with_items(&["ordinary"]);

    let _ = core.set_buffer(":q");
    assert_eq!(core.handle_intent(Intent::Complete), IntentOutcome::Exited);
    assert_eq!(core.entry().buffer(), ":quit");
}

#[test]
fn activating_an_item_pushes_an_action_layer_whose_cards_are_its_bid_actions() {
    let (mut core, mut frontend) = core_with_activatable_items(&["a", "b"]);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    core.handle_intent(Intent::CursorDown); // scope cursor -> a
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::Activate);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    let transcript = frontend.transcript();
    let last = transcript.last().unwrap();
    let mut labels: Vec<&str> = last.iter().map(|card| card.spec.primary.as_str()).collect();
    labels.sort();
    assert_eq!(
        labels,
        ["Copy", "Delete"],
        "the action Layer's cards must be the item's bid actions"
    );
}

#[test]
fn back_pops_and_the_scope_layers_cursor_is_where_it_was_before_activating() {
    let (mut core, mut frontend) = core_with_activatable_items(&["a", "b", "c"]);
    let presentation = core.render(); // scope cursor already on "a" (§2, §7.1)
    frontend.present(presentation.entry, presentation.cards);

    core.handle_intent(Intent::CursorDown); // scope cursor -> b
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::ShowActions);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    let outcome = core.handle_intent(Intent::Back);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    assert_eq!(
        outcome,
        IntentOutcome::Continue,
        "popping a non-root Layer must not signal exit"
    );

    let transcript = frontend.transcript();
    let last = cursor_card(transcript.last().unwrap()).unwrap();
    assert_eq!(
        last.spec.primary, "b",
        "the scope Layer's cursor must be exactly where it was left"
    );
}

#[test]
fn back_at_the_root_signals_exit_rather_than_popping_into_nothing() {
    let (mut core, _frontend) = core_with_items(&["a"]);

    let outcome = core.handle_intent(Intent::Back);
    let _ = core.render();
    assert_eq!(outcome, IntentOutcome::Exited);
}

#[test]
fn moving_in_an_action_layer_does_not_move_the_scope_layers_cursor() {
    let (mut core, mut frontend) = core_with_activatable_items(&["a", "b"]);
    let presentation = core.render(); // scope cursor already on "a" (§2, §7.1)
    frontend.present(presentation.entry, presentation.cards);

    core.handle_intent(Intent::ShowActions);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::CursorDown); // moves the action Layer's own cursor only
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    core.handle_intent(Intent::Back);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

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
    let _ = core.render(); // scope cursor already on "a" (§2, §7.1)

    core.handle_intent(Intent::Activate); // subject fixed at "a"
    let _ = core.render();

    let LayerKind::Item { subject, .. } = core.top_layer().kind() else {
        panic!("expected an action Layer");
    };
    assert_eq!(subject, &vec![ItemId::from_str("a")]);

    // The action Layer's own Cursor/Selection — established over its own
    // bid cards (§2, §7.1), a different Layer's state entirely — is not
    // the fixed subject above (§5.13) and must not be confused for it:
    // an action Layer never carries a Control (§9.1), so its Cursor
    // always lands on a `CardKey::Action`, which `core.subject()` (items
    // only) filters out regardless of where the Cursor sits.
    assert!(core.subject().is_empty());
}

#[test]
fn with_a_selection_of_two_items_the_action_layers_subject_is_both() {
    let (mut core, _frontend) = core_with_activatable_items(&["a", "b", "c"]);
    let _ = core.render(); // scope cursor already on "a" (§2, §7.1)

    core.handle_intent(Intent::ToggleSelection); // select a
    let _ = core.render();
    core.handle_intent(Intent::CursorDown); // scope cursor -> b
    let _ = core.render();
    core.handle_intent(Intent::ToggleSelection); // select b
    let _ = core.render();
    core.handle_intent(Intent::Activate); // subject fixed at {a, b}
    let _ = core.render();

    let LayerKind::Item { subject, .. } = core.top_layer().kind() else {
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
    let (mut core, mut frontend) = core_with_activatable_items(&["a", "b"]);
    let presentation = core.render(); // scope cursor already on "a" (§2, §7.1)
    frontend.present(presentation.entry, presentation.cards);

    core.handle_intent(Intent::ShowActions);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    let before = frontend.transcript().last().unwrap().clone();

    core.handle_intent(Intent::CursorDown); // moves only the action Layer's own cursor
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    let after = frontend.transcript().last().unwrap().clone();

    fn labels(cards: &[PresentedCard]) -> Vec<&str> {
        cards.iter().map(|c| c.spec.primary.as_str()).collect()
    }
    assert_eq!(
        labels(&before),
        labels(&after),
        "the bid cards themselves must not change"
    );

    let LayerKind::Item { subject, .. } = core.top_layer().kind() else {
        panic!("expected an action Layer");
    };
    assert_eq!(
        subject,
        &vec![ItemId::from_str("a")],
        "the fixed subject must not change either"
    );
}

#[test]
fn an_action_layers_tail_narrows_its_cards_and_tab_activates_the_match() {
    let (mut core, mut frontend) = core_with_both_default_capabilities(vec![directory_item("a")]);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::ShowActions);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    let presentation = core.set_buffer("Op");
    assert_eq!(
        presentation
            .cards
            .iter()
            .map(|card| card.spec.primary.as_str())
            .collect::<Vec<_>>(),
        ["Open", "Open terminal here", "Copy"],
        "a prefix match must precede a case-insensitive mid-string match"
    );
    assert!(presentation.cards[0].cursor, "the Cursor must land on Open");
    assert_eq!(presentation.entry.ghost, Some("en"));
    frontend.present(presentation.entry, presentation.cards);

    let presentation = core.set_buffer("e");
    assert_eq!(
        presentation
            .cards
            .iter()
            .map(|card| card.spec.primary.as_str())
            .collect::<Vec<_>>(),
        ["Open", "Delete", "Open terminal here"],
        "shorter mid-string matches must precede longer ones"
    );
    frontend.present(presentation.entry, presentation.cards);

    let presentation = core.set_buffer("");
    let mut restored: Vec<_> = presentation
        .cards
        .iter()
        .map(|card| card.spec.primary.as_str())
        .collect();
    restored.sort_unstable();
    assert_eq!(restored, ["Copy", "Delete", "Open", "Open terminal here"]);
    frontend.present(presentation.entry, presentation.cards);

    let _ = core.set_buffer("Op");
    core.handle_intent(Intent::Complete);
    let _ = core.render();
    assert!(
        core.top_layer().container().is_some(),
        "Tab on the narrowed Open card must enter its container"
    );
}

/// §7.1: typing re-specifies the query, so its replacement starts at the
/// top match instead of carrying the prior query's cursor by identity.
#[test]
fn typing_resets_the_cursor_to_the_top_match() {
    let mut responses = HashMap::new();
    responses.insert(String::new(), items(&["a", "b", "c"]));
    responses.insert("x".to_string(), items(&["a", "c", "b"]));
    let calls = Rc::new(RefCell::new(0));
    let mut frontend = RecordingFrontend::new();
    let mut core = Core::new(
        vec![Box::new(ScriptedProvider {
            responses,
            calls: calls.clone(),
        })],
        Vec::new(),
        Vec::new(),
    )
    .expect("a single Provider must construct");

    let presentation = core.render(); // searches "" -> [a, b, c]; cursor already on "a" (§2, §7.1)
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::CursorDown); // cursor -> b
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    core.handle_intent(Intent::Insert('x')); // buffer "x" -> [a, c, b]
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    let transcript = frontend.transcript();
    let last = cursor_card(transcript.last().unwrap()).unwrap();
    assert_eq!(
        last.spec.primary, "a",
        "typing must reset the cursor to the top match"
    );
}

/// §7.1: even when the prior item disappears, typing resets to the top
/// match rather than choosing the nearest survivor from the abandoned
/// query.
#[test]
fn typing_that_drops_the_cursors_item_resets_to_the_top_match() {
    let mut responses = HashMap::new();
    responses.insert(String::new(), items(&["a", "b", "c", "d", "e"]));
    responses.insert("y".to_string(), items(&["a", "b", "e"]));
    let calls = Rc::new(RefCell::new(0));
    let mut frontend = RecordingFrontend::new();
    let mut core = Core::new(
        vec![Box::new(ScriptedProvider {
            responses,
            calls: calls.clone(),
        })],
        Vec::new(),
        Vec::new(),
    )
    .expect("a single Provider must construct");

    let presentation = core.render(); // "" -> [a, b, c, d, e]; cursor already on "a" (§2, §7.1)
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::CursorDown); // b
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::CursorDown); // c
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    core.handle_intent(Intent::Insert('y')); // buffer "y" -> [a, b, e], "c" is gone
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    let transcript = frontend.transcript();
    let last = cursor_card(transcript.last().unwrap()).unwrap();
    assert_eq!(
        last.spec.primary, "a",
        "typing must reset the cursor to the top match"
    );
}

/// §7.1: "A Selection shrinks silently as members disappear."
#[test]
fn a_re_query_that_drops_a_selected_item_shrinks_the_selection_silently() {
    let mut responses = HashMap::new();
    responses.insert(String::new(), items(&["a", "b", "c"]));
    responses.insert("z".to_string(), items(&["a", "b"]));
    let calls = Rc::new(RefCell::new(0));
    let mut frontend = RecordingFrontend::new();
    let mut core = Core::new(
        vec![Box::new(ScriptedProvider {
            responses,
            calls: calls.clone(),
        })],
        Vec::new(),
        Vec::new(),
    )
    .expect("a single Provider must construct");

    let presentation = core.render(); // "" -> [a, b, c]; cursor already on "a" (§2, §7.1)
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::ToggleSelection); // select a
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::CursorDown); // b
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::CursorDown); // c
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::ToggleSelection); // select c
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    core.handle_intent(Intent::Insert('z')); // buffer "z" -> [a, b], "c" is gone
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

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
    let mut frontend = RecordingFrontend::new();
    let mut core = Core::new(
        vec![Box::new(ScriptedProvider {
            responses: [(String::new(), items_with_path(&["a", "b"]))]
                .into_iter()
                .collect(),
            calls: calls.clone(),
        })],
        vec![Box::new(FileAdapter)],
        Vec::new(),
    )
    .expect("a Provider and the file capability must construct without conflict");

    let presentation = core.render(); // the only search this test expects
    frontend.present(presentation.entry, presentation.cards);
    assert_eq!(*calls.borrow(), 1);

    core.handle_intent(Intent::CursorDown); // scope cursor -> a
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::ShowActions);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::Back); // pop back to the scope Layer; no search
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    assert_eq!(
        *calls.borrow(),
        1,
        "the Provider must not be consulted again to redisplay a set the scope Layer already held"
    );

    let transcript = frontend.transcript();
    let last = transcript.last().unwrap();
    let mut labels: Vec<&str> = last.iter().map(|c| c.spec.primary.as_str()).collect();
    labels.sort();
    assert_eq!(
        labels,
        ["a", "b"],
        "the scope Layer's own set must still be exactly what it was searched for"
    );
}

/// §4.3, §4.4: an item whose kind resolves to a default action does not
/// open the action Layer — Core resolves the default instead.
#[test]
fn activating_a_directory_resolves_its_default_action_instead_of_opening_the_action_layer() {
    let (mut core, _frontend) = core_with_both_default_capabilities(vec![directory_item("a")]);
    let _ = core.render();

    core.handle_intent(Intent::CursorDown); // scope cursor -> a
    let _ = core.render();
    core.handle_intent(Intent::Activate);
    let _ = core.render();

    assert!(
        matches!(core.top_layer().kind(), LayerKind::Scope { .. }),
        "a resolved default must not push an action Layer"
    );
}

#[test]
fn selecting_open_from_an_action_layer_enters_a_directory() {
    let (mut core, _frontend) = core_with_both_default_capabilities(vec![directory_item("a")]);
    core.render();
    core.handle_intent(Intent::CursorDown);
    core.handle_intent(Intent::ShowActions);
    let _ = core.set_buffer("Open");

    core.handle_intent(Intent::Activate);

    assert!(matches!(core.top_layer().kind(), LayerKind::Scope { .. }));
    assert_eq!(
        core.top_layer().container().map(|item| &item.identity),
        Some(&ItemId::from_str("a"))
    );
}

/// §11.5, §4.4: `CoreEffect::EnterContainer` is only defined for a single
/// subject item (drilling into two containers at once has no declared
/// meaning, per this task's own scope note) — a multi-item Subject whose
/// uniform kind still resolves to it reports unavailability rather than
/// entering one of the two arbitrarily.
#[test]
fn resolving_a_default_action_core_cannot_perform_reports_unavailability() {
    let (mut core, _frontend) =
        core_with_both_default_capabilities(vec![directory_item("a"), directory_item("b")]);
    let _ = core.render(); // scope cursor already on "a" (§2, §7.1)

    assert_eq!(
        core.last_outcome(),
        None,
        "nothing has resolved a default yet"
    );

    core.handle_intent(Intent::ToggleSelection); // select a
    let _ = core.render();
    core.handle_intent(Intent::CursorDown); // scope cursor -> b
    let _ = core.render();
    core.handle_intent(Intent::ToggleSelection); // select b — Subject is now {a, b}
    let _ = core.render();
    core.handle_intent(Intent::Activate);
    let _ = core.render();

    assert_eq!(core.last_outcome(), Some(&Err(Unavailable::NotApplicable)));
    assert!(
        matches!(core.top_layer().kind(), LayerKind::Scope { .. })
            && core.top_layer().container().is_none(),
        "an unavailable default must not drill into either directory"
    );
}

/// §4.3: `ContainerAdapter` claims `open` as the default for `Directory`;
/// this is what `Core` reads to carry it out itself, once drill-in
/// exists (§4).
#[test]
fn the_directorys_default_action_is_declared_core_performed() {
    let (mut core, _frontend) = core_with_both_default_capabilities(Vec::new());
    let subject = vec![directory_item("a")];

    let actions = core.actions_for(&subject);
    let open = actions
        .iter()
        .find(|action| action.id == ActionId::from_str("open"))
        .expect("the container capability must bid \"open\" on a Directory item");

    assert_eq!(open.performer, Performer::Core(CoreEffect::EnterContainer));
}

/// §4.4: a `File` item has no Adapter claiming a default for its kind, so
/// `Activate` falls back to the action Layer exactly as it did before any
/// kind had a default.
#[test]
fn activating_a_file_with_no_default_still_opens_the_action_layer() {
    let (mut core, mut frontend) = core_with_both_default_capabilities(vec![file_item("a")]);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    core.handle_intent(Intent::CursorDown); // scope cursor -> a
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::Activate);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    assert!(
        matches!(core.top_layer().kind(), LayerKind::Item { .. }),
        "a kind with no default must still open the action Layer"
    );
    assert_eq!(
        core.last_outcome(),
        None,
        "nothing was resolved, so nothing is unavailable"
    );

    let transcript = frontend.transcript();
    let last = transcript.last().unwrap();
    let mut labels: Vec<&str> = last.iter().map(|card| card.spec.primary.as_str()).collect();
    labels.sort();
    assert_eq!(labels, ["Copy", "Delete"]);
}

/// §4.4, §9.1, §11.2: `ShowActions` on a card whose kind *does* supply a
/// default opens the action Layer instead of running that default — the
/// only way to reach a Directory's other actions (`Copy`, `Delete`),
/// since `Activate` always resolves `open` for it (§4.3).
#[test]
fn show_actions_on_a_card_with_a_default_opens_the_action_layer_instead_of_running_it() {
    let (mut core, mut frontend) = core_with_both_default_capabilities(vec![directory_item("a")]);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    core.handle_intent(Intent::CursorDown); // scope cursor -> a
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::ShowActions);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    assert!(
        matches!(core.top_layer().kind(), LayerKind::Item { .. }),
        "ShowActions must open the action Layer even though \"a\" has a default"
    );
    assert_eq!(
        core.last_outcome(),
        None,
        "the default must not have run at all"
    );

    let transcript = frontend.transcript();
    let last = transcript.last().unwrap();
    let mut labels: Vec<&str> = last.iter().map(|card| card.spec.primary.as_str()).collect();
    labels.sort();
    assert_eq!(
        labels,
        ["Copy", "Delete", "Open", "Open terminal here"],
        "every action bid on \"a\" must be offered, default included"
    );
}

/// §4.4: on a card with no default, `ShowActions` reaches the same place
/// the §4.4 fallback already does — same bid cards, not a second
/// implementation of opening an action Layer.
#[test]
fn show_actions_on_a_card_without_a_default_opens_the_same_layer_the_fallback_would() {
    let (mut core, mut frontend) = core_with_both_default_capabilities(vec![file_item("a")]);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    core.handle_intent(Intent::CursorDown); // scope cursor -> a
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::ShowActions);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    assert!(matches!(core.top_layer().kind(), LayerKind::Item { .. }));

    let transcript = frontend.transcript();
    let last = transcript.last().unwrap();
    let mut labels: Vec<&str> = last.iter().map(|card| card.spec.primary.as_str()).collect();
    labels.sort();
    assert_eq!(
        labels,
        ["Copy", "Delete"],
        "the same bid cards `Activate`'s fallback would have produced"
    );
}

/// §4.4: the Subject is items, and a Control has none — `ShowActions`
/// with the Cursor on Back must be the same kind of no-op backspace
/// against an empty tail is (§4, `Interaction::handle`'s doc comment),
/// not an error and not a second Layer pushed.
#[test]
fn show_actions_with_the_cursor_on_a_control_changes_nothing() {
    let mut containers = BTreeMap::new();
    containers.insert(ItemId::from_str("dir-a"), Vec::new());
    let (mut core, mut frontend, _search_calls, _children_calls) =
        core_with_tree(vec![tree_dir("dir-a")], containers);
    let presentation = core.render(); // root cursor already on "dir-a"
    frontend.present(presentation.entry, presentation.cards);

    core.handle_intent(Intent::Activate); // enter dir-a; it has no children, cursor lands on Back
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    assert_eq!(
        core.cursor().current(),
        Some(&CardKey::Control(ControlId::from_str("back")))
    );

    let container_before = core
        .top_layer()
        .container()
        .map(|item| item.identity.clone());
    let cursor_before = core.cursor().current().cloned();

    core.handle_intent(Intent::ShowActions);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    assert!(
        matches!(core.top_layer().kind(), LayerKind::Scope { .. }),
        "ShowActions on a Control must not push an action Layer"
    );
    assert_eq!(
        core.top_layer()
            .container()
            .map(|item| item.identity.clone()),
        container_before,
        "ShowActions on a Control must not change the Layer at all"
    );
    assert_eq!(
        core.cursor().current().cloned(),
        cursor_before,
        "the Cursor must not move"
    );
    let transcript = frontend.transcript();
    assert_eq!(
        transcript.last().unwrap().len(),
        1,
        "Back must still be the only card"
    );
}

/// §4.4: an action Layer's own cards are `CardKey::Action`, not items —
/// `ShowActions` reached while the Cursor sits on one of those has no
/// Subject to act on and must leave the action Layer exactly as it was,
/// the same no-op shape as the Control case above.
#[test]
fn show_actions_with_the_cursor_on_an_action_inside_an_action_layer_changes_nothing() {
    let (mut core, mut frontend) = core_with_both_default_capabilities(vec![file_item("a")]);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    core.handle_intent(Intent::CursorDown); // scope cursor -> a
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::ShowActions);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    assert!(matches!(core.top_layer().kind(), LayerKind::Item { .. }));

    let labels_before: Vec<String> = frontend
        .transcript()
        .last()
        .unwrap()
        .iter()
        .map(|card| card.spec.primary.clone())
        .collect();

    core.handle_intent(Intent::ShowActions);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    assert!(
        matches!(core.top_layer().kind(), LayerKind::Item { .. }),
        "ShowActions must not replace the action Layer with another one"
    );
    let labels_after: Vec<String> = frontend
        .transcript()
        .last()
        .unwrap()
        .iter()
        .map(|card| card.spec.primary.clone())
        .collect();
    assert_eq!(
        labels_before, labels_after,
        "the action Layer's own cards must be unchanged"
    );
}

/// §4.4, §5.13: whichever path opens the action Layer — `Activate`'s
/// fallback, or `ShowActions` directly — its Subject is fixed to the same
/// card the Cursor was on.
#[test]
fn the_action_layers_subject_is_the_same_whichever_path_opened_it() {
    let (mut core_via_fallback, _) = core_with_both_default_capabilities(vec![file_item("a")]);
    let _ = core_via_fallback.render();
    core_via_fallback.handle_intent(Intent::CursorDown); // scope cursor -> a
    let _ = core_via_fallback.render();
    core_via_fallback.handle_intent(Intent::Activate); // no default: falls back
    let _ = core_via_fallback.render();

    let (mut core_via_show_actions, _) = core_with_both_default_capabilities(vec![file_item("a")]);
    let _ = core_via_show_actions.render();
    core_via_show_actions.handle_intent(Intent::CursorDown); // scope cursor -> a
    let _ = core_via_show_actions.render();
    core_via_show_actions.handle_intent(Intent::ShowActions);
    let _ = core_via_show_actions.render();

    let LayerKind::Item {
        subject: fallback_subject,
        ..
    } = core_via_fallback.top_layer().kind()
    else {
        panic!("expected an action Layer");
    };
    let LayerKind::Item {
        subject: show_actions_subject,
        ..
    } = core_via_show_actions.top_layer().kind()
    else {
        panic!("expected an action Layer");
    };
    assert_eq!(fallback_subject, show_actions_subject);
}

/// §4.3: `Activate` still runs a Directory's default and does not open the
/// action Layer — `ShowActions` existing alongside it must not change
/// this.
#[test]
fn activate_still_runs_the_default_where_one_exists() {
    let (mut core, _frontend) = core_with_both_default_capabilities(vec![directory_item("a")]);
    let _ = core.render();

    core.handle_intent(Intent::CursorDown); // scope cursor -> a
    let _ = core.render();
    core.handle_intent(Intent::Activate);
    let _ = core.render();

    assert!(
        matches!(core.top_layer().kind(), LayerKind::Scope { .. })
            && core.top_layer().container().is_some(),
        "Activate must still drill into the directory via its default"
    );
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
            Box::new(ClaimsDefault {
                kind: "Directory",
                action: "open",
            }),
            Box::new(ClaimsDefault {
                kind: "Directory",
                action: "enter",
            }),
        ],
        Vec::new(),
    );

    match result {
        Err(RegistryError::ConflictingDefaultAction {
            kind,
            existing,
            attempted,
        }) => {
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
    let (mut typed_core, mut typed_frontend) = core_with_items(&["apple", "banana", "cherry"]);
    let presentation = typed_core.render();
    typed_frontend.present(presentation.entry, presentation.cards);
    for c in "ban".chars() {
        typed_core.handle_intent(Intent::Insert(c));
        let presentation = typed_core.render();
        typed_frontend.present(presentation.entry, presentation.cards);
    }

    let (mut set_core, mut set_frontend) = core_with_items(&["apple", "banana", "cherry"]);
    let presentation = set_core.set_buffer("ban");
    set_frontend.present(presentation.entry, presentation.cards);

    assert_eq!(
        typed_frontend.transcript().last(),
        set_frontend.transcript().last(),
        "typing \"ban\" and setting the buffer to \"ban\" must render identically"
    );
}

// --- Container drill-in (§8.2, §4, §11.1) -------------------------------
//
// `TreeProvider` is a small, explicitly-declared tree rather than a real
// filesystem — enough to exercise `Provider::children` and the
// container-bound Layer it feeds, without this crate taking on a
// filesystem dependency. It counts `search` and `children` calls
// separately, behind shared handles, so a test can assert exactly which
// one a given intent triggered (§9.1: popping must not re-consult either).

const TREE_PROVENANCE: &str = "tree";

/// A directory Item in the shape the files Provider itself produces
/// (§8.2's spec: identified by kind and the `container` facet, not by
/// this test crate inventing its own vocabulary).
fn tree_dir(id: &str) -> Item {
    Item {
        identity: ItemId::from_str(id),
        kind: "Directory".to_string(),
        facets: [Facet("container".to_string())].into_iter().collect(),
        attributes: Default::default(),
        provenance: TREE_PROVENANCE.to_string(),
        presentation_hints: PresentationHints {
            found_in: None,
            gauges: Default::default(),
            glyph: "d".to_string(),
            primary: id.to_string(),
            supporting: Vec::new(),
            bound_slots: Vec::new(),
            trailing: Vec::new(),
            visual: None,
        },
    }
}

/// A plain file Item — carries `path` so `FileAdapter` bids Copy/Delete
/// on it, the same way `item_with_path` does above.
fn tree_file(id: &str) -> Item {
    let mut item = Item {
        identity: ItemId::from_str(id),
        kind: "File".to_string(),
        facets: [Facet("path".to_string())].into_iter().collect(),
        attributes: Default::default(),
        provenance: TREE_PROVENANCE.to_string(),
        presentation_hints: PresentationHints {
            found_in: None,
            gauges: Default::default(),
            glyph: "f".to_string(),
            primary: id.to_string(),
            supporting: Vec::new(),
            bound_slots: Vec::new(),
            trailing: Vec::new(),
            visual: None,
        },
    };
    item.attributes.insert(
        AttributeName::new("path"),
        Attribute::Path(std::path::PathBuf::from(format!("/fixture/{id}"))),
    );
    item
}

/// `top` is what `search` answers (the root listing); `containers` maps a
/// directory's `ItemId` to its children, which is what `children` answers
/// once Core routes a container query here by provenance (§4.2) — this
/// Provider's own recognition check, the same shape
/// `manifold-provider-files`'s real one uses.
struct TreeProvider {
    top: Vec<Item>,
    containers: BTreeMap<ItemId, Vec<Item>>,
    search_calls: Rc<RefCell<usize>>,
    children_calls: Rc<RefCell<usize>>,
}

impl Provider for TreeProvider {
    fn browses(&self) -> Option<&dyn manifold_provider::Browses> {
        Some(self)
    }

    fn search(
        &self,
        query: &str,
        _modifiers: &[manifold_vocab::ModifierId],
        _source: &dyn manifold_provider::SourceAccess,
    ) -> SearchResult {
        *self.search_calls.borrow_mut() += 1;
        SearchResult {
            items: self
                .top
                .iter()
                .filter(|item| item.presentation_hints.primary.contains(query))
                .cloned()
                .collect(),
            reason: None,
        }
    }
}

impl manifold_provider::Browses for TreeProvider {
    fn children(
        &self,
        container: &Item,
        query: &str,
        _modifiers: &[manifold_vocab::ModifierId],
    ) -> Option<SearchResult> {
        if container.provenance != TREE_PROVENANCE {
            return None;
        }
        let children = self.containers.get(&container.identity)?;
        *self.children_calls.borrow_mut() += 1;
        Some(SearchResult {
            items: children
                .iter()
                .filter(|item| item.presentation_hints.primary.contains(query))
                .cloned()
                .collect(),
            reason: None,
        })
    }
    /// The same provenance check `children` makes (§4.2) — a directory's
    /// commit token is its own presentation hints, carried across
    /// unchanged, the same shape `manifold-provider-files`'s real
    /// implementation uses.
    fn commit(&self, item: &Item) -> Option<CommittedToken> {
        if item.provenance != TREE_PROVENANCE {
            return None;
        }
        Some(CommittedToken {
            key: CardKey::Item(item.identity.clone()),
            label: item.presentation_hints.primary.clone(),
            glyph: item.presentation_hints.glyph.clone(),
            kind: CommittedTokenKind::Container,
        })
    }
}

fn core_with_tree(
    top: Vec<Item>,
    containers: BTreeMap<ItemId, Vec<Item>>,
) -> (
    Core,
    RecordingFrontend,
    Rc<RefCell<usize>>,
    Rc<RefCell<usize>>,
) {
    let frontend = RecordingFrontend::new();
    let search_calls = Rc::new(RefCell::new(0));
    let children_calls = Rc::new(RefCell::new(0));
    let core = Core::new(
        vec![Box::new(TreeProvider {
            top,
            containers,
            search_calls: search_calls.clone(),
            children_calls: children_calls.clone(),
        })],
        vec![Box::new(FileAdapter), Box::new(ContainerAdapter)],
        vec![Box::new(ExistingPathIntegrator)],
    )
    .expect("the tree Provider and both capabilities must construct without conflict");
    (core, frontend, search_calls, children_calls)
}

struct ModifierTreeProvider {
    root: Item,
    children: Vec<Item>,
}

impl Provider for ModifierTreeProvider {
    fn completes(&self) -> Option<&dyn manifold_provider::Completes> {
        Some(self)
    }

    fn browses(&self) -> Option<&dyn manifold_provider::Browses> {
        Some(self)
    }

    fn search(
        &self,
        _query: &str,
        _modifiers: &[ModifierId],
        _source: &dyn manifold_provider::SourceAccess,
    ) -> SearchResult {
        SearchResult {
            items: vec![self.root.clone()],
            reason: None,
        }
    }
}

impl manifold_provider::Completes for ModifierTreeProvider {
    fn modifier_candidates(&self, partial: &str) -> Vec<manifold_provider::SigilCandidate> {
        ("lua".starts_with(partial))
            .then(|| {
                manifold_provider::SigilCandidate::Modifier(Modifier::new(
                    ModifierId::from_str("tree:lua"),
                    "#lua",
                    "t",
                ))
            })
            .into_iter()
            .collect()
    }
}

impl manifold_provider::Browses for ModifierTreeProvider {
    fn children(
        &self,
        container: &Item,
        _query: &str,
        modifiers: &[ModifierId],
    ) -> Option<SearchResult> {
        (container.provenance == TREE_PROVENANCE).then(|| SearchResult {
            items: self
                .children
                .iter()
                .filter(|item| {
                    !modifiers.contains(&ModifierId::from_str("tree:lua"))
                        || item.presentation_hints.primary.ends_with(".lua")
                })
                .cloned()
                .collect(),
            reason: None,
        })
    }
    fn commit(&self, item: &Item) -> Option<CommittedToken> {
        (item.provenance == TREE_PROVENANCE).then(|| CommittedToken {
            key: CardKey::Item(item.identity.clone()),
            label: item.presentation_hints.primary.clone(),
            glyph: item.presentation_hints.glyph.clone(),
            kind: CommittedTokenKind::Container,
        })
    }
}

#[test]
fn a_committed_lua_modifier_still_filters_children_after_drilling_in() {
    let mut core = Core::new(
        vec![Box::new(ModifierTreeProvider {
            root: tree_dir("src"),
            children: vec![tree_file("script.lua"), tree_file("notes.txt")],
        })],
        vec![Box::new(ContainerAdapter)],
        Vec::new(),
    )
    .unwrap();

    core.set_buffer("#lua");
    core.handle_intent(Intent::Complete);
    let _ = core.render();
    core.handle_intent(Intent::Activate);
    let _ = core.render();

    assert_eq!(
        core.top_layer()
            .items()
            .iter()
            .map(|item| item.presentation_hints.primary.as_str())
            .collect::<Vec<_>>(),
        ["script.lua"],
        "the Provider receives the committed Modifier while listing container children"
    );
}

/// The task's own first test: activating a directory pushes a scope
/// Layer whose contents are that directory's children.
#[test]
fn activating_a_directory_pushes_a_scope_layer_listing_its_children() {
    let mut containers = BTreeMap::new();
    containers.insert(ItemId::from_str("dir-a"), vec![tree_file("a-file")]);
    let (mut core, mut frontend, _search_calls, children_calls) =
        core_with_tree(vec![tree_dir("dir-a")], containers);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    core.handle_intent(Intent::CursorDown); // root cursor -> dir-a
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::Activate); // enters dir-a
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    assert!(matches!(core.top_layer().kind(), LayerKind::Scope { .. }));
    assert_eq!(
        *children_calls.borrow(),
        1,
        "entering must query dir-a's children exactly once"
    );

    let transcript = frontend.transcript();
    let labels: Vec<&str> = transcript
        .last()
        .unwrap()
        .iter()
        .map(|card| card.spec.primary.as_str())
        .collect();
    assert_eq!(
        labels,
        ["Back", "a-file"],
        "the pushed Layer's contents must be dir-a's children, with Back placed first"
    );
}

/// Escape pops back, and the parent's listing, cursor and selection are
/// unchanged — the Provider is not re-consulted on pop, for either
/// `search` (the root) or `children` (the popped Layer).
#[test]
fn escape_pops_back_to_the_parent_unchanged_without_re_consulting_the_provider() {
    let mut containers = BTreeMap::new();
    containers.insert(ItemId::from_str("dir-a"), vec![tree_file("a-file")]);
    let (mut core, mut frontend, search_calls, children_calls) =
        core_with_tree(vec![tree_dir("dir-a"), tree_dir("dir-b")], containers);
    let presentation = core.render(); // root cursor already on "dir-a" (§2, §7.1)
    frontend.present(presentation.entry, presentation.cards);
    assert_eq!(*search_calls.borrow(), 1);

    core.handle_intent(Intent::Activate); // enter dir-a
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    assert_eq!(*children_calls.borrow(), 1);

    let outcome = core.handle_intent(Intent::Back); // pop back to the root
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    assert_eq!(outcome, IntentOutcome::Continue);

    assert_eq!(
        *search_calls.borrow(),
        1,
        "the root must not be re-searched on pop"
    );
    assert_eq!(
        *children_calls.borrow(),
        1,
        "no further container query happens on pop"
    );

    assert!(
        core.top_layer().container().is_none(),
        "back at the root, there is no container binding"
    );
    let transcript = frontend.transcript();
    let last = cursor_card(transcript.last().unwrap()).unwrap();
    assert_eq!(
        last.spec.primary, "dir-a",
        "the root's cursor must be exactly where it was left"
    );
}

/// Drilling two levels and escaping twice returns through each level
/// correctly: each pop restores the container binding, listing and
/// cursor of the Layer it uncovers, never the root's.
#[test]
fn drilling_two_levels_and_escaping_twice_returns_through_each_level() {
    let mut containers = BTreeMap::new();
    containers.insert(ItemId::from_str("dir-a"), vec![tree_dir("dir-b")]);
    containers.insert(ItemId::from_str("dir-b"), vec![tree_file("b-file")]);
    let (mut core, mut frontend, _search_calls, _children_calls) =
        core_with_tree(vec![tree_dir("dir-a")], containers);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    core.handle_intent(Intent::CursorDown); // root cursor -> dir-a
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::Activate); // enter dir-a
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    assert_eq!(
        core.top_layer()
            .container()
            .map(|item| item.identity.clone()),
        Some(ItemId::from_str("dir-a"))
    );

    core.handle_intent(Intent::CursorDown); // dir-a's own cursor -> dir-b
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::Activate); // enter dir-b
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    assert_eq!(
        core.top_layer()
            .container()
            .map(|item| item.identity.clone()),
        Some(ItemId::from_str("dir-b"))
    );
    let transcript = frontend.transcript();
    let labels: Vec<&str> = transcript
        .last()
        .unwrap()
        .iter()
        .map(|card| card.spec.primary.as_str())
        .collect();
    assert_eq!(labels, ["Back", "b-file"]);

    core.handle_intent(Intent::Back); // pop back to dir-a's own listing
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    assert_eq!(
        core.top_layer()
            .container()
            .map(|item| item.identity.clone()),
        Some(ItemId::from_str("dir-a")),
        "one Escape must land back inside dir-a, not at the root"
    );
    let transcript = frontend.transcript();
    let last = cursor_card(transcript.last().unwrap()).unwrap();
    assert_eq!(
        last.spec.primary, "dir-b",
        "dir-a's cursor must still be on dir-b"
    );

    core.handle_intent(Intent::Back); // pop back to the root
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    assert!(
        core.top_layer().container().is_none(),
        "a second Escape must reach the unbound root"
    );
    let transcript = frontend.transcript();
    let last = cursor_card(transcript.last().unwrap()).unwrap();
    assert_eq!(
        last.spec.primary, "dir-a",
        "the root's cursor must still be on dir-a"
    );
}

/// A container-bound Layer re-queries within its container when the
/// buffer changes — never against the root, and never producing the
/// root's own items.
#[test]
fn typing_inside_a_drilled_in_layer_re_queries_the_container_not_the_root() {
    let mut containers = BTreeMap::new();
    containers.insert(
        ItemId::from_str("dir-a"),
        vec![tree_file("apple"), tree_file("banana")],
    );
    let (mut core, mut frontend, search_calls, children_calls) =
        core_with_tree(vec![tree_dir("dir-a")], containers);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    assert_eq!(*search_calls.borrow(), 1);

    core.handle_intent(Intent::CursorDown); // root cursor -> dir-a
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::Activate); // enter dir-a; lists [apple, banana]
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    assert_eq!(*children_calls.borrow(), 1);

    core.handle_intent(Intent::Insert('b')); // narrows within dir-a to "banana"
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    assert_eq!(
        *search_calls.borrow(),
        1,
        "typing inside dir-a must never search the root again"
    );
    assert_eq!(
        *children_calls.borrow(),
        2,
        "typing inside dir-a must re-query its own children"
    );

    let transcript = frontend.transcript();
    let labels: Vec<&str> = transcript
        .last()
        .unwrap()
        .iter()
        .map(|card| card.spec.primary.as_str())
        .collect();
    assert_eq!(
        labels,
        ["Back", "banana"],
        "Back must survive the narrowing query alongside the one item that still matches"
    );
}

/// Activating a file in a drilled-in Layer still opens the action Layer —
/// drill-in changes what a Scope layer's own result set is queried
/// against, not how `Activate` behaves once the Subject is a file.
#[test]
fn activating_a_file_inside_a_drilled_in_layer_still_opens_the_action_layer() {
    let mut containers = BTreeMap::new();
    containers.insert(ItemId::from_str("dir-a"), vec![tree_file("a-file")]);
    let (mut core, mut frontend, _search_calls, _children_calls) =
        core_with_tree(vec![tree_dir("dir-a")], containers);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    core.handle_intent(Intent::CursorDown); // root cursor -> dir-a
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::Activate); // enter dir-a
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    core.handle_intent(Intent::CursorDown); // dir-a's own cursor -> a-file
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::ShowActions);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    assert!(matches!(core.top_layer().kind(), LayerKind::Item { .. }));
    let transcript = frontend.transcript();
    let mut labels: Vec<&str> = transcript
        .last()
        .unwrap()
        .iter()
        .map(|card| card.spec.primary.as_str())
        .collect();
    labels.sort();
    assert_eq!(labels, ["Copy", "Delete"]);
}

// --- Committed tokens (§12.3, §12.4) -------------------------------------

/// The task's own first test: entering a container commits a token, and
/// the child Layer's tail (its own editable text) starts empty.
#[test]
fn drilling_into_a_container_commits_a_token_and_the_childs_tail_is_empty() {
    let mut containers = BTreeMap::new();
    containers.insert(ItemId::from_str("dir-a"), vec![tree_file("a-file")]);
    let (mut core, _frontend, _search_calls, _children_calls) =
        core_with_tree(vec![tree_dir("dir-a")], containers);
    let _ = core.render();

    assert!(
        core.committed_tokens().is_empty(),
        "the root carries no committed token"
    );

    core.handle_intent(Intent::CursorDown); // root cursor -> dir-a
    let _ = core.render();
    core.handle_intent(Intent::Activate); // enter dir-a
    let _ = core.render();

    let tokens = core.committed_tokens();
    assert_eq!(tokens.len(), 1);
    assert_eq!(tokens[0].label, "dir-a");
    assert_eq!(
        core.entry().buffer(),
        "",
        "a fresh child Layer starts with an empty tail"
    );
}

/// §12.4: identity, not just text, is what a commit preserves. Two items
/// could share a label; the `CardKey` is what tells them apart.
#[test]
fn a_committed_token_retains_the_card_key_of_the_item_committed_not_just_its_label() {
    let mut containers = BTreeMap::new();
    containers.insert(ItemId::from_str("dir-a"), vec![tree_file("a-file")]);
    let (mut core, _frontend, _search_calls, _children_calls) =
        core_with_tree(vec![tree_dir("dir-a")], containers);
    let _ = core.render();

    core.handle_intent(Intent::CursorDown);
    let _ = core.render();
    core.handle_intent(Intent::Activate);
    let _ = core.render();

    let tokens = core.committed_tokens();
    assert_eq!(tokens[0].key, CardKey::Item(ItemId::from_str("dir-a")));
}

/// Lockstep (§12.3): popping the Layer removes its token, and the
/// parent's own tail — untouched by anything the child did — comes back
/// exactly as it was left.
#[test]
fn popping_removes_the_token_and_restores_the_parents_tail_exactly() {
    let mut containers = BTreeMap::new();
    containers.insert(ItemId::from_str("dir-a"), vec![tree_file("a-file")]);
    let (mut core, _frontend, _search_calls, _children_calls) =
        core_with_tree(vec![tree_dir("dir-a"), tree_dir("dir-b")], containers);
    let _ = core.render();

    core.handle_intent(Intent::CursorDown); // root cursor -> dir-a
    let _ = core.render();
    core.handle_intent(Intent::Insert('d')); // root's own tail is "d"; both dir-a and dir-b still match
    let _ = core.render();
    assert_eq!(core.entry().buffer(), "d");

    core.handle_intent(Intent::Activate); // enter dir-a
    let _ = core.render();
    assert_eq!(core.committed_tokens().len(), 1);
    assert_eq!(
        core.entry().buffer(),
        "",
        "the child starts with its own empty tail"
    );

    core.handle_intent(Intent::Back);
    let _ = core.render();
    assert!(
        core.committed_tokens().is_empty(),
        "the token must be removed on pop"
    );
    assert_eq!(
        core.entry().buffer(),
        "d",
        "the root's own tail must be restored exactly"
    );
}

/// Two levels of drill-in produce two tokens in stack order; escaping
/// twice removes them in the same order they were added.
#[test]
fn two_levels_of_drill_in_produce_two_tokens_in_order_and_escaping_twice_removes_them_in_order() {
    let mut containers = BTreeMap::new();
    containers.insert(ItemId::from_str("dir-a"), vec![tree_dir("dir-b")]);
    containers.insert(ItemId::from_str("dir-b"), vec![tree_file("b-file")]);
    let (mut core, _frontend, _search_calls, _children_calls) =
        core_with_tree(vec![tree_dir("dir-a")], containers);
    let _ = core.render();

    core.handle_intent(Intent::CursorDown); // root cursor -> dir-a
    let _ = core.render();
    core.handle_intent(Intent::Activate); // enter dir-a
    let _ = core.render();
    core.handle_intent(Intent::CursorDown); // dir-a's own cursor -> dir-b
    let _ = core.render();
    core.handle_intent(Intent::Activate); // enter dir-b
    let _ = core.render();

    let tokens = core.committed_tokens();
    let token_labels: Vec<String> = tokens.iter().map(|t| t.label.clone()).collect();
    assert_eq!(token_labels, vec!["dir-a".to_string(), "dir-b".to_string()]);

    core.handle_intent(Intent::Back); // pop dir-b
    let _ = core.render();
    let token_labels: Vec<String> = core
        .committed_tokens()
        .iter()
        .map(|t| t.label.clone())
        .collect();
    assert_eq!(token_labels, vec!["dir-a".to_string()]);

    core.handle_intent(Intent::Back); // pop dir-a
    let _ = core.render();
    assert!(core.committed_tokens().is_empty());
}

/// The tail belongs to the current Layer alone: typing inside a child
/// never touches the tail of the Layer beneath it.
#[test]
fn a_childs_tail_is_independent_of_the_parents_tail() {
    let mut containers = BTreeMap::new();
    containers.insert(
        ItemId::from_str("dir-a"),
        vec![tree_file("apple"), tree_file("banana")],
    );
    let (mut core, _frontend, _search_calls, _children_calls) =
        core_with_tree(vec![tree_dir("dir-a")], containers);
    let _ = core.render();

    core.handle_intent(Intent::CursorDown); // root cursor -> dir-a
    let _ = core.render();
    core.handle_intent(Intent::Activate); // enter dir-a; tail starts empty
    let _ = core.render();
    assert_eq!(core.entry().buffer(), "");

    core.handle_intent(Intent::Insert('b')); // filters within dir-a to "banana"
    let _ = core.render();
    assert_eq!(core.entry().buffer(), "b");

    core.handle_intent(Intent::Back); // pop back to the root
    let _ = core.render();
    assert_eq!(
        core.entry().buffer(),
        "",
        "the root's own tail, never typed into, must still be empty"
    );
}

/// §4.2's recognition check, applied to `commit`: a Provider asked about
/// an item it did not emit declines rather than guessing.
#[test]
fn a_provider_asked_to_commit_an_item_it_did_not_emit_declines() {
    let provider = TreeProvider {
        top: Vec::new(),
        containers: BTreeMap::new(),
        search_calls: Rc::new(RefCell::new(0)),
        children_calls: Rc::new(RefCell::new(0)),
    };
    let foreign = item("not-mine"); // provenance "test", not TREE_PROVENANCE

    assert_eq!(provider.commit(&foreign), None);
}

// --- Left and Right traverse the stack (§1.1, amended) -------------------
//
// §12.3: the Entry and the Layer stack are two renderings of one state, so
// advancing through text (Right) and advancing through the stack (drilling
// into a container) are the same act, and retreating (Left) is that act's
// exact inverse. These tests drive the amended §1.1 rule directly through
// `Intent::TextCursorRight`/`Intent::TextCursorLeft` — never `Activate` or
// `Back` — to show the new bindings stand on their own.

/// Right with text still to its right is unchanged: the text cursor moves,
/// and nothing about the Layer stack is touched.
#[test]
fn right_with_text_to_the_right_moves_the_text_cursor_and_pushes_nothing() {
    let (mut core, _frontend) = core_with_items(&["apple", "banana"]);
    let _ = core.render();

    core.handle_intent(Intent::Insert('a'));
    let _ = core.render();
    core.handle_intent(Intent::Insert('p'));
    let _ = core.render();
    core.handle_intent(Intent::Insert('p'));
    let _ = core.render();
    core.handle_intent(Intent::TextCursorLeft);
    let _ = core.render();
    core.handle_intent(Intent::TextCursorLeft);
    let _ = core.render();
    assert_eq!(core.entry().text_cursor(), 1, "\"a|pp\"");

    core.handle_intent(Intent::TextCursorRight);
    let _ = core.render();

    assert_eq!(
        core.entry().text_cursor(),
        2,
        "the text cursor must move right within existing text"
    );
    assert_eq!(
        core.entry().buffer(),
        "app",
        "the buffer itself must be untouched"
    );
    assert!(
        core.top_layer().container().is_none(),
        "moving within text must not push a Layer"
    );
    assert!(
        core.committed_tokens().is_empty(),
        "moving within text must not commit anything"
    );
}

/// Right at the end of the tail on a container commits its token and
/// pushes a Scope layer bound to it — the same push `Activate`'s
/// default-action path already performs, reached here without sending
/// `Activate` at all.
#[test]
fn right_at_the_end_of_the_tail_on_a_container_pushes_its_layer_and_commits_a_token() {
    let mut containers = BTreeMap::new();
    containers.insert(ItemId::from_str("dir-a"), vec![tree_file("a-file")]);
    let (mut core, _frontend, _search_calls, children_calls) =
        core_with_tree(vec![tree_dir("dir-a")], containers);
    let _ = core.render(); // root cursor already on "dir-a"; tail starts empty, so the cursor is already at its end

    assert!(core.committed_tokens().is_empty());

    core.handle_intent(Intent::TextCursorRight);
    let _ = core.render();

    assert_eq!(
        *children_calls.borrow(),
        1,
        "drilling via Right must query dir-a's children exactly once"
    );
    assert!(
        core.top_layer().container().is_some(),
        "Right must have pushed a Layer bound to dir-a"
    );
    let tokens = core.committed_tokens();
    assert_eq!(tokens.len(), 1);
    assert_eq!(tokens[0].label, "dir-a");
    assert_eq!(
        core.entry().buffer(),
        "",
        "the freshly pushed child Layer starts with an empty tail"
    );
}

/// Right at the end of the tail on a leaf — no default action at all, the
/// same as an item whose kind supplies one that is not
/// `CoreEffect::EnterContainer` — has nothing to advance into yet (§12.3's
/// action position is not built): the press is consumed, and nothing about
/// the Layer stack or the tail changes.
#[test]
fn right_at_the_end_of_the_tail_on_a_leaf_commits_without_pushing_a_layer() {
    let (mut core, _frontend) = core_with_items(&["apple", "banana"]);
    let _ = core.render();

    for c in "apple".chars() {
        core.handle_intent(Intent::Insert(c)); // narrows to "apple"; text cursor already at the end
        let _ = core.render();
    }
    assert_eq!(core.entry().text_cursor(), core.entry().buffer().len());

    core.handle_intent(Intent::TextCursorRight);
    let _ = core.render();

    assert_eq!(core.entry().buffer(), "apple", "the tail must be unchanged");
    assert!(
        core.top_layer().container().is_none(),
        "a leaf commit must not push a Layer"
    );
    assert!(
        core.committed_tokens().is_empty(),
        "a leaf commit produces no token to show in the Entry"
    );
}

/// Left with text still to its left is unchanged: the text cursor moves,
/// and the committed token it is still standing under (this Layer's own)
/// is untouched.
#[test]
fn left_with_text_to_the_left_moves_the_text_cursor_and_pops_nothing() {
    let mut containers = BTreeMap::new();
    containers.insert(ItemId::from_str("dir-a"), vec![tree_file("a-file")]);
    let (mut core, _frontend, _search_calls, _children_calls) =
        core_with_tree(vec![tree_dir("dir-a")], containers);
    let _ = core.render();

    core.handle_intent(Intent::TextCursorRight); // drill into dir-a
    let _ = core.render();
    core.handle_intent(Intent::Insert('a'));
    let _ = core.render();
    core.handle_intent(Intent::Insert('p'));
    let _ = core.render();
    assert_eq!(core.entry().text_cursor(), 2);

    core.handle_intent(Intent::TextCursorLeft);
    let _ = core.render();

    assert_eq!(
        core.entry().text_cursor(),
        1,
        "the text cursor must move left within existing text"
    );
    assert_eq!(
        core.entry().buffer(),
        "ap",
        "the buffer itself must be untouched"
    );
    assert_eq!(
        core.committed_tokens().len(),
        1,
        "moving within text must not pop the Layer or its token"
    );
}

/// Left at the start of the tail retreats: the last committed token is
/// removed and its Layer popped, in one press — the exact inverse of
/// `advance`'s container arm, undoing it without a second keystroke.
#[test]
fn backspace_on_an_empty_tail_leaves_a_container_with_the_layer_beneath_as_it_was() {
    let mut containers = BTreeMap::new();
    containers.insert(ItemId::from_str("dir-b"), vec![tree_file("b-file")]);
    let (mut core, _frontend, _search_calls, _children_calls) =
        core_with_tree(vec![tree_dir("dir-a"), tree_dir("dir-b")], containers);
    let _ = core.render();
    core.handle_intent(Intent::Insert('d'));
    let _ = core.render();
    core.handle_intent(Intent::CursorDown);
    let before: Vec<_> = core.render().cards.iter().map(|card| card.cursor).collect();
    core.handle_intent(Intent::TextCursorRight); // drill into dir-b
    let _ = core.render();
    core.handle_intent(Intent::Insert('x'));
    let _ = core.render();

    core.handle_intent(Intent::DeleteBackward); // the typed character
    let _ = core.render();
    assert_eq!(core.committed_tokens().len(), 1);
    core.handle_intent(Intent::DeleteBackward); // the container
    let after: Vec<_> = core.render().cards.iter().map(|card| card.cursor).collect();

    assert!(core.committed_tokens().is_empty());
    assert_eq!(core.entry().buffer(), "d");
    assert_eq!(after, before, "the Cursor stays where it was left");
}

#[test]
fn backspace_on_an_empty_root_neither_changes_nor_exits() {
    let (mut core, _frontend, _search_calls, _children_calls) =
        core_with_tree(vec![tree_dir("dir-a")], BTreeMap::new());
    let _ = core.render();

    let outcome = core.handle_intent(Intent::DeleteBackward);

    assert_eq!(outcome, IntentOutcome::Continue);
    assert!(core.committed_tokens().is_empty());
}

#[test]
fn left_at_the_start_of_the_tail_pops_the_layer_and_removes_the_token_in_one_press() {
    let mut containers = BTreeMap::new();
    containers.insert(ItemId::from_str("dir-a"), vec![tree_dir("dir-b")]);
    let (mut core, _frontend, _search_calls, _children_calls) =
        core_with_tree(vec![tree_dir("dir-a"), tree_dir("dir-c")], containers);
    let _ = core.render();

    core.handle_intent(Intent::Insert('d')); // root's own tail is "d"; still matches everything here
    let _ = core.render();
    assert_eq!(core.entry().buffer(), "d");

    core.handle_intent(Intent::TextCursorRight); // drill into dir-a
    let _ = core.render();
    assert_eq!(core.committed_tokens().len(), 1);
    assert_eq!(core.entry().buffer(), "");

    core.handle_intent(Intent::TextCursorLeft); // retreat: pop dir-a, remove its token
    let _ = core.render();

    assert!(
        core.committed_tokens().is_empty(),
        "the token must be removed"
    );
    assert!(
        core.top_layer().container().is_none(),
        "the Layer must be popped back to the root"
    );
    assert_eq!(
        core.entry().buffer(),
        "d",
        "the root's own tail must be restored exactly"
    );
}

/// A Layer with nothing committed onto it — here, the root — has no token
/// for Left to retreat through: an honest no-op, the same honesty
/// `Entry::delete_backward` already has at an empty tail. Crucially, this
/// must not fall through to Escape's unconditional pop: `Back` at the root
/// signals exit, and Left must not.
#[test]
fn left_at_the_start_of_the_tail_on_the_root_layer_with_no_committed_token_does_nothing() {
    let (mut core, _frontend) = core_with_items(&["a", "b"]);
    let _ = core.render();

    let outcome = core.handle_intent(Intent::TextCursorLeft);
    let _ = core.render();

    assert_eq!(
        outcome,
        IntentOutcome::Continue,
        "Left at the root must not signal exit"
    );
    assert_eq!(core.entry().buffer(), "");
    assert!(core.committed_tokens().is_empty());
}

/// Right then Left returns to the previous state exactly: same listing,
/// same cursor, same tail — the general guarantee `LayerStack::pop`
/// already provides (it drops the pushed Layer, including its own tail
/// and token, without having touched the one beneath), exercised here
/// through the new bindings rather than `Activate`/`Back`.
#[test]
fn right_then_left_returns_to_the_previous_state_exactly() {
    let mut containers = BTreeMap::new();
    containers.insert(ItemId::from_str("dir-a"), vec![tree_file("a-file")]);
    let (mut core, mut frontend, _search_calls, _children_calls) =
        core_with_tree(vec![tree_dir("dir-a"), tree_dir("dir-b")], containers);
    let presentation = core.render(); // root cursor -> dir-a
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::Insert('d')); // root tail "d"; both dir-a and dir-b still match
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    let before = frontend.transcript().last().unwrap().clone();
    let tail_before = core.entry().buffer().to_string();
    let text_cursor_before = core.entry().text_cursor();

    core.handle_intent(Intent::TextCursorRight); // drill into dir-a
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::CursorDown); // move around inside dir-a
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::TextCursorLeft); // retreat back to the root
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    assert_eq!(core.entry().buffer(), tail_before, "same tail");
    assert_eq!(
        core.entry().text_cursor(),
        text_cursor_before,
        "same text cursor"
    );
    let after = frontend.transcript().last().unwrap().clone();
    let labels = |cards: &[PresentedCard]| -> Vec<(String, bool)> {
        cards
            .iter()
            .map(|c| (c.spec.primary.clone(), c.cursor))
            .collect()
    };
    assert_eq!(labels(&after), labels(&before), "same listing, same cursor");
}

/// §11.3, §1.1: on an argument-resolution Layer, Right and Enter are
/// different operations. Right drills into a container candidate — here,
/// into "destdir" to find "nested" — without picking or invoking anything;
/// Enter still picks whatever the cursor lands on as the argument, exactly
/// as `entering_a_container_candidate_on_a_pending_layer_picks_it_rather_than_drilling_in`
/// already shows for Enter alone.
#[test]
fn on_a_pending_layer_right_drills_and_enter_picks() {
    let dir = ScratchDir::new("copy-right-drills-on-pending");
    std::fs::write(dir.path.join("a.txt"), b"payload").unwrap();
    std::fs::create_dir(dir.path.join("destdir")).unwrap();
    std::fs::create_dir(dir.path.join("destdir").join("nested")).unwrap();

    let (mut core, mut frontend) = core_for_real_copy(&dir.path);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    move_cursor_to_item_labelled(&mut core, &mut frontend, "a.txt");
    core.handle_intent(Intent::ShowActions);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    move_cursor_to_bid_labelled(&mut core, "Copy");
    core.handle_intent(Intent::Activate); // pushes the destination Layer: [destdir]
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    assert!(core.top_layer().pending_argument().is_some());

    move_cursor_to_item_labelled(&mut core, &mut frontend, "destdir");
    core.handle_intent(Intent::TextCursorRight); // drill into destdir — must not pick it
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    assert_eq!(
        core.last_outcome(),
        None,
        "drilling must not have invoked copy"
    );
    assert!(
        !dir.path.join("destdir").join("a.txt").exists(),
        "drilling must not have picked destdir either"
    );
    assert!(
        core.top_layer().pending_argument().is_some(),
        "the pushed Layer must still be resolving the same pending argument"
    );

    move_cursor_to_item_labelled(&mut core, &mut frontend, "nested");
    core.handle_intent(Intent::Activate); // Enter still picks
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    assert_eq!(core.last_outcome(), Some(&Ok(Outcome::Succeeded)));
    assert!(
        dir.path
            .join("destdir")
            .join("nested")
            .join("a.txt")
            .exists(),
        "picking \"nested\" after drilling into destdir must land the copy there"
    );
}

// --- Controls: Back (§3.3, §4.2, §9.1) -----------------------------------

/// §9.1: the root Layer has nowhere to go back to, so it carries no Back
/// Control at all — not even Core's own default.
#[test]
fn the_root_layer_has_no_back_control() {
    let (mut core, mut frontend) = core_with_items(&["a", "b"]);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    let transcript = frontend.transcript();
    let labels: Vec<&str> = transcript
        .last()
        .unwrap()
        .iter()
        .map(|card| card.spec.primary.as_str())
        .collect();
    assert!(
        !labels.contains(&"Back"),
        "the root Layer must not carry a Back Control"
    );
}

/// §9.1: an action Layer is a flow Layer, not a spatial one — there is a
/// step behind it, not a location, so it gets no Back Control either.
#[test]
fn an_action_layer_has_no_back_control() {
    let (mut core, mut frontend) = core_with_activatable_items(&["a", "b"]);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    core.handle_intent(Intent::CursorDown);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::ShowActions);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    let transcript = frontend.transcript();
    let labels: Vec<&str> = transcript
        .last()
        .unwrap()
        .iter()
        .map(|card| card.spec.primary.as_str())
        .collect();
    assert!(
        !labels.contains(&"Back"),
        "an action Layer must not carry a Back Control"
    );
}

/// §2, §7.1: a freshly populated Layer already has a Cursor, with no
/// `Intent` sent to put it there, and that default lands on the first
/// card that is eligible — Back declares it is not (§10.6), so the very
/// first render of a drilled-into Layer must skip over it rather than
/// landing there.
#[test]
fn the_cursor_on_a_fresh_container_bound_layer_lands_on_the_first_item_not_back() {
    let mut containers = BTreeMap::new();
    containers.insert(
        ItemId::from_str("dir-a"),
        vec![tree_file("a-file"), tree_file("b-file")],
    );
    let (mut core, mut frontend, _search_calls, _children_calls) =
        core_with_tree(vec![tree_dir("dir-a")], containers);
    let presentation = core.render(); // root cursor already on "dir-a"
    frontend.present(presentation.entry, presentation.cards);

    core.handle_intent(Intent::Activate); // enter dir-a; no CursorDown sent inside it
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    let transcript = frontend.transcript();
    let last = cursor_card(transcript.last().unwrap()).unwrap();
    assert_eq!(
        last.spec.primary, "a-file",
        "the default landing spot must be the first item, not Back — established without any cursor movement inside dir-a"
    );
}

/// §10.6: Back's survival is independent of what a query narrows down to
/// — it is Core-authored, not part of the searched result set, so it
/// remains even when nothing else does.
#[test]
fn back_survives_a_query_that_matches_nothing_else() {
    let mut containers = BTreeMap::new();
    containers.insert(ItemId::from_str("dir-a"), vec![tree_file("apple")]);
    let (mut core, mut frontend, _search_calls, _children_calls) =
        core_with_tree(vec![tree_dir("dir-a")], containers);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    core.handle_intent(Intent::CursorDown); // root cursor -> dir-a
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::Activate); // enter dir-a
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    core.handle_intent(Intent::Insert('z')); // matches nothing in dir-a
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    let transcript = frontend.transcript();
    let labels: Vec<&str> = transcript
        .last()
        .unwrap()
        .iter()
        .map(|card| card.spec.primary.as_str())
        .collect();
    assert_eq!(
        labels,
        ["Back"],
        "Back must remain even though nothing else matches"
    );
}

/// §3.3, §4.2: activating Back is a different gesture from Escape but
/// must reach the identical effect — popping the Layer and restoring the
/// parent exactly as it was left (§9.1).
#[test]
fn activating_back_pops_the_layer_and_restores_the_parent_exactly() {
    let mut containers = BTreeMap::new();
    containers.insert(ItemId::from_str("dir-a"), vec![tree_file("a-file")]);
    let (mut core, mut frontend, _search_calls, _children_calls) =
        core_with_tree(vec![tree_dir("dir-a"), tree_dir("dir-b")], containers);
    let presentation = core.render(); // root cursor already on "dir-a" (§2, §7.1)
    frontend.present(presentation.entry, presentation.cards);

    core.handle_intent(Intent::Activate); // enter dir-a; its own cursor lands on "a-file" automatically
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::CursorUp); // moves onto Back, dir-a's first card
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    let outcome = core.handle_intent(Intent::Activate); // activates Back
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    assert_eq!(
        outcome,
        IntentOutcome::Continue,
        "popping a non-root Layer must not signal exit"
    );
    assert!(
        core.top_layer().container().is_none(),
        "activating Back must land back at the root"
    );

    let transcript = frontend.transcript();
    let last = cursor_card(transcript.last().unwrap()).unwrap();
    assert_eq!(
        last.spec.primary, "dir-a",
        "the root's cursor must be exactly where it was left before drilling in"
    );
}

/// §9.1: escape's semantics are unconditional — a Layer with no Back
/// Control at all (the root has none) still pops on Escape, here shown by
/// exiting, which is what popping the root means.
#[test]
fn escape_still_pops_a_layer_with_no_back_control() {
    let (mut core, _frontend) = core_with_items(&["a"]);

    let outcome = core.handle_intent(Intent::Back);
    let _ = core.render();
    assert_eq!(
        outcome,
        IntentOutcome::Exited,
        "Escape must still pop — here, exit — with no Back Control shown"
    );
}

/// §9.1: Back's presentation is asked of whoever owns the destination
/// Layer. The real files Provider has its own idiom (`..`); the
/// `TreeProvider` used elsewhere in this file never overrides
/// `back_presentation`, so every other Back-bearing test above already
/// exercises Core's own default — this test is the other half, the case
/// where an owner actually answers.
#[test]
fn backs_presentation_comes_from_the_destination_layers_owner_when_it_has_one() {
    let dir = std::env::temp_dir().join(format!(
        "manifold-core-back-presentation-test-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    let files_provider = manifold_provider_files::FilesProvider::from_dir(&dir).unwrap();

    let mut frontend = RecordingFrontend::new();
    let mut core = Core::new(
        vec![Box::new(files_provider)],
        vec![Box::new(FileAdapter), Box::new(ContainerAdapter)],
        Vec::new(),
    )
    .expect("the files Provider and both capabilities must construct without conflict");
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    core.handle_intent(Intent::CursorDown); // root cursor -> "sub"
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::Activate); // enter "sub"
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    let transcript = frontend.transcript();
    let back = transcript
        .last()
        .unwrap()
        .iter()
        .find(|card| card.spec.primary == "..")
        .expect("the files Provider's own idiom, \"..\", must be Back's label");
    assert_eq!(
        back.spec.glyph, "\u{f060}",
        "the files Provider's idiom applies to the glyph too"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

// --- The Cursor is established, not merely moved (§2, §7.1) -------------

/// §2: "the Cursor is where the user is — exactly one card, always." A
/// populated Layer with no Cursor is a state the model does not permit,
/// so a fresh Layer must already have one the moment its cards are known
/// — here, the very first `render`, before any `Intent` has ever been
/// sent.
#[test]
fn a_freshly_populated_layer_has_a_cursor_before_any_intent_is_sent() {
    let (mut core, mut frontend) = core_with_items(&["a", "b", "c"]);

    let presentation = core.render(); // no Intent sent yet
    frontend.present(presentation.entry, presentation.cards);

    assert_eq!(
        core.cursor().current(),
        Some(&CardKey::Item(ItemId::from_str("a"))),
        "Core's own Cursor must already be established"
    );
    let transcript = frontend.transcript();
    let marked = cursor_card(transcript.last().unwrap());
    assert_eq!(
        marked.map(|card| card.spec.primary.as_str()),
        Some("a"),
        "the Frontend must already see a card marked as the Cursor"
    );
}

/// §7.1, §10.6: the total form of the default-cursor rule — "the first
/// eligible card, or the first card of any kind when none are eligible"
/// — has to answer even when every card present is a Control. A
/// container-bound Layer whose directory is empty has exactly this
/// shape: Back is its only card, and Back declares itself ineligible.
#[test]
fn a_layer_whose_cards_are_all_controls_still_has_a_cursor() {
    let mut containers = BTreeMap::new();
    containers.insert(ItemId::from_str("dir-a"), Vec::new());
    let (mut core, mut frontend, _search_calls, _children_calls) =
        core_with_tree(vec![tree_dir("dir-a")], containers);
    let presentation = core.render(); // root cursor already on "dir-a"
    frontend.present(presentation.entry, presentation.cards);

    core.handle_intent(Intent::Activate); // enter dir-a; it has no children at all
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    assert_eq!(
        core.cursor().current(),
        Some(&CardKey::Control(ControlId::from_str("back"))),
        "with nothing eligible, the Cursor must still land on the one card present"
    );
    let transcript = frontend.transcript();
    let last = transcript.last().unwrap();
    assert_eq!(last.len(), 1, "Back must be the only card");
    assert!(
        last[0].cursor,
        "the Frontend must see Back itself marked as the Cursor"
    );
}

/// §7.1: typing a query is a result-set replacement like any other —
/// narrowing all the way to nothing still leaves the Cursor set, because
/// Back (Core-authored, outside the searched set entirely) is still
/// there to land on.
#[test]
fn typing_that_narrows_the_result_set_to_nothing_still_leaves_a_cursor_set() {
    let mut containers = BTreeMap::new();
    containers.insert(ItemId::from_str("dir-a"), vec![tree_file("apple")]);
    let (mut core, _frontend, _search_calls, _children_calls) =
        core_with_tree(vec![tree_dir("dir-a")], containers);
    let _ = core.render();

    core.handle_intent(Intent::Activate); // enter dir-a; cursor lands on "apple"
    let _ = core.render();
    assert_eq!(
        core.cursor().current(),
        Some(&CardKey::Item(ItemId::from_str("apple")))
    );

    core.handle_intent(Intent::Insert('z')); // matches nothing in dir-a
    let _ = core.render();

    assert_eq!(
        core.cursor().current(),
        Some(&CardKey::Control(ControlId::from_str("back"))),
        "narrowing to nothing must not leave the Cursor unset — Back is still there"
    );
}

// §4.2's invocation path, end to end: Core → Adapter (produces request) →
// Core (resolves Integrator) → Integrator. The repository capability
// (`manifold-adapter-repository`) and the git Integrator
// (`manifold-integrator-git`) are the concrete pair this slice builds;
// these tests drive them through Core exactly as a Frontend would, via
// `Intent`s alone, never by calling either crate directly.

/// An item carrying the `path` facet *and* attribute (§3.2). Every
/// fixture above this point only ever needed the facet — `FileAdapter`
/// and `ContainerAdapter` bid on shape alone — but the repository
/// capability's `invoke` reads the actual path back out of the item to
/// build a request, so its own tests need one that carries both.
fn item_with_path_attribute(name: &str, path: &std::path::Path) -> Item {
    let mut attributes = BTreeMap::new();
    attributes.insert(
        AttributeName::new("path"),
        Attribute::Path(path.to_path_buf()),
    );
    Item {
        facets: [Facet("path".to_string())].into_iter().collect(),
        attributes,
        ..item(name)
    }
}

fn core_with_repository_capability(
    items: Vec<Item>,
    integrators: Vec<Box<dyn manifold_integrator::Integrator>>,
) -> (Core, RecordingFrontend) {
    let frontend = RecordingFrontend::new();
    let core = Core::new(
        vec![Box::new(FixedProvider { items })],
        vec![Box::new(RepositoryAdapter)],
        integrators,
    )
    .expect("the repository capability must construct without conflict");
    (core, frontend)
}

/// Drives the Cursor onto the one bid card an action Layer holds and
/// activates it — the shape every test below shares: push the action
/// Layer, then invoke the single card on it.
fn push_and_invoke_the_only_bid_action(core: &mut Core) {
    core.handle_intent(Intent::ShowActions);
    let _ = core.render();
    assert!(
        matches!(core.top_layer().kind(), LayerKind::Item { .. }),
        "repository-state is never a default action, so Activate must open the action Layer"
    );
    core.handle_intent(Intent::Activate); // invokes the (only) bid card the Cursor already starts on
    let _ = core.render();
}

/// This project's own working tree (`CARGO_MANIFEST_DIR` is
/// `crates/core`, itself inside the `manifold` repository) stands in for
/// "a real repository" — no repository is constructed by this test, and
/// nothing here spawns `git` or touches `gix` directly; Core only ever
/// sees the path.
fn this_crates_repository_path() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// A Provider that uses only the role-level source contract. It knows the
/// repository question and response shape, but neither Core nor which
/// Integrator Core selects to answer it.
struct RepositorySourcingProvider {
    path: std::path::PathBuf,
    received: Rc<RefCell<Option<RepositoryDescription>>>,
}

impl Provider for RepositorySourcingProvider {
    fn search(
        &self,
        _query: &str,
        _modifiers: &[manifold_vocab::ModifierId],
        source: &dyn SourceAccess,
    ) -> SearchResult {
        let response = source.source(&SourceRequest {
            kind: RequestKind("repository-description".into()),
            payload: Box::new(RepositoryDescriptionRequest {
                path: self.path.clone(),
            }),
        });
        let description = response.and_then(|response| {
            response
                .payload
                .downcast::<RepositoryDescription>()
                .map(|description| *description)
                .map_err(|_| Unavailable::Failed)
        });
        match description {
            Ok(description) => {
                *self.received.borrow_mut() = Some(description);
                SearchResult::default()
            }
            Err(reason) => SearchResult {
                items: Vec::new(),
                reason: Some(reason),
            },
        }
    }
}

#[test]
fn a_provider_sources_a_repository_description_through_core_without_naming_an_integrator() {
    let root = this_crates_repository_path()
        .ancestors()
        .nth(2)
        .expect("crates/core must be nested below the workspace root")
        .to_path_buf();
    let received = Rc::new(RefCell::new(None));
    let mut core = Core::new(
        vec![Box::new(RepositorySourcingProvider {
            path: root.clone(),
            received: received.clone(),
        })],
        Vec::new(),
        vec![Box::new(GitIntegrator)],
    )
    .expect("the source Provider and Integrator must construct");

    let _ = core.render();

    let description = received
        .borrow()
        .clone()
        .expect("the Provider must receive Core's source response");
    assert_eq!(description.worktree, root);
}

#[test]
fn files_provider_sources_filesystem_entries_through_core() {
    let directory = std::env::temp_dir().join(format!(
        "manifold-files-source-routing-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("sourced-entry.txt"), b"").unwrap();
    let mut core = Core::new(
        vec![Box::new(
            manifold_provider_files::FilesProvider::from_dir(&directory).unwrap(),
        )],
        Vec::new(),
        vec![Box::new(FilesystemIntegrator::default())],
    )
    .expect("the files Provider and filesystem Integrator must construct");

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        let presentation = core.set_buffer("sourced-entry");
        if presentation
            .cards
            .iter()
            .any(|card| card.spec.primary == "sourced-entry.txt")
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "filesystem source did not arrive"
        );
    }

    let _ = std::fs::remove_dir_all(&directory);
}

struct WrongSourceResponse;

impl SourceAccess for WrongSourceResponse {
    fn source(&self, _request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        Ok(SourceResponse {
            payload: Box::new(()),
        })
    }
}

#[test]
fn a_provider_reports_failed_when_a_source_response_has_the_wrong_payload() {
    let received = Rc::new(RefCell::new(None));
    let provider = RepositorySourcingProvider {
        path: std::path::PathBuf::new(),
        received,
    };

    let result = provider.search("", &[], &WrongSourceResponse);

    assert_eq!(result.reason, Some(Unavailable::Failed));
}

#[test]
fn invoking_the_repository_action_against_a_real_repository_reports_no_unavailability() {
    let path = this_crates_repository_path();
    let (mut core, _frontend) = core_with_repository_capability(
        vec![item_with_path_attribute("a", &path)],
        vec![Box::new(GitIntegrator)],
    );
    let _ = core.render();

    push_and_invoke_the_only_bid_action(&mut core);

    assert_eq!(
        core.last_outcome(),
        Some(&Ok(Outcome::Succeeded)),
        "an Integrator bound to serve the request, invoked on a real repository, must not report unavailability"
    );
    assert!(
        matches!(core.top_layer().kind(), LayerKind::Scope { .. }),
        "a successful invocation unwinds the action Layer it was built from, subject-gone or not"
    );
}

/// The bid cards an action Layer holds for whichever item the Cursor is
/// on — pushed by `Activate` when the subject's kind has no default
/// (`repository-state` never is one), the same push
/// `push_and_invoke_the_only_bid_action` drives further.
fn bid_action_ids(core: &Core) -> Vec<ActionId> {
    let LayerKind::Item { actions, .. } = core.top_layer().kind() else {
        panic!("expected an Action layer");
    };
    actions.iter().map(|action| action.id.clone()).collect()
}

/// §6.1's first checkpoint, §17's own conformance target: a file inside a
/// worktree is offered the repository action.
#[test]
fn a_file_inside_a_worktree_is_offered_the_repository_action() {
    let path = this_crates_repository_path();
    let (mut core, _frontend) = core_with_repository_capability(
        vec![item_with_path_attribute("a", &path)],
        vec![Box::new(GitIntegrator)],
    );
    let _ = core.render();

    core.handle_intent(Intent::Activate);
    let _ = core.render();

    assert_eq!(
        bid_action_ids(&core),
        vec![ActionId::from_str("repository-state")]
    );
}

/// §11.1: the worktree premise is a relevance question, so a false answer
/// omits the repository action rather than adding ordinary directories to
/// the action Layer as unavailable noise.
#[test]
fn a_file_outside_any_worktree_does_not_offer_the_repository_action() {
    let dir = std::env::temp_dir().join(format!(
        "manifold-core-repository-outside-any-repo-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();

    let (mut core, _frontend) = core_with_repository_capability(
        vec![item_with_path_attribute("a", &dir)],
        vec![Box::new(GitIntegrator)],
    );
    let _ = core.render();

    core.handle_intent(Intent::Activate);
    let _ = core.render();

    assert!(
        bid_action_ids(&core).is_empty(),
        "a failed not-relevant premise must omit the action"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

struct PremiseAdapter {
    failure: PremiseFailure,
}

impl Adapter for PremiseAdapter {
    fn actions(&self, _subject: &[Item]) -> Vec<Action> {
        vec![Action {
            id: ActionId::from_str("premised-action"),
            label: "Premised action".to_string(),
            glyph: "?".to_string(),
            performer: Performer::Integrator,
            disposition: manifold_vocab::Disposition::Stay,
            exposure: Exposure::ActionLayer,
            premises: vec![PremiseRequest::new(
                RequestKind("test-premise".into()),
                self.failure,
                (),
            )],
            unavailable: None,
            argument: None,
        }]
    }
}

struct FailedPremiseIntegrator;

impl manifold_integrator::Integrator for FailedPremiseIntegrator {
    fn serves(&self) -> Vec<RequestKind> {
        Vec::new()
    }

    fn invoke(&self, _request: &manifold_vocab::InvocationRequest) -> Result<Outcome, Unavailable> {
        Err(Unavailable::NotApplicable)
    }

    fn probes(&self) -> Vec<RequestKind> {
        vec![RequestKind("test-premise".into())]
    }

    fn probe(&self, _request: &PremiseRequest) -> Result<bool, Unavailable> {
        Err(Unavailable::NotRunning)
    }
}

#[test]
fn a_not_relevant_premise_failure_omits_the_action() {
    let mut core = Core::new(
        Vec::new(),
        vec![Box::new(PremiseAdapter {
            failure: PremiseFailure::NotRelevant,
        })],
        vec![Box::new(FailedPremiseIntegrator)],
    )
    .unwrap();

    assert!(core.actions_for(&[item("subject")]).is_empty());
}

#[test]
fn an_unavailable_premise_failure_presents_the_action_with_its_reason() {
    let mut core = Core::new(
        Vec::new(),
        vec![Box::new(PremiseAdapter {
            failure: PremiseFailure::Unavailable,
        })],
        vec![Box::new(FailedPremiseIntegrator)],
    )
    .unwrap();

    let actions = core.actions_for(&[item("subject")]);
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].unavailable, Some(Unavailable::NotRunning));
}

struct PromotedActionAdapter {
    invoked_subject: Rc<RefCell<Option<ItemId>>>,
}

impl Adapter for PromotedActionAdapter {
    fn actions(&self, subject: &[Item]) -> Vec<Action> {
        let Some(subject) = subject.first() else {
            return Vec::new();
        };
        if subject.identity != ItemId::from_str("player") {
            return Vec::new();
        }
        vec![
            Action {
                id: ActionId::from_str("ordinary-action"),
                label: "Ordinary".to_string(),
                glyph: "o".to_string(),
                performer: Performer::Integrator,
                disposition: manifold_vocab::Disposition::Stay,
                exposure: Exposure::ActionLayer,
                premises: Vec::new(),
                unavailable: None,
                argument: None,
            },
            Action {
                id: ActionId::from_str("promoted-action"),
                label: "Promoted".to_string(),
                glyph: "p".to_string(),
                performer: Performer::Integrator,
                disposition: manifold_vocab::Disposition::Stay,
                exposure: Exposure::SelectionViewSection(SectionId("playback".to_string())),
                premises: vec![PremiseRequest::new(
                    RequestKind("counted-premise".into()),
                    PremiseFailure::Unavailable,
                    (),
                )],
                unavailable: None,
                argument: None,
            },
        ]
    }

    fn invoke(
        &self,
        action_id: &ActionId,
        subject: &[Item],
        _argument: Option<manifold_vocab::Argument<'_>>,
    ) -> Vec<manifold_vocab::InvocationRequest> {
        if action_id == &ActionId::from_str("promoted-action") {
            *self.invoked_subject.borrow_mut() = subject.first().map(|item| item.identity.clone());
        }
        Vec::new()
    }
}

struct CountingPremiseIntegrator(Arc<AtomicUsize>);

impl manifold_integrator::Integrator for CountingPremiseIntegrator {
    fn serves(&self) -> Vec<RequestKind> {
        Vec::new()
    }

    fn invoke(&self, _request: &manifold_vocab::InvocationRequest) -> Result<Outcome, Unavailable> {
        Ok(Outcome::Succeeded)
    }

    fn probes(&self) -> Vec<RequestKind> {
        vec![RequestKind("counted-premise".into())]
    }

    fn probe(&self, _request: &PremiseRequest) -> Result<bool, Unavailable> {
        self.0.fetch_add(1, Ordering::Relaxed);
        Ok(true)
    }

    fn probe_freshness(&self, _kind: RequestKind) -> Duration {
        Duration::from_secs(1)
    }
}

#[test]
fn promoted_actions_surface_and_invoke_their_own_subject_without_cursor_probes() {
    let invoked_subject = Rc::new(RefCell::new(None));
    let premise_checks = Arc::new(AtomicUsize::new(0));
    let mut core = Core::new(
        vec![Box::new(SectionProvider {
            section: Section {
                id: SectionId("playback".to_string()),
                heading: "Playback".to_string(),
                holds_in_search: false,
            },
            items: vec![item("player"), item("queue-a"), item("queue-b")],
            assigned: vec![ItemId::from_str("player")],
        })],
        vec![Box::new(PromotedActionAdapter {
            invoked_subject: Rc::clone(&invoked_subject),
        })],
        vec![Box::new(CountingPremiseIntegrator(Arc::clone(
            &premise_checks,
        )))],
    )
    .unwrap();

    let presentation = core.render();
    let playback = presentation
        .sections
        .iter()
        .find(|section| section.heading.as_deref() == Some("Playback"))
        .expect("the promoted action declares the playback section");
    assert_eq!(
        playback
            .cards
            .iter()
            .map(|card| card.spec.primary.as_str())
            .collect::<Vec<_>>(),
        ["player", "Promoted"]
    );
    assert!(
        presentation
            .cards
            .iter()
            .all(|card| card.spec.primary != "Ordinary"),
        "an action-layer-only declaration must not leak into a Scope section"
    );
    assert_eq!(premise_checks.load(Ordering::Relaxed), 1);

    for _ in 0..3 {
        core.handle_intent(Intent::CursorDown);
        let _ = core.render();
    }
    assert_eq!(
        premise_checks.load(Ordering::Relaxed),
        1,
        "cursor renders must not re-check a promoted action's premise"
    );

    core.handle_intent(Intent::Activate);
    assert_eq!(*invoked_subject.borrow(), Some(ItemId::from_str("player")));
}

/// A fake Integrator that always answers the worktree premise `true` but
/// declares no request kind it serves — used to exercise
/// §4.1's "no Integrator serves this" answer specifically at the
/// *invocation* step, now that a bound-but-silent-on-invoke Integrator is
/// the only way to reach that step at all: with none bound whatsoever,
/// the premise itself cannot resolve (see the "outside any worktree"
/// test above), so the action is never offered in the first place.
struct WorktreeOnlyIntegrator;

impl manifold_integrator::Integrator for WorktreeOnlyIntegrator {
    fn serves(&self) -> Vec<manifold_vocab::RequestKind> {
        Vec::new()
    }

    fn invoke(&self, _request: &manifold_vocab::InvocationRequest) -> Result<Outcome, Unavailable> {
        Err(Unavailable::NotApplicable)
    }

    fn probes(&self) -> Vec<manifold_vocab::RequestKind> {
        vec![manifold_vocab::RequestKind("worktree".into())]
    }

    fn probe(&self, _request: &manifold_vocab::PremiseRequest) -> Result<bool, Unavailable> {
        Ok(true)
    }
}

/// §4.2, §4.1: with the premise answered but no Integrator bound to serve
/// the *invocation* itself, "no Integrator serves this" is a legitimate,
/// permanent answer for this deployment — not a placeholder — and Core
/// reports it through §11.5's closed reason set without ever having
/// named `manifold-integrator-git` to reach that conclusion (it is not
/// even linked into this test's Core).
#[test]
fn a_request_no_bound_integrator_serves_reports_unavailability() {
    let path = this_crates_repository_path();
    let (mut core, _frontend) = core_with_repository_capability(
        vec![item_with_path_attribute("a", &path)],
        vec![Box::new(WorktreeOnlyIntegrator)],
    );
    let _ = core.render();

    push_and_invoke_the_only_bid_action(&mut core);

    assert_eq!(core.last_outcome(), Some(&Err(Unavailable::NotApplicable)));
}

/// A fake Integrator whose worktree answer is read from a shared flag, so
/// a test can flip the world between two checkpoints — and whose
/// freshness is always zero, so the flip is never masked by a cached
/// answer.
struct FlakyWorktreeIntegrator {
    still_a_worktree: Arc<Mutex<bool>>,
}

impl manifold_integrator::Integrator for FlakyWorktreeIntegrator {
    fn serves(&self) -> Vec<manifold_vocab::RequestKind> {
        vec![manifold_vocab::RequestKind("repository-state".into())]
    }

    fn invoke(&self, request: &manifold_vocab::InvocationRequest) -> Result<Outcome, Unavailable> {
        request
            .payload
            .downcast_ref::<RepositoryStateRequest>()
            .map(|_| Outcome::Succeeded)
            .ok_or(Unavailable::Failed)
    }

    fn probes(&self) -> Vec<manifold_vocab::RequestKind> {
        vec![manifold_vocab::RequestKind("worktree".into())]
    }

    fn probe(&self, _request: &manifold_vocab::PremiseRequest) -> Result<bool, Unavailable> {
        Ok(*self
            .still_a_worktree
            .lock()
            .expect("worktree flag mutex poisoned"))
    }
}

/// §6.1's two checkpoints, distinctly: a premise that held when the
/// action was offered and no longer holds when it is invoked is reported
/// as the premise failing (`Unavailable::NotApplicable`) — never reaching
/// `FlakyWorktreeIntegrator::invoke`, which would report `Ok(())` if it
/// were ever asked. Nothing about this Integrator's `invoke` changes
/// between the two `Activate`s below; only the premise does, which is
/// exactly what isolates the second checkpoint's own behaviour from
/// whatever invocation itself would have reported.
#[test]
fn a_premise_that_held_at_the_first_checkpoint_and_fails_at_the_second_reports_that_distinctly() {
    let still_a_worktree = Arc::new(Mutex::new(true));
    let path = this_crates_repository_path();
    let (mut core, _frontend) = core_with_repository_capability(
        vec![item_with_path_attribute("a", &path)],
        vec![Box::new(FlakyWorktreeIntegrator {
            still_a_worktree: still_a_worktree.clone(),
        })],
    );
    let _ = core.render();

    core.handle_intent(Intent::ShowActions);
    let _ = core.render();
    assert_eq!(
        bid_action_ids(&core),
        vec![ActionId::from_str("repository-state")],
        "the premise holds, so the action must be offered"
    );

    *still_a_worktree
        .lock()
        .expect("worktree flag mutex poisoned") = false; // the world moves between offer and invoke

    core.handle_intent(Intent::Activate); // invokes the bid card; the second checkpoint re-checks
    let _ = core.render();

    assert_eq!(
        core.last_outcome(),
        Some(&Err(Unavailable::NotApplicable)),
        "a premise that no longer holds at invocation must be reported distinctly from a handler failure"
    );
}

/// A fake Integrator that counts how many times its worktree premise is
/// asked, with a configurable freshness policy — used both to prove
/// several cards sharing a directory share one probe, and that a probe
/// answer is not reused past its declared freshness.
struct CountingWorktreeIntegrator {
    calls: Arc<Mutex<u32>>,
    freshness: std::time::Duration,
}

impl manifold_integrator::Integrator for CountingWorktreeIntegrator {
    fn serves(&self) -> Vec<manifold_vocab::RequestKind> {
        vec![manifold_vocab::RequestKind("repository-state".into())]
    }

    fn invoke(&self, request: &manifold_vocab::InvocationRequest) -> Result<Outcome, Unavailable> {
        request
            .payload
            .downcast_ref::<RepositoryStateRequest>()
            .map(|_| Outcome::Succeeded)
            .ok_or(Unavailable::Failed)
    }

    fn probes(&self) -> Vec<manifold_vocab::RequestKind> {
        vec![manifold_vocab::RequestKind("worktree".into())]
    }

    fn probe(&self, _request: &manifold_vocab::PremiseRequest) -> Result<bool, Unavailable> {
        *self.calls.lock().expect("worktree count mutex poisoned") += 1;
        Ok(true)
    }

    fn probe_freshness(&self, _kind: manifold_vocab::RequestKind) -> std::time::Duration {
        self.freshness
    }
}

/// §6.2: nothing may probe speculatively. Constructing `Core` and taking
/// its first frame (`render`, the same call a real Frontend makes before
/// reading any input) must not touch the Integrator at all — a probe only
/// ever runs from a checkpoint that is actually deciding whether to offer
/// or invoke something, and nothing has asked either question yet.
#[test]
fn nothing_probes_before_something_asks() {
    let calls = Arc::new(Mutex::new(0u32));
    let path = this_crates_repository_path();
    let (mut core, _frontend) = core_with_repository_capability(
        vec![item_with_path_attribute("a", &path)],
        vec![Box::new(CountingWorktreeIntegrator {
            calls: calls.clone(),
            freshness: std::time::Duration::from_secs(60),
        })],
    );

    let _ = core.render();

    assert_eq!(
        *calls.lock().expect("worktree count mutex poisoned"),
        0,
        "the first frame must not probe anything the Cursor has not yet asked about"
    );
}

/// §6, §6.2: several cards in one directory resolve the repository
/// premise without one probe per card. `gix`'s own discovery walks
/// upward from a directory, so a plain file's premise is asked about its
/// *parent* (`manifold-adapter-repository`'s own doc comment) — three
/// sibling files therefore produce the identical `PremiseRequest`, and
/// Core's cache (keyed on that request, §6.2) answers the second and
/// third from the first without asking the Integrator again.
#[test]
fn several_cards_in_one_directory_resolve_the_premise_without_one_probe_per_card() {
    let calls = Arc::new(Mutex::new(0u32));
    let dir = this_crates_repository_path();
    let siblings: Vec<Item> = ["a", "b", "c"]
        .iter()
        .map(|name| item_with_path_attribute(name, &dir.join(name)))
        .collect();

    let (mut core, _frontend) = core_with_repository_capability(
        siblings.clone(),
        vec![Box::new(CountingWorktreeIntegrator {
            calls: calls.clone(),
            freshness: std::time::Duration::from_secs(60),
        })],
    );
    let _ = core.render();

    for sibling in &siblings {
        let actions = core.actions_for(std::slice::from_ref(sibling));
        assert_eq!(
            actions.len(),
            1,
            "each sibling file must still be offered the action on its own"
        );
    }

    assert!(
        (*calls.lock().expect("worktree count mutex poisoned") as usize) < siblings.len(),
        "expected fewer probes ({}) than cards ({})",
        calls.lock().expect("worktree count mutex poisoned"),
        siblings.len()
    );
}

/// §6.2: a probe answer is not reused past its declared freshness. With
/// freshness zero, asking twice must probe twice — the mirror image of
/// the sharing test above, which uses a freshness long enough that its
/// second and third asks are cache hits.
#[test]
fn a_probe_answer_is_not_reused_past_its_declared_freshness() {
    let calls = Arc::new(Mutex::new(0u32));
    let path = this_crates_repository_path();
    let item = item_with_path_attribute("a", &path);
    let (mut core, _frontend) = core_with_repository_capability(
        vec![item.clone()],
        vec![Box::new(CountingWorktreeIntegrator {
            calls: calls.clone(),
            freshness: std::time::Duration::ZERO,
        })],
    );
    let _ = core.render();

    core.actions_for(std::slice::from_ref(&item));
    core.actions_for(std::slice::from_ref(&item));

    assert_eq!(
        *calls.lock().expect("worktree count mutex poisoned"),
        2,
        "a probe declared with zero freshness must be asked again every time"
    );
}

// --- Outcomes (§11's last paragraph, §5.13) ------------------------------
//
// An Integrator's `invoke` reports a structural fact — success, or
// success-and-the-subject-is-gone — and Core is the only thing that acts
// on it: popping whichever Layer's fixed subject just vanished, then
// re-querying eagerly. These tests drive the real delete pipeline
// end to end (`FileAdapter` → `FilesystemIntegrator`) against a scratch
// directory each test builds and tears down itself, never a real home
// directory.

/// A uniquely named directory under the OS temp dir, built and torn down
/// by the test itself — the same shape `manifold-provider-files`'s own
/// `TempDir` uses, duplicated here rather than shared across a crate
/// boundary for one helper.
struct ScratchDir {
    path: std::path::PathBuf,
}

impl ScratchDir {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "manifold-core-outcomes-{label}-{}-{}",
            std::process::id(),
            label.len()
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Builds a Core wired for a real delete: the files Provider rooted at
/// `dir`, `FileAdapter` to declare Copy/Delete, and `FilesystemIntegrator`
/// to actually carry Delete out. The same combination `manifold-raw`'s
/// own wiring uses, assembled here instead of invented for the test.
///
/// `dir` must contain exactly one entry, a subdirectory named `sub`
/// holding whatever files the test wants to delete — never a file at the
/// root directly. `FilesProvider::search` (the root listing) reads its
/// directory once, at construction, and never again (its own doc
/// comment: "read once, hold what was read"); only `Provider::children`
/// (a container query, used once a Layer is drilled into `sub`) re-reads
/// the filesystem on every call. A delete's eager re-query (§7.1, §11's
/// popping section) therefore only has something real to observe one
/// level in — at the root it would silently pass against a listing that
/// was never going to change.
fn core_for_real_delete(dir: &std::path::Path) -> (Core, RecordingFrontend) {
    let frontend = RecordingFrontend::new();
    let provider = manifold_provider_files::FilesProvider::from_dir(dir)
        .expect("the scratch directory must be readable");
    let core = Core::new(
        vec![Box::new(provider)],
        // `ContainerAdapter` too, alongside `FileAdapter`: entering
        // "sub" is `Activate` resolving a Directory's default action
        // (§4.3), and only `ContainerAdapter` claims one — without it,
        // "sub" would fall back to opening its own action Layer instead
        // of being drilled into.
        vec![Box::new(FileAdapter), Box::new(ContainerAdapter)],
        vec![Box::new(FilesystemIntegrator::default())],
    )
    .expect("the files Provider and both capabilities must construct without conflict");
    (core, frontend)
}

/// Drills from the root into `sub` — the one entry `core_for_real_delete`
/// requires to be there — landing the resulting container-bound Scope
/// layer's own Cursor on its first real item (§2, §7.1: a freshly
/// populated Layer already has a Cursor, skipping Back).
fn drill_into_sub(core: &mut Core) {
    let _ = core.render(); // root lists exactly ["sub"]; cursor already on it
    core.handle_intent(Intent::Activate); // enters sub via children_of, a real, fresh read
    let _ = core.render();
    assert!(
        core.top_layer().container().is_some(),
        "drilling into \"sub\" must produce a container-bound Layer"
    );
}

/// Drives the Cursor onto whichever bid card in the action Layer has
/// `label`, the same "find the card, then activate it" shape
/// `push_and_invoke_the_only_bid_action` uses for the single-card case —
/// this one exists because `FileAdapter` bids two cards (Copy and
/// Delete), and a test needs the second.
fn move_cursor_to_bid_labelled(core: &mut Core, label: &str) {
    loop {
        let LayerKind::Item {
            actions, cursor, ..
        } = core.top_layer().kind()
        else {
            panic!("expected an Action layer");
        };
        let on_target = cursor
            .current()
            .and_then(|key| match key {
                CardKey::Action(id) => actions.iter().find(|action| &action.id == id),
                _ => None,
            })
            .is_some_and(|action| action.label == label);
        if on_target {
            return;
        }
        core.handle_intent(Intent::CursorDown);
        let _ = core.render();
    }
}

fn activate_delete(core: &mut Core) {
    core.handle_intent(Intent::Activate);
    let _ = core.render();
    assert!(matches!(
        core.top_layer().kind(),
        LayerKind::Confirmation { .. }
    ));
    assert_eq!(
        core.cursor().current(),
        Some(&CardKey::Control(ControlId::from_str("cancel"))),
        "Cancel is the preferred confirmation Control"
    );
}

fn confirm_delete(core: &mut Core) {
    core.handle_intent(Intent::CursorDown);
    let _ = core.render();
    assert_eq!(
        core.cursor().current(),
        Some(&CardKey::Control(ControlId::from_str("confirm")))
    );
    core.handle_intent(Intent::Activate);
    let _ = core.render();
}

#[test]
fn invoking_delete_on_a_file_pops_the_action_layer() {
    let dir = ScratchDir::new("pops-action-layer");
    std::fs::create_dir(dir.path.join("sub")).unwrap();
    std::fs::write(dir.path.join("sub").join("victim.txt"), b"gone soon").unwrap();

    let (mut core, _frontend) = core_for_real_delete(&dir.path);
    drill_into_sub(&mut core); // cursor already on victim.txt, sub's only item

    core.handle_intent(Intent::ShowActions);
    let _ = core.render();
    assert!(matches!(core.top_layer().kind(), LayerKind::Item { .. }));

    move_cursor_to_bid_labelled(&mut core, "Delete");
    activate_delete(&mut core);
    confirm_delete(&mut core);

    assert!(
        matches!(core.top_layer().kind(), LayerKind::Scope { .. })
            && core.top_layer().container().is_some(),
        "a subject reported gone must pop the action Layer that was invoked on it, landing back inside \"sub\""
    );
    assert!(
        !dir.path.join("sub").join("victim.txt").exists(),
        "the file itself must actually be gone"
    );
}

#[test]
fn activating_delete_pushes_confirmation_without_deleting() {
    let dir = ScratchDir::new("delete-needs-confirmation");
    std::fs::create_dir(dir.path.join("sub")).unwrap();
    let file = dir.path.join("sub").join("victim.txt");
    std::fs::write(&file, b"still here").unwrap();

    let (mut core, mut frontend) = core_for_real_delete(&dir.path);
    drill_into_sub(&mut core);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::ShowActions);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    move_cursor_to_bid_labelled(&mut core, "Delete");
    activate_delete(&mut core);
    let presentation = core.render();
    Frontend::present(
        &mut frontend,
        presentation.entry,
        presentation.panel,
        presentation.cards,
        presentation.sections,
        presentation.hints,
    );

    let Some((_, prompt)) = core.top_layer().confirmation() else {
        panic!("expected the confirmation Layer to retain its prompt");
    };
    assert!(
        prompt.starts_with("Delete ") && prompt != "Delete this item?",
        "{prompt}"
    );
    let prompt = prompt.to_string();
    let panel = frontend
        .panels()
        .last()
        .and_then(Option::as_ref)
        .expect("confirmation panel");
    assert_eq!(panel.spec.heading.value, prompt);
    assert_eq!(panel.spec.fields[0].label, "Consequence");
    assert_eq!(panel.spec.fields[0].value.value, "This cannot be undone.");
    assert!(
        file.exists(),
        "a pending confirmation must not invoke Delete"
    );
    let transcript = frontend.transcript();
    let cards = transcript.last().unwrap();
    assert_eq!(
        cards
            .iter()
            .map(|card| card.spec.primary.as_str())
            .collect::<Vec<_>>(),
        ["Cancel", "Confirm"],
        "a confirmation Layer contains exactly its two Controls"
    );
    assert!(
        cards[0].cursor,
        "Cancel, not Confirm, is the default cursor target"
    );
}

#[test]
fn cancelling_or_escaping_delete_abandons_the_pending_action() {
    for (label, intent) in [
        ("delete-cancel", Intent::Activate),
        ("delete-escape", Intent::Back),
    ] {
        let dir = ScratchDir::new(label);
        std::fs::create_dir(dir.path.join("sub")).unwrap();
        let file = dir.path.join("sub").join("victim.txt");
        std::fs::write(&file, b"still here").unwrap();

        let (mut core, _frontend) = core_for_real_delete(&dir.path);
        drill_into_sub(&mut core);
        core.handle_intent(Intent::ShowActions);
        let _ = core.render();
        move_cursor_to_bid_labelled(&mut core, "Delete");
        activate_delete(&mut core);
        core.handle_intent(intent);
        let _ = core.render();

        assert!(matches!(core.top_layer().kind(), LayerKind::Item { .. }));
        assert!(file.exists());
        assert_eq!(
            core.last_outcome(),
            None,
            "cancellation must not invoke or fail Delete"
        );
    }
}

#[test]
fn after_popping_the_parents_listing_no_longer_contains_the_deleted_file_without_any_intent() {
    let dir = ScratchDir::new("listing-drops-deleted-file");
    std::fs::create_dir(dir.path.join("sub")).unwrap();
    std::fs::write(dir.path.join("sub").join("victim.txt"), b"gone soon").unwrap();
    std::fs::write(dir.path.join("sub").join("keep.txt"), b"stays").unwrap();

    let (mut core, mut frontend) = core_for_real_delete(&dir.path);
    drill_into_sub(&mut core);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    // Land on victim.txt specifically, regardless of `read_dir`'s
    // unspecified listing order.
    while cursor_card(frontend.transcript().last().unwrap())
        .map(|card| card.spec.primary != "victim.txt")
        .unwrap_or(true)
    {
        core.handle_intent(Intent::CursorDown);
        let presentation = core.render();
        frontend.present(presentation.entry, presentation.cards);
    }
    core.handle_intent(Intent::ShowActions);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    move_cursor_to_bid_labelled(&mut core, "Delete");
    activate_delete(&mut core);
    confirm_delete(&mut core); // no further Intent is sent
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    let transcript = frontend.transcript();
    let labels: Vec<&str> = transcript
        .last()
        .unwrap()
        .iter()
        .map(|card| card.spec.primary.as_str())
        .collect();
    assert_eq!(
        labels,
        ["..", "keep.txt"],
        "sub's listing must already reflect the deletion, with no CursorDown or Insert sent"
    );
}

/// §4.4's own worked example, driven end to end: deleting a two-item
/// Subject produces two `DeleteFile` requests (`FileAdapter::invoke`,
/// one per member) and two `SubjectGone` outcomes, folded by
/// `aggregate_outcome` into one — both files must actually be gone on
/// disk, not just reported as such.
#[test]
fn deleting_two_selected_files_produces_two_requests_and_removes_both() {
    let dir = ScratchDir::new("multi-delete");
    std::fs::write(dir.path.join("a.txt"), b"a").unwrap();
    std::fs::write(dir.path.join("b.txt"), b"b").unwrap();

    let mut frontend = RecordingFrontend::new();
    let provider = manifold_provider_files::FilesProvider::from_dir(&dir.path)
        .expect("the scratch directory must be readable");
    let mut core = Core::new(
        vec![Box::new(provider)],
        vec![Box::new(FileAdapter), Box::new(ContainerAdapter)],
        vec![Box::new(FilesystemIntegrator::default())],
    )
    .expect("the files Provider and both capabilities must construct without conflict");

    let presentation = core.render(); // [a.txt, b.txt]; cursor on the first
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::ToggleSelection); // select the first
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::CursorDown);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::ToggleSelection); // select the second — Subject is now both
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    core.handle_intent(Intent::ShowActions); // opens the action Layer for the two-item Subject
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    move_cursor_to_bid_labelled(&mut core, "Delete");
    activate_delete(&mut core);
    confirm_delete(&mut core); // invokes delete against both

    assert_eq!(
        core.last_outcome(),
        Some(&Ok(Outcome::SubjectGone)),
        "a batch of requests that all succeed and all report gone folds to one SubjectGone"
    );
    assert!(
        !dir.path.join("a.txt").exists(),
        "the first file must actually be gone"
    );
    assert!(
        !dir.path.join("b.txt").exists(),
        "the second file must actually be gone"
    );
}

/// An Adapter whose only purpose is recording exactly the `subject` slice
/// it was invoked with — bidding unconditionally, on every item, so a
/// test can drive `ShowActions`/`Activate` over a multi-item Subject and
/// then inspect what actually reached `invoke`, rather than only what was
/// offered.
struct SubjectRecordingAdapter {
    seen: Rc<RefCell<Option<Vec<Item>>>>,
}

impl Adapter for SubjectRecordingAdapter {
    fn actions(&self, subject: &[Item]) -> Vec<Action> {
        if subject.is_empty() {
            return Vec::new();
        }
        vec![Action {
            id: ActionId::from_str("record"),
            label: "Record".to_string(),
            glyph: "r".to_string(),
            performer: Performer::Integrator,
            disposition: manifold_vocab::Disposition::Stay,
            exposure: Exposure::ActionLayer,
            premises: Vec::new(),
            unavailable: None,
            argument: None,
        }]
    }

    fn invoke(
        &self,
        action_id: &ActionId,
        subject: &[Item],
        _argument: Option<manifold_vocab::Argument<'_>>,
    ) -> Vec<manifold_vocab::InvocationRequest> {
        if action_id == &ActionId::from_str("record") {
            *self.seen.borrow_mut() = Some(subject.to_vec());
        }
        Vec::new()
    }
}

/// §4.4: "An action's subject is the thing its Layer says it is" — for a
/// two-item Subject, that means both items, not the first one Core
/// happens to reach first. `SubjectRecordingAdapter::invoke` is the one
/// place that can tell the two apart: a bug that quietly narrowed to the
/// first member would still offer the action correctly, so this checks
/// what was actually handed to `invoke`, not what was offered.
#[test]
fn an_action_invoked_on_a_multi_item_subject_receives_every_member() {
    let seen: Rc<RefCell<Option<Vec<Item>>>> = Rc::new(RefCell::new(None));
    let mut frontend = RecordingFrontend::new();
    let mut core = Core::new(
        vec![Box::new(FixedProvider {
            items: items(&["a", "b", "c"]),
        })],
        vec![Box::new(SubjectRecordingAdapter { seen: seen.clone() })],
        Vec::new(),
    )
    .expect("a single Adapter with no registrations must construct");

    let presentation = core.render(); // [a, b, c]; cursor -> a
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::ToggleSelection); // select a
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::CursorDown);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::ToggleSelection); // select b — Subject is now {a, b}
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    core.handle_intent(Intent::ShowActions); // opens the action Layer for {a, b}
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::Activate); // invokes the only bid card, "record"
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    let recorded = seen
        .borrow()
        .clone()
        .expect("invoke must have been reached");
    let mut names: Vec<&str> = recorded
        .iter()
        .map(|item| item.presentation_hints.primary.as_str())
        .collect();
    names.sort();
    assert_eq!(
        names,
        vec!["a", "b"],
        "invoke must receive every Subject member, not just the first"
    );
}

/// A Provider standing in for the files Provider, but over a fixed,
/// known order of real files (§7.1's reanchoring needs to know exactly
/// what a re-query returns to prove "nearest survivor" is a real
/// property, not an artifact of `std::fs::read_dir`'s unspecified
/// order): built from a list of real paths, and a query answers with
/// whichever of them still exist on disk, in that fixed order — deleting
/// one through `FilesystemIntegrator`, exactly as `FileAdapter`'s own
/// delete action does, is therefore visible on the very next query,
/// without this Provider watching the filesystem itself.
struct OrderedRealFilesProvider {
    items: Vec<Item>,
}

impl Provider for OrderedRealFilesProvider {
    fn search(
        &self,
        _query: &str,
        _modifiers: &[manifold_vocab::ModifierId],
        _source: &dyn manifold_provider::SourceAccess,
    ) -> SearchResult {
        SearchResult {
            items: self
                .items
                .iter()
                .filter(
                    |item| match item.attributes.get(&AttributeName::new("path")) {
                        Some(Attribute::Path(path)) => path.exists(),
                        _ => false,
                    },
                )
                .cloned()
                .collect(),
            reason: None,
        }
    }
}

#[test]
fn the_cursor_after_the_eager_requery_lands_on_the_nearest_survivor_by_prior_position() {
    let dir = ScratchDir::new("nearest-survivor");
    for name in ["a", "b", "c", "d", "e"] {
        std::fs::write(dir.path.join(format!("{name}.txt")), b"x").unwrap();
    }
    let items: Vec<Item> = ["a", "b", "c", "d", "e"]
        .iter()
        .map(|name| item_with_path_attribute(name, &dir.path.join(format!("{name}.txt"))))
        .collect();

    let mut frontend = RecordingFrontend::new();
    let mut core = Core::new(
        vec![Box::new(OrderedRealFilesProvider { items })],
        vec![Box::new(FileAdapter)],
        vec![Box::new(FilesystemIntegrator::default())],
    )
    .expect("the fixed-order Provider and the file capability must construct without conflict");

    let presentation = core.render(); // [a, b, c, d, e]; cursor -> a
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::CursorDown); // -> b
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::CursorDown); // -> c
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    core.handle_intent(Intent::ShowActions);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    move_cursor_to_bid_labelled(&mut core, "Delete");
    activate_delete(&mut core);
    confirm_delete(&mut core); // deletes c.txt; pops; eager re-query -> [a, b, d, e]
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    assert!(matches!(core.top_layer().kind(), LayerKind::Scope { .. }));
    let transcript = frontend.transcript();
    let cursor = cursor_card(transcript.last().unwrap()).unwrap();
    assert_eq!(
        cursor.spec.primary, "b",
        "the cursor must land on \"b\", the nearest survivor to \"c\"'s prior position — not reset to the top"
    );
}

#[test]
fn an_action_that_succeeds_without_its_subject_vanishing_still_unwinds_the_action_layer() {
    // The unwind rule (`Core::unwind_invocation_layers`) is structural,
    // not tied to `SubjectGone`: the action Layer was pushed to build
    // this invocation, so it pops once the invocation succeeds,
    // regardless of whether the subject itself is still there.
    // `SubjectGone` is a *separate* mechanism (`pop_layers_for_vanished_subject`)
    // that happens not to be involved here at all — repository-state
    // never reports a subject gone.
    let path = this_crates_repository_path();
    let (mut core, _frontend) = core_with_repository_capability(
        vec![item_with_path_attribute("a", &path)],
        vec![Box::new(GitIntegrator)],
    );
    let _ = core.render();

    push_and_invoke_the_only_bid_action(&mut core);

    assert_eq!(core.last_outcome(), Some(&Ok(Outcome::Succeeded)));
    assert!(
        matches!(core.top_layer().kind(), LayerKind::Scope { .. }),
        "a successful invocation unwinds the action Layer it was built from, subject-gone or not"
    );
}

#[test]
fn a_failed_invocation_pops_nothing_and_the_listing_is_unchanged() {
    let dir = ScratchDir::new("failed-invocation");
    std::fs::create_dir(dir.path.join("sub")).unwrap();
    std::fs::write(dir.path.join("sub").join("ghost.txt"), b"boo").unwrap();

    let (mut core, mut frontend) = core_for_real_delete(&dir.path);
    drill_into_sub(&mut core); // cursor already on ghost.txt, sub's only item

    core.handle_intent(Intent::ShowActions);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    move_cursor_to_bid_labelled(&mut core, "Delete");

    // The file vanishes out from under the action, between offer and
    // invocation — the same race `FilesystemIntegrator`'s own
    // `NotFound` branch exists for, forced here instead of waited for.
    std::fs::remove_file(dir.path.join("sub").join("ghost.txt")).unwrap();

    activate_delete(&mut core);
    let before = frontend.transcript().last().unwrap().clone();
    confirm_delete(&mut core); // second checkpoint finds the file already gone

    assert_eq!(
        core.last_outcome(),
        Some(&Err(Unavailable::NotApplicable)),
        "a delete that finds nothing left to delete must report unavailability, not success"
    );
    assert!(
        matches!(core.top_layer().kind(), LayerKind::Confirmation { .. }),
        "a failed second checkpoint must not pop the confirmation Layer"
    );
    let after = frontend.transcript().last().unwrap().clone();
    fn labels(cards: &[PresentedCard]) -> Vec<&str> {
        cards.iter().map(|c| c.spec.primary.as_str()).collect()
    }
    assert_eq!(
        labels(&before),
        labels(&after),
        "a failed invocation must leave confirmation in place"
    );
}

#[test]
fn delete_is_offered_unavailable_when_its_subject_is_already_gone() {
    let dir = ScratchDir::new("delete-first-checkpoint");
    let missing = dir.path.join("missing.txt");
    let mut core = Core::new(
        vec![Box::new(FixedProvider {
            items: vec![item_with_path_attribute("missing.txt", &missing)],
        })],
        vec![Box::new(FileAdapter)],
        vec![Box::new(FilesystemIntegrator::default())],
    )
    .expect("the file capability and filesystem Integrator must construct");

    let actions = core.actions_for(&[item_with_path_attribute("missing.txt", &missing)]);
    assert!(actions.iter().any(|action| {
        action.label == "Delete" && action.unavailable == Some(Unavailable::NotApplicable)
    }));
    assert!(
        actions.iter().any(|action| action.label == "Copy"),
        "Copy has no new existence premise"
    );
}

#[test]
fn core_holds_the_last_outcome_distinguishably_for_success_and_for_failure() {
    let dir = ScratchDir::new("last-outcome-distinct");
    std::fs::create_dir(dir.path.join("sub")).unwrap();
    std::fs::write(dir.path.join("sub").join("victim.txt"), b"gone soon").unwrap();

    let (mut core, _frontend) = core_for_real_delete(&dir.path);
    let _ = core.render();
    assert_eq!(core.last_outcome(), None, "nothing has been invoked yet");

    drill_into_sub(&mut core); // cursor already on victim.txt, sub's only item
    core.handle_intent(Intent::ShowActions);
    let _ = core.render();
    move_cursor_to_bid_labelled(&mut core, "Delete");
    activate_delete(&mut core);
    confirm_delete(&mut core); // invokes delete; succeeds and the subject is gone

    assert_eq!(
        core.last_outcome(),
        Some(&Ok(Outcome::SubjectGone)),
        "a successful delete must be held as a typed success, distinguishable from a reason"
    );

    // Deleting the same, now-vanished file a second time — reached
    // through the very listing that has already dropped it, by opening
    // an action Layer on a stale row a real Frontend could never
    // present — is this test's only way to force a second, failing
    // invocation without inventing a second file; it exists purely to
    // exercise `invoke_action`'s failing arm again.
    let path = this_crates_repository_path();
    let (mut core, _frontend) = core_with_repository_capability(
        vec![item_with_path_attribute("a", &path)],
        vec![Box::new(WorktreeOnlyIntegrator)],
    );
    let _ = core.render();
    push_and_invoke_the_only_bid_action(&mut core);

    assert_eq!(
        core.last_outcome(),
        Some(&Err(Unavailable::NotApplicable)),
        "a failed invocation must be held as a typed reason, distinguishable from success"
    );
}

// --- §11.3: argument resolution — copy's destination ------------------

/// Builds a Core wired for a real copy: the files Provider rooted at
/// `dir`, both `FileAdapter` and `ContainerAdapter` (copy needs the
/// second for drilling into a candidate directory — the same reason
/// `core_for_real_delete` pulls it in), and `FilesystemIntegrator` to
/// actually carry `CopyFile` out. Unlike `core_for_real_delete`, `dir`
/// may hold anything: nothing here ever deletes from the root, so the
/// root listing `FilesProvider` read once at construction never needs to
/// go stale to stay correct.
fn core_for_real_copy(dir: &std::path::Path) -> (Core, RecordingFrontend) {
    let frontend = RecordingFrontend::new();
    let provider = manifold_provider_files::FilesProvider::from_dir(dir)
        .expect("the scratch directory must be readable");
    let core = Core::new(
        vec![Box::new(provider)],
        vec![Box::new(FileAdapter), Box::new(ContainerAdapter)],
        vec![Box::new(FilesystemIntegrator::default())],
    )
    .expect("the files Provider and both capabilities must construct without conflict");
    (core, frontend)
}

/// Drives the Cursor onto whichever card the Frontend was last told to
/// render has `label` — the Scope-layer counterpart to
/// `move_cursor_to_bid_labelled`, used here because a destination
/// candidate's own row (not a bid card) is what every copy test needs to
/// land on, at whatever depth the destination Layer happens to be
/// browsing.
///
/// Resets to the first card before searching forward: `std::fs::read_dir`
/// gives no ordering guarantee, so a label earlier in this Layer's own
/// list than wherever the Cursor already sits would otherwise be
/// unreachable by `CursorDown` alone (`Cursor::move_down` stops at the
/// last row rather than wrapping). Pressing `CursorUp` once per card
/// already on screen always reaches the first row, since it stops there
/// the same way; searching forward from a known start then finds any
/// label present exactly once, regardless of the order the filesystem
/// happened to hand back.
fn move_cursor_to_item_labelled(core: &mut Core, frontend: &mut RecordingFrontend, label: &str) {
    let card_count = frontend
        .transcript()
        .last()
        .map(|cards| cards.len())
        .unwrap_or(0);
    for _ in 0..card_count {
        core.handle_intent(Intent::CursorUp);
        let presentation = core.render();
        frontend.present(presentation.entry, presentation.cards);
    }

    while cursor_card(frontend.transcript().last().unwrap())
        .map(|card| card.spec.primary != label)
        .unwrap_or(true)
    {
        core.handle_intent(Intent::CursorDown);
        let presentation = core.render();
        frontend.present(presentation.entry, presentation.cards);
    }
}

fn start_copy(core: &mut Core, frontend: &mut RecordingFrontend, source: &str) {
    move_cursor_to_item_labelled(core, frontend, source);
    core.handle_intent(Intent::ShowActions);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    move_cursor_to_bid_labelled(core, "Copy");
    core.handle_intent(Intent::Activate);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
}

fn picker_item_labels(core: &Core) -> Vec<&str> {
    core.top_layer()
        .items()
        .iter()
        .map(|item| item.presentation_hints.primary.as_str())
        .collect()
}

#[test]
fn a_committed_modifier_before_copy_does_not_narrow_the_destination_picker() {
    let dir = ScratchDir::new("copy-picker-committed-modifier-boundary");
    std::fs::write(dir.path.join("a.txt"), b"payload").unwrap();
    std::fs::create_dir(dir.path.join("destdir")).unwrap();

    let (mut core, mut frontend) = core_for_real_copy(&dir.path);
    let presentation = core.set_buffer("#file");
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::Complete);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    start_copy(&mut core, &mut frontend, "a.txt");

    assert_eq!(
        picker_item_labels(&core),
        ["destdir"],
        "the #file Modifier committed before Copy must not filter its directory picker"
    );
}

#[test]
fn hidden_committed_before_copy_does_not_apply_in_the_destination_picker() {
    let dir = ScratchDir::new("copy-picker-hidden-boundary");
    std::fs::write(dir.path.join("a.txt"), b"payload").unwrap();
    std::fs::create_dir(dir.path.join("destdir")).unwrap();
    std::fs::create_dir(dir.path.join(".hidden-dest")).unwrap();

    let (mut core, mut frontend) = core_for_real_copy(&dir.path);
    let presentation = core.set_buffer("#hidden");
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::Complete);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    start_copy(&mut core, &mut frontend, "a.txt");

    assert_eq!(
        picker_item_labels(&core),
        ["destdir"],
        "the picker retains its ordinary hidden-child behavior instead of inheriting #hidden"
    );
}

#[test]
fn a_typed_closed_modifier_before_copy_does_not_narrow_the_destination_picker() {
    let dir = ScratchDir::new("copy-picker-typed-modifier-boundary");
    std::fs::write(dir.path.join("a.txt"), b"payload").unwrap();
    std::fs::create_dir(dir.path.join("destdir")).unwrap();

    let (mut core, mut frontend) = core_for_real_copy(&dir.path);
    let presentation = core.set_buffer("#file ");
    frontend.present(presentation.entry, presentation.cards);

    start_copy(&mut core, &mut frontend, "a.txt");

    assert_eq!(
        picker_item_labels(&core),
        ["destdir"],
        "a closed typed Modifier belongs to the search before Copy, not its destination picker"
    );
}

#[test]
fn a_modifier_committed_inside_the_destination_picker_narrows_it_and_preserves_copy() {
    let dir = ScratchDir::new("copy-picker-committed-modifier-pending");
    std::fs::write(dir.path.join("a.txt"), b"payload").unwrap();
    std::fs::create_dir(dir.path.join("destdir")).unwrap();
    std::fs::create_dir(dir.path.join(".hidden-dest")).unwrap();

    let (mut core, mut frontend) = core_for_real_copy(&dir.path);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    start_copy(&mut core, &mut frontend, "a.txt");

    let presentation = core.set_buffer("#hidden");
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::Complete);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    assert!(
        core.top_layer().pending_argument().is_some(),
        "committing a Modifier in the picker must retain the pending copy argument"
    );
    assert_eq!(
        picker_item_labels(&core),
        [".hidden-dest", "destdir"],
        "the committed #hidden Modifier must narrow the destination picker itself"
    );

    move_cursor_to_item_labelled(&mut core, &mut frontend, ".hidden-dest");
    core.handle_intent(Intent::Activate);
    let _ = core.render();

    assert_eq!(core.last_outcome(), Some(&Ok(Outcome::Succeeded)));
    assert!(dir.path.join(".hidden-dest").join("a.txt").exists());
    assert!(
        matches!(core.top_layer().kind(), LayerKind::Scope { .. })
            && core.top_layer().pending_argument().is_none(),
        "successful copy must unwind the Modifier and destination layers back to its origin"
    );
}

/// §11.3's argument-resolution task: activating an action whose
/// `Action::argument` is `Some` must not invoke it — it pushes a Scope
/// layer resolving the requirement instead (§11's pending state), and
/// that Layer's own candidates are exactly the items carrying both facets
/// copy requires. A plain file lacks `container` and must not appear; the
/// scratch directory's own subdirectory has both and must.
#[test]
fn activating_copy_pushes_a_pending_layer_listing_only_items_with_both_required_facets() {
    let dir = ScratchDir::new("copy-candidates");
    std::fs::write(dir.path.join("a.txt"), b"a").unwrap();
    std::fs::write(dir.path.join("plain.txt"), b"x").unwrap();
    std::fs::create_dir(dir.path.join("destdir")).unwrap();

    let (mut core, mut frontend) = core_for_real_copy(&dir.path);
    let presentation = core.render(); // [a.txt, destdir, plain.txt] in some order
    frontend.present(presentation.entry, presentation.cards);

    move_cursor_to_item_labelled(&mut core, &mut frontend, "a.txt");
    core.handle_intent(Intent::ShowActions); // opens the action Layer for a.txt
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    move_cursor_to_bid_labelled(&mut core, "Copy");
    core.handle_intent(Intent::Activate); // Copy needs a destination — pushes a pending Layer
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    assert!(
        core.top_layer().pending_argument().is_some(),
        "activating an action with an argument requirement must push a Layer resolving it, not invoke"
    );
    let LayerKind::Scope { items, .. } = core.top_layer().kind() else {
        panic!("expected a Scope layer resolving copy's destination");
    };
    let labels: Vec<&str> = items
        .iter()
        .map(|item| item.presentation_hints.primary.as_str())
        .collect();
    assert_eq!(
        labels,
        vec!["destdir"],
        "only the directory, which carries both path and container, may appear as a candidate destination"
    );
}

/// Picking one of the listed candidates supplies the argument and
/// invokes copy (§11.3): the file lands at the picked destination and
/// the original is untouched — a copy, not a move. Enter is what picks
/// (§1.1): it is still "act on the thing under the cursor", resolved to
/// "supply it as the argument" on this kind of Layer.
#[test]
fn picking_a_destination_copies_the_subject_there_and_the_original_remains() {
    let dir = ScratchDir::new("copy-pick");
    std::fs::write(dir.path.join("a.txt"), b"payload").unwrap();
    std::fs::create_dir(dir.path.join("destdir")).unwrap();

    let (mut core, mut frontend) = core_for_real_copy(&dir.path);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    move_cursor_to_item_labelled(&mut core, &mut frontend, "a.txt");
    core.handle_intent(Intent::ShowActions);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    move_cursor_to_bid_labelled(&mut core, "Copy");
    core.handle_intent(Intent::Activate); // pushes the destination Layer
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    move_cursor_to_item_labelled(&mut core, &mut frontend, "destdir");
    core.handle_intent(Intent::Activate); // Enter picks destdir, invoking copy
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    assert_eq!(core.last_outcome(), Some(&Ok(Outcome::Succeeded)));
    assert!(dir.path.join("a.txt").exists(), "the original must remain");
    assert_eq!(
        std::fs::read(dir.path.join("destdir").join("a.txt")).unwrap(),
        b"payload",
        "the copy must land at the picked destination"
    );
}

/// §11's pending state: popping the Layer that resolves an argument
/// abandons the action rather than failing it — nothing is invoked, and
/// nothing is reported through `last_outcome`.
#[test]
fn escaping_the_destination_layer_copies_nothing_and_reports_no_failure() {
    let dir = ScratchDir::new("copy-escape");
    std::fs::write(dir.path.join("a.txt"), b"payload").unwrap();
    std::fs::create_dir(dir.path.join("destdir")).unwrap();

    let (mut core, mut frontend) = core_for_real_copy(&dir.path);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    move_cursor_to_item_labelled(&mut core, &mut frontend, "a.txt");
    core.handle_intent(Intent::ShowActions);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    move_cursor_to_bid_labelled(&mut core, "Copy");
    core.handle_intent(Intent::Activate); // pushes the destination Layer
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    assert!(core.top_layer().pending_argument().is_some());

    core.handle_intent(Intent::Back); // Escape: abandons the pending action
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    assert_eq!(
        core.last_outcome(),
        None,
        "an abandoned action is never invoked, so nothing is reported"
    );
    assert!(
        matches!(core.top_layer().kind(), LayerKind::Item { .. }),
        "escaping the destination Layer must return to the action Layer copy was activated from"
    );
    assert!(!dir.path.join("destdir").join("a.txt").exists());
    assert!(dir.path.join("a.txt").exists());
}

/// §1.1: a key means one thing everywhere. `ShowActions` (Ctrl+A) on a
/// pending destination Layer still only means show-actions — it opens
/// the action Layer for the candidate under the cursor, exactly as it
/// would on any other Scope layer, and does not pick that candidate as
/// the argument. Picking is Enter's job (the tests above).
#[test]
fn show_actions_on_a_pending_layer_opens_the_action_layer_for_the_candidate_instead_of_picking_it()
{
    let dir = ScratchDir::new("copy-showactions-on-pending");
    std::fs::write(dir.path.join("a.txt"), b"payload").unwrap();
    std::fs::create_dir(dir.path.join("destdir")).unwrap();

    let (mut core, mut frontend) = core_for_real_copy(&dir.path);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    move_cursor_to_item_labelled(&mut core, &mut frontend, "a.txt");
    core.handle_intent(Intent::ShowActions);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    move_cursor_to_bid_labelled(&mut core, "Copy");
    core.handle_intent(Intent::Activate); // pushes the destination Layer
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    assert!(core.top_layer().pending_argument().is_some());

    move_cursor_to_item_labelled(&mut core, &mut frontend, "destdir");
    core.handle_intent(Intent::ShowActions); // must show actions on destdir, not pick it
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    assert!(
        matches!(core.top_layer().kind(), LayerKind::Item { .. }),
        "ShowActions on a pending Layer must open an action Layer for the candidate under the cursor"
    );
    assert_eq!(core.last_outcome(), None, "nothing must have been invoked");
    assert!(
        !dir.path.join("destdir").join("a.txt").exists(),
        "copy must not have been picked/invoked"
    );
}

/// Drilling into a container candidate is, for now, without a binding
/// (§1.1, §11.3): Enter on a pending Layer always picks, even when the
/// card under the cursor is itself a container. `destdir` is therefore
/// picked as the argument directly — copy lands there, not in some
/// subdirectory of it, and nothing is entered.
#[test]
fn entering_a_container_candidate_on_a_pending_layer_picks_it_rather_than_drilling_in() {
    let dir = ScratchDir::new("copy-container-candidate");
    std::fs::write(dir.path.join("a.txt"), b"payload").unwrap();
    std::fs::create_dir(dir.path.join("destdir")).unwrap();
    std::fs::create_dir(dir.path.join("destdir").join("nested")).unwrap();

    let (mut core, mut frontend) = core_for_real_copy(&dir.path);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    move_cursor_to_item_labelled(&mut core, &mut frontend, "a.txt");
    core.handle_intent(Intent::ShowActions);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    move_cursor_to_bid_labelled(&mut core, "Copy");
    core.handle_intent(Intent::Activate); // pushes the destination Layer: [destdir]
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    move_cursor_to_item_labelled(&mut core, &mut frontend, "destdir");
    core.handle_intent(Intent::Activate); // picks destdir — must not drill in
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    assert_eq!(core.last_outcome(), Some(&Ok(Outcome::Succeeded)));
    assert!(
        dir.path.join("destdir").join("a.txt").exists(),
        "copy must land directly in the picked destdir"
    );
    assert!(
        !dir.path
            .join("destdir")
            .join("nested")
            .join("a.txt")
            .exists(),
        "picking must not have drilled into nested first"
    );
    assert!(dir.path.join("a.txt").exists());
}

/// The multi-item-subject shape, exercised for copy the same way it
/// already is for delete: two selected files copied into one directory
/// both arrive, in one invocation.
#[test]
fn copying_two_selected_files_into_one_directory_places_both() {
    let dir = ScratchDir::new("copy-two-into-one");
    std::fs::write(dir.path.join("a.txt"), b"a").unwrap();
    std::fs::write(dir.path.join("b.txt"), b"b").unwrap();
    std::fs::create_dir(dir.path.join("destdir")).unwrap();

    let (mut core, mut frontend) = core_for_real_copy(&dir.path);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    move_cursor_to_item_labelled(&mut core, &mut frontend, "a.txt");
    core.handle_intent(Intent::ToggleSelection);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    move_cursor_to_item_labelled(&mut core, &mut frontend, "b.txt");
    core.handle_intent(Intent::ToggleSelection);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    core.handle_intent(Intent::ShowActions);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    move_cursor_to_bid_labelled(&mut core, "Copy");
    core.handle_intent(Intent::Activate); // pushes the destination Layer
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    move_cursor_to_item_labelled(&mut core, &mut frontend, "destdir");
    core.handle_intent(Intent::Activate); // Enter picks destdir, invoking copy against both
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    assert_eq!(core.last_outcome(), Some(&Ok(Outcome::Succeeded)));
    assert!(dir.path.join("destdir").join("a.txt").exists());
    assert!(dir.path.join("destdir").join("b.txt").exists());
    assert!(dir.path.join("a.txt").exists(), "the originals must remain");
    assert!(dir.path.join("b.txt").exists());
}

// --- Unwind: Layers built to construct an invocation pop on success ------

/// The unwind rule's own worked example: copy succeeds and leaves the
/// action Layer and the destination Layer behind (neither has anything
/// left to be about), landing back on the scope Layer copy was activated
/// from — not on `destdir`, where the Cursor happened to be when Enter
/// picked it.
#[test]
fn copying_successfully_returns_to_the_scope_layer_the_action_was_invoked_from() {
    let dir = ScratchDir::new("unwind-copy-returns-to-origin");
    std::fs::write(dir.path.join("a.txt"), b"payload").unwrap();
    std::fs::create_dir(dir.path.join("destdir")).unwrap();

    let (mut core, mut frontend) = core_for_real_copy(&dir.path);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    move_cursor_to_item_labelled(&mut core, &mut frontend, "a.txt");
    core.handle_intent(Intent::ShowActions);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    move_cursor_to_bid_labelled(&mut core, "Copy");
    core.handle_intent(Intent::Activate); // pushes the destination Layer
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    let tail_before = core.entry().buffer().to_string();
    let text_cursor_before = core.entry().text_cursor();

    move_cursor_to_item_labelled(&mut core, &mut frontend, "destdir");
    core.handle_intent(Intent::Activate); // Enter picks destdir, invoking copy
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    assert_eq!(core.last_outcome(), Some(&Ok(Outcome::Succeeded)));
    assert!(
        matches!(core.top_layer().kind(), LayerKind::Scope { .. })
            && core.top_layer().container().is_none(),
        "a successful copy must unwind the action Layer and the destination Layer, landing on the root scope Layer it was invoked from"
    );
    let transcript = frontend.transcript();
    let cursor = cursor_card(transcript.last().unwrap()).unwrap();
    assert_eq!(
        cursor.spec.primary, "a.txt",
        "the Layer returned to must have the Cursor it had before the action was invoked, not one left over from the destination Layer"
    );
    assert_eq!(
        core.entry().buffer(),
        tail_before,
        "the tail must be exactly what it was before the action was invoked"
    );
    assert_eq!(core.entry().text_cursor(), text_cursor_before);
}

/// Drilling two directories deep while browsing for a destination, then
/// picking, still returns to the Layer the action was invoked from — not
/// to some intermediate point in that browse. Right (`TextCursorRight`)
/// is what drills on a pending Layer; Enter only ever picks there (see
/// `on_a_pending_layer_right_drills_and_enter_picks`).
#[test]
fn drilling_two_levels_for_a_destination_still_returns_to_the_original_layer_on_success() {
    let dir = ScratchDir::new("unwind-copy-two-levels-of-drill-in");
    std::fs::write(dir.path.join("a.txt"), b"payload").unwrap();
    std::fs::create_dir(dir.path.join("destdir")).unwrap();
    std::fs::create_dir(dir.path.join("destdir").join("nested")).unwrap();
    std::fs::create_dir(dir.path.join("destdir").join("nested").join("deeper")).unwrap();

    let (mut core, mut frontend) = core_for_real_copy(&dir.path);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    move_cursor_to_item_labelled(&mut core, &mut frontend, "a.txt");
    core.handle_intent(Intent::ShowActions);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    move_cursor_to_bid_labelled(&mut core, "Copy");
    core.handle_intent(Intent::Activate); // pushes the destination Layer: [destdir]
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    move_cursor_to_item_labelled(&mut core, &mut frontend, "destdir");
    core.handle_intent(Intent::TextCursorRight); // drill into destdir
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    move_cursor_to_item_labelled(&mut core, &mut frontend, "nested");
    core.handle_intent(Intent::TextCursorRight); // drill into destdir/nested — two levels deep now
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    move_cursor_to_item_labelled(&mut core, &mut frontend, "deeper");
    core.handle_intent(Intent::Activate); // Enter picks "deeper"
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    assert_eq!(core.last_outcome(), Some(&Ok(Outcome::Succeeded)));
    assert!(
        dir.path
            .join("destdir")
            .join("nested")
            .join("deeper")
            .join("a.txt")
            .exists(),
        "the copy must land in the picked, two-levels-deep destination"
    );
    assert!(
        matches!(core.top_layer().kind(), LayerKind::Scope { .. })
            && core.top_layer().container().is_none(),
        "browsing two directories deep for a destination must still unwind all of it, landing back on the root Layer copy was invoked from"
    );
    let transcript = frontend.transcript();
    let cursor = cursor_card(transcript.last().unwrap()).unwrap();
    assert_eq!(
        cursor.spec.primary, "a.txt",
        "the original Layer's Cursor must be exactly where it was left"
    );
}

/// Success only: a failed copy pops nothing, so the destination Layer —
/// where the failure happened — stays on top, ready to retry.
#[test]
fn a_failed_copy_pops_nothing_and_the_destination_layer_stays_on_top() {
    let dir = ScratchDir::new("unwind-failed-copy-pops-nothing");
    std::fs::write(dir.path.join("a.txt"), b"payload").unwrap();
    std::fs::create_dir(dir.path.join("destdir")).unwrap();

    let (mut core, mut frontend) = core_for_real_copy(&dir.path);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    move_cursor_to_item_labelled(&mut core, &mut frontend, "a.txt");
    core.handle_intent(Intent::ShowActions);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    move_cursor_to_bid_labelled(&mut core, "Copy");
    core.handle_intent(Intent::Activate); // pushes the destination Layer
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    move_cursor_to_item_labelled(&mut core, &mut frontend, "destdir");

    // The source vanishes out from under the action, between offer and
    // invocation — the same race `a_failed_invocation_pops_nothing_and_the_listing_is_unchanged`
    // forces for delete, applied here to copy's own subject instead.
    std::fs::remove_file(dir.path.join("a.txt")).unwrap();

    core.handle_intent(Intent::Activate); // Enter picks destdir; copy has nothing left to read
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    assert_eq!(
        core.last_outcome(),
        Some(&Err(Unavailable::NotApplicable)),
        "a copy whose source vanished must report unavailability, not success"
    );
    assert!(
        core.top_layer().pending_argument().is_some(),
        "a failed invocation must not unwind — the destination Layer must still be the one resolving copy's argument"
    );
    let transcript = frontend.transcript();
    let cursor = cursor_card(transcript.last().unwrap()).unwrap();
    assert_eq!(
        cursor.spec.primary, "destdir",
        "the destination Layer, where the failure happened, must stay on top"
    );
    assert!(!dir.path.join("destdir").join("a.txt").exists());
}

/// Delete's own outcome (`SubjectGone`) and the unwind rule both apply to
/// the same invocation: unwind pops the action Layer because it was built
/// to construct this invocation, and `SubjectGone` finds nothing left of
/// its own to pop — the stack still ends up exactly where it did before
/// this task, by two mechanisms agreeing rather than one substituting for
/// the other.
#[test]
fn deleting_successfully_still_leaves_the_stack_correct_with_both_mechanisms_applying() {
    let dir = ScratchDir::new("unwind-delete-both-mechanisms");
    std::fs::create_dir(dir.path.join("sub")).unwrap();
    std::fs::write(dir.path.join("sub").join("victim.txt"), b"gone soon").unwrap();

    let (mut core, _frontend) = core_for_real_delete(&dir.path);
    drill_into_sub(&mut core); // cursor already on victim.txt, sub's only item

    core.handle_intent(Intent::ShowActions);
    let _ = core.render();
    move_cursor_to_bid_labelled(&mut core, "Delete");
    activate_delete(&mut core);
    confirm_delete(&mut core);

    assert_eq!(core.last_outcome(), Some(&Ok(Outcome::SubjectGone)));
    assert!(
        matches!(core.top_layer().kind(), LayerKind::Scope { .. })
            && core.top_layer().container().is_some(),
        "the action Layer must be gone, landing back inside \"sub\" — whichever mechanism actually popped it"
    );
    assert!(!dir.path.join("sub").join("victim.txt").exists());
}

/// An action invoked from a Layer reached by drilling in returns to that
/// drilled-in Layer, not to the root — unwind stops at the Layer the
/// action was invoked from, wherever in the stack that happens to be.
#[test]
fn an_action_invoked_from_a_drilled_in_layer_returns_to_that_layer_not_the_root() {
    let dir = ScratchDir::new("unwind-returns-to-drilled-in-layer");
    std::fs::create_dir(dir.path.join("sub")).unwrap();
    std::fs::write(dir.path.join("sub").join("a.txt"), b"payload").unwrap();
    std::fs::create_dir(dir.path.join("destdir")).unwrap();

    let (mut core, mut frontend) = core_for_real_copy(&dir.path);
    let presentation = core.render(); // root lists [sub, destdir]
    frontend.present(presentation.entry, presentation.cards);

    move_cursor_to_item_labelled(&mut core, &mut frontend, "sub");
    core.handle_intent(Intent::Activate); // drills into sub
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    assert!(core.top_layer().container().is_some());

    // sub's only item is a.txt, already under the Cursor (§7.1: a freshly
    // populated Layer already has one).
    core.handle_intent(Intent::ShowActions);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    move_cursor_to_bid_labelled(&mut core, "Copy");
    core.handle_intent(Intent::Activate); // pushes the destination Layer: [destdir], read from root
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    move_cursor_to_item_labelled(&mut core, &mut frontend, "destdir");
    core.handle_intent(Intent::Activate); // Enter picks destdir, invoking copy
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    assert_eq!(core.last_outcome(), Some(&Ok(Outcome::Succeeded)));
    assert!(dir.path.join("destdir").join("a.txt").exists());
    let LayerKind::Scope { container, .. } = core.top_layer().kind() else {
        panic!("expected a Scope layer");
    };
    assert_eq!(
        container
            .as_ref()
            .map(|item| item.presentation_hints.primary.as_str()),
        Some("sub"),
        "the invocation was built from \"sub\", so unwind must land back inside \"sub\", not the root"
    );
    let transcript = frontend.transcript();
    let cursor = cursor_card(transcript.last().unwrap()).unwrap();
    assert_eq!(cursor.spec.primary, "a.txt");
}

// §12.2's pending completion slot and §12's Tab, exercised through a real
// Core rather than `Entry` in isolation (the `interaction` module's own
// unit tests already cover `Entry::commit_pending_completion`'s mechanics).
// `core_with_items` uses `FixedProvider`, whose own match quality is
// substring containment (this file's own doc comment on it) — the stub
// completion source (task brief: "not the completion feature... a stub
// source only to exercise the mechanism") narrows that further to a
// prefix match, so these tests pick item names where "contains" and
// "starts with" agree.

#[test]
fn a_uniquely_matching_tail_produces_a_pending_candidate_covering_the_unmatched_remainder() {
    let (mut core, _frontend) = core_with_items(&["apple", "banana"]);
    let _ = core.render();

    for c in "app".chars() {
        core.handle_intent(Intent::Insert(c));
        let _ = core.render();
    }

    let pending = core
        .entry()
        .pending_completion()
        .expect("\"app\" matches only \"apple\", which starts with it");
    assert_eq!(pending.candidate, "apple");
    assert_eq!(pending.range, 0..3);
    assert_eq!(
        pending.remainder(),
        "le",
        "only the unmatched remainder, not the whole candidate"
    );
}

#[test]
fn a_tail_matching_zero_items_produces_no_pending_candidate() {
    let (mut core, _frontend) = core_with_items(&["apple", "banana"]);
    let _ = core.render();

    for c in "zzz".chars() {
        core.handle_intent(Intent::Insert(c));
        let _ = core.render();
    }

    assert!(
        core.entry().pending_completion().is_none(),
        "nothing in the result set matches \"zzz\""
    );
}

/// §12.2: ghost text is a read of the real Cursor's own item, not a
/// second list to choose from. When several items match the typed tail
/// ("apple" and "approve" both start with "app"), the Cursor is already
/// on one of them (§7.1's default-cursor-target rule), and moving it —
/// the same `CursorDown` that always moves the real Cursor through the
/// real list — changes which item's remainder is previewed. There is no
/// separate intent for "pick among the matches": this is the entire
/// mechanism.
#[test]
fn moving_the_cursor_to_a_different_matching_item_changes_the_ghost_text() {
    let (mut core, _frontend) = core_with_items(&["apple", "approve", "banana"]);
    let _ = core.render();

    for c in "app".chars() {
        core.handle_intent(Intent::Insert(c));
        let _ = core.render();
    }

    let pending = core
        .entry()
        .pending_completion()
        .expect("the Cursor's own item, \"apple\", extends \"app\"");
    assert_eq!(pending.candidate, "apple");
    assert_eq!(pending.remainder(), "le");

    core.handle_intent(Intent::CursorDown);
    let _ = core.render();

    let pending = core
        .entry()
        .pending_completion()
        .expect("the Cursor now sits on \"approve\", which also extends \"app\"");
    assert_eq!(pending.candidate, "approve");
    assert_eq!(pending.remainder(), "rove");
}

#[test]
fn ghost_text_is_computed_for_an_action_card_whose_primary_extends_the_tail() {
    let (mut core, _frontend) = core_with_activatable_items(&["mycopy"]);
    let _ = core.render();
    core.handle_intent(Intent::ShowActions);
    let _ = core.render();

    for c in "cop".chars() {
        core.handle_intent(Intent::Insert(c));
        let _ = core.render();
    }

    let pending = core
        .entry()
        .pending_completion()
        .expect("the Cursor's action card, \"Copy\", extends \"cop\"");
    assert_eq!(pending.candidate, "Copy");
    assert_eq!(pending.remainder(), "y");
}

#[test]
fn ghost_text_is_computed_for_a_control_card_whose_primary_extends_the_tail() {
    let mut containers = BTreeMap::new();
    containers.insert(ItemId::from_str("dir-a"), vec![tree_file("child")]);
    let (mut core, _frontend, _search_calls, _children_calls) =
        core_with_tree(vec![tree_dir("dir-a")], containers);
    let _ = core.render();
    core.handle_intent(Intent::Activate);
    let _ = core.render();

    for c in "Ba".chars() {
        core.handle_intent(Intent::Insert(c));
        let _ = core.render();
    }

    let pending = core
        .entry()
        .pending_completion()
        .expect("the Cursor's Back Control extends \"Ba\"");
    assert_eq!(pending.candidate, "Back");
    assert_eq!(pending.remainder(), "ck");
}

#[test]
fn ghost_text_is_absent_when_the_cursors_card_primary_does_not_extend_the_tail() {
    let (mut core, _frontend) = core_with_activatable_items(&["mycopy"]);
    let _ = core.render();
    core.handle_intent(Intent::ShowActions);
    let _ = core.render();

    for c in "op".chars() {
        core.handle_intent(Intent::Insert(c));
        let _ = core.render();
    }
    core.handle_intent(Intent::CursorDown);
    let _ = core.render();

    assert!(
        core.entry().pending_completion().is_none(),
        "the Cursor is on Copy, whose primary does not extend \"op\""
    );
}

#[test]
fn tab_on_a_leaf_card_completes_and_commits_in_one_press() {
    let (mut core, _frontend) = core_with_items(&["apple", "banana"]);
    let _ = core.render();
    for c in "app".chars() {
        core.handle_intent(Intent::Insert(c));
        let _ = core.render();
    }
    assert!(core.entry().pending_completion().is_some());

    core.handle_intent(Intent::Complete);
    let _ = core.render();

    let LayerKind::Item { subject, .. } = core.top_layer().kind() else {
        panic!("Tab on a leaf must advance to its action position");
    };
    assert_eq!(
        subject,
        &vec![ItemId::from_str("apple")],
        "the completed card is committed as the action Layer's subject"
    );
}

#[test]
fn tab_with_no_pending_candidate_does_nothing() {
    let (mut core, _frontend) = core_with_items(&["apple", "banana"]);
    let _ = core.render();
    core.handle_intent(Intent::Insert('z')); // matches neither item
    let _ = core.render();

    core.handle_intent(Intent::Complete);
    let _ = core.render();

    assert_eq!(
        core.entry().buffer(),
        "z",
        "Tab with nothing pending changes nothing"
    );
    assert_eq!(core.entry().text_cursor(), 1);
}

#[test]
fn tab_on_a_container_card_completes_and_drills_in_one_press() {
    let mut containers = BTreeMap::new();
    containers.insert(
        ItemId::from_str("dir-a"),
        vec![tree_file("apple"), tree_file("banana")],
    );
    let (mut core, _frontend, _search_calls, _children_calls) =
        core_with_tree(vec![tree_dir("dir-a")], containers);
    let _ = core.render();

    for c in "dir".chars() {
        core.handle_intent(Intent::Insert(c));
        let _ = core.render();
    }
    core.handle_intent(Intent::Complete);
    let _ = core.render();

    assert!(
        core.top_layer().container().is_some(),
        "Tab accepts dir-a and enters it without a second key press"
    );
    assert_eq!(
        core.committed_tokens(),
        vec![CommittedToken {
            key: CardKey::Item(ItemId::from_str("dir-a")),
            label: "dir-a".to_string(),
            glyph: "d".to_string(),
            kind: CommittedTokenKind::Container,
        }],
        "entering through Tab commits the container token"
    );

    core.handle_intent(Intent::Back);
    let _ = core.render();
    assert_eq!(
        core.entry().buffer(),
        "dir",
        "popping after Tab restores the pre-completion tail"
    );
}

/// Ghost text is an affordance, not a selectable thing (§12.2: "it does
/// not compete with §3.3") — it produces no card of its own, so the
/// Cursor and Selection can only ever land on the real items a Provider
/// actually returned.
#[test]
fn the_pending_candidate_produces_no_card_and_cannot_be_activated_or_selected() {
    let (mut core, mut frontend) = core_with_items(&["apple", "banana"]);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    for c in "app".chars() {
        core.handle_intent(Intent::Insert(c));
        let presentation = core.render();
        frontend.present(presentation.entry, presentation.cards);
    }
    assert!(core.entry().pending_completion().is_some());

    let transcript = frontend.transcript();
    let cards = transcript.last().unwrap();
    let labels: Vec<&str> = cards
        .iter()
        .map(|card| card.spec.primary.as_str())
        .collect();
    assert_eq!(
        labels,
        ["apple"],
        "no phantom card for the ghost text — only the real search result"
    );
    assert_eq!(
        core.cursor().current(),
        Some(&CardKey::Item(ItemId::from_str("apple")))
    );
    assert!(core.selection().is_empty());

    core.handle_intent(Intent::ToggleSelection);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    assert!(
        core.selection()
            .contains(&CardKey::Item(ItemId::from_str("apple"))),
        "toggling selects the real item under the Cursor, never the ghost text"
    );
}

/// §12.4: Tab on an Item commits it as a chip and opens its Layer. The chip
/// carries the Item's identity, not its text, and Backspace on the empty tail
/// removes it, returning to the list as it was left (§12).
#[test]
fn tab_on_an_item_commits_it_as_a_chip_and_backspace_removes_it() {
    use manifold_vocab::CommittedTokenKind;

    let (mut core, mut frontend) = core_with_both_default_capabilities(vec![file_item("a")]);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::CursorDown); // scope cursor -> a
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    core.handle_intent(Intent::Complete);
    core.render();

    assert!(matches!(core.top_layer().kind(), LayerKind::Item { .. }));
    let tokens = core.committed_tokens();
    let [chip] = tokens.as_slice() else {
        panic!("one chip for the one subject, got {tokens:?}");
    };
    assert_eq!(chip.kind, CommittedTokenKind::Item);
    assert_eq!(chip.key, CardKey::Item(file_item("a").identity));

    core.handle_intent(Intent::DeleteBackward);
    core.render();
    assert!(matches!(core.top_layer().kind(), LayerKind::Scope { .. }));
    assert!(
        core.committed_tokens().is_empty(),
        "the chip went with the Layer"
    );
}

/// §12.4: committing a subject chooses *what*, so Tab never runs a default
/// action the way Enter does. Text typed after the chip filters its actions.
#[test]
fn text_after_an_item_chip_filters_its_actions() {
    let (mut core, mut frontend) = core_with_both_default_capabilities(vec![file_item("a")]);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::CursorDown);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::Complete);
    core.handle_intent(Intent::Insert('d'));
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    let last = frontend.transcript().last().unwrap().clone();
    let labels: Vec<&str> = last.iter().map(|card| card.spec.primary.as_str()).collect();
    assert_eq!(labels, ["Delete"]);
}

/// §9.4, §13.1: the item Layer's panel is the Provider's own description of
/// the subject — its kind and supporting lines — and a glyph, since a file
/// has no picture. Nothing in it is gathered by Core.
#[test]
fn the_item_layer_panel_describes_its_subject() {
    let mut item = file_item("a");
    item.presentation_hints.supporting = vec!["Artist · Album".to_string()];
    let (mut core, mut frontend) = core_with_both_default_capabilities(vec![item]);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::CursorDown);
    core.render();
    core.handle_intent(Intent::Complete);
    let presentation = core.render();

    let panel = presentation.panel.expect("the item Layer has a panel");
    let fields: Vec<_> = panel
        .spec
        .fields
        .iter()
        .map(|field| (field.label.as_str(), field.value.value.as_str()))
        .collect();
    assert_eq!(fields, [("Kind", "File"), ("", "Artist · Album")]);
    assert_eq!(
        panel.spec.visual.as_ref().expect("a glyph").prominence,
        manifold_vocab::VisualProminence::Accessory
    );
}

/// §12.4, §13.3: the item Layer names its subject in the panel and heads its
/// cards by what they are, so "Actions" is a section and not a title.
#[test]
fn the_item_layer_names_the_subject_in_the_panel_and_heads_the_actions() {
    let (mut core, mut frontend) = core_with_both_default_capabilities(vec![file_item("a")]);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    core.handle_intent(Intent::CursorDown);
    core.render();
    core.handle_intent(Intent::Complete);
    let presentation = core.render();

    assert_eq!(presentation.panel.expect("a panel").spec.heading.value, "a");
    let headings: Vec<_> = presentation
        .sections
        .iter()
        .map(|section| section.heading.as_deref())
        .collect();
    assert_eq!(headings, [Some("Actions")]);
}

/// §12.4: several subjects leave one chip that says how many.
#[test]
fn a_selection_commits_as_one_chip_that_counts_its_subjects() {
    let (mut core, mut frontend) =
        core_with_both_default_capabilities(vec![file_item("a"), file_item("b")]);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    // The Cursor already starts on the first card (§2, §7.1).
    core.handle_intent(Intent::ToggleSelection);
    core.handle_intent(Intent::CursorDown);
    core.handle_intent(Intent::ToggleSelection);
    core.render();
    core.handle_intent(Intent::Complete);
    core.render();

    let tokens = core.committed_tokens();
    let [chip] = tokens.as_slice() else {
        panic!("one chip for the selection, got {tokens:?}");
    };
    assert_eq!(chip.label, "2 items");
}

/// Marks each of `names` and opens the actions for the set.
fn select_and_show_actions(core: &mut Core, frontend: &mut RecordingFrontend, names: &[&str]) {
    for name in names {
        move_cursor_to_item_labelled(core, frontend, name);
        core.handle_intent(Intent::ToggleSelection);
        let presentation = core.render();
        frontend.present(presentation.entry, presentation.cards);
    }
    core.handle_intent(Intent::ShowActions);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
}

fn card_named(core: &mut Core, name: &str) -> Option<(bool, Option<Unavailable>)> {
    core.render()
        .cards
        .iter()
        .find(|card| card.spec.primary == name)
        .map(|card| (card.selected, card.unavailable.clone()))
}

/// §17: four files selected, one gone while the destination is being chosen.
#[test]
fn a_copy_of_four_with_one_gone_places_three_and_names_only_the_fourth() {
    let dir = ScratchDir::new("copy-four-one-gone");
    let names = ["a.txt", "b.txt", "c.txt", "d.txt"];
    for name in names {
        std::fs::write(dir.path.join(name), name).unwrap();
    }
    std::fs::create_dir(dir.path.join("destdir")).unwrap();
    let (mut core, mut frontend) = core_for_real_copy(&dir.path);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    select_and_show_actions(&mut core, &mut frontend, &names);
    move_cursor_to_bid_labelled(&mut core, "Copy");
    core.handle_intent(Intent::Activate);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);
    move_cursor_to_item_labelled(&mut core, &mut frontend, "destdir");
    std::fs::remove_file(dir.path.join("b.txt")).unwrap();
    core.handle_intent(Intent::Activate);

    for name in ["a.txt", "c.txt", "d.txt"] {
        assert!(dir.path.join("destdir").join(name).exists(), "{name}");
        // Done, so no longer marked and nothing to say about it.
        assert_eq!(card_named(&mut core, name), Some((false, None)), "{name}");
    }
    assert!(!dir.path.join("destdir/b.txt").exists());
    assert_eq!(core.last_outcome(), Some(&Err(Unavailable::NotApplicable)));
}

/// Only what was removed leaves the listing; what could not be stays, marked.
#[test]
fn a_delete_that_half_succeeds_removes_only_what_it_deleted() {
    let dir = ScratchDir::new("delete-half");
    std::fs::write(dir.path.join("a.txt"), b"a").unwrap();
    std::fs::write(dir.path.join("b.txt"), b"b").unwrap();
    let (mut core, mut frontend) = core_for_real_copy(&dir.path);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    select_and_show_actions(&mut core, &mut frontend, &["a.txt", "b.txt"]);
    move_cursor_to_bid_labelled(&mut core, "Delete");
    activate_delete(&mut core);
    // Replaced by a directory, which a file delete will not remove.
    std::fs::remove_file(dir.path.join("b.txt")).unwrap();
    std::fs::create_dir(dir.path.join("b.txt")).unwrap();
    confirm_delete(&mut core);

    assert!(!dir.path.join("a.txt").exists());
    assert!(
        card_named(&mut core, "a.txt").is_none(),
        "gone from the list"
    );
    let (selected, reason) = card_named(&mut core, "b.txt").expect("still listed");
    assert!(selected);
    assert_eq!(reason, Some(Unavailable::NotApplicable));
}
