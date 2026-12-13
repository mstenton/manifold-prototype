//! What a quiet shell asks for: only the critical toasts (§9.5).

use manifold_core::Core;
use manifold_integrator::Integrator;
use manifold_protocols::{Notification, Urgency};
use manifold_provider_notifications::NotificationsProvider;
use manifold_vocab::{
    InvocationRequest, Outcome, RequestKind, SourceRequest, SourceResponse, SubscriptionName,
    Unavailable,
};

struct History;

impl Integrator for History {
    fn serves(&self) -> Vec<RequestKind> {
        vec![RequestKind("notification-list".into())]
    }

    fn subscriptions(&self) -> Vec<SubscriptionName> {
        vec![SubscriptionName("notifications.changed".into())]
    }

    fn source(&self, _: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        let sent = |id, summary: &str, toast, urgency| Notification {
            id,
            app: "app".into(),
            summary: summary.into(),
            body: String::new(),
            urgency,
            actions: Vec::new(),
            received: 0,
            toast,
            image: None,
        };
        Ok(SourceResponse {
            payload: Box::new(vec![
                sent(3, "ordinary and showing", true, Urgency::Normal),
                sent(2, "critical and showing", true, Urgency::Critical),
                sent(1, "critical and ended", false, Urgency::Critical),
            ]),
        })
    }

    fn invoke(&self, _: &InvocationRequest) -> Result<Outcome, Unavailable> {
        Err(Unavailable::Failed)
    }
}

#[test]
fn both_committed_facets_must_hold() {
    let mut core = Core::new(
        vec![Box::new(NotificationsProvider)],
        Vec::new(),
        vec![Box::new(History)],
    )
    .unwrap();
    core.render();
    // As the daemon begins a session on one Provider: its scope, then `start`.
    core.begin("@notifications #toast #critical");
    let frame = core.render();
    let shown: Vec<_> = frame
        .cards
        .iter()
        .map(|card| card.spec.primary.as_str())
        .collect();
    assert_eq!(shown, ["critical and showing"]);
}
