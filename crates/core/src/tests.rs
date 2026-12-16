use super::*;
use manifold_provider::{Presents, SearchResult};
use manifold_vocab::{
    Action, ActionId, AttributeName, AttributeShape, BoundSlot, CardSlot, Facet, FacetContract,
    IntegratorEvent, Item, Lease, LiveOrdering, LiveResultSet, RequestKind, Section, SectionId,
    SubscriptionName,
};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

struct SilentProvider;
impl Provider for SilentProvider {
    fn search(
        &self,
        _query: &str,
        _modifiers: &[manifold_vocab::ModifierId],
        _source: &dyn SourceAccess,
    ) -> SearchResult {
        SearchResult::default()
    }
}

struct SilentAdapter;
impl Adapter for SilentAdapter {
    fn actions(&self, _subject: &[Item]) -> Vec<Action> {
        Vec::new()
    }
}

struct LiveCardProvider;
impl Provider for LiveCardProvider {
    fn search(
        &self,
        _query: &str,
        _modifiers: &[manifold_vocab::ModifierId],
        _source: &dyn SourceAccess,
    ) -> SearchResult {
        SearchResult {
            items: vec![Item {
                identity: ItemId::from_str("live"),
                kind: "Live".to_string(),
                facets: BTreeSet::new(),
                attributes: BTreeMap::new(),
                provenance: "test".to_string(),
                presentation_hints: PresentationHints {
                    found_in: None,
                    gauges: Default::default(),
                    glyph: "*".to_string(),
                    primary: "static fallback".to_string(),
                    supporting: vec!["static copy".to_string(), "other fallback".to_string()],
                    bound_slots: vec![
                        BoundSlot {
                            slot: CardSlot::Primary,
                            subscription: SubscriptionName("test.live".to_string()),
                            field: "value".to_string(),
                        },
                        BoundSlot {
                            slot: CardSlot::Supporting(0),
                            subscription: SubscriptionName("test.live".to_string()),
                            field: "value".to_string(),
                        },
                        BoundSlot {
                            slot: CardSlot::Supporting(1),
                            subscription: SubscriptionName("test.live".to_string()),
                            field: "other".to_string(),
                        },
                    ],
                    trailing: Vec::new(),
                    visual: None,
                },
            }],
            reason: None,
        }
    }
}

struct LeaseRecorder(Arc<Mutex<Vec<(bool, Lease)>>>);
impl Integrator for LeaseRecorder {
    fn serves(&self) -> Vec<RequestKind> {
        Vec::new()
    }

    fn invoke(&self, _request: &manifold_vocab::InvocationRequest) -> Result<Outcome, Unavailable> {
        Err(Unavailable::NotApplicable)
    }

    fn subscriptions(&self) -> Vec<SubscriptionName> {
        vec![SubscriptionName("test.live".to_string())]
    }

    fn grant_lease(&self, lease: &Lease) {
        self.0.lock().unwrap().push((true, lease.clone()));
    }

    fn release_lease(&self, lease: &Lease) {
        self.0.lock().unwrap().push((false, lease.clone()));
    }
}

struct LiveSetProvider {
    responses: Arc<Mutex<Vec<Vec<Item>>>>,
    calls: Arc<AtomicUsize>,
}

type LeaseEvents = Arc<Mutex<Vec<(bool, Lease)>>>;

impl Provider for LiveSetProvider {
    fn arranges(&self) -> Option<&dyn manifold_provider::Arranges> {
        Some(self)
    }

    fn search(
        &self,
        _: &str,
        _: &[manifold_vocab::ModifierId],
        _: &dyn SourceAccess,
    ) -> SearchResult {
        self.calls.fetch_add(1, Ordering::Relaxed);
        SearchResult {
            items: self.responses.lock().unwrap().remove(0),
            reason: None,
        }
    }
}

impl manifold_provider::Arranges for LiveSetProvider {
    fn sections(&self) -> Vec<Section> {
        vec![Section {
            id: SectionId("live".to_string()),
            heading: "Live".to_string(),
            holds_in_search: false,
        }]
    }
    fn section_for(&self, _: &Item) -> Option<SectionId> {
        Some(SectionId("live".to_string()))
    }
    fn live_result_sets(&self) -> Vec<LiveResultSet> {
        vec![LiveResultSet {
            section: Some(SectionId("live".to_string())),
            subscription: SubscriptionName("test.live".to_string()),
            ordering: LiveOrdering::Stable,
        }]
    }
}

fn live_core(responses: Vec<Vec<Item>>) -> (Core, Arc<AtomicUsize>, LeaseEvents) {
    let calls = Arc::new(AtomicUsize::new(0));
    let events = Arc::new(Mutex::new(Vec::new()));
    let core = Core::new(
        vec![Box::new(LiveSetProvider {
            responses: Arc::new(Mutex::new(responses)),
            calls: Arc::clone(&calls),
        })],
        Vec::new(),
        vec![Box::new(LeaseRecorder(Arc::clone(&events)))],
    )
    .unwrap();
    (core, calls, events)
}

fn live_lease() -> Lease {
    Lease {
        element: LeaseElement::Section(SectionId("live".to_string())),
        subscription: SubscriptionName("test.live".to_string()),
    }
}

fn trigger_live(core: &mut Core) {
    assert!(core.handle_event(IntegratorEvent::Invalidate(live_lease())));
    std::thread::sleep(Duration::from_millis(110));
    let _ = core.render();
}

fn live_item(name: &str) -> Item {
    Item {
        identity: ItemId::from_str(name),
        kind: "Live".to_string(),
        facets: BTreeSet::new(),
        attributes: BTreeMap::new(),
        provenance: "test".to_string(),
        presentation_hints: PresentationHints {
            found_in: None,
            gauges: Default::default(),
            glyph: "*".to_string(),
            primary: name.to_string(),
            supporting: Vec::new(),
            bound_slots: Vec::new(),
            trailing: Vec::new(),
            visual: None,
        },
    }
}

#[test]
fn a_live_rerun_keeps_existing_order_and_inserts_new_items_at_their_rank() {
    let (mut core, _, _) = live_core(vec![
        vec![live_item("a"), live_item("c")],
        vec![live_item("a"), live_item("b"), live_item("c")],
    ]);
    // Commit 3: a non-empty query keeps this unscoped root fanning
    // out; `LiveSetProvider::search` ignores its `query` argument, so
    // any non-empty text reaches the same fixed responses.
    let _ = core.set_buffer("x");
    trigger_live(&mut core);
    assert_eq!(
        core.top_layer()
            .items()
            .iter()
            .map(|item| item.presentation_hints.primary.as_str())
            .collect::<Vec<_>>(),
        ["a", "b", "c"]
    );
}

#[test]
fn a_live_rerun_reanchors_cursor_and_shrinks_selection() {
    let (mut core, _, _) = live_core(vec![
        vec![
            live_item("a"),
            live_item("b"),
            live_item("c"),
            live_item("d"),
            live_item("e"),
        ],
        vec![live_item("a"), live_item("b"), live_item("e")],
    ]);
    // Commit 3: see the comment on the previous test.
    let _ = core.set_buffer("x");
    core.handle_intent(Intent::CursorDown);
    core.handle_intent(Intent::CursorDown);
    core.handle_intent(Intent::ToggleSelection);
    trigger_live(&mut core);
    assert_eq!(
        core.cursor().current(),
        Some(&CardKey::Item(ItemId::from_str("b")))
    );
    assert!(core.selection().is_empty());
}

#[test]
fn live_events_coalesce_and_an_unmounted_section_stops_rerunning() {
    let (mut core, calls, events) = live_core(vec![vec![live_item("a")], Vec::new()]);
    // Commit 3: see the comment on `a_live_rerun_keeps_existing_order_and_inserts_new_items_at_their_rank`.
    let _ = core.set_buffer("x");
    for _ in 0..3 {
        assert!(core.handle_event(IntegratorEvent::Invalidate(live_lease())));
    }
    std::thread::sleep(Duration::from_millis(110));
    let _ = core.render();
    assert_eq!(calls.load(Ordering::Relaxed), 2);
    assert_eq!(
        events
            .lock()
            .unwrap()
            .iter()
            .map(|(granted, _)| *granted)
            .collect::<Vec<_>>(),
        [true, false]
    );
    assert!(!core.handle_event(IntegratorEvent::Invalidate(live_lease())));
    assert_eq!(calls.load(Ordering::Relaxed), 2);
}

/// A Provider whose whole listing is live: no section, no heading.
struct WholeListingProvider {
    responses: Arc<Mutex<Vec<Vec<Item>>>>,
    calls: Arc<AtomicUsize>,
}

impl Provider for WholeListingProvider {
    fn arranges(&self) -> Option<&dyn manifold_provider::Arranges> {
        Some(self)
    }

    fn search(
        &self,
        _: &str,
        _: &[manifold_vocab::ModifierId],
        _: &dyn SourceAccess,
    ) -> SearchResult {
        self.calls.fetch_add(1, Ordering::Relaxed);
        let mut responses = self.responses.lock().unwrap();
        let items = if responses.len() > 1 {
            responses.remove(0)
        } else {
            responses.first().cloned().unwrap_or_default()
        };
        SearchResult {
            items,
            reason: None,
        }
    }
}

impl manifold_provider::Arranges for WholeListingProvider {
    fn live_result_sets(&self) -> Vec<LiveResultSet> {
        vec![LiveResultSet {
            section: None,
            subscription: SubscriptionName("test.live".to_string()),
            ordering: LiveOrdering::Stable,
        }]
    }
}

fn whole_listing_core(responses: Vec<Vec<Item>>) -> (Core, Arc<AtomicUsize>, LeaseEvents) {
    let calls = Arc::new(AtomicUsize::new(0));
    let events = Arc::new(Mutex::new(Vec::new()));
    let core = Core::new(
        vec![Box::new(WholeListingProvider {
            responses: Arc::new(Mutex::new(responses)),
            calls: Arc::clone(&calls),
        })],
        Vec::new(),
        vec![Box::new(LeaseRecorder(Arc::clone(&events)))],
    )
    .unwrap();
    (core, calls, events)
}

fn whole_listing_lease() -> Lease {
    Lease {
        element: LeaseElement::SelectionView,
        subscription: SubscriptionName("test.live".to_string()),
    }
}

#[test]
fn a_whole_listing_is_leased_while_empty_and_wakes_when_something_arrives() {
    // §7.1: nothing has arrived at the first frame, which is exactly when a
    // section's lease would not exist for want of a card to hold it.
    let (mut core, calls, events) =
        whole_listing_core(vec![Vec::new(), vec![live_item("a"), live_item("b")]]);
    let first = core.set_buffer("");
    assert!(first.cards.is_empty());
    core.report_visibility(VisibilityReport::default());
    assert_eq!(
        events.lock().unwrap().as_slice(),
        [(true, whole_listing_lease())]
    );

    assert!(core.handle_event(IntegratorEvent::Invalidate(whole_listing_lease())));
    std::thread::sleep(Duration::from_millis(110));
    let shown = core.render();
    assert_eq!(calls.load(Ordering::Relaxed), 2);
    assert_eq!(
        shown
            .cards
            .iter()
            .map(|card| card.spec.primary.as_str())
            .collect::<Vec<_>>(),
        ["a", "b"]
    );
    // No section was declared, so none is headed (§9.2).
    assert!(shown.sections.is_empty());
}

#[test]
fn a_whole_listing_lease_is_released_when_the_listing_is_left() {
    let (mut core, _, events) = whole_listing_core(vec![vec![live_item("a")]]);
    let _ = core.set_buffer("");
    core.report_visibility(VisibilityReport::default());
    // Committing the item opens its Layer: the listing is no longer shown.
    core.handle_intent(Intent::ShowActions);
    let _ = core.render();
    core.report_visibility(VisibilityReport::default());
    assert_eq!(
        events
            .lock()
            .unwrap()
            .iter()
            .map(|(granted, _)| *granted)
            .collect::<Vec<_>>(),
        [true, false]
    );
    assert!(!core.handle_event(IntegratorEvent::Invalidate(whole_listing_lease())));
}

struct LivePanelProvider;
impl Provider for LivePanelProvider {
    fn presents(&self) -> Option<&dyn manifold_provider::Presents> {
        Some(self)
    }

    fn search(
        &self,
        _query: &str,
        _modifiers: &[manifold_vocab::ModifierId],
        _source: &dyn SourceAccess,
    ) -> SearchResult {
        SearchResult::default()
    }
}

impl Presents for LivePanelProvider {
    fn context_panel(&self, _container: Option<&Item>) -> Option<PanelSpec> {
        Some(PanelSpec {
            heading: PanelValue {
                value: "Live panel".to_string(),
                binding: None,
            },
            visual: None,
            fields: vec![PanelField {
                label: "Value".to_string(),
                value: PanelValue {
                    value: "static fallback".to_string(),
                    binding: Some(manifold_vocab::PanelBinding {
                        subscription: SubscriptionName("test.live".to_string()),
                        field: "value".to_string(),
                    }),
                },
                progress: None,
            }],
        })
    }
}

struct PanelThenNoneProvider;
impl Provider for PanelThenNoneProvider {
    fn presents(&self) -> Option<&dyn manifold_provider::Presents> {
        Some(self)
    }

    fn search(
        &self,
        _query: &str,
        _modifiers: &[manifold_vocab::ModifierId],
        _source: &dyn SourceAccess,
    ) -> SearchResult {
        SearchResult::default()
    }
}

impl Presents for PanelThenNoneProvider {
    fn context_panel(&self, container: Option<&Item>) -> Option<PanelSpec> {
        container.is_none().then(|| PanelSpec {
            heading: PanelValue {
                value: "Live panel".to_string(),
                binding: None,
            },
            visual: None,
            fields: vec![PanelField {
                label: "Value".to_string(),
                value: PanelValue {
                    value: "static fallback".to_string(),
                    binding: Some(manifold_vocab::PanelBinding {
                        subscription: SubscriptionName("test.live".to_string()),
                        field: "value".to_string(),
                    }),
                },
                progress: None,
            }],
        })
    }
}

struct PanelProvider {
    name: &'static str,
    container: bool,
}

impl Provider for PanelProvider {
    fn browses(&self) -> Option<&dyn manifold_provider::Browses> {
        Some(self)
    }

    fn presents(&self) -> Option<&dyn manifold_provider::Presents> {
        Some(self)
    }

    fn search(
        &self,
        _query: &str,
        _modifiers: &[manifold_vocab::ModifierId],
        _source: &dyn SourceAccess,
    ) -> SearchResult {
        SearchResult {
            items: vec![Item {
                identity: ItemId::from_str(self.name),
                kind: if self.container { "Directory" } else { "Item" }.to_string(),
                facets: if self.container {
                    BTreeSet::from([Facet("container".to_string())])
                } else {
                    BTreeSet::new()
                },
                attributes: BTreeMap::new(),
                provenance: self.name.to_string(),
                presentation_hints: PresentationHints {
                    found_in: None,
                    gauges: Default::default(),
                    glyph: String::new(),
                    primary: self.name.to_string(),
                    supporting: Vec::new(),
                    bound_slots: Vec::new(),
                    trailing: Vec::new(),
                    visual: None,
                },
            }],
            reason: None,
        }
    }

    fn registrations(&self) -> manifold_vocab::Registrations {
        manifold_vocab::Registrations {
            scope: Some(manifold_vocab::ScopeName(self.name.to_string())),
            ..Default::default()
        }
    }
}

impl manifold_provider::Browses for PanelProvider {
    fn children(
        &self,
        container: &Item,
        _query: &str,
        _modifiers: &[manifold_vocab::ModifierId],
    ) -> Option<SearchResult> {
        (container.provenance == self.name).then_some(SearchResult::default())
    }
}

impl Presents for PanelProvider {
    fn context_panel(&self, container: Option<&Item>) -> Option<PanelSpec> {
        container
            .is_none_or(|container| container.provenance == self.name)
            .then(|| PanelSpec {
                heading: PanelValue {
                    value: format!("{} panel", self.name),
                    binding: None,
                },
                visual: None,
                fields: vec![PanelField {
                    label: "Value".to_string(),
                    value: PanelValue {
                        value: "static fallback".to_string(),
                        binding: Some(manifold_vocab::PanelBinding {
                            subscription: SubscriptionName("test.live".to_string()),
                            field: "value".to_string(),
                        }),
                    },
                    progress: None,
                }],
            })
    }
}

struct DispositionAdapter;
impl Adapter for DispositionAdapter {
    fn actions(&self, _subject: &[Item]) -> Vec<Action> {
        Vec::new()
    }

    fn invoke(
        &self,
        _action_id: &ActionId,
        _subject: &[Item],
        _argument: Option<manifold_vocab::Argument<'_>>,
    ) -> Vec<manifold_vocab::InvocationRequest> {
        vec![manifold_vocab::InvocationRequest {
            kind: RequestKind("test.disposition".to_string()),
            payload: Box::new(()),
        }]
    }
}

struct DispositionIntegrator(Result<Outcome, Unavailable>);
impl Integrator for DispositionIntegrator {
    fn serves(&self) -> Vec<RequestKind> {
        vec![RequestKind("test.disposition".to_string())]
    }

    fn invoke(&self, _request: &manifold_vocab::InvocationRequest) -> Result<Outcome, Unavailable> {
        self.0.clone()
    }
}

fn disposition_action(disposition: Disposition) -> Action {
    Action {
        id: ActionId::from_str("test-disposition"),
        label: "Test".to_string(),
        glyph: "!".to_string(),
        performer: Performer::Integrator,
        disposition,
        exposure: Exposure::ActionLayer,
        premises: Vec::new(),
        unavailable: None,
        argument: None,
    }
}

fn core_for_disposition(result: Result<Outcome, Unavailable>) -> Core {
    Core::new(
        Vec::new(),
        vec![Box::new(DispositionAdapter)],
        vec![Box::new(DispositionIntegrator(result))],
    )
    .unwrap()
}

#[test]
fn the_placeholder_follows_what_the_layer_is_answering_from() {
    let provider =
        |name, container| -> Box<dyn Provider> { Box::new(PanelProvider { name, container }) };
    let integrator = LeaseRecorder(Arc::new(Mutex::new(Vec::new())));
    let mut core = Core::new(
        vec![provider("files", true), provider("music", false)],
        Vec::new(),
        vec![Box::new(integrator)],
    )
    .unwrap();
    assert_eq!(core.render().entry.placeholder, Some("Search"));

    core.interaction.layers.push_scope(
        Item {
            identity: ItemId::from_str("dir"),
            kind: "Directory".to_string(),
            facets: BTreeSet::new(),
            attributes: BTreeMap::new(),
            provenance: "files".to_string(),
            presentation_hints: PresentationHints {
                primary: "Projects".to_string(),
                ..PresentationHints::default()
            },
        },
        None,
        None,
    );
    assert_eq!(core.render().entry.placeholder, Some("Filter Projects"));
}

#[test]
fn pointing_moves_the_cursor_only_to_a_presented_card() {
    let mut core = Core::new(
        vec![
            Box::new(PanelProvider {
                name: "first",
                container: false,
            }),
            Box::new(PanelProvider {
                name: "second",
                container: false,
            }),
        ],
        Vec::new(),
        vec![Box::new(LeaseRecorder(Arc::new(Mutex::new(Vec::new()))))],
    )
    .unwrap();
    let _ = core.set_buffer("x");
    let second = CardKey::Item(ItemId::from_str("second"));

    let _ = core.handle_intent(Intent::PointAt(second.clone()));
    assert_eq!(core.cursor().current(), Some(&second));

    let gone = CardKey::Item(ItemId::from_str("gone"));
    let _ = core.handle_intent(Intent::PointAt(gone));
    assert_eq!(core.cursor().current(), Some(&second));
}

#[test]
fn a_card_names_its_domain_only_where_domains_are_mixed() {
    let provider = |name| -> Box<dyn Provider> {
        Box::new(PanelProvider {
            name,
            container: false,
        })
    };
    let trailing = |providers| {
        let integrator = LeaseRecorder(Arc::new(Mutex::new(Vec::new())));
        let mut core = Core::new(providers, Vec::new(), vec![Box::new(integrator)]).unwrap();
        let _ = core.set_buffer("x");
        core.presented_cards
            .iter()
            .map(|card| card.spec.markers.clone())
            .collect::<Vec<_>>()
    };

    assert_eq!(
        trailing(vec![provider("files"), provider("music")]),
        [["files"], ["music"]]
    );
    assert_eq!(trailing(vec![provider("files")]), [Vec::<String>::new()]);
}

#[test]
fn dismiss_exits_after_both_success_and_unavailability() {
    for result in [Ok(Outcome::Succeeded), Err(Unavailable::NotRunning)] {
        let mut core = core_for_disposition(result.clone());
        assert_eq!(
            core.invoke_action(&disposition_action(Disposition::Dismiss), 0, &[], None),
            IntentOutcome::Exited
        );
        assert_eq!(core.last_outcome(), Some(&result));
    }
}

#[test]
fn dismiss_on_success_retains_unavailability_but_exits_after_success() {
    let mut succeeded = core_for_disposition(Ok(Outcome::Succeeded));
    assert_eq!(
        succeeded.invoke_action(
            &disposition_action(Disposition::DismissOnSuccess),
            0,
            &[],
            None
        ),
        IntentOutcome::Exited
    );

    let mut failed = core_for_disposition(Err(Unavailable::NotRunning));
    assert_eq!(
        failed.invoke_action(
            &disposition_action(Disposition::DismissOnSuccess),
            0,
            &[],
            None
        ),
        IntentOutcome::Continue
    );
    assert_eq!(failed.last_outcome(), Some(&Err(Unavailable::NotRunning)));
}

#[test]
fn stay_never_exits() {
    for result in [Ok(Outcome::Succeeded), Err(Unavailable::NotRunning)] {
        let mut core = core_for_disposition(result);
        assert_eq!(
            core.invoke_action(&disposition_action(Disposition::Stay), 0, &[], None),
            IntentOutcome::Continue
        );
    }
}

#[test]
fn successful_dismiss_unwinds_invocation_scaffolding_before_exit() {
    let mut core = core_for_disposition(Ok(Outcome::Succeeded));
    core.interaction
        .layers
        .push_item_layer(Vec::new(), Vec::new());

    assert_eq!(
        core.invoke_action(&disposition_action(Disposition::Dismiss), 0, &[], None),
        IntentOutcome::Exited
    );
    assert_eq!(core.interaction.layers.depth(), 1);
}

#[test]
fn visibility_leases_follow_the_viewport_without_rendering() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let mut core = Core::new(
        vec![Box::new(LiveCardProvider)],
        Vec::new(),
        vec![Box::new(LeaseRecorder(Arc::clone(&events)))],
    )
    .unwrap();
    // Commit 3: see the comment on `a_bound_event_updates_every_matching_field_but_not_other_fields`.
    let _ = core.set_buffer("x");
    let presented = core.presented_cards.clone();

    // No report is no lease: headless and CLI remain static by construction.
    assert!(core.leases.is_empty());
    assert!(events.lock().unwrap().is_empty());

    let visible = VisibilityReport {
        cards: [CardKey::Item(ItemId::from_str("live"))]
            .into_iter()
            .collect(),
        context_panel: false,
    };
    core.report_visibility(visible.clone());
    assert_eq!(core.presented_cards, presented);
    assert!(!core.query_changed);

    core.report_visibility(VisibilityReport::default());
    core.report_visibility(visible);
    assert_eq!(
        events
            .lock()
            .unwrap()
            .iter()
            .map(|(granted, _)| *granted)
            .collect::<Vec<_>>(),
        [true, false, true]
    );
}

#[test]
fn a_live_heading_can_answer_with_the_fallback_itself() {
    let mut heading = PanelValue {
        value: "Idle".into(),
        binding: Some(manifold_vocab::PanelBinding {
            subscription: SubscriptionName("test.live".into()),
            field: "title".into(),
        }),
    };
    let lease = Lease {
        element: LeaseElement::ContextPanel,
        subscription: SubscriptionName("test.live".into()),
    };
    let mut unavailable = BTreeMap::new();
    let mut values = BTreeMap::new();
    assert!(apply_panel_binding(
        &mut heading,
        "heading",
        &values,
        &mut unavailable
    ));
    for answer in [Ok("Idle".into()), Err(Unavailable::NotRunning)] {
        values.insert((lease.clone(), "title".into()), answer);
        assert!(!apply_panel_binding(
            &mut heading,
            "heading",
            &values,
            &mut unavailable
        ));
    }
}

#[test]
fn a_panel_lease_survives_a_layer_change_with_the_same_subscription() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let mut core = Core::new(
        vec![Box::new(LivePanelProvider)],
        Vec::new(),
        vec![Box::new(LeaseRecorder(Arc::clone(&events)))],
    )
    .unwrap();
    core.render();
    core.report_visibility(VisibilityReport {
        cards: BTreeSet::new(),
        context_panel: true,
    });

    core.interaction.layers.push_scope(
        Item {
            identity: ItemId::from_str("next"),
            kind: "Scope".to_string(),
            facets: BTreeSet::new(),
            attributes: BTreeMap::new(),
            provenance: "test".to_string(),
            presentation_hints: PresentationHints::default(),
        },
        None,
        None,
    );
    core.render();
    core.report_visibility(VisibilityReport {
        cards: BTreeSet::new(),
        context_panel: true,
    });

    assert_eq!(
        events
            .lock()
            .unwrap()
            .iter()
            .map(|(granted, _)| *granted)
            .collect::<Vec<_>>(),
        [true]
    );
}

#[test]
fn a_panel_lease_releases_when_the_next_layer_declares_no_panel() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let mut core = Core::new(
        vec![Box::new(PanelThenNoneProvider)],
        Vec::new(),
        vec![Box::new(LeaseRecorder(Arc::clone(&events)))],
    )
    .unwrap();
    core.render();
    core.report_visibility(VisibilityReport {
        cards: BTreeSet::new(),
        context_panel: true,
    });
    core.interaction.layers.push_scope(
        Item {
            identity: ItemId::from_str("next"),
            kind: "Scope".to_string(),
            facets: BTreeSet::new(),
            attributes: BTreeMap::new(),
            provenance: "test".to_string(),
            presentation_hints: PresentationHints::default(),
        },
        None,
        None,
    );
    core.render();
    core.report_visibility(VisibilityReport {
        cards: BTreeSet::new(),
        context_panel: false,
    });

    assert_eq!(
        events
            .lock()
            .unwrap()
            .iter()
            .map(|(granted, _)| *granted)
            .collect::<Vec<_>>(),
        [true, false]
    );
}

#[test]
fn a_single_provider_scope_shows_its_panel() {
    let mut core = Core::new(
        vec![Box::new(PanelProvider {
            name: "one",
            container: false,
        })],
        Vec::new(),
        Vec::new(),
    )
    .unwrap();

    assert_eq!(core.render().panel.unwrap().spec.heading.value, "one panel");
}

#[test]
fn a_multi_provider_scope_shows_no_provider_panel_or_panel_lease() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let mut core = Core::new(
        vec![
            Box::new(PanelProvider {
                name: "one",
                container: false,
            }),
            Box::new(PanelProvider {
                name: "two",
                container: false,
            }),
        ],
        Vec::new(),
        vec![Box::new(LeaseRecorder(Arc::clone(&events)))],
    )
    .unwrap();

    // Commit 3: a non-empty query keeps this unscoped root fanning
    // out to both Providers; `PanelProvider::search` ignores its
    // `query` argument, so any non-empty text reaches the same fixed
    // cards.
    let presentation = core.set_buffer("x");
    assert!(presentation.panel.is_none());
    assert_eq!(presentation.cards.len(), 2, "both Providers contribute");
    core.report_visibility(VisibilityReport {
        cards: BTreeSet::new(),
        context_panel: true,
    });

    assert!(events.lock().unwrap().is_empty());
}

#[test]
fn drilling_into_a_provider_container_restores_its_panel() {
    let mut core = Core::new(
        vec![
            Box::new(PanelProvider {
                name: "one",
                container: true,
            }),
            Box::new(PanelProvider {
                name: "two",
                container: false,
            }),
        ],
        vec![Box::new(manifold_adapter_container::ContainerAdapter)],
        Vec::new(),
    )
    .unwrap();

    // Commit 3: see the comment on `a_multi_provider_scope_shows_no_provider_panel_or_panel_lease`.
    assert!(core.set_buffer("x").panel.is_none());
    core.handle_intent(Intent::Activate);

    assert_eq!(core.render().panel.unwrap().spec.heading.value, "one panel");
}

#[test]
fn a_scoped_provider_shows_its_panel_even_with_others_loaded() {
    let mut core = Core::new(
        vec![
            Box::new(PanelProvider {
                name: "music",
                container: false,
            }),
            Box::new(PanelProvider {
                name: "files",
                container: false,
            }),
        ],
        Vec::new(),
        Vec::new(),
    )
    .unwrap();

    core.set_buffer("@music");
    core.handle_intent(Intent::Complete);

    let presentation = core.render();
    assert_eq!(
        presentation.panel.unwrap().spec.heading.value,
        "music panel"
    );
    assert_eq!(
        presentation.cards.len(),
        1,
        "the active scope narrows search to music alone"
    );
}

#[test]
fn a_sigil_offers_the_typed_form_of_the_scope_under_the_cursor_as_ghost_text() {
    let mut core = Core::new(
        vec![
            Box::new(PanelProvider {
                name: "music",
                container: false,
            }),
            Box::new(PanelProvider {
                name: "files",
                container: false,
            }),
        ],
        Vec::new(),
        Vec::new(),
    )
    .unwrap();

    // The card reads as the scope's name; what completes `@` is its `@name`.
    let ghost = core.set_buffer("@").entry.ghost;
    assert!(
        ghost.is_some_and(|rest| !rest.is_empty()),
        "a lone @ completes to the scope under the cursor: {ghost:?}"
    );
    let ghost = core.set_buffer("@mu").entry.ghost;
    assert_eq!(ghost, Some("sic"));
}

#[test]
fn a_second_scope_is_not_offered_once_one_is_chosen() {
    let mut core = Core::new(
        vec![
            Box::new(PanelProvider {
                name: "music",
                container: false,
            }),
            Box::new(PanelProvider {
                name: "files",
                container: false,
            }),
        ],
        Vec::new(),
        Vec::new(),
    )
    .unwrap();

    core.set_buffer("@music");
    core.handle_intent(Intent::Complete);
    // Two domains would narrow to the Providers both name, which is none.
    let ghost = core.set_buffer("@fi").entry.ghost;
    assert_eq!(ghost, None, "no second scope is completed");
    assert_eq!(
        core.render().entry.tokens.len(),
        1,
        "the chosen scope stays"
    );
}

#[test]
fn drilling_into_a_container_under_an_active_scope_keeps_the_panel() {
    let mut core = Core::new(
        vec![
            Box::new(PanelProvider {
                name: "one",
                container: true,
            }),
            Box::new(PanelProvider {
                name: "two",
                container: false,
            }),
        ],
        vec![Box::new(manifold_adapter_container::ContainerAdapter)],
        Vec::new(),
    )
    .unwrap();

    core.set_buffer("@one");
    core.handle_intent(Intent::Complete);
    assert_eq!(core.render().panel.unwrap().spec.heading.value, "one panel");

    core.handle_intent(Intent::Activate);
    assert_eq!(core.render().panel.unwrap().spec.heading.value, "one panel");
}

#[test]
fn confirmation_panel_contains_its_prompt_and_consequence() {
    let mut core = Core::new(vec![Box::new(SilentProvider)], Vec::new(), Vec::new()).unwrap();
    let action = Action {
        id: ActionId::from_str("delete"),
        label: "Delete".to_string(),
        glyph: "!".to_string(),
        performer: Performer::Integrator,
        disposition: Disposition::Stay,
        exposure: Exposure::ActionLayer,
        premises: Vec::new(),
        unavailable: None,
        argument: Some(ArgumentRequirement::Confirmation),
    };
    core.interaction.layers.push_confirmation(
        PendingArgument {
            action: action.clone(),
            adapter: 0,
            subject: Vec::new(),
            requirement: ArgumentRequirement::Confirmation,
        },
        confirmation_prompt(&action, &[]),
    );
    let panel = core
        .render()
        .panel
        .cloned()
        .expect("confirmation has a panel");
    assert_eq!(panel.spec.heading.value, "Delete 0 items?");
    assert_eq!(panel.spec.fields[0].label, "Consequence");
    assert_eq!(panel.spec.fields[0].value.value, "This cannot be undone.");
}

#[test]
fn a_bound_event_updates_every_matching_field_but_not_other_fields() {
    let mut core = Core::new(
        vec![Box::new(LiveCardProvider)],
        Vec::new(),
        vec![Box::new(LeaseRecorder(Arc::new(Mutex::new(Vec::new()))))],
    )
    .unwrap();
    // Commit 3: an unscoped, empty-query root shows no cards, so a
    // non-empty query is what still fans out to this single Provider
    // here — `LiveCardProvider::search` ignores its `query` argument,
    // so any non-empty text reaches the same fixed card.
    let _ = core.set_buffer("x");
    let lease = Lease {
        element: LeaseElement::Card(CardKey::Item(ItemId::from_str("live"))),
        subscription: SubscriptionName("test.live".to_string()),
    };
    core.report_visibility(VisibilityReport {
        cards: [CardKey::Item(ItemId::from_str("live"))]
            .into_iter()
            .collect(),
        context_panel: false,
    });

    assert!(core.bind_value(BindValue {
        lease,
        field: "value".to_string(),
        value: Ok("updated".to_string()),
    }));
    let presentation = core.render();
    assert_eq!(presentation.cards[0].spec.primary, "updated");
    assert_eq!(presentation.cards[0].spec.supporting[0], "updated");
    assert_eq!(presentation.cards[0].spec.supporting[1], "other fallback");
}

#[test]
fn an_event_for_a_released_lease_is_dropped_silently() {
    let mut core = Core::new(
        vec![Box::new(LiveCardProvider)],
        Vec::new(),
        vec![Box::new(LeaseRecorder(Arc::new(Mutex::new(Vec::new()))))],
    )
    .unwrap();
    // Commit 3: see the comment on the previous test.
    let _ = core.set_buffer("x");
    let lease = Lease {
        element: LeaseElement::Card(CardKey::Item(ItemId::from_str("live"))),
        subscription: SubscriptionName("test.live".to_string()),
    };
    core.report_visibility(VisibilityReport {
        cards: [CardKey::Item(ItemId::from_str("live"))]
            .into_iter()
            .collect(),
        context_panel: false,
    });
    core.report_visibility(VisibilityReport::default());

    assert!(!core.bind_value(BindValue {
        lease,
        field: "value".to_string(),
        value: Ok("late".to_string()),
    }));
    assert_eq!(core.render().cards[0].spec.primary, "static fallback");
}

#[test]
fn no_visibility_report_means_cli_cannot_receive_a_bound_value() {
    let mut core = Core::new(
        vec![Box::new(LiveCardProvider)],
        Vec::new(),
        vec![Box::new(LeaseRecorder(Arc::new(Mutex::new(Vec::new()))))],
    )
    .unwrap();
    core.render();

    assert!(!core.bind_value(BindValue {
        lease: Lease {
            element: LeaseElement::Card(CardKey::Item(ItemId::from_str("live"))),
            subscription: SubscriptionName("test.live".to_string()),
        },
        field: "value".to_string(),
        value: Ok("not delivered".to_string()),
    }));
}

#[test]
fn unavailable_bound_value_keeps_the_static_fallback_and_reason() {
    let mut core = Core::new(
        vec![Box::new(LiveCardProvider)],
        Vec::new(),
        vec![Box::new(LeaseRecorder(Arc::new(Mutex::new(Vec::new()))))],
    )
    .unwrap();
    // Commit 3: see the comment on `a_bound_event_updates_every_matching_field_but_not_other_fields`.
    let _ = core.set_buffer("x");
    let lease = Lease {
        element: LeaseElement::Card(CardKey::Item(ItemId::from_str("live"))),
        subscription: SubscriptionName("test.live".to_string()),
    };
    core.report_visibility(VisibilityReport {
        cards: [CardKey::Item(ItemId::from_str("live"))]
            .into_iter()
            .collect(),
        context_panel: false,
    });
    core.bind_value(BindValue {
        lease,
        field: "value".to_string(),
        value: Err(Unavailable::NotRunning),
    });

    let presentation = core.render();
    assert_eq!(presentation.cards[0].spec.primary, "static fallback");
    assert_eq!(
        presentation.cards[0]
            .spec
            .bound_unavailable
            .get(&CardSlot::Primary),
        Some(&Unavailable::NotRunning)
    );
}

struct RelationSubjectProvider;
impl Provider for RelationSubjectProvider {
    fn search(
        &self,
        _query: &str,
        _modifiers: &[manifold_vocab::ModifierId],
        _source: &dyn SourceAccess,
    ) -> SearchResult {
        SearchResult {
            items: vec![Item {
                identity: ItemId::from_str("subject"),
                kind: "File".to_string(),
                facets: BTreeSet::new(),
                attributes: BTreeMap::new(),
                provenance: "subject".to_string(),
                presentation_hints: PresentationHints {
                    found_in: None,
                    gauges: Default::default(),
                    glyph: "f".to_string(),
                    primary: "subject".to_string(),
                    supporting: Vec::new(),
                    bound_slots: Vec::new(),
                    trailing: Vec::new(),
                    visual: None,
                },
            }],
            reason: None,
        }
    }
}

struct EmptyRelationProvider(Arc<AtomicUsize>);
impl Provider for EmptyRelationProvider {
    fn relates(&self) -> Option<&dyn manifold_provider::Relates> {
        Some(self)
    }

    fn search(
        &self,
        _query: &str,
        _modifiers: &[manifold_vocab::ModifierId],
        _source: &dyn SourceAccess,
    ) -> SearchResult {
        SearchResult::default()
    }

    fn registrations(&self) -> manifold_vocab::Registrations {
        manifold_vocab::Registrations {
            relation_names: vec![RelationName::new("empty")],
            ..Default::default()
        }
    }
}

impl manifold_provider::Relates for EmptyRelationProvider {
    fn relations(&self, _item: &Item) -> Vec<RelationOffer> {
        vec![RelationOffer {
            volatile: false,
            name: RelationName::new("empty"),
            label: "Empty".to_string(),
        }]
    }
    fn resolve_relation(
        &self,
        _item: &Item,
        _relation: &RelationName,
        _source: &dyn SourceAccess,
    ) -> Option<Vec<Item>> {
        self.0.fetch_add(1, Ordering::Relaxed);
        Some(Vec::new())
    }
}

#[test]
fn an_empty_relation_is_resolved_once_then_cached() {
    let calls = Arc::new(AtomicUsize::new(0));
    let mut core = Core::new(
        vec![
            Box::new(RelationSubjectProvider),
            Box::new(EmptyRelationProvider(Arc::clone(&calls))),
        ],
        vec![Box::new(SilentAdapter)],
        Vec::new(),
    )
    .unwrap();

    // Commit 3: a non-empty query keeps this unscoped root fanning
    // out; `RelationSubjectProvider::search` ignores its `query`
    // argument, so any non-empty text reaches the same fixed card.
    let first = core.set_buffer("x");
    assert!(first.cards[0].spec.markers.is_empty());
    let _ = core.render();

    assert_eq!(calls.load(Ordering::Relaxed), 0);
    core.handle_intent(Intent::ShowActions);
    let _ = core.render();
    assert_eq!(calls.load(Ordering::Relaxed), 1);
}

struct LazyAttributeProvider(Arc<AtomicUsize>);
impl Provider for LazyAttributeProvider {
    fn relates(&self) -> Option<&dyn manifold_provider::Relates> {
        Some(self)
    }

    fn search(
        &self,
        _query: &str,
        _modifiers: &[manifold_vocab::ModifierId],
        _source: &dyn SourceAccess,
    ) -> SearchResult {
        SearchResult {
            items: (0..1_000)
                .map(|index| Item {
                    identity: ItemId::from_str(&format!("lazy-{index}")),
                    kind: "File".to_string(),
                    facets: BTreeSet::new(),
                    attributes: BTreeMap::new(),
                    provenance: "lazy".to_string(),
                    presentation_hints: PresentationHints {
                        found_in: None,
                        gauges: Default::default(),
                        glyph: "f".to_string(),
                        primary: format!("lazy-{index}"),
                        supporting: Vec::new(),
                        bound_slots: Vec::new(),
                        trailing: Vec::new(),
                        visual: None,
                    },
                })
                .collect(),
            reason: None,
        }
    }

    fn registrations(&self) -> manifold_vocab::Registrations {
        manifold_vocab::Registrations {
            attribute_names: vec![(AttributeName::new("dimensions"), AttributeShape::Text)],
            lazy_attribute_names: vec![AttributeName::new("dimensions")],
            ..Default::default()
        }
    }
}

impl manifold_provider::Relates for LazyAttributeProvider {
    fn resolve_attributes(
        &self,
        _item: &Item,
        _names: &[AttributeName],
        _source: &dyn SourceAccess,
    ) -> BTreeMap<AttributeName, Attribute> {
        self.0.fetch_add(1, Ordering::Relaxed);
        BTreeMap::new()
    }
}

#[test]
fn lazy_attributes_resolve_only_visible_cards_and_cache_nothing() {
    let calls = Arc::new(AtomicUsize::new(0));
    let mut core = Core::new(
        vec![Box::new(LazyAttributeProvider(Arc::clone(&calls)))],
        Vec::new(),
        Vec::new(),
    )
    .unwrap();

    let card_count = core.set_buffer("lazy").cards.len();
    assert_eq!(card_count, RESULT_BUDGET);
    assert_eq!(
        calls.load(Ordering::Relaxed),
        0,
        "constructing 1,000 cards must not resolve attributes"
    );
    core.report_visibility(VisibilityReport {
        cards: [CardKey::Item(ItemId::from_str("lazy-0"))]
            .into_iter()
            .collect(),
        context_panel: false,
    });
    let _ = core.render();
    let _ = core.render();
    assert_eq!(
        calls.load(Ordering::Relaxed),
        1,
        "a missing lazy value is resolved once"
    );
}

struct ResolvedRelationProvider;
impl Provider for ResolvedRelationProvider {
    fn relates(&self) -> Option<&dyn manifold_provider::Relates> {
        Some(self)
    }

    fn search(
        &self,
        _query: &str,
        _modifiers: &[manifold_vocab::ModifierId],
        _source: &dyn SourceAccess,
    ) -> SearchResult {
        SearchResult::default()
    }

    fn registrations(&self) -> manifold_vocab::Registrations {
        manifold_vocab::Registrations {
            relation_names: vec![RelationName::new("related")],
            ..Default::default()
        }
    }
}

impl manifold_provider::Relates for ResolvedRelationProvider {
    fn relations(&self, _item: &Item) -> Vec<RelationOffer> {
        vec![RelationOffer {
            volatile: false,
            name: RelationName::new("related"),
            label: "Related".to_string(),
        }]
    }
    fn resolve_relation(
        &self,
        _item: &Item,
        _relation: &RelationName,
        _source: &dyn SourceAccess,
    ) -> Option<Vec<Item>> {
        Some(vec![Item {
            identity: ItemId::from_str("related"),
            kind: "Repository".to_string(),
            facets: BTreeSet::new(),
            attributes: BTreeMap::new(),
            provenance: "relation".to_string(),
            presentation_hints: PresentationHints {
                found_in: None,
                gauges: Default::default(),
                glyph: "r".to_string(),
                primary: "related".to_string(),
                supporting: Vec::new(),
                bound_slots: Vec::new(),
                trailing: Vec::new(),
                visual: None,
            },
        }])
    }
}

#[test]
fn resolved_relations_mark_scope_cards_and_join_action_layer_narrowing() {
    let mut core = Core::new(
        vec![
            Box::new(RelationSubjectProvider),
            Box::new(ResolvedRelationProvider),
        ],
        vec![Box::new(SilentAdapter)],
        Vec::new(),
    )
    .unwrap();

    // Commit 3: see the comment on `an_empty_relation_is_resolved_once_then_cached`.
    let scope = core.set_buffer("x");
    assert!(scope.cards[0].spec.markers.is_empty());
    core.handle_intent(Intent::ShowActions);
    let action = core.render();
    assert!(
        action
            .cards
            .iter()
            .any(|card| card.spec.primary == "related")
    );
    let narrowed = core.set_buffer("related");
    assert_eq!(narrowed.cards.len(), 1);
    assert_eq!(narrowed.cards[0].spec.primary, "related");
}

#[test]
#[ignore = "records cold and warm relation presentation over ten visible files"]
fn measure_relation_presentation_over_ten_visible_files() {
    let root =
        std::env::temp_dir().join(format!("manifold-relation-measure-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    for index in 0..10 {
        std::fs::write(
            root.join(format!("visible-{index}.txt")),
            b"relation measurement",
        )
        .unwrap();
    }
    let provider = manifold_provider_files::FilesProvider::from_dir(&root).unwrap();
    let mut core = Core::new(
        vec![Box::new(provider)],
        vec![Box::new(SilentAdapter)],
        vec![Box::new(
            manifold_integrator_filesystem::FilesystemIntegrator::default(),
        )],
    )
    .unwrap();

    let cold_started = Instant::now();
    let cold = core.render();
    let cold_elapsed = cold_started.elapsed();
    assert_eq!(cold.cards.len(), 10);
    let warm_started = Instant::now();
    let warm = core.render();
    let warm_elapsed = warm_started.elapsed();
    assert_eq!(warm.cards.len(), 10);
    eprintln!(
        "relation presentation: cold={}us warm={}us",
        cold_elapsed.as_micros(),
        warm_elapsed.as_micros()
    );
    std::fs::remove_dir_all(root).unwrap();
}

struct ContainerProvider;
impl Provider for ContainerProvider {
    fn search(
        &self,
        _query: &str,
        _modifiers: &[manifold_vocab::ModifierId],
        _source: &dyn SourceAccess,
    ) -> SearchResult {
        SearchResult::default()
    }

    fn registrations(&self) -> manifold_vocab::Registrations {
        manifold_vocab::Registrations {
            facets: vec![(Facet("container".into()), FacetContract::None)],
            attribute_names: Vec::new(),
            lazy_attribute_names: Vec::new(),
            relation_names: Vec::new(),
            scope: None,
            ..manifold_vocab::Registrations::default()
        }
    }
}

struct PathProvider;
impl Provider for PathProvider {
    fn search(
        &self,
        _query: &str,
        _modifiers: &[manifold_vocab::ModifierId],
        _source: &dyn SourceAccess,
    ) -> SearchResult {
        SearchResult::default()
    }

    fn registrations(&self) -> manifold_vocab::Registrations {
        manifold_vocab::Registrations {
            facets: vec![(
                Facet("path".into()),
                FacetContract::RequiresAttribute {
                    name: AttributeName::new("path"),
                    shape: AttributeShape::Text,
                },
            )],
            attribute_names: Vec::new(),
            lazy_attribute_names: Vec::new(),
            relation_names: Vec::new(),
            scope: None,
            ..manifold_vocab::Registrations::default()
        }
    }
}

struct BarePathAdapter;
impl Adapter for BarePathAdapter {
    fn actions(&self, _subject: &[Item]) -> Vec<Action> {
        Vec::new()
    }

    fn registrations(&self) -> manifold_vocab::Registrations {
        manifold_vocab::Registrations {
            facets: vec![(Facet("path".into()), FacetContract::None)],
            attribute_names: Vec::new(),
            lazy_attribute_names: Vec::new(),
            relation_names: Vec::new(),
            scope: None,
            ..manifold_vocab::Registrations::default()
        }
    }
}

struct ExistingPathIntegrator;
impl Integrator for ExistingPathIntegrator {
    fn serves(&self) -> Vec<RequestKind> {
        Vec::new()
    }

    fn invoke(&self, _request: &manifold_vocab::InvocationRequest) -> Result<Outcome, Unavailable> {
        Err(Unavailable::NotApplicable)
    }

    fn probes(&self) -> Vec<RequestKind> {
        vec![RequestKind("paths-exist".into())]
    }

    fn probe(&self, _request: &PremiseRequest) -> Result<bool, Unavailable> {
        Ok(true)
    }
}

#[test]
fn roles_that_register_nothing_leave_the_registry_empty() {
    let core = Core::new(
        vec![Box::new(SilentProvider)],
        vec![Box::new(SilentAdapter)],
        Vec::new(),
    )
    .expect("construction with no registrations must succeed");
    assert!(
        core.registry
            .lookup_facet(&Facet("container".into()))
            .is_err()
    );
}

#[test]
fn integrator_request_kinds_are_registered_during_construction() {
    let core = Core::new(vec![], vec![], vec![Box::new(ExistingPathIntegrator)])
        .expect("a declared request kind must register during construction");

    assert_eq!(
        core.registry
            .lookup_request_kind(&RequestKind("paths-exist".into())),
        Ok(())
    );
}

#[test]
fn sourcing_an_unregistered_request_kind_reports_unavailability() {
    let core =
        Core::new(vec![], vec![], Vec::new()).expect("construction without roles must succeed");

    let result = SourceRouter {
        integrators: Arc::clone(&core.integrators),
    }
    .source(&SourceRequest {
        kind: RequestKind("unregistered-source".into()),
        payload: Box::new(()),
    });

    assert!(matches!(result, Err(Unavailable::NotApplicable)));
}

#[test]
fn one_role_registering_a_facet_makes_it_look_up() {
    let core = Core::new(vec![Box::new(ContainerProvider)], vec![], Vec::new())
        .expect("a single registration must succeed");
    assert_eq!(
        core.registry.lookup_facet(&Facet("container".into())),
        Ok(&FacetContract::None)
    );
}

#[test]
fn two_roles_registering_the_same_facet_identically_succeeds() {
    let core = Core::new(
        vec![Box::new(ContainerProvider), Box::new(ContainerProvider)],
        vec![],
        Vec::new(),
    )
    .expect("an identical re-registration must not conflict");
    assert_eq!(
        core.registry.lookup_facet(&Facet("container".into())),
        Ok(&FacetContract::None)
    );
}

#[test]
fn conflicting_registrations_fail_and_name_the_facet() {
    let result = Core::new(
        vec![Box::new(PathProvider)],
        vec![Box::new(BarePathAdapter)],
        Vec::new(),
    );
    match result {
        Err(RegistryError::ConflictingFacet { facet, .. }) => {
            assert_eq!(facet, Facet("path".into()));
        }
        Err(other) => panic!("expected a conflicting facet error, got {other:?}"),
        Ok(_) => panic!("expected a conflicting facet error, got Ok"),
    }
}

struct ScopeProvider(&'static str);
impl Provider for ScopeProvider {
    fn search(
        &self,
        _query: &str,
        _modifiers: &[manifold_vocab::ModifierId],
        _source: &dyn SourceAccess,
    ) -> SearchResult {
        SearchResult::default()
    }

    fn registrations(&self) -> manifold_vocab::Registrations {
        manifold_vocab::Registrations {
            scope: Some(manifold_vocab::ScopeName(self.0.to_string())),
            ..Default::default()
        }
    }
}

#[test]
fn duplicate_provider_scope_names_fail_at_load() {
    let result = Core::new(
        vec![
            Box::new(ScopeProvider("same")),
            Box::new(ScopeProvider("same")),
        ],
        Vec::new(),
        Vec::new(),
    );

    assert!(matches!(
        result,
        Err(RegistryError::ConflictingScopeName { .. })
    ));
}

fn item_with_hints(glyph: &str, primary: &str) -> Item {
    Item {
        identity: manifold_vocab::ItemId::from_str(primary),
        kind: "Line".to_string(),
        facets: Default::default(),
        attributes: Default::default(),
        provenance: "test".to_string(),
        presentation_hints: manifold_vocab::PresentationHints {
            found_in: None,
            gauges: Default::default(),
            glyph: glyph.to_string(),
            primary: primary.to_string(),
            supporting: Vec::new(),
            bound_slots: Vec::new(),
            trailing: Vec::new(),
            visual: None,
        },
    }
}

#[test]
fn item_card_spec_carries_provider_formatted_supporting_lines_unchanged() {
    let mut item = item_with_hints("f", "image.png");
    item.presentation_hints.supporting = vec!["Dimensions: 2 x 3 px".to_string()];

    assert_eq!(
        card_spec(&item, Vec::new()).supporting,
        ["Dimensions: 2 x 3 px".to_string()]
    );
}

#[test]
fn tab_on_a_modifier_candidate_commits_it_and_pushes_a_fresh_scope() {
    let directory =
        std::env::temp_dir().join(format!("manifold-modifier-tab-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let provider = manifold_provider_files::FilesProvider::from_dir(&directory).unwrap();
    let mut core = Core::new(vec![Box::new(provider)], Vec::new(), Vec::new()).unwrap();

    core.set_buffer("#");
    core.handle_intent(Intent::Complete);

    assert_eq!(core.top_layer().tail().buffer(), "");
    assert_eq!(core.committed_tokens().len(), 1);
    assert_eq!(core.interaction.layers.depth(), 2);

    // Back returns what was typed, not what Tab completed it to.
    core.handle_intent(Intent::Back);
    assert_eq!(core.entry().buffer(), "#");

    core.set_buffer("#hid");
    core.handle_intent(Intent::Complete);
    assert_eq!(core.top_layer().tail().buffer(), "");
    assert_eq!(core.committed_tokens().len(), 1);
    assert_eq!(core.interaction.layers.depth(), 2);

    core.handle_intent(Intent::DeleteBackward);
    assert_eq!(core.entry().buffer(), "#hid");
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn tab_on_a_scope_candidate_uses_the_modifier_scope_push() {
    let directory = std::env::temp_dir().join(format!("manifold-scope-tab-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let provider = manifold_provider_files::FilesProvider::from_dir(&directory).unwrap();
    let mut core = Core::new(vec![Box::new(provider)], Vec::new(), Vec::new()).unwrap();

    core.set_buffer("@files");
    core.handle_intent(Intent::Complete);

    assert_eq!(core.interaction.layers.depth(), 2);
    assert!(matches!(
        core.top_layer().kind(),
        LayerKind::Scope {
            container: None,
            ..
        }
    ));
    assert!(matches!(
        core.committed_tokens().as_slice(),
        [CommittedToken {
            kind: CommittedTokenKind::Scope,
            ..
        }]
    ));

    core.handle_intent(Intent::Back);
    assert_eq!(core.entry().buffer(), "@files");
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn activating_a_modifier_card_commits_it_through_the_modifier_scope_push() {
    let directory =
        std::env::temp_dir().join(format!("manifold-modifier-activate-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let provider = manifold_provider_files::FilesProvider::from_dir(&directory).unwrap();
    let mut core = Core::new(vec![Box::new(provider)], Vec::new(), Vec::new()).unwrap();

    let _ = core.set_buffer("#hidden");
    assert_eq!(
        core.handle_intent(Intent::Activate),
        IntentOutcome::Continue
    );

    assert_eq!(core.interaction.layers.depth(), 2);
    assert!(matches!(
        core.committed_tokens().as_slice(),
        [CommittedToken {
            kind: CommittedTokenKind::Modifier,
            ..
        }]
    ));
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn activating_a_colon_control_already_uses_its_declared_effect() {
    let mut core = Core::new(Vec::new(), Vec::new(), Vec::new()).unwrap();

    let _ = core.set_buffer(":quit");

    assert_eq!(core.handle_intent(Intent::Activate), IntentOutcome::Exited);
}

#[test]
fn tab_on_a_fully_typed_item_commits_the_cursor() {
    let directory = std::env::temp_dir().join(format!("manifold-item-tab-{}", std::process::id()));
    let documents = directory.join("Documents");
    std::fs::create_dir_all(&documents).unwrap();
    let provider = manifold_provider_files::FilesProvider::from_dir(&directory).unwrap();
    let mut core = Core::new(
        vec![Box::new(provider)],
        vec![Box::new(manifold_adapter_container::ContainerAdapter)],
        vec![Box::new(
            manifold_integrator_filesystem::FilesystemIntegrator::default(),
        )],
    )
    .unwrap();

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
    loop {
        let presentation = core.set_buffer("Documents");
        if presentation
            .cards
            .iter()
            .any(|card| card.spec.primary == "Documents")
            || std::time::Instant::now() >= deadline
        {
            break;
        }
        let _ = core.set_buffer("Document");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    core.handle_intent(Intent::Complete);

    assert_eq!(core.interaction.layers.depth(), 2);
    assert_eq!(core.committed_tokens().len(), 1);
    assert_eq!(core.top_layer().tail().buffer(), "");
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn completion_replaces_only_the_token_under_the_cursor() {
    assert_eq!(completion_token_range("#hidden doc", 11), 8..11);
    assert_eq!(completion_token_range("#hidden #dir doc", 16), 13..16);
}

#[test]
fn typed_modifiers_apply_only_after_the_cursor_leaves_their_token() {
    let directory =
        std::env::temp_dir().join(format!("manifold-modifier-closure-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let provider = manifold_provider_files::FilesProvider::from_dir(&directory).unwrap();
    let mut core = Core::new(vec![Box::new(provider)], Vec::new(), Vec::new()).unwrap();

    core.set_buffer("#hidden");
    assert!(core.modifier_request("#hidden").1.is_empty());

    core.set_buffer("#hidden ");
    assert_eq!(core.modifier_request("#hidden ").1.len(), 1);

    core.set_buffer("#hidden #dir ");
    assert_eq!(core.modifier_request("#hidden #dir ").1.len(), 2);
    let _ = std::fs::remove_dir_all(directory);
}

fn stub_modifier_candidates(partial: &str) -> Vec<manifold_provider::SigilCandidate> {
    [("stub:shared", "#hidden"), ("stub:only", "#stub")]
        .into_iter()
        .filter(|(_, label)| label[1..].starts_with(partial))
        .map(|(id, label)| {
            manifold_provider::SigilCandidate::Modifier(manifold_vocab::Modifier::new(
                manifold_vocab::ModifierId::from_str(id),
                label,
                "?",
            ))
        })
        .collect()
}

#[test]
fn modifier_sigil_collects_candidates_from_provider_and_core_authorities() {
    let directory = std::env::temp_dir().join(format!(
        "manifold-modifier-authorities-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&directory).unwrap();
    let provider = manifold_provider_files::FilesProvider::from_dir(&directory).unwrap();
    let mut core = Core::new(vec![Box::new(provider)], Vec::new(), Vec::new()).unwrap();
    core.sigils = vec![sigil::Sigil::new(
        '#',
        vec![
            sigil::SigilAuthority::Providers,
            sigil::SigilAuthority::Core(stub_modifier_candidates),
        ],
    )];

    let presentation = core.set_buffer("#");
    let labels: Vec<_> = presentation
        .cards
        .iter()
        .map(|card| card.spec.primary.as_str())
        .collect();

    assert!(labels.contains(&"#stub"));
    assert_eq!(
        labels.iter().filter(|label| **label == "#hidden").count(),
        2,
        "same-name proposals remain distinct candidates until co-authorship has a rule"
    );
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn card_spec_carries_the_items_glyph_and_primary() {
    let item = item_with_hints(">", "hello world");
    let spec = card_spec(&item, Vec::new());
    assert_eq!(spec.glyph, ">");
    assert_eq!(spec.primary, "hello world");
}

fn core_with_both_capabilities() -> Core {
    Core::new(
        Vec::new(),
        vec![
            Box::new(manifold_adapter_file::FileAdapter),
            Box::new(manifold_adapter_container::ContainerAdapter),
        ],
        vec![Box::new(ExistingPathIntegrator)],
    )
    .expect("the file and container capabilities must register without conflict")
}

fn item_with_facets(facets: &[&str]) -> Item {
    let mut item = Item {
        identity: manifold_vocab::ItemId::from_str("test"),
        kind: "Item".to_string(),
        facets: facets.iter().map(|f| Facet(f.to_string())).collect(),
        attributes: Default::default(),
        provenance: "test".to_string(),
        presentation_hints: manifold_vocab::PresentationHints::default(),
    };
    if facets.contains(&"path") {
        item.attributes.insert(
            AttributeName::new("path"),
            manifold_vocab::Attribute::Path(std::path::PathBuf::from("/test")),
        );
    }
    item
}

#[test]
fn a_file_item_receives_bids_from_the_file_capability_only() {
    let mut core = core_with_both_capabilities();
    let file_item = item_with_facets(&["path"]);

    let actions = core.actions_for(std::slice::from_ref(&file_item));
    let ids: Vec<_> = actions.iter().map(|action| action.id.clone()).collect();

    assert_eq!(
        ids,
        [ActionId::from_str("copy"), ActionId::from_str("delete")]
    );
}

#[test]
fn a_directory_item_receives_bids_from_both_capabilities() {
    let mut core = core_with_both_capabilities();
    let dir_item = item_with_facets(&["path", "container"]);

    let actions = core.actions_for(std::slice::from_ref(&dir_item));
    let mut ids: Vec<_> = actions.iter().map(|action| action.id.clone()).collect();
    ids.sort();

    // Copy and Delete require a path, Open only a container, and a
    // terminal both.
    assert_eq!(
        ids,
        [
            ActionId::from_str("copy"),
            ActionId::from_str("delete"),
            ActionId::from_str("open"),
            ActionId::from_str("open-terminal")
        ]
    );
}

#[test]
fn actions_requiring_a_path_are_not_offered_by_the_container_capability() {
    let mut core = core_with_both_capabilities();
    let dir_item = item_with_facets(&["path", "container"]);

    let actions = core.actions_for(std::slice::from_ref(&dir_item));
    let copy_bids: Vec<_> = actions
        .iter()
        .filter(|action| action.id == ActionId::from_str("copy"))
        .collect();

    assert_eq!(
        copy_bids.len(),
        1,
        "expected Copy only from the path capability, got {copy_bids:?}"
    );
}

#[test]
fn an_item_with_no_matching_facets_receives_no_bids_without_erroring() {
    let mut core = core_with_both_capabilities();
    let bare_item = item_with_facets(&[]);

    let actions = core.actions_for(std::slice::from_ref(&bare_item));

    assert!(actions.is_empty());
}

// --- §4.4: the Subject is a set, and bidding over it is facet
// intersection --------------------------------------------------------

#[test]
fn two_files_selected_are_offered_path_based_actions() {
    let mut core = core_with_both_capabilities();
    let files = vec![item_with_facets(&["path"]), item_with_facets(&["path"])];

    let actions = core.actions_for(&files);
    let mut ids: Vec<_> = actions.iter().map(|action| action.id.clone()).collect();
    ids.sort();

    assert_eq!(
        ids,
        [ActionId::from_str("copy"), ActionId::from_str("delete")]
    );
}

#[test]
fn a_file_and_a_directory_selected_lose_container_but_keep_path() {
    let mut core = core_with_both_capabilities();
    // A plain file (`path` only) and a directory (`path` and
    // `container`): the intersection is `path` alone, so `open` —
    // `container`'s action — must not appear, while `copy`/`delete`,
    // which only need `path`, still do (§4.4: "a file and a directory
    // together lose `container` from the intersection, so entering is
    // not offered").
    let subject = vec![
        item_with_facets(&["path"]),
        item_with_facets(&["path", "container"]),
    ];

    let actions = core.actions_for(&subject);
    let mut ids: Vec<_> = actions.iter().map(|action| action.id.clone()).collect();
    ids.sort();

    assert_eq!(
        ids,
        [ActionId::from_str("copy"), ActionId::from_str("delete")]
    );
    assert!(
        !ids.contains(&ActionId::from_str("open")),
        "no single container is common to a file and a directory, so entering must not be offered"
    );
}

#[test]
fn a_subject_of_one_bids_identically_to_a_bare_item_call() {
    // §4.4: "nothing branches on the Subject's size." A subject built
    // as a one-element `Vec` must produce exactly what the existing
    // single-item tests already expect — no special case, no
    // different path.
    let mut core = core_with_both_capabilities();
    let file_item = item_with_facets(&["path"]);

    let actions = core.actions_for(&[file_item]);
    let ids: Vec<_> = actions.iter().map(|action| action.id.clone()).collect();

    assert_eq!(
        ids,
        [ActionId::from_str("copy"), ActionId::from_str("delete")]
    );
}

#[test]
fn two_items_with_no_facets_in_common_offer_nothing_and_this_is_not_an_error() {
    let mut core = core_with_both_capabilities();
    // One item carries `path`, the other only `container` — no facet
    // is common to both, so the intersection is empty and neither
    // capability may bid (§4.4, §4.5).
    let subject = vec![
        item_with_facets(&["path"]),
        item_with_facets(&["container"]),
    ];

    let actions = core.actions_for(&subject);

    assert!(actions.is_empty());
}

#[test]
fn confirmation_controls_declare_preferred_cancel_and_destructive_confirm() {
    let mut core = core_with_both_capabilities();
    core.interaction.layers.push_confirmation(
        PendingArgument {
            action: Action {
                id: ActionId::from_str("test"),
                label: "Test".to_string(),
                glyph: "!".to_string(),
                performer: Performer::Integrator,
                disposition: Disposition::Stay,
                exposure: Exposure::ActionLayer,
                premises: Vec::new(),
                unavailable: None,
                argument: Some(ArgumentRequirement::Confirmation),
            },
            adapter: 0,
            subject: Vec::new(),
            requirement: ArgumentRequirement::Confirmation,
        },
        "Test confirmation.".to_string(),
    );

    let controls = core.controls();
    assert_eq!(controls.len(), 2);
    assert_eq!(controls[0].label, "Cancel");
    assert!(controls[0].default_cursor_eligible);
    assert_eq!(controls[0].emphasis, ControlEmphasis::Normal);
    assert_eq!(controls[1].label, "Confirm");
    assert!(!controls[1].default_cursor_eligible);
    assert_eq!(controls[1].emphasis, ControlEmphasis::Destructive);
}

#[test]
fn both_capabilities_registering_alongside_the_files_provider_succeeds() {
    let dir = std::env::temp_dir().join(format!(
        "manifold-core-bidding-registration-check-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let files_provider = manifold_provider_files::FilesProvider::from_dir(&dir).unwrap();
    let _ = std::fs::remove_dir_all(&dir);

    let result = Core::new(
        vec![Box::new(files_provider)],
        vec![
            Box::new(manifold_adapter_file::FileAdapter),
            Box::new(manifold_adapter_container::ContainerAdapter),
        ],
        Vec::new(),
    );

    assert!(
        result.is_ok(),
        "expected the files Provider and both capabilities to register without conflict, got {:?}",
        result.err()
    );
}

/// Lists what the others say is standing, and has no Items of its own.
struct StandingLister;

impl Provider for StandingLister {
    fn search(
        &self,
        _: &str,
        _: &[manifold_vocab::ModifierId],
        _: &dyn SourceAccess,
    ) -> SearchResult {
        SearchResult::default()
    }

    fn registrations(&self) -> manifold_vocab::Registrations {
        manifold_vocab::Registrations {
            scope: Some(manifold_vocab::ScopeName("kept".to_string())),
            addressed_only: true,
            lists_standing: true,
            ..Default::default()
        }
    }
}

/// Has something standing while `on`, and a listing of its own that must not
/// show up in the lister's.
struct Standing {
    on: bool,
}

impl Provider for Standing {
    fn presents(&self) -> Option<&dyn manifold_provider::Presents> {
        Some(self)
    }

    fn search(
        &self,
        _: &str,
        _: &[manifold_vocab::ModifierId],
        _: &dyn SourceAccess,
    ) -> SearchResult {
        SearchResult::default()
    }

    fn registrations(&self) -> manifold_vocab::Registrations {
        manifold_vocab::Registrations {
            scope: Some(manifold_vocab::ScopeName("player".to_string())),
            ..Default::default()
        }
    }
}

impl manifold_provider::Presents for Standing {
    fn standing(&self, _: &dyn SourceAccess) -> Vec<Item> {
        if !self.on {
            return Vec::new();
        }
        vec![Item {
            identity: ItemId::from_str("playing"),
            kind: "Player".to_string(),
            facets: BTreeSet::new(),
            attributes: BTreeMap::new(),
            provenance: "player".to_string(),
            presentation_hints: PresentationHints {
                primary: "A song".to_string(),
                ..PresentationHints::default()
            },
        }]
    }
}

fn kept_listing(on: bool) -> Vec<String> {
    let mut core = Core::new(
        vec![Box::new(StandingLister), Box::new(Standing { on })],
        Vec::new(),
        Vec::new(),
    )
    .unwrap();
    core.begin("@kept");
    core.render()
        .cards
        .iter()
        .map(|card| card.spec.primary.clone())
        .collect()
}

#[test]
fn what_is_standing_appears_in_a_listing_that_shows_it_and_goes_when_it_stops() {
    assert_eq!(kept_listing(true), ["A song"]);
    assert!(kept_listing(false).is_empty());
}

#[test]
fn what_is_standing_is_not_in_a_search() {
    let mut core = Core::new(
        vec![Box::new(StandingLister), Box::new(Standing { on: true })],
        Vec::new(),
        Vec::new(),
    )
    .unwrap();
    core.begin("");
    for character in "song".chars() {
        core.handle_intent(Intent::Insert(character));
    }
    assert!(core.render().cards.is_empty());
}

struct Authoring;

impl Provider for Authoring {
    fn presents(&self) -> Option<&dyn manifold_provider::Presents> {
        Some(self)
    }

    fn search(
        &self,
        _: &str,
        _: &[manifold_vocab::ModifierId],
        _: &dyn SourceAccess,
    ) -> SearchResult {
        SearchResult {
            items: vec![Item {
                identity: ItemId::from_str("p"),
                kind: "Player".to_string(),
                facets: BTreeSet::new(),
                attributes: BTreeMap::new(),
                provenance: "authoring".to_string(),
                presentation_hints: PresentationHints {
                    primary: "plain".to_string(),
                    ..PresentationHints::default()
                },
            }],
            reason: None,
        }
    }

    fn registrations(&self) -> manifold_vocab::Registrations {
        manifold_vocab::Registrations {
            scope: Some(manifold_vocab::ScopeName("authoring".to_string())),
            ..Default::default()
        }
    }
}

impl manifold_provider::Presents for Authoring {
    fn item_panel(&self, _: &Item) -> Option<manifold_vocab::PanelSpec> {
        Some(manifold_vocab::PanelSpec {
            heading: manifold_vocab::PanelValue {
                value: "authored".to_string(),
                binding: None,
            },
            visual: None,
            fields: Vec::new(),
        })
    }
}

#[test]
fn a_provider_that_authors_an_items_panel_gives_the_layer_that_panel() {
    let mut core = Core::new(vec![Box::new(Authoring)], Vec::new(), Vec::new()).unwrap();
    core.begin("");
    core.render();
    core.handle_intent(Intent::Complete);
    let panel = core
        .render()
        .panel
        .map(|panel| panel.spec.heading.value.clone());
    assert_eq!(panel.as_deref(), Some("authored"));
}
