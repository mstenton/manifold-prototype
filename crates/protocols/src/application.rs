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
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WindowListRequest;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Window {
    /// Opaque to everyone but the Integrator that issued it.
    pub id: String,
    pub title: String,
    /// The application identity the window declares for itself.
    pub application: String,
    pub workspace: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FocusWindowRequest {
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CloseWindowRequest {
    pub id: String,
}
