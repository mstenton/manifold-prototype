//! What an open window affords (§4.1): bringing it forward or closing it.
//! Which window system answers is not known here (§4.2).

use manifold_adapter::Adapter;
use manifold_protocols::{CloseWindowRequest, FocusWindowRequest};
use manifold_vocab::{
    Action, ActionId, Attribute, AttributeName, Disposition, Exposure, Facet, InvocationRequest,
    Item, Performer, RequestKind,
};

const WINDOW_FACET: &str = "window";
const ID_ATTRIBUTE: &str = "window-id";
const FOCUS_ACTION: &str = "focus-window";
const CLOSE_ACTION: &str = "close-window";

pub struct WindowAdapter;

fn window_id(item: &Item) -> Option<&str> {
    if !item.facets.contains(&Facet(WINDOW_FACET.to_string())) {
        return None;
    }
    match item.attributes.get(&AttributeName::new(ID_ATTRIBUTE)) {
        Some(Attribute::Text(id)) => Some(id),
        _ => None,
    }
}

fn action(id: &str, label: &str, glyph: &str) -> Action {
    Action {
        id: ActionId::from_str(id),
        label: label.to_string(),
        glyph: glyph.to_string(),
        performer: Performer::Integrator,
        disposition: Disposition::DismissOnSuccess,
        exposure: Exposure::ActionLayer,
        premises: Vec::new(),
        unavailable: None,
        argument: None,
    }
}

impl Adapter for WindowAdapter {
    /// Only one window can be focused, so a set affords closing alone (§4.4).
    fn actions(&self, subject: &[Item]) -> Vec<Action> {
        if subject.is_empty() || !subject.iter().all(|item| window_id(item).is_some()) {
            return Vec::new();
        }
        let close = action(CLOSE_ACTION, "Close window", "\u{f00d}");
        match subject {
            // Core lists shorter labels first, so the harmless action must
            // have the shorter one to sit under the Cursor.
            [_] => vec![action(FOCUS_ACTION, "Focus", "\u{f2d0}"), close],
            _ => vec![close],
        }
    }

    fn invoke(
        &self,
        action_id: &ActionId,
        subject: &[Item],
        _argument: Option<manifold_vocab::Argument<'_>>,
    ) -> Vec<InvocationRequest> {
        let ids = subject.iter().filter_map(window_id).map(str::to_string);
        if action_id == &ActionId::from_str(FOCUS_ACTION) && subject.len() == 1 {
            ids.map(|id| InvocationRequest {
                kind: RequestKind("window-focus".into()),
                payload: Box::new(FocusWindowRequest { id }),
            })
            .collect()
        } else if action_id == &ActionId::from_str(CLOSE_ACTION) {
            ids.map(|id| InvocationRequest {
                kind: RequestKind("window-close".into()),
                payload: Box::new(CloseWindowRequest { id }),
            })
            .collect()
        } else {
            Vec::new()
        }
    }

    fn default_for_kinds(&self) -> Vec<(String, ActionId)> {
        vec![("Window".to_string(), ActionId::from_str(FOCUS_ACTION))]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_harmless_action_has_the_shorter_label() {
        let item = Item {
            identity: manifold_vocab::ItemId::from_str("window:0x1"),
            kind: "Window".to_string(),
            facets: [Facet(WINDOW_FACET.to_string())].into(),
            attributes: [(
                AttributeName::new(ID_ATTRIBUTE),
                Attribute::Text("0x1".to_string()),
            )]
            .into(),
            provenance: "test".to_string(),
            presentation_hints: Default::default(),
        };
        let labels: Vec<_> = WindowAdapter
            .actions(&[item])
            .into_iter()
            .map(|action| action.label)
            .collect();
        assert_eq!(labels, ["Focus", "Close window"]);
        assert!(labels[0].len() < labels[1].len());
    }
}
