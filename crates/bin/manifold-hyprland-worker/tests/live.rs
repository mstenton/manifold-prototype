//! The real worker, confined, reaching the running compositor. Needs a Hyprland
//! session, so it is not run by default:
//! `cargo test -p manifold-hyprland-worker -- --ignored`. It only reads.

use std::process::Command;

use manifold_integrator::Integrator;
use manifold_integrator_hyprland::codecs;
use manifold_integrator_sandbox::Remote;
use manifold_protocols::{Window, WindowListRequest};
use manifold_vocab::{RequestKind, SourceRequest};

#[test]
#[ignore = "needs a Hyprland session"]
fn the_window_list_is_read_through_a_confined_worker() {
    manifold_integrator::environment::set(Some(std::env::vars_os().collect()));
    let remote = Remote::start(
        || {
            let mut command = Command::new(env!("CARGO_BIN_EXE_manifold-hyprland-worker"));
            command.env_clear();
            for name in ["XDG_RUNTIME_DIR", "PATH"] {
                if let Some(value) = std::env::var_os(name) {
                    command.env(name, value);
                }
            }
            command
        },
        codecs(),
    )
    .expect("the worker confines itself and starts")
    .forwarding_the_session_environment();
    let answer = remote
        .source(&SourceRequest {
            kind: RequestKind("window-list".into()),
            payload: Box::new(WindowListRequest),
        })
        .expect("the compositor answers");
    let windows = *answer.payload.downcast::<Vec<Window>>().unwrap();
    println!("{} windows", windows.len());
    assert!(!windows.is_empty());
}
