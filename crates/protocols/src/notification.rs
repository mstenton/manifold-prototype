/// Read the notification history, newest first. The answer is a
/// `Vec<Notification>`.
pub struct NotificationListRequest;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    /// Opaque to everyone but the Integrator that issued it.
    pub id: u32,
    /// The sending program's own name for itself, as it said it.
    pub app: String,
    pub summary: String,
    pub body: String,
    pub urgency: Urgency,
    /// What the sender offered, as `(key, label)`. A key is the sender's; it is
    /// never shown, and never run.
    pub actions: Vec<(String, String)>,
    /// Seconds since the epoch, when it arrived.
    pub received: u64,
    /// Whether it is still being shown as a toast.
    pub toast: bool,
    /// A picture the Integrator vetted and copied; a path it owns.
    pub image: Option<std::path::PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Urgency {
    Low,
    Normal,
    Critical,
}

/// Take one out of the history, and tell its sender it was dismissed.
pub struct DismissNotificationRequest {
    pub id: u32,
}

/// Tell the sender the user chose one of its actions.
pub struct InvokeNotificationActionRequest {
    pub id: u32,
    pub key: String,
}

/// Forget every notification.
pub struct ClearNotificationsRequest;

/// The subscription a Provider's listing re-runs on and the Integrator
/// invalidates: written once here, as §6.2 asks of a family two roles share.
pub const NOTIFICATIONS_CHANGED: &str = "notifications.changed";
