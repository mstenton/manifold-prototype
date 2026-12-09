use std::path::PathBuf;

/// Start the application a desktop entry describes.
pub struct LaunchApplicationRequest {
    pub entry: PathBuf,
}

/// Open a terminal with its shell in a directory.
pub struct OpenTerminalRequest {
    pub directory: PathBuf,
}

/// Read the open windows, most recently focused first. The answer is a
/// `Vec<Window>`.
pub struct WindowListRequest;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Window {
    /// Opaque to everyone but the Integrator that issued it.
    pub id: String,
    pub title: String,
    /// The application identity the window declares for itself.
    pub application: String,
    pub workspace: String,
}

pub struct FocusWindowRequest {
    pub id: String,
}

pub struct CloseWindowRequest {
    pub id: String,
}
