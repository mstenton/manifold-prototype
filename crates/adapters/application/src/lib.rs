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
const ACTIONS_ATTRIBUTE: &str = "desktop-actions";
/// Before an entry's own action id, so one called `launch` stays itself.
const OWN: &str = "desktop-action:";

pub struct ApplicationAdapter;

/// The actions an item's entry declares: each one's id and name.
fn declared(item: &Item) -> impl Iterator<Item = (&str, &str)> {
    let lines = match item.attributes.get(&AttributeName::new(ACTIONS_ATTRIBUTE)) {
        Some(Attribute::Text(lines)) => lines.as_str(),
        _ => "",
    };
    lines.lines().filter_map(|line| line.split_once('\t'))
}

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
        let action = |id: ActionId, label: &str, glyph: &str| Action {
            id,
            label: label.to_string(),
            glyph: glyph.to_string(),
            performer: Performer::Integrator,
            disposition: Disposition::DismissOnSuccess,
            exposure: Exposure::ActionLayer,
            premises: Vec::new(),
            unavailable: None,
            argument: None,
        };
        let mut actions = vec![action(
            ActionId::from_str(LAUNCH_ACTION),
            "Launch",
            "\u{f04b}",
        )];
        // An entry's own actions are one application's, not a set's.
        if let [item] = subject {
            actions.extend(declared(item).map(|(id, name)| {
                action(ActionId::from_str(&format!("{OWN}{id}")), name, "\u{f04e}")
            }));
        }
        actions
    }

    fn invoke(
        &self,
        action_id: &ActionId,
        subject: &[Item],
        _argument: Option<manifold_vocab::Argument<'_>>,
    ) -> Vec<InvocationRequest> {
        let request = |path: &std::path::PathBuf, action: Option<&str>| InvocationRequest {
            kind: RequestKind("application-launch".into()),
            payload: Box::new(LaunchApplicationRequest {
                entry: path.clone(),
                action: action.map(str::to_string),
            }),
        };
        if action_id == &ActionId::from_str(LAUNCH_ACTION) {
            return subject
                .iter()
                .filter_map(entry_path)
                .map(|path| request(path, None))
                .collect();
        }
        let [item] = subject else {
            return Vec::new();
        };
        declared(item)
            .find(|(id, _)| action_id == &ActionId::from_str(&format!("{OWN}{id}")))
            .and_then(|(id, _)| Some(request(entry_path(item)?, Some(id))))
            .into_iter()
            .collect()
    }

    fn default_for_kinds(&self) -> Vec<(String, ActionId)> {
        vec![("Application".to_string(), ActionId::from_str(LAUNCH_ACTION))]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entrys_own_action_launches_that_entry_by_that_action() {
        let item = Item {
            identity: manifold_vocab::ItemId::from_str("a"),
            kind: "Application".to_string(),
            facets: [Facet(LAUNCHABLE_FACET.to_string())].into(),
            attributes: [
                (
                    AttributeName::new(ENTRY_ATTRIBUTE),
                    Attribute::Path("/x/a.desktop".into()),
                ),
                (
                    AttributeName::new(ACTIONS_ATTRIBUTE),
                    Attribute::Text("new\tNew Window\nlaunch\tPrivate Window".to_string()),
                ),
            ]
            .into(),
            provenance: "test".to_string(),
            presentation_hints: Default::default(),
        };
        let subject = std::slice::from_ref(&item);
        let offered = ApplicationAdapter.actions(subject);
        let labels: Vec<_> = offered.iter().map(|action| action.label.as_str()).collect();
        assert_eq!(labels, ["Launch", "New Window", "Private Window"]);

        // One named like the plain action is still its own.
        let request = ApplicationAdapter.invoke(&offered[2].id, subject, None);
        let payload = request[0]
            .payload
            .downcast_ref::<LaunchApplicationRequest>()
            .unwrap();
        assert_eq!(payload.action.as_deref(), Some("launch"));
        // And a set is only launched.
        let two = [item.clone(), item.clone()];
        assert_eq!(ApplicationAdapter.actions(&two).len(), 1);
    }
}
