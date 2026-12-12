//! The real worker, confined, reaching the real site through its proxy. Needs
//! the network, so it is not run by default:
//! `cargo test -p manifold-duckduckgo-worker -- --ignored`.

use std::{process::Command, time::Duration};

use manifold_integrator::Integrator;
use manifold_integrator_duckduckgo::{allowed, codecs};
use manifold_integrator_sandbox::{PROXY_VARIABLE, Proxy, Remote};
use manifold_protocols::SuggestRequest;
use manifold_vocab::{RequestKind, SourceRequest};

#[test]
#[ignore = "needs the network"]
fn suggestions_arrive_through_the_proxy() {
    let proxy = Proxy::start(allowed()).unwrap();
    let port = proxy.port();
    let remote = Remote::start(
        move || {
            let mut command = Command::new(env!("CARGO_BIN_EXE_manifold-duckduckgo-worker"));
            command.env_clear().env("PATH", "/usr/bin:/bin");
            command.env(PROXY_VARIABLE, port.to_string());
            command
        },
        codecs(),
    )
    .expect("the worker confines itself and starts");
    for _ in 0..20 {
        let answer = remote
            .source(&SourceRequest {
                kind: RequestKind("search-suggest".into()),
                payload: Box::new(SuggestRequest {
                    text: "rust lang".into(),
                }),
            })
            .unwrap();
        let found = *answer.payload.downcast::<Vec<String>>().unwrap();
        if !found.is_empty() {
            println!("{} suggestions", found.len());
            return;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    panic!("no suggestions");
}
