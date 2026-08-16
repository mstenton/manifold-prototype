use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
};

use manifold_adapter::Adapter;
use manifold_core::{Core, Intent};
use manifold_integrator::Integrator;
use manifold_provider::{Provider, SearchResult, SourceAccess};
use manifold_vocab::{
    Action, ActionId, Disposition, Exposure, Facet, InvocationRequest, Item, ItemId, Outcome,
    Performer, PresentationHints, RequestKind, Unavailable,
};

struct Items;

impl Provider for Items {
    fn search(
        &self,
        _: &str,
        _: &[manifold_vocab::ModifierId],
        _: &dyn SourceAccess,
    ) -> SearchResult {
        SearchResult {
            items: ["red", "blue"].map(item).into(),
            reason: None,
        }
    }
}

struct ShapeAdapter(&'static str);

impl Adapter for ShapeAdapter {
    fn actions(&self, subject: &[Item]) -> Vec<Action> {
        let facet = Facet(self.0.to_string());
        if subject.is_empty() || !subject.iter().all(|item| item.facets.contains(&facet)) {
            return Vec::new();
        }
        vec![Action {
            id: ActionId::from_str("play"),
            label: "Play".to_string(),
            glyph: ">".to_string(),
            performer: Performer::Integrator,
            disposition: Disposition::Stay,
            exposure: Exposure::ActionLayer,
            premises: Vec::new(),
            unavailable: None,
            argument: None,
        }]
    }

    fn invoke(
        &self,
        action: &ActionId,
        subject: &[Item],
        _: Option<&Item>,
    ) -> Vec<InvocationRequest> {
        (action == &ActionId::from_str("play")
            && subject
                .iter()
                .all(|item| item.facets.contains(&Facet(self.0.to_string()))))
        .then(|| InvocationRequest {
            kind: RequestKind(self.0.to_string()),
            payload: Box::new(()),
        })
        .into_iter()
        .collect()
    }
}

struct Recorder(Arc<Mutex<Vec<String>>>);

impl Integrator for Recorder {
    fn serves(&self) -> Vec<RequestKind> {
        vec![
            RequestKind("red".to_string()),
            RequestKind("blue".to_string()),
        ]
    }

    fn invoke(&self, request: &InvocationRequest) -> Result<Outcome, Unavailable> {
        self.0.lock().unwrap().push(request.kind.0.clone());
        Ok(Outcome::Succeeded)
    }
}

fn item(shape: &str) -> Item {
    Item {
        identity: ItemId::from_str(shape),
        kind: "Item".to_string(),
        facets: BTreeSet::from([Facet(shape.to_string())]),
        attributes: Default::default(),
        provenance: "test".to_string(),
        presentation_hints: PresentationHints {
            primary: shape.to_string(),
            ..Default::default()
        },
    }
}

#[test]
fn identical_action_ids_invoke_the_adapter_that_offered_each_subject() {
    let invoked = Arc::new(Mutex::new(Vec::new()));
    let mut core = Core::new(
        vec![Box::new(Items)],
        vec![
            Box::new(ShapeAdapter("red")),
            Box::new(ShapeAdapter("blue")),
        ],
        vec![Box::new(Recorder(Arc::clone(&invoked)))],
    )
    .unwrap();

    core.render();
    core.handle_intent(Intent::ShowActions);
    core.render();
    core.handle_intent(Intent::Activate);
    core.handle_intent(Intent::CursorDown);
    core.handle_intent(Intent::ShowActions);
    core.render();
    core.handle_intent(Intent::Activate);

    assert_eq!(*invoked.lock().unwrap(), ["red", "blue"]);
}
