//! The notification domain (§4): what was sent to the user, newest first.
//!
//! Addressed only (§8.5): a notification is what someone else decided to tell
//! you, which can be a message or a one-time code, and a passing search must not
//! surface it.

use std::collections::{BTreeMap, BTreeSet};

use manifold_protocols::{NOTIFICATIONS_CHANGED, Notification, NotificationListRequest, Urgency};
use manifold_provider::{
    Arranges, Completes, Provider, Ranks, SearchResult, SigilCandidate, SourceAccess,
    score::{Score, Used},
};
use manifold_vocab::{
    Attribute, AttributeName, AttributeShape, CardVisual, Facet, FacetContract, Item, ItemId,
    LiveOrdering, LiveResultSet, Meaning, Modifier, ModifierId, PresentationHints, Registrations,
    RequestKind, ScopeName, SourceRequest, SubscriptionName, Unavailable, VisualProminence,
};

const PROVENANCE: &str = "notifications";
const NOTIFICATION_FACET: &str = "notification";
/// Still being shown as a toast.
const TOAST_FACET: &str = "toast";
const CRITICAL_FACET: &str = "critical";
const ID_ATTRIBUTE: &str = "notification-id";
const ACTION_ATTRIBUTE_PREFIX: &str = "notification-action:";

/// The Modifiers, as `(name, facet, what it says)`.
const MODIFIERS: [(&str, &str, &str); 2] = [
    ("toast", TOAST_FACET, "Still showing"),
    ("critical", CRITICAL_FACET, "Critical"),
];

pub struct NotificationsProvider;

fn history(source: &dyn SourceAccess) -> Result<Vec<Notification>, Unavailable> {
    source
        .source(&SourceRequest {
            kind: RequestKind("notification-list".into()),
            payload: Box::new(NotificationListRequest),
        })?
        .payload
        .downcast::<Vec<Notification>>()
        .map(|list| *list)
        .map_err(|_| Unavailable::Failed)
}

/// How long ago, in the fewest words.
fn age(seconds: u64) -> String {
    match seconds {
        0..=59 => "now".to_string(),
        60..=3599 => format!("{}m", seconds / 60),
        3600..=86_399 => format!("{}h", seconds / 3600),
        _ => format!("{}d", seconds / 86_400),
    }
}

/// An action's key is kept as an attribute so the Adapter can offer it. The key
/// is the sender's text and is only ever sent back to that sender (§11.3).
pub fn action_attribute(key: &str) -> AttributeName {
    AttributeName::new(format!("{ACTION_ATTRIBUTE_PREFIX}{key}"))
}

fn item(notification: Notification, now: u64) -> Item {
    let mut facets = BTreeSet::from([Facet(NOTIFICATION_FACET.to_string())]);
    if notification.toast {
        facets.insert(Facet(TOAST_FACET.to_string()));
    }
    if notification.urgency == Urgency::Critical {
        facets.insert(Facet(CRITICAL_FACET.to_string()));
    }
    let mut attributes = BTreeMap::from([(
        AttributeName::new(ID_ATTRIBUTE),
        Attribute::Text(notification.id.to_string()),
    )]);
    for (key, label) in &notification.actions {
        attributes.insert(action_attribute(key), Attribute::Text(label.clone()));
    }
    let primary = if notification.summary.is_empty() {
        notification.app.clone()
    } else {
        notification.summary.clone()
    };
    let first_line = notification.body.lines().next().unwrap_or("").to_string();
    let mut supporting = Vec::new();
    if !first_line.is_empty() {
        supporting.push(first_line);
    }
    if !notification.app.is_empty() && notification.app != primary {
        supporting.push(notification.app.clone());
    }
    Item {
        identity: ItemId::from_str(&format!("notification:{}", notification.id)),
        kind: "Notification".to_string(),
        facets,
        attributes,
        provenance: PROVENANCE.to_string(),
        presentation_hints: PresentationHints {
            found_in: None,
            gauges: Default::default(),
            glyph: if notification.urgency == Urgency::Critical {
                "\u{f071}"
            } else {
                "\u{f0f3}"
            }
            .to_string(),
            primary,
            supporting,
            bound_slots: Vec::new(),
            trailing: vec![age(now.saturating_sub(notification.received))],
            // The Integrator's vetted copy, if it kept one. Where the picture
            // is, so the card has its shape before it is decoded (§10.5).
            visual: notification.image.map(|image| CardVisual {
                image,
                prominence: VisualProminence::Accessory,
                badge: None,
            }),
        },
    }
}

fn modifier_id(name: &str) -> ModifierId {
    ModifierId::from_str(&format!("{PROVENANCE}:{name}"))
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl Provider for NotificationsProvider {
    fn ranks(&self) -> Option<&dyn Ranks> {
        Some(self)
    }

    fn completes(&self) -> Option<&dyn Completes> {
        Some(self)
    }

    fn arranges(&self) -> Option<&dyn Arranges> {
        Some(self)
    }

    fn registrations(&self) -> Registrations {
        Registrations {
            facets: [NOTIFICATION_FACET, TOAST_FACET, CRITICAL_FACET]
                .iter()
                .map(|facet| (Facet((*facet).to_string()), FacetContract::None))
                .collect(),
            attribute_names: vec![(AttributeName::new(ID_ATTRIBUTE), AttributeShape::Text)],
            scope: Some(ScopeName(PROVENANCE.to_string())),
            scope_card: Some(manifold_vocab::ScopeCard::new("\u{f0f3}", "Notifications")),
            addressed_only: true,
            ..Registrations::default()
        }
    }

    fn search(
        &self,
        query: &str,
        modifiers: &[ModifierId],
        source: &dyn SourceAccess,
    ) -> SearchResult {
        // Anything still forwarded is another Provider's, and cannot be honoured.
        if !modifiers.is_empty() {
            return SearchResult::default();
        }
        let entries = match history(source) {
            Ok(entries) => entries,
            Err(reason) => {
                return SearchResult {
                    items: Vec::new(),
                    reason: Some(reason),
                };
            }
        };
        let query = query.to_lowercase();
        let words: Vec<&str> = query.split_whitespace().collect();
        let at = now();
        SearchResult {
            items: entries
                .into_iter()
                .filter(|entry| {
                    let text =
                        format!("{} {} {}", entry.summary, entry.body, entry.app).to_lowercase();
                    words.iter().all(|word| text.contains(word))
                })
                .map(|entry| item(entry, at))
                .collect(),
            reason: None,
        }
    }
}

impl Ranks for NotificationsProvider {
    /// What someone told you is never written down by choosing it (§10.6).
    fn usage_key(&self, _: &Item) -> Option<Vec<u8>> {
        None
    }

    /// Equal matches keep the history's order, newest first.
    fn weight(&self, item: &Item, query: &str, used: Used) -> i64 {
        Score::new(query)
            .used(used)
            .name(&item.presentation_hints.primary)
            .kind(10)
            .total()
    }
}

impl Completes for NotificationsProvider {
    fn modifier_candidates(&self, partial: &str) -> Vec<SigilCandidate> {
        MODIFIERS
            .iter()
            .filter(|(name, _, _)| name.starts_with(partial))
            .map(|(name, facet, about)| {
                SigilCandidate::Modifier(
                    Modifier::new(modifier_id(name), &format!("#{name}"), "\u{f02b}")
                        .about(about)
                        .meaning(Meaning::Facet {
                            facet: Facet((*facet).to_string()),
                            present: true,
                        }),
                )
            })
            .collect()
    }
}

impl Arranges for NotificationsProvider {
    /// The whole listing re-runs when something arrives, is dismissed or stops
    /// being a toast (§7.1): a surface that stays open shows it as it happens.
    fn live_result_sets(&self) -> Vec<LiveResultSet> {
        vec![LiveResultSet {
            section: None,
            subscription: SubscriptionName(NOTIFICATIONS_CHANGED.to_string()),
            ordering: LiveOrdering::Stable,
        }]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use manifold_vocab::SourceResponse;

    struct History(Vec<Notification>);

    impl SourceAccess for History {
        fn source(&self, _: &SourceRequest) -> Result<SourceResponse, Unavailable> {
            Ok(SourceResponse {
                payload: Box::new(self.0.clone()),
            })
        }
    }

    fn sent(id: u32, summary: &str, body: &str, toast: bool, urgency: Urgency) -> Notification {
        Notification {
            id,
            app: "mail".into(),
            summary: summary.into(),
            body: body.into(),
            urgency,
            actions: vec![("reply".into(), "Reply".into())],
            received: now(),
            toast,
            image: None,
        }
    }

    fn all() -> History {
        History(vec![
            sent(
                3,
                "New message",
                "from Ada\nsecond line",
                true,
                Urgency::Normal,
            ),
            sent(2, "Build failed", "main", false, Urgency::Critical),
            sent(1, "Reminder", "", false, Urgency::Low),
        ])
    }

    #[test]
    fn newest_first_as_the_history_gives_them() {
        let found = NotificationsProvider.search("", &[], &all()).items;
        let names: Vec<_> = found
            .iter()
            .map(|i| i.presentation_hints.primary.as_str())
            .collect();
        assert_eq!(names, ["New message", "Build failed", "Reminder"]);
    }

    #[test]
    fn words_find_it_in_the_text_the_body_or_the_sender() {
        for (query, count) in [("ada", 1), ("MAIL", 3), ("failed main", 1), ("nothing", 0)] {
            let found = NotificationsProvider.search(query, &[], &all()).items;
            assert_eq!(found.len(), count, "{query}");
        }
    }

    #[test]
    fn a_toast_and_a_critical_one_say_so_in_their_facets() {
        let found = NotificationsProvider.search("", &[], &all()).items;
        let has = |item: &Item, facet: &str| item.facets.contains(&Facet(facet.into()));
        assert!(has(&found[0], TOAST_FACET) && !has(&found[0], CRITICAL_FACET));
        assert!(has(&found[1], CRITICAL_FACET) && !has(&found[1], TOAST_FACET));
    }

    #[test]
    fn it_shows_the_first_line_of_the_body_and_the_sender_and_how_long_ago() {
        let found = NotificationsProvider.search("", &[], &all()).items;
        let hints = &found[0].presentation_hints;
        assert_eq!(hints.supporting, ["from Ada", "mail"]);
        assert_eq!(hints.trailing, ["now"]);
    }

    #[test]
    fn an_action_is_offered_under_the_senders_key() {
        let found = NotificationsProvider.search("", &[], &all()).items;
        assert_eq!(
            found[0].attributes.get(&action_attribute("reply")),
            Some(&Attribute::Text("Reply".into()))
        );
    }

    #[test]
    fn no_history_is_said_not_shown_as_empty() {
        struct Down;
        impl SourceAccess for Down {
            fn source(
                &self,
                _: &SourceRequest,
            ) -> Result<manifold_vocab::SourceResponse, Unavailable> {
                Err(Unavailable::NotRunning)
            }
        }
        let result = NotificationsProvider.search("", &[], &Down);
        assert_eq!(result.reason, Some(Unavailable::NotRunning));
    }

    #[test]
    fn it_is_addressed_only_and_never_recorded() {
        assert!(NotificationsProvider.registrations().addressed_only);
        let found = NotificationsProvider.search("", &[], &all()).items;
        assert_eq!(NotificationsProvider.usage_key(&found[0]), None);
    }

    #[test]
    fn ages_are_short() {
        assert_eq!(
            [0, 59, 60, 3599, 3600, 86_399, 86_400, 200_000].map(age),
            ["now", "now", "1m", "59m", "1h", "23h", "1d", "2d"]
        );
    }

    #[test]
    fn a_notification_with_a_vetted_picture_declares_it_as_its_visual() {
        let mut note = sent(1, "Anna", "lunch?", true, Urgency::Normal);
        note.image = Some("/run/user/1000/manifold/notification-images/a.png".into());
        let hints = item(note, now()).presentation_hints;
        let visual = hints.visual.expect("declared");
        assert_eq!(visual.prominence, VisualProminence::Accessory);
        assert!(visual.image.ends_with("a.png"));
        let plain = item(sent(2, "Bob", "", true, Urgency::Normal), now());
        assert!(plain.presentation_hints.visual.is_none());
    }
}
