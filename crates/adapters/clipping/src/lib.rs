//! What a kept clipping affords (§4.1): putting it back, typing it, or
//! forgetting it. A clipping is named, not carried: the item shows a preview
//! and whoever keeps the history supplies the whole of it when asked.

use manifold_adapter::Adapter;
use manifold_protocols::{
    DeleteClippingRequest, InsertClippingRequest, RestoreClippingRequest, SearchClippingRequest,
};
use manifold_vocab::{
    Action, ActionId, Attribute, AttributeName, Disposition, Exposure, Facet, InvocationRequest,
    Item, Performer, RequestKind,
};

const CLIPPING_FACET: &str = "clipping";
/// Declared by clippings that are text, and so can be typed.
const TYPABLE_FACET: &str = "typable";
const ID_ATTRIBUTE: &str = "clipping-id";
const COPY_ACTION: &str = "copy-clipping";
const INSERT_ACTION: &str = "insert-clipping";
const DELETE_ACTION: &str = "delete-clipping";
const SEARCH_ACTION: &str = "search-web";

#[derive(Default)]
pub struct ClippingAdapter {
    search_template: Option<String>,
}

impl ClippingAdapter {
    pub fn new(search_template: Option<&str>) -> Self {
        Self {
            search_template: search_template.map(str::to_string),
        }
    }
}

fn is_text(item: &Item) -> bool {
    item.facets.contains(&Facet(TYPABLE_FACET.to_string()))
}

fn clipping_id(item: &Item) -> Option<&str> {
    if !item.facets.contains(&Facet(CLIPPING_FACET.to_string())) {
        return None;
    }
    match item.attributes.get(&AttributeName::new(ID_ATTRIBUTE)) {
        Some(Attribute::Text(id)) => Some(id),
        _ => None,
    }
}

fn action(id: &str, label: &str, glyph: &str, disposition: Disposition) -> Action {
    Action {
        id: ActionId::from_str(id),
        label: label.to_string(),
        glyph: glyph.to_string(),
        performer: Performer::Integrator,
        disposition,
        exposure: Exposure::ActionLayer,
        premises: Vec::new(),
        unavailable: None,
        argument: None,
    }
}

impl Adapter for ClippingAdapter {
    /// A clipboard holds one thing and typing wants one place, so a set of
    /// clippings affords deleting alone (§4.4).
    fn actions(&self, subject: &[Item]) -> Vec<Action> {
        if subject.is_empty() || !subject.iter().all(|item| clipping_id(item).is_some()) {
            return Vec::new();
        }
        let delete = action(DELETE_ACTION, "Delete", "\u{f1f8}", Disposition::Stay);
        let [item] = subject else {
            return vec![delete];
        };
        let mut actions = vec![action(
            COPY_ACTION,
            "Copy",
            "\u{f0c5}",
            Disposition::DismissOnSuccess,
        )];
        if is_text(item) {
            actions.push(action(
                INSERT_ACTION,
                "Insert",
                "\u{f11c}",
                Disposition::DismissOnSuccess,
            ));
            if self.search_template.is_some() {
                actions.push(action(
                    SEARCH_ACTION,
                    "Search the web",
                    "\u{f0ac}",
                    Disposition::DismissOnSuccess,
                ));
            }
        }
        actions.push(delete);
        actions
    }

    fn invoke(
        &self,
        action_id: &ActionId,
        subject: &[Item],
        _argument: Option<manifold_vocab::Argument<'_>>,
    ) -> Vec<InvocationRequest> {
        if action_id == &ActionId::from_str(SEARCH_ACTION) {
            if let (Some(template), [item]) = (&self.search_template, subject)
                && is_text(item)
                && let Some(id) = clipping_id(item)
            {
                return vec![InvocationRequest {
                    kind: RequestKind("clipping-search".into()),
                    payload: Box::new(SearchClippingRequest {
                        id: id.to_string(),
                        template: template.clone(),
                    }),
                }];
            }
            return Vec::new();
        }
        subject
            .iter()
            .filter_map(clipping_id)
            .filter_map(|id| {
                let id = id.to_string();
                let (kind, payload): (_, Box<dyn std::any::Any + Send + Sync>) =
                    if action_id == &ActionId::from_str(COPY_ACTION) {
                        ("clipping-restore", Box::new(RestoreClippingRequest { id }))
                    } else if action_id == &ActionId::from_str(INSERT_ACTION) {
                        ("clipping-insert", Box::new(InsertClippingRequest { id }))
                    } else if action_id == &ActionId::from_str(DELETE_ACTION) {
                        ("clipping-delete", Box::new(DeleteClippingRequest { id }))
                    } else {
                        return None;
                    };
                Some(InvocationRequest {
                    kind: RequestKind(kind.into()),
                    payload,
                })
            })
            .collect()
    }

    fn default_for_kinds(&self) -> Vec<(String, ActionId)> {
        vec![("Clipping".to_string(), ActionId::from_str(COPY_ACTION))]
    }
}
