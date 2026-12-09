//! Hyprland (§4, §5.1): its request socket, its JSON and its dispatch syntax.
//! Nothing outside this crate knows any of the three.

use std::{
    io::{ErrorKind, Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    time::Duration,
};

use manifold_integrator::Integrator;
use manifold_protocols::{CloseWindowRequest, FocusWindowRequest, Window, WindowListRequest};
use manifold_vocab::{
    InvocationRequest, Outcome, RaiseApplicationRequest, RequestKind, SourceRequest,
    SourceResponse, Unavailable,
};

/// The window list is read on the keystroke path (§1.2).
const TIMEOUT: Duration = Duration::from_millis(50);

pub struct HyprlandIntegrator {
    /// Absent when this session is not running under Hyprland.
    socket: Option<PathBuf>,
}

impl Default for HyprlandIntegrator {
    fn default() -> Self {
        let socket = std::env::var_os("XDG_RUNTIME_DIR")
            .zip(std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE"))
            .map(|(runtime, signature)| {
                PathBuf::from(runtime)
                    .join("hypr")
                    .join(signature)
                    .join(".socket.sock")
            });
        Self { socket }
    }
}

impl HyprlandIntegrator {
    fn request(&self, command: &str) -> Result<String, Unavailable> {
        let path = self.socket.as_ref().ok_or(Unavailable::NotRunning)?;
        let mut stream = UnixStream::connect(path).map_err(|_| Unavailable::NotRunning)?;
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
            "window-list",
            "window-focus",
            "window-close",
            "application-raise",
        ]
        .map(|kind| RequestKind(kind.into()))
        .to_vec()
    }

    fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        if request
            .payload
            .downcast_ref::<WindowListRequest>()
            .is_none()
        {
            return Err(Unavailable::Failed);
        }
        Ok(SourceResponse {
            payload: Box::new(windows(&self.request("j/clients")?)?),
        })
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
        } else {
            Err(Unavailable::Failed)
        }
    }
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
    fn only_hexadecimal_addresses_are_dispatched() {
        assert_eq!(address("0x55ab"), Ok("0x55ab"));
        for id in ["55ab", "0x", "0x1\" }) os.execute(\"x"] {
            assert!(address(id).is_err(), "{id}");
        }
    }

    #[test]
    fn outside_hyprland_the_reason_is_not_running() {
        let integrator = HyprlandIntegrator { socket: None };
        assert_eq!(
            integrator.request("j/clients"),
            Err(Unavailable::NotRunning)
        );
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
