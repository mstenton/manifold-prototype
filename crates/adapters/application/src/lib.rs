//! What a launchable thing affords (§4.1): starting it. Named for the shape;
//! which program does the starting is not known here (§4.2).

use manifold_adapter::Adapter;
use manifold_protocols::LaunchApplicationRequest;
use manifold_vocab::{
    Action, ActionId, Attribute, AttributeName, Disposition, Exposure, Facet, InvocationRequest,
    Item, Performer, RequestKind,
};

const LAUNCHABLE_FACET: &str = "launchable";
const ENTRY_ATTRIBUTE: &str = "desktop-entry";
const LAUNCH_ACTION: &str = "launch";

pub struct ApplicationAdapter;

fn entry_path(item: &Item) -> Option<&std::path::PathBuf> {
    if !item.facets.contains(&Facet(LAUNCHABLE_FACET.to_string())) {
        return None;
    }
    match item.attributes.get(&AttributeName::new(ENTRY_ATTRIBUTE)) {
        Some(Attribute::Path(path)) => Some(path),
        _ => None,
    }
}

impl Adapter for ApplicationAdapter {
    fn actions(&self, subject: &[Item]) -> Vec<Action> {
        if subject.is_empty() || !subject.iter().all(|item| entry_path(item).is_some()) {
            return Vec::new();
        }
        vec![Action {
            id: ActionId::from_str(LAUNCH_ACTION),
            label: "Launch".to_string(),
            glyph: "\u{f04b}".to_string(),
            performer: Performer::Integrator,
            disposition: Disposition::DismissOnSuccess,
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
    ) -> Vec<InvocationRequest> {
        if action_id != &ActionId::from_str(LAUNCH_ACTION) {
            return Vec::new();
        }
        subject
            .iter()
            .filter_map(entry_path)
            .map(|path| InvocationRequest {
                kind: RequestKind("application-launch".into()),
                payload: Box::new(LaunchApplicationRequest {
                    entry: path.clone(),
                }),
            })
            .collect()
    }

    fn default_for_kinds(&self) -> Vec<(String, ActionId)> {
        vec![("Application".to_string(), ActionId::from_str(LAUNCH_ACTION))]
    }
}
