//! Hyprland (§4, §5.1): its request socket, its JSON and its dispatch syntax.
//! Nothing outside this crate knows any of the three.

use std::{
    io::{ErrorKind, Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    time::Duration,
};

use manifold_integrator::Integrator;
use manifold_protocols::{
    CloseWindowRequest, FocusWindowRequest, FocusWorkspaceRequest, PlacedWindow, Window,
    WindowListRequest, Workspace, WorkspaceListRequest,
};
use manifold_vocab::{
    Area, Attachment, AttachmentRequest, InvocationRequest, Outcome, RaiseApplicationRequest,
    RequestKind, SourceRequest, SourceResponse, Unavailable,
};

/// The window list is read on the keystroke path (§1.2).
const TIMEOUT: Duration = Duration::from_millis(50);

#[derive(Default)]
pub struct HyprlandIntegrator {
    /// A socket fixed by whoever built this (a test). Normally absent, and the
    /// socket is found from the session's environment at each request: a daemon
    /// outlives the compositor it was started under, and the signature in the
    /// path changes with each one (§15).
    socket: Option<PathBuf>,
}

/// `$XDG_RUNTIME_DIR/hypr/<signature>/.socket.sock`, as this session sees it;
/// none when it is not running under Hyprland.
fn session_socket() -> Option<PathBuf> {
    let runtime = manifold_integrator::environment::var("XDG_RUNTIME_DIR")?;
    let signature = manifold_integrator::environment::var("HYPRLAND_INSTANCE_SIGNATURE")?;
    Some(
        PathBuf::from(runtime)
            .join("hypr")
            .join(signature)
            .join(".socket.sock"),
    )
}

impl HyprlandIntegrator {
    fn request(&self, command: &str) -> Result<String, Unavailable> {
        let path = self
            .socket
            .clone()
            .or_else(session_socket)
            .ok_or(Unavailable::NotRunning)?;
        let mut stream = UnixStream::connect(&path).map_err(|_| Unavailable::NotRunning)?;
        let reason = |error: std::io::Error| match error.kind() {
            ErrorKind::WouldBlock | ErrorKind::TimedOut => Unavailable::TimedOut,
            _ => Unavailable::Failed,
        };
        stream.set_read_timeout(Some(TIMEOUT)).map_err(reason)?;
        stream.set_write_timeout(Some(TIMEOUT)).map_err(reason)?;
        stream.write_all(command.as_bytes()).map_err(reason)?;
        let mut reply = String::new();
        stream.read_to_string(&mut reply).map_err(reason)?;
        Ok(reply)
    }

    fn focus(&self, id: &str) -> Result<Outcome, Unavailable> {
        let id = address(id)?;
        self.dispatch(
            &format!("hl.dsp.focus({{ window = \"address:{id}\" }})"),
            &format!("focuswindow address:{id}"),
        )
    }

    /// A Lua-configured Hyprland takes Lua dispatchers and an older one takes
    /// words, and each rejects the other's form, so try both.
    fn dispatch(&self, lua: &str, words: &str) -> Result<Outcome, Unavailable> {
        for command in [lua, words] {
            if self.request(&format!("/dispatch {command}"))?.trim() == "ok" {
                return Ok(Outcome::Succeeded);
            }
        }
        Err(Unavailable::Failed)
    }
}

impl Integrator for HyprlandIntegrator {
    fn serves(&self) -> Vec<RequestKind> {
        [
            "attachment",
            "window-list",
            "window-focus",
            "window-close",
            "application-raise",
            "workspace-list",
            "workspace-focus",
        ]
        .map(|kind| RequestKind(kind.into()))
        .to_vec()
    }

    fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        let payload: Box<dyn std::any::Any + Send + Sync> =
            if request.payload.is::<WindowListRequest>() {
                Box::new(windows(&self.request("j/clients")?)?)
            } else if request.payload.is::<WorkspaceListRequest>() {
                Box::new(workspaces(
                    &self.request("j/workspaces")?,
                    &self.request("j/monitors")?,
                    &self.request("j/clients")?,
                )?)
            } else if request.payload.is::<AttachmentRequest>() {
                Box::new(focused(
                    &self.request("j/activewindow")?,
                    &self.request("j/monitors")?,
                )?)
            } else {
                return Err(Unavailable::Failed);
            };
        Ok(SourceResponse { payload })
    }

    fn invoke(&self, request: &InvocationRequest) -> Result<Outcome, Unavailable> {
        if let Some(request) = request.payload.downcast_ref::<FocusWindowRequest>() {
            self.focus(&request.id)
        } else if let Some(request) = request.payload.downcast_ref::<RaiseApplicationRequest>() {
            let windows = windows(&self.request("j/clients")?)?;
            let window = recent(&windows, &request.applications).ok_or(Unavailable::NotRunning)?;
            self.focus(&window.id)
        } else if let Some(request) = request.payload.downcast_ref::<CloseWindowRequest>() {
            let id = address(&request.id)?;
            self.dispatch(
                &format!("hl.dsp.window.close({{ window = \"address:{id}\" }})"),
                &format!("closewindow address:{id}"),
            )
        } else if let Some(request) = request.payload.downcast_ref::<FocusWorkspaceRequest>() {
            let (lua, words) = workspace_dispatch(&request.id)?;
            self.dispatch(&lua, &words)
        } else {
            Err(Unavailable::Failed)
        }
    }
}

/// What crosses to the worker (§4.2): the two questions and three actions this
/// Integrator serves.
pub fn codecs() -> Vec<manifold_integrator_sandbox::Codec> {
    use manifold_integrator_sandbox::Codec;
    vec![
        Codec::new::<WindowListRequest, Vec<Window>>("window-list"),
        Codec::new::<AttachmentRequest, Option<Attachment>>("attachment"),
        Codec::invoke::<FocusWindowRequest>("window-focus"),
        Codec::invoke::<CloseWindowRequest>("window-close"),
        Codec::invoke::<RaiseApplicationRequest>("application-raise"),
        Codec::new::<WorkspaceListRequest, Vec<Workspace>>("workspace-list"),
        Codec::invoke::<FocusWorkspaceRequest>("workspace-focus"),
    ]
}

/// What the worker may touch (§15): the system to run from, and the compositor's
/// directory of sockets, to connect to and nothing else. No files are written.
/// `None` without a runtime directory: with nowhere to look, there is no
/// compositor to reach.
pub fn manifest() -> Option<manifold_integrator_sandbox::Manifest> {
    let runtime = std::path::PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?);
    ensure_socket_directory(&runtime);
    Some(manifest_in(runtime))
}

/// The confinement grants a directory, not a name: the rule is attached to what
/// is there when the worker confines itself, and a directory made later is not
/// covered. The daemon starts at login, which can be before the compositor, so
/// the directory is made here if it is missing. The compositor uses one that is
/// already there.
///
/// Failure is ignored: the worker then reaches no compositor, as it would have.
fn ensure_socket_directory(runtime: &std::path::Path) {
    use std::os::unix::fs::DirBuilderExt;
    let _ = std::fs::DirBuilder::new()
        .mode(0o700)
        .create(runtime.join("hypr"));
}

fn manifest_in(runtime: std::path::PathBuf) -> manifold_integrator_sandbox::Manifest {
    manifold_integrator_sandbox::Manifest {
        read: ["/usr", "/bin", "/lib", "/lib64", "/etc"]
            .map(std::path::PathBuf::from)
            .to_vec(),
        write: Vec::new(),
        connect: Vec::new(),
        socket_dirs: vec![runtime.join("hypr")],
        ..Default::default()
    }
}

/// The window with the keyboard, placed on its own monitor. An empty
/// workspace has none, which Hyprland says with an empty object.
fn focused(window: &str, monitors: &str) -> Result<Option<Attachment>, Unavailable> {
    let parse = |json: &str| {
        serde_json::from_str::<serde_json::Value>(json).map_err(|_| Unavailable::Failed)
    };
    let (window, monitors) = (parse(window)?, parse(monitors)?);
    let Some(id) = window["address"].as_str() else {
        return Ok(None);
    };
    let monitor = monitors
        .as_array()
        .and_then(|all| {
            all.iter()
                .find(|monitor| monitor["id"] == window["monitor"])
        })
        .ok_or(Unavailable::Failed)?;
    let number = |value: &serde_json::Value| {
        value
            .as_i64()
            .map(|number| number as i32)
            .ok_or(Unavailable::Failed)
    };
    // A monitor's size is in device pixels and unrotated, while window
    // positions are logical.
    let scale = monitor["scale"].as_f64().unwrap_or(1.0);
    let logical = |value| Ok((f64::from(number(value)?) / scale).round() as i32);
    let mut output = (logical(&monitor["width"])?, logical(&monitor["height"])?);
    if monitor["transform"].as_i64().unwrap_or(0) % 2 == 1 {
        output = (output.1, output.0);
    }
    Ok(Some(Attachment {
        window: id.to_string(),
        application: window["class"].as_str().unwrap_or_default().to_string(),
        area: Area {
            x: number(&window["at"][0])? - number(&monitor["x"])?,
            y: number(&window["at"][1])? - number(&monitor["y"])?,
            width: number(&window["size"][0])?,
            height: number(&window["size"][1])?,
        },
        output,
    }))
}

/// The workspaces in number order, then the named ones. Special workspaces are
/// overlays that are toggled, not places to go to, and are left out.
fn workspaces(
    workspaces: &str,
    monitors: &str,
    clients: &str,
) -> Result<Vec<Workspace>, Unavailable> {
    let parse = |json: &str| {
        serde_json::from_str::<Vec<serde_json::Value>>(json).map_err(|_| Unavailable::Failed)
    };
    let (all, monitors, placed) = (parse(workspaces)?, parse(monitors)?, parse(clients)?);
    let windows = windows(clients)?;
    let number = |value: &serde_json::Value| value.as_i64().unwrap_or_default() as i32;
    let mut listed: Vec<(i64, Workspace)> = all
        .iter()
        .filter_map(|workspace| {
            let id = workspace["id"].as_i64()?;
            let name = workspace["name"].as_str()?.to_string();
            if name.starts_with("special") {
                return None;
            }
            let monitor = monitors
                .iter()
                .find(|monitor| monitor["name"] == workspace["monitor"]);
            // A monitor's size is in device pixels and unrotated, while window
            // positions are logical.
            let (mut width, mut height, mut left, mut top) = (0, 0, 0, 0);
            if let Some(monitor) = monitor {
                let scale = monitor["scale"]
                    .as_f64()
                    .filter(|s| *s > 0.0)
                    .unwrap_or(1.0);
                let logical = |value| (f64::from(number(value)) / scale).round() as i32;
                (width, height) = (logical(&monitor["width"]), logical(&monitor["height"]));
                if number(&monitor["transform"]) % 2 == 1 {
                    (width, height) = (height, width);
                }
                (left, top) = (number(&monitor["x"]), number(&monitor["y"]));
            }
            let on_it = windows
                .iter()
                .filter_map(|window| {
                    let client = placed.iter().find(|c| {
                        c["address"].as_str() == Some(&window.id)
                            && c["workspace"]["id"].as_i64() == Some(id)
                    })?;
                    Some(PlacedWindow {
                        window: window.clone(),
                        x: number(&client["at"][0]) - left,
                        y: number(&client["at"][1]) - top,
                        width: number(&client["size"][0]),
                        height: number(&client["size"][1]),
                    })
                })
                .collect();
            // A named workspace has a negative id that changes between
            // sessions, so it is addressed by name.
            let handle = if id > 0 {
                id.to_string()
            } else {
                format!("name:{name}")
            };
            Some((
                id,
                Workspace {
                    id: handle,
                    shown: monitor.is_some_and(|m| m["activeWorkspace"]["id"].as_i64() == Some(id)),
                    monitor: workspace["monitor"]
                        .as_str()
                        .unwrap_or_default()
                        .to_string(),
                    name,
                    width,
                    height,
                    windows: on_it,
                },
            ))
        })
        .collect();
    listed.sort_by_key(|(id, _)| (*id <= 0, *id));
    Ok(listed.into_iter().map(|(_, workspace)| workspace).collect())
}

/// The two forms of "show this workspace". Only a number, or a name of letters,
/// digits, spaces, `-` and `_`, reaches a command string that Hyprland may
/// evaluate as Lua.
fn workspace_dispatch(id: &str) -> Result<(String, String), Unavailable> {
    let plain = |c: char| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_');
    let name = id.strip_prefix("name:").unwrap_or(id);
    if name.is_empty() || !name.chars().all(plain) {
        return Err(Unavailable::Failed);
    }
    Ok((
        format!("hl.dsp.focus({{ workspace = \"{id}\" }})"),
        format!("workspace {id}"),
    ))
}

/// The first of the listed applications' windows, in a list that is most
/// recently focused first.
fn recent<'a>(windows: &'a [Window], applications: &[String]) -> Option<&'a Window> {
    windows
        .iter()
        .find(|window| applications.contains(&window.application))
}

/// Only a hexadecimal address reaches a command string, which Hyprland may
/// evaluate as Lua.
fn address(id: &str) -> Result<&str, Unavailable> {
    id.strip_prefix("0x")
        .filter(|hex| !hex.is_empty() && hex.chars().all(|c| c.is_ascii_hexdigit()))
        .map(|_| id)
        .ok_or(Unavailable::Failed)
}

fn windows(json: &str) -> Result<Vec<Window>, Unavailable> {
    let clients: Vec<serde_json::Value> =
        serde_json::from_str(json).map_err(|_| Unavailable::Failed)?;
    let mut windows: Vec<(i64, Window)> = clients
        .iter()
        .filter(|client| client["mapped"].as_bool() != Some(false))
        .filter_map(|client| {
            let text = |value: &serde_json::Value| value.as_str().unwrap_or_default().to_string();
            Some((
                client["focusHistoryID"].as_i64().unwrap_or(i64::MAX),
                Window {
                    id: client["address"].as_str()?.to_string(),
                    title: text(&client["title"]),
                    application: text(&client["class"]),
                    workspace: text(&client["workspace"]["name"]),
                },
            ))
        })
        .collect();
    windows.sort_by_key(|(focused, _)| *focused);
    Ok(windows.into_iter().map(|(_, window)| window).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_socket_directory_is_there_to_be_granted_before_the_compositor_is() {
        let runtime = std::env::temp_dir().join(format!("manifold-hypr-{}", std::process::id()));
        std::fs::create_dir_all(&runtime).unwrap();
        ensure_socket_directory(&runtime);
        assert!(runtime.join("hypr").is_dir());
        // A second worker finds it there, and that is not a failure.
        ensure_socket_directory(&runtime);
        std::fs::remove_dir_all(&runtime).unwrap();
    }

    #[test]
    fn workspaces_are_listed_with_their_windows_placed_on_their_monitor() {
        let all = r#"[{"id":-1337,"name":"mail","monitor":"B"},
            {"id":2,"name":"2","monitor":"B"},
            {"id":-98,"name":"special:bar","monitor":"A"},
            {"id":1,"name":"1","monitor":"A"}]"#;
        let monitors = r#"[
            {"name":"A","width":3840,"height":2160,"scale":2.0,"x":0,"y":0,"activeWorkspace":{"id":1}},
            {"name":"B","width":1080,"height":1920,"scale":1.0,"x":1920,"y":0,"activeWorkspace":{"id":2}}]"#;
        let clients = r#"[{"address":"0x1","mapped":true,"title":"a","class":"A",
            "workspace":{"id":2,"name":"2"},"at":[1930,20],"size":[500,400],"focusHistoryID":0}]"#;
        let listed = workspaces(all, monitors, clients).unwrap();
        let names: Vec<_> = listed.iter().map(|w| w.name.as_str()).collect();
        assert_eq!(names, ["1", "2", "mail"]);
        assert_eq!((listed[0].width, listed[0].height), (1920, 1080));
        assert!(listed[0].shown && listed[1].shown && !listed[2].shown);
        let window = &listed[1].windows[0];
        assert_eq!((window.x, window.y, window.width), (10, 20, 500));
        assert_eq!(listed[2].id, "name:mail");
    }

    #[test]
    fn a_workspace_name_that_could_be_read_as_code_is_refused() {
        assert!(workspace_dispatch("3").is_ok());
        assert!(workspace_dispatch("name:mail").is_ok());
        assert!(workspace_dispatch("name:a\" }) os.exit() --").is_err());
        assert!(workspace_dispatch("name:").is_err());
    }

    #[test]
    fn mapped_clients_are_listed_most_recently_focused_first() {
        let json = r#"[
            {"address":"0x2","mapped":true,"title":"b","class":"B","workspace":{"name":"2"},"focusHistoryID":1},
            {"address":"0x3","mapped":false,"title":"gone","class":"C","focusHistoryID":2},
            {"address":"0x1","mapped":true,"title":"a","class":"A","workspace":{"name":"1"},"focusHistoryID":0}
        ]"#;
        let titles: Vec<_> = windows(json)
            .unwrap()
            .into_iter()
            .map(|window| window.title)
            .collect();
        assert_eq!(titles, ["a", "b"]);
    }

    #[test]
    fn the_most_recently_used_window_of_an_application_is_raised() {
        let window = |id: &str, application: &str| Window {
            id: id.to_string(),
            title: String::new(),
            application: application.to_string(),
            workspace: String::new(),
        };
        let open = [
            window("0x1", "term"),
            window("0x2", "web"),
            window("0x3", "web"),
        ];
        let wanted = ["other".to_string(), "web".to_string()];
        assert_eq!(recent(&open, &wanted).unwrap().id, "0x2");
        assert_eq!(recent(&open, &["none".to_string()]), None);
    }

    #[test]
    fn the_focused_window_is_placed_on_its_own_monitor() {
        let monitors = r#"[
            {"id":0,"x":0,"y":0,"width":1920,"height":1080,"scale":1.0,"transform":0},
            {"id":1,"x":1920,"y":0,"width":3840,"height":2160,"scale":2.0,"transform":1}
        ]"#;
        let window =
            r#"{"address":"0x1","class":"web","monitor":1,"at":[1940,30],"size":[800,600]}"#;
        let attached = focused(window, monitors).unwrap().unwrap();
        assert_eq!(
            attached.area,
            Area {
                x: 20,
                y: 30,
                width: 800,
                height: 600
            }
        );
        assert_eq!(attached.output, (1080, 1920));
        assert_eq!(focused("{}", monitors), Ok(None));
    }

    #[test]
    fn only_hexadecimal_addresses_are_dispatched() {
        assert_eq!(address("0x55ab"), Ok("0x55ab"));
        for id in ["55ab", "0x", "0x1\" }) os.execute(\"x"] {
            assert!(address(id).is_err(), "{id}");
        }
    }

    #[test]
    fn outside_hyprland_the_reason_is_not_running() {
        // A session whose environment names no compositor, whatever this
        // process was started under.
        manifold_integrator::environment::set(Some(Vec::new()));
        let asked = HyprlandIntegrator::default().request("j/clients");
        manifold_integrator::environment::set(None);
        assert_eq!(asked, Err(Unavailable::NotRunning));
    }

    /// Read-only. Run by hand inside a Hyprland session.
    #[test]
    #[ignore = "needs a live Hyprland session"]
    fn live_window_list_is_readable() {
        let integrator = HyprlandIntegrator::default();
        let windows = windows(&integrator.request("j/clients").unwrap()).unwrap();
        assert!(!windows.is_empty());
    }
}
