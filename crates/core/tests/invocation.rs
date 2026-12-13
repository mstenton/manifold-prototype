//! §6.1's second checkpoint asks the world, not the cache.

use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use std::time::Duration;

use manifold_adapter::Adapter;
use manifold_core::{Core, Intent};
use manifold_integrator::Integrator;
use manifold_provider::{Provider, SearchResult, SourceAccess};
use manifold_vocab::{
    Action, ActionId, ArgumentRequirement, Disposition, Exposure, InvocationRequest, Item, ItemId,
    ModifierId, Outcome, Performer, PremiseFailure, PremiseRequest, RequestKind, Unavailable,
};

struct One;

impl Provider for One {
    fn search(&self, _: &str, _: &[ModifierId], _: &dyn SourceAccess) -> SearchResult {
        SearchResult {
            items: vec![Item {
                identity: ItemId::from_str("thing"),
                kind: "Thing".to_string(),
                facets: Default::default(),
                attributes: Default::default(),
                provenance: "test".to_string(),
                presentation_hints: Default::default(),
            }],
            reason: None,
        }
    }
}

/// One guarded action, which may ask to be confirmed first.
struct Guarded(Option<ArgumentRequirement>);

impl Adapter for Guarded {
    fn actions(&self, _: &[Item]) -> Vec<Action> {
        vec![Action {
            id: ActionId::from_str("act"),
            label: "Act".to_string(),
            glyph: "a".to_string(),
            performer: Performer::Integrator,
            disposition: Disposition::Stay,
            exposure: Exposure::ActionLayer,
            premises: vec![PremiseRequest::new(
                RequestKind("still-true".into()),
                PremiseFailure::Unavailable,
                (),
            )],
            unavailable: None,
            argument: self.0.clone(),
        }]
    }

    fn invoke(
        &self,
        _: &ActionId,
        _: &[Item],
        _: Option<manifold_vocab::Argument<'_>>,
    ) -> Vec<InvocationRequest> {
        vec![InvocationRequest {
            kind: RequestKind("act".into()),
            payload: Box::new(()),
        }]
    }
}

/// Says the premise holds for a long time, and can stop holding.
struct World {
    holds: Arc<AtomicBool>,
    reached: Arc<AtomicUsize>,
}

impl Integrator for World {
    fn serves(&self) -> Vec<RequestKind> {
        vec![RequestKind("act".into())]
    }

    fn invoke(&self, _: &InvocationRequest) -> Result<Outcome, Unavailable> {
        self.reached.fetch_add(1, Ordering::SeqCst);
        Ok(Outcome::Succeeded)
    }

    fn probes(&self) -> Vec<RequestKind> {
        vec![RequestKind("still-true".into())]
    }

    fn probe(&self, _: &PremiseRequest) -> Result<bool, Unavailable> {
        if self.holds.load(Ordering::SeqCst) {
            Ok(true)
        } else {
            Err(Unavailable::NotRunning)
        }
    }

    fn probe_freshness(&self, _: RequestKind) -> Duration {
        Duration::from_secs(3600)
    }
}

#[test]
fn a_premise_that_changed_since_the_offer_stops_the_invocation_and_says_why() {
    let holds = Arc::new(AtomicBool::new(true));
    let reached = Arc::new(AtomicUsize::new(0));
    let mut core = Core::new(
        vec![Box::new(One)],
        vec![Box::new(Guarded(None))],
        vec![Box::new(World {
            holds: Arc::clone(&holds),
            reached: Arc::clone(&reached),
        })],
    )
    .unwrap();
    core.render();
    core.handle_intent(Intent::ShowActions);
    core.render();

    holds.store(false, Ordering::SeqCst);
    core.handle_intent(Intent::Activate);

    assert_eq!(reached.load(Ordering::SeqCst), 0);
    assert_eq!(core.last_outcome(), Some(&Err(Unavailable::NotRunning)));
}

/// §11.4: what was confirmed is checked again when it is confirmed, not only
/// when it was offered or chosen.
#[test]
fn confirming_does_not_stand_in_for_the_check_before_invocation() {
    let holds = Arc::new(AtomicBool::new(true));
    let reached = Arc::new(AtomicUsize::new(0));
    let mut core = Core::new(
        vec![Box::new(One)],
        vec![Box::new(Guarded(Some(ArgumentRequirement::Confirmation)))],
        vec![Box::new(World {
            holds: Arc::clone(&holds),
            reached: Arc::clone(&reached),
        })],
    )
    .unwrap();
    core.render();
    core.handle_intent(Intent::ShowActions);
    core.render();
    core.handle_intent(Intent::Activate);
    core.render();
    assert_eq!(reached.load(Ordering::SeqCst), 0, "not yet confirmed");

    holds.store(false, Ordering::SeqCst);
    // The preferred control is Cancel, so Confirm is one step down.
    core.handle_intent(Intent::CursorDown);
    core.render();
    core.handle_intent(Intent::Activate);

    assert_eq!(reached.load(Ordering::SeqCst), 0);
    assert_eq!(core.last_outcome(), Some(&Err(Unavailable::NotRunning)));
}
