//! §11: an effect in an already open window is followed by focusing it.

use std::sync::{Arc, Mutex};

use manifold_adapter::Adapter;
use manifold_core::{Core, Intent, IntentOutcome};
use manifold_integrator::Integrator;
use manifold_provider::{Provider, SearchResult, SourceAccess};
use manifold_vocab::{
    Action, ActionId, Argument, Disposition, Exposure, InvocationRequest, Item, ItemId, ModifierId,
    Outcome, Performer, PresentationHints, RaiseApplicationRequest, RequestKind, Unavailable,
};

struct One;

impl Provider for One {
    fn search(&self, _: &str, _: &[ModifierId], _: &dyn SourceAccess) -> SearchResult {
        SearchResult {
            items: vec![Item {
                identity: ItemId::from_str("a"),
                kind: "Thing".to_string(),
                facets: Default::default(),
                attributes: Default::default(),
                provenance: "test".to_string(),
                presentation_hints: PresentationHints::default(),
            }],
            reason: None,
        }
    }
}

struct Show;

impl Adapter for Show {
    fn actions(&self, _: &[Item]) -> Vec<Action> {
        vec![Action {
            id: ActionId::from_str("show"),
            label: "Show".to_string(),
            glyph: "s".to_string(),
            performer: Performer::Integrator,
            disposition: Disposition::DismissOnSuccess,
            exposure: Exposure::ActionLayer,
            premises: Vec::new(),
            unavailable: None,
            argument: None,
        }]
    }

    fn invoke(&self, _: &ActionId, _: &[Item], _: Option<Argument<'_>>) -> Vec<InvocationRequest> {
        vec![InvocationRequest {
            kind: RequestKind("show".into()),
            payload: Box::new(()),
        }]
    }

    fn default_for_kinds(&self) -> Vec<(String, ActionId)> {
        vec![("Thing".to_string(), ActionId::from_str("show"))]
    }
}

struct Shows;

impl Integrator for Shows {
    fn serves(&self) -> Vec<RequestKind> {
        vec![RequestKind("show".into())]
    }

    fn invoke(&self, _: &InvocationRequest) -> Result<Outcome, Unavailable> {
        Ok(Outcome::ShownIn(vec!["viewer".to_string()]))
    }
}

/// Records what it was asked to raise, and then fails to.
struct Windows(Arc<Mutex<Vec<String>>>);

impl Integrator for Windows {
    fn serves(&self) -> Vec<RequestKind> {
        vec![RequestKind("application-raise".into())]
    }

    fn invoke(&self, request: &InvocationRequest) -> Result<Outcome, Unavailable> {
        let request = request
            .payload
            .downcast_ref::<RaiseApplicationRequest>()
            .ok_or(Unavailable::Failed)?;
        self.0.lock().unwrap().extend(request.applications.clone());
        Err(Unavailable::Failed)
    }
}

fn activate(integrators: Vec<Box<dyn Integrator>>) -> IntentOutcome {
    let mut core = Core::new(vec![Box::new(One)], vec![Box::new(Show)], integrators).unwrap();
    let _ = core.render();
    core.handle_intent(Intent::Activate)
}

#[test]
fn the_window_is_raised_and_failing_to_does_not_fail_the_action() {
    let raised = Arc::new(Mutex::new(Vec::new()));
    let outcome = activate(vec![
        Box::new(Shows),
        Box::new(Windows(Arc::clone(&raised))),
    ]);
    assert_eq!(*raised.lock().unwrap(), ["viewer"]);
    assert_eq!(outcome, IntentOutcome::Exited);

    // With nothing managing windows the action is no less done.
    assert_eq!(activate(vec![Box::new(Shows)]), IntentOutcome::Exited);
}
