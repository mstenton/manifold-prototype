//! What a workspace affords (§4.1): going to it. Which window system answers
//! is not known here (§4.2).

use manifold_adapter::Adapter;
use manifold_protocols::FocusWorkspaceRequest;
use manifold_vocab::{
    Action, ActionId, Argument, Attribute, AttributeName, Disposition, Exposure, Facet,
    InvocationRequest, Item, Performer, RequestKind,
};

const WORKSPACE_FACET: &str = "workspace";
const ID_ATTRIBUTE: &str = "workspace-id";
const SWITCH_ACTION: &str = "switch-workspace";

pub struct WorkspaceAdapter;

fn workspace_id(item: &Item) -> Option<&str> {
    if !item.facets.contains(&Facet(WORKSPACE_FACET.to_string())) {
        return None;
    }
    match item.attributes.get(&AttributeName::new(ID_ATTRIBUTE)) {
        Some(Attribute::Text(id)) => Some(id),
        _ => None,
    }
}

impl Adapter for WorkspaceAdapter {
    /// One place at a time, so a set affords nothing (§4.4).
    fn actions(&self, subject: &[Item]) -> Vec<Action> {
        match subject {
            [item] if workspace_id(item).is_some() => vec![Action {
                id: ActionId::from_str(SWITCH_ACTION),
                label: "Switch to".to_string(),
                glyph: "\u{f2d2}".to_string(),
                performer: Performer::Integrator,
                disposition: Disposition::DismissOnSuccess,
                exposure: Exposure::ActionLayer,
                premises: Vec::new(),
                unavailable: None,
                argument: None,
            }],
            _ => Vec::new(),
        }
    }

    fn invoke(
        &self,
        action_id: &ActionId,
        subject: &[Item],
        _argument: Option<Argument<'_>>,
    ) -> Vec<InvocationRequest> {
        match subject {
            [item] if action_id == &ActionId::from_str(SWITCH_ACTION) => workspace_id(item)
                .map(|id| InvocationRequest {
                    kind: RequestKind("workspace-focus".into()),
                    payload: Box::new(FocusWorkspaceRequest { id: id.to_string() }),
                })
                .into_iter()
                .collect(),
            _ => Vec::new(),
        }
    }

    fn default_for_kinds(&self) -> Vec<(String, ActionId)> {
        vec![("Workspace".to_string(), ActionId::from_str(SWITCH_ACTION))]
    }
}
