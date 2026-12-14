/// Read what was copied, newest first. The answer is a `Vec<Clipping>`.
pub struct ClippingListRequest;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clipping {
    /// Opaque to everyone but the Integrator that issued it.
    pub id: String,
    /// One line standing for the content, possibly cut short.
    pub preview: String,
    pub content: ClippingContent,
    /// A picture's own bytes as a file, for the newest few pictures only: the
    /// Integrator holds them privately and removes them with the entry.
    pub picture: Option<std::path::PathBuf>,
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

/// Use a kept text entry, whole, to produce a search address (§11).
pub struct SearchClippingRequest {
    pub id: String,
    pub template: String,
}

pub struct DeleteClippingRequest {
    pub id: String,
}
