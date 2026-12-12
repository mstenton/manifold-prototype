//! The notification server (§4.2): `org.freedesktop.Notifications`, and the
//! history it keeps.

mod image;
mod service;
mod store;
mod vault;

pub use service::{Hub, Subscriber, hub, install_offline, plain, start};
pub use store::{DEFAULT_TOAST_MS, History, Incoming};

use std::sync::Arc;
use std::sync::mpsc::Sender;

use manifold_integrator::Integrator;
use manifold_protocols::{
    ClearNotificationsRequest, DismissNotificationRequest, InvokeNotificationActionRequest,
    NotificationListRequest,
};
use manifold_vocab::{
    IntegratorEvent, InvocationRequest, Lease, Outcome, RequestKind, SourceRequest, SourceResponse,
    SubscriptionName, Unavailable,
};

/// What every Core's Provider and Adapter reach the history through. The state
/// is the daemon's one [`Hub`]; this holds only the Core's own event channel and
/// leases.
pub struct NotificationsIntegrator {
    subscriber: Arc<Subscriber>,
}

pub const CHANGED: &str = manifold_protocols::NOTIFICATIONS_CHANGED;

impl Default for NotificationsIntegrator {
    fn default() -> Self {
        let subscriber = Arc::new(Subscriber::default());
        if let Some(hub) = hub() {
            hub.subscribe(Arc::clone(&subscriber));
        }
        Self { subscriber }
    }
}

impl Integrator for NotificationsIntegrator {
    fn serves(&self) -> Vec<RequestKind> {
        ["list", "dismiss", "action", "clear"]
            .iter()
            .map(|name| RequestKind(format!("notification-{name}")))
            .collect()
    }

    fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        if !request.payload.is::<NotificationListRequest>() {
            return Err(Unavailable::Failed);
        }
        let hub = hub().ok_or(Unavailable::NotRunning)?;
        let list = hub.history.lock().expect("history").list();
        Ok(SourceResponse {
            payload: Box::new(list),
        })
    }

    fn invoke(&self, request: &InvocationRequest) -> Result<Outcome, Unavailable> {
        let hub = hub().ok_or(Unavailable::NotRunning)?;
        if let Some(request) = request.payload.downcast_ref::<DismissNotificationRequest>() {
            return hub
                .dismiss(request.id)
                .then_some(Outcome::Succeeded)
                .ok_or(Unavailable::NotApplicable);
        }
        if let Some(request) = request
            .payload
            .downcast_ref::<InvokeNotificationActionRequest>()
        {
            return hub
                .invoke(request.id, &request.key)
                .then_some(Outcome::Succeeded)
                .ok_or(Unavailable::NotApplicable);
        }
        if request.payload.is::<ClearNotificationsRequest>() {
            hub.clear();
            return Ok(Outcome::Succeeded);
        }
        Err(Unavailable::Failed)
    }

    fn subscriptions(&self) -> Vec<SubscriptionName> {
        vec![SubscriptionName(CHANGED.to_string())]
    }

    fn set_event_sender(&self, sender: Sender<IntegratorEvent>) {
        *self.subscriber.sender.lock().expect("sender") = Some(sender);
    }

    fn grant_lease(&self, lease: &Lease) {
        if lease.subscription.0 == CHANGED {
            self.subscriber
                .leases
                .lock()
                .expect("leases")
                .insert(lease.clone());
        }
    }

    fn release_lease(&self, lease: &Lease) {
        self.subscriber.leases.lock().expect("leases").remove(lease);
    }
}
