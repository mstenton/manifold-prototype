//! Who serves a live value is asked of each Integrator as a lease is granted,
//! not read from what they listed when Core loaded (§6.2). A family's members
//! come and go: a card for a device plugged in since is bound to a name nothing
//! listed, and that must be served if its Integrator has it, and must not stop
//! the program if no one does.

use std::sync::{Arc, Mutex};

use manifold_core::{Core, VisibilityReport};
use manifold_integrator::Integrator;
use manifold_provider::{Provider, SearchResult, SourceAccess};
use manifold_vocab::{
    BoundSlot, CardKey, CardSlot, InvocationRequest, Item, ItemId, ModifierId, Outcome,
    PresentationHints, RequestKind, SubscriptionName, Unavailable,
};

/// One card, bound to a name that is the test's to choose.
struct Card(&'static str);

impl Provider for Card {
    fn search(&self, _: &str, _: &[ModifierId], _: &dyn SourceAccess) -> SearchResult {
        SearchResult {
            items: vec![Item {
                identity: ItemId::from_str("card"),
                kind: "Live".to_string(),
                facets: Default::default(),
                attributes: Default::default(),
                provenance: "test".to_string(),
                presentation_hints: PresentationHints {
                    found_in: None,
                    gauges: Default::default(),
                    glyph: "*".to_string(),
                    primary: "card".to_string(),
                    supporting: Vec::new(),
                    bound_slots: vec![BoundSlot {
                        slot: CardSlot::Marker(0),
                        subscription: SubscriptionName(self.0.to_string()),
                        field: "text".to_string(),
                    }],
                    trailing: Vec::new(),
                    visual: None,
                },
            }],
            reason: None,
        }
    }
}

/// Lists nothing, and serves whatever starts with `hot.`: a family whose
/// members are not known ahead.
struct Hot(Arc<Mutex<Vec<String>>>);

impl Integrator for Hot {
    fn serves(&self) -> Vec<RequestKind> {
        Vec::new()
    }

    fn invoke(&self, _: &InvocationRequest) -> Result<Outcome, Unavailable> {
        Err(Unavailable::NotApplicable)
    }

    fn serves_subscription(&self, name: &SubscriptionName) -> bool {
        name.family() == "hot"
    }

    fn grant_lease(&self, lease: &manifold_vocab::Lease) {
        self.0.lock().unwrap().push(lease.subscription.0.clone());
    }
}

fn granted(bound_to: &'static str) -> Vec<String> {
    let granted = Arc::new(Mutex::new(Vec::new()));
    let mut core = Core::new(
        vec![Box::new(Card(bound_to))],
        Vec::new(),
        vec![Box::new(Hot(Arc::clone(&granted)))],
    )
    .unwrap();
    core.set_buffer("c");
    let shown = core
        .render()
        .cards
        .iter()
        .map(|card| card.key.clone())
        .collect::<std::collections::BTreeSet<CardKey>>();
    assert!(!shown.is_empty());
    core.report_visibility(VisibilityReport {
        cards: shown,
        context_panel: false,
    });
    granted.lock().unwrap().clone()
}

#[test]
fn a_member_nothing_listed_is_leased_when_its_integrator_serves_it() {
    // `subscriptions()` never named this, and could not have: it is the family
    // `hot` and the member that says which, and the member did not exist when
    // Core loaded. Before, this was refused as unregistered.
    assert_eq!(granted("hot/unplugged-later"), ["hot/unplugged-later"]);
}

#[test]
fn a_name_no_integrator_serves_is_no_lease_and_does_not_stop_the_program() {
    // The card has nothing to bind and shows what it declared. Before, Core
    // panicked ("bound slot subscription must be registered").
    assert!(granted("cold/nobody").is_empty());
}
