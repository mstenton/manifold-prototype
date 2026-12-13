//! Workspaces and the windows on them are related both ways (§13.3), and the
//! relation is read again each time: what is on a workspace changes.

use std::sync::{Arc, Mutex};

use manifold_adapter_workspace::WorkspaceAdapter;
use manifold_core::{Core, Intent};
use manifold_desktop_entry::Icons;
use manifold_integrator::Integrator;
use manifold_protocols::{PlacedWindow, Window, Workspace, WorkspaceListRequest};
use manifold_provider_applications::{ApplicationsProvider, WorkspacesProvider};
use manifold_vocab::{
    InvocationRequest, Outcome, RequestKind, SourceRequest, SourceResponse, Unavailable,
};

/// One workspace, holding a window for each title.
struct Desk(Arc<Mutex<Vec<&'static str>>>);

fn window(index: usize, title: &str) -> Window {
    Window {
        id: format!("0x{index}"),
        title: title.to_string(),
        application: "editor".to_string(),
        workspace: "1".to_string(),
    }
}

impl Integrator for Desk {
    fn serves(&self) -> Vec<RequestKind> {
        vec![RequestKind("workspace-list".to_string())]
    }

    fn invoke(&self, _: &InvocationRequest) -> Result<Outcome, Unavailable> {
        Err(Unavailable::NotApplicable)
    }

    fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        assert!(request.payload.is::<WorkspaceListRequest>());
        let windows = self.0.lock().unwrap();
        Ok(SourceResponse {
            payload: Box::new(vec![Workspace {
                id: "1".to_string(),
                name: "1".to_string(),
                monitor: "DP-1".to_string(),
                shown: true,
                width: 1920,
                height: 1080,
                windows: windows
                    .iter()
                    .enumerate()
                    .map(|(index, title)| PlacedWindow {
                        window: window(index, title),
                        x: 0,
                        y: 0,
                        width: 960,
                        height: 1080,
                    })
                    .collect(),
            }]),
        })
    }
}

fn primaries(core: &mut Core) -> Vec<String> {
    core.render()
        .cards
        .iter()
        .map(|card| card.spec.primary.clone())
        .collect()
}

#[test]
fn a_workspace_and_its_windows_are_related_both_ways_and_read_afresh() {
    let titles = Arc::new(Mutex::new(vec!["First"]));
    let applications =
        ApplicationsProvider::new(Vec::new(), Icons::new(Vec::new(), None, Vec::new()));
    let mut core = Core::new(
        vec![Box::new(WorkspacesProvider::new(applications))],
        vec![Box::new(WorkspaceAdapter)],
        vec![Box::new(Desk(Arc::clone(&titles)))],
    )
    .unwrap();
    core.begin("@workspaces");
    assert_eq!(primaries(&mut core), ["Workspace 1"]);

    core.handle_intent(Intent::ShowActions);
    let opened = primaries(&mut core);
    assert!(opened.contains(&"Switch to".to_string()), "{opened:?}");
    assert!(opened.contains(&"First · editor".to_string()), "{opened:?}");
    let panel = core.render().panel.expect("a panel").spec.clone();
    let arrangement = panel.visual.expect("a picture").arrangement.expect("tiles");
    assert_eq!(arrangement.tiles.len(), 1);

    core.handle_intent(Intent::Back);
    titles.lock().unwrap().push("Second");
    core.handle_intent(Intent::ShowActions);
    let reopened = primaries(&mut core);
    assert!(
        reopened.contains(&"Second · editor".to_string()),
        "{reopened:?}"
    );

    // From a window, back to where it is.
    let at = reopened.iter().position(|p| p == "First · editor").unwrap();
    for _ in 0..at {
        core.handle_intent(Intent::CursorDown);
    }
    core.handle_intent(Intent::ShowActions);
    let window = primaries(&mut core);
    assert!(window.contains(&"Workspace 1".to_string()), "{window:?}");
}
