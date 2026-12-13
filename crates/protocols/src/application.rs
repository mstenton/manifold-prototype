use std::path::PathBuf;

/// Start the application a desktop entry describes.
pub struct LaunchApplicationRequest {
    pub entry: PathBuf,
    /// One of the entry's own actions, by its id; none starts it plainly.
    pub action: Option<String>,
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

/// Read the workspaces and what is on each. The answer is a `Vec<Workspace>`,
/// in the window system's numbering.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WorkspaceListRequest;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Workspace {
    /// Opaque to everyone but the Integrator that issued it.
    pub id: String,
    pub name: String,
    pub monitor: String,
    /// Whether a monitor is showing it now.
    pub shown: bool,
    /// The size of its monitor, in the units its windows are placed in.
    pub width: i32,
    pub height: i32,
    /// Most recently focused first.
    pub windows: Vec<PlacedWindow>,
}

/// A window and where it sits on its monitor.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PlacedWindow {
    pub window: Window,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Show a workspace.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FocusWorkspaceRequest {
    pub id: String,
}
