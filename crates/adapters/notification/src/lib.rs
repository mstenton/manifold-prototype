//! What a notification affords (§4.1): answering it with one of the actions its
//! sender offered, dismissing it, or clearing them all. A notification is named,
//! not carried: the item shows what was said and whoever keeps the history acts
//! on it by its id.

use manifold_adapter::Adapter;
use manifold_protocols::{
    ClearNotificationsRequest, DismissNotificationRequest, InvokeNotificationActionRequest,
};
use manifold_vocab::{
    Action, ActionId, Attribute, AttributeName, Disposition, Exposure, Facet, InvocationRequest,
    Item, Performer, RequestKind,
};

const NOTIFICATION_FACET: &str = "notification";
const ID_ATTRIBUTE: &str = "notification-id";
/// Shared with the Provider that sets them, by name and not by dependency.
const ACTION_ATTRIBUTE_PREFIX: &str = "notification-action:";
const ACTION_PREFIX: &str = "answer:";
const DISMISS_ACTION: &str = "dismiss-notification";
const CLEAR_ACTION: &str = "clear-notifications";

pub struct NotificationAdapter;

fn notification_id(item: &Item) -> Option<u32> {
    if !item.facets.contains(&Facet(NOTIFICATION_FACET.to_string())) {
        return None;
    }
    match item.attributes.get(&AttributeName::new(ID_ATTRIBUTE)) {
        Some(Attribute::Text(id)) => id.parse().ok(),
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

impl Adapter for NotificationAdapter {
    fn actions(&self, subject: &[Item]) -> Vec<Action> {
        if subject.is_empty() || !subject.iter().all(|item| notification_id(item).is_some()) {
            return Vec::new();
        }
        let mut actions = Vec::new();
        // A sender's actions answer one notification, not a set (§4.4).
        if let [item] = subject {
            for (name, value) in &item.attributes {
                if let (Some(key), Attribute::Text(label)) =
                    (name.as_str().strip_prefix(ACTION_ATTRIBUTE_PREFIX), value)
                {
                    actions.push(action(
                        &format!("{ACTION_PREFIX}{key}"),
                        label,
                        "\u{f112}",
                        Disposition::DismissOnSuccess,
                    ));
                }
            }
        }
        actions.push(action(
            DISMISS_ACTION,
            "Dismiss",
            "\u{f00d}",
            Disposition::Stay,
        ));
        actions.push(action(
            CLEAR_ACTION,
            "Clear all",
            "\u{f1f8}",
            Disposition::Stay,
        ));
        actions
    }

    fn invoke(
        &self,
        action_id: &ActionId,
        subject: &[Item],
        _argument: Option<manifold_vocab::Argument<'_>>,
    ) -> Vec<InvocationRequest> {
        let request =
            |kind: &str, payload: Box<dyn std::any::Any + Send + Sync>| InvocationRequest {
                kind: RequestKind(kind.into()),
                payload,
            };
        if action_id == &ActionId::from_str(CLEAR_ACTION) {
            return vec![request(
                "notification-clear",
                Box::new(ClearNotificationsRequest),
            )];
        }
        if action_id == &ActionId::from_str(DISMISS_ACTION) {
            return subject
                .iter()
                .filter_map(notification_id)
                .map(|id| {
                    request(
                        "notification-dismiss",
                        Box::new(DismissNotificationRequest { id }),
                    )
                })
                .collect();
        }
        // An action id is opaque, so an answer is found by asking which of the
        // item's own keys makes it. An id that none makes asks for nothing.
        let [item] = subject else { return Vec::new() };
        let Some(id) = notification_id(item) else {
            return Vec::new();
        };
        item.attributes
            .keys()
            .filter_map(|name| name.as_str().strip_prefix(ACTION_ATTRIBUTE_PREFIX))
            .filter(|key| action_id == &ActionId::from_str(&format!("{ACTION_PREFIX}{key}")))
            .map(|key| {
                request(
                    "notification-action",
                    Box::new(InvokeNotificationActionRequest {
                        id,
                        key: key.to_string(),
                    }),
                )
            })
            .collect()
    }

    fn default_for_kinds(&self) -> Vec<(String, ActionId)> {
        vec![(
            "Notification".to_string(),
            ActionId::from_str(DISMISS_ACTION),
        )]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use manifold_vocab::{ItemId, PresentationHints};
    use std::collections::{BTreeMap, BTreeSet};

    fn note(id: u32, actions: &[(&str, &str)]) -> Item {
        let mut attributes = BTreeMap::from([(
            AttributeName::new(ID_ATTRIBUTE),
            Attribute::Text(id.to_string()),
        )]);
        for (key, label) in actions {
            attributes.insert(
                AttributeName::new(format!("{ACTION_ATTRIBUTE_PREFIX}{key}")),
                Attribute::Text((*label).to_string()),
            );
        }
        Item {
            identity: ItemId::from_str(&format!("notification:{id}")),
            kind: "Notification".into(),
            facets: BTreeSet::from([Facet(NOTIFICATION_FACET.into())]),
            attributes,
            provenance: "notifications".into(),
            presentation_hints: PresentationHints::default(),
        }
    }

    fn labels(subject: &[Item]) -> Vec<String> {
        NotificationAdapter
            .actions(subject)
            .into_iter()
            .map(|a| a.label)
            .collect()
    }

    #[test]
    fn a_senders_actions_come_first_then_dismiss_and_clear() {
        assert_eq!(
            labels(&[note(1, &[("reply", "Reply"), ("open", "Open")])]),
            ["Open", "Reply", "Dismiss", "Clear all"]
        );
    }

    #[test]
    fn a_set_affords_dismiss_and_clear_but_not_one_senders_answers() {
        assert_eq!(
            labels(&[note(1, &[("reply", "Reply")]), note(2, &[])]),
            ["Dismiss", "Clear all"]
        );
    }

    #[test]
    fn nothing_is_offered_on_what_is_not_a_notification() {
        let mut other = note(1, &[]);
        other.facets.clear();
        assert!(labels(&[other]).is_empty());
        assert!(labels(&[]).is_empty());
    }

    #[test]
    fn an_answer_names_the_notification_and_the_key_it_carries() {
        let subject = [note(7, &[("reply", "Reply")])];
        let made = NotificationAdapter.invoke(&ActionId::from_str("answer:reply"), &subject, None);
        let request = made[0]
            .payload
            .downcast_ref::<InvokeNotificationActionRequest>()
            .unwrap();
        assert_eq!((request.id, request.key.as_str()), (7, "reply"));
    }

    #[test]
    fn a_key_the_notification_did_not_offer_asks_for_nothing() {
        let subject = [note(7, &[("reply", "Reply")])];
        assert!(
            NotificationAdapter
                .invoke(&ActionId::from_str("answer:wipe"), &subject, None)
                .is_empty()
        );
    }

    #[test]
    fn dismissing_a_set_dismisses_each() {
        let subject = [note(1, &[]), note(2, &[])];
        let made = NotificationAdapter.invoke(&ActionId::from_str(DISMISS_ACTION), &subject, None);
        let ids: Vec<u32> = made
            .iter()
            .map(|r| {
                r.payload
                    .downcast_ref::<DismissNotificationRequest>()
                    .unwrap()
                    .id
            })
            .collect();
        assert_eq!(ids, [1, 2]);
    }
}
