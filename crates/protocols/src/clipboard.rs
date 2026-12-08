/// Read what was copied, newest first. The answer is a `Vec<Clipping>`.
pub struct ClippingListRequest;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clipping {
    /// Opaque to everyone but the Integrator that issued it.
    pub id: String,
    /// One line standing for the content, possibly cut short.
    pub preview: String,
    pub content: ClippingContent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClippingContent {
    Text,
    /// Anything else, an image usually. It can be restored but not typed.
    Binary,
}

/// Put a kept entry back on the clipboard, whole.
pub struct RestoreClippingRequest {
    pub id: String,
}

/// Type a kept text entry, whole, as `InsertTextRequest` does.
pub struct InsertClippingRequest {
    pub id: String,
}

pub struct DeleteClippingRequest {
    pub id: String,
}
