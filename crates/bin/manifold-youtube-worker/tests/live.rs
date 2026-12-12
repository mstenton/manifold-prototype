//! The real worker, confined, reaching the real site through its proxy. These
//! need the network, so they are not run by default:
//! `cargo test -p manifold-youtube-worker -- --ignored`.

use std::{process::Command, time::Duration};

use manifold_integrator::Integrator;
use manifold_integrator_sandbox::{PROXY_VARIABLE, Proxy, Remote};
use manifold_integrator_youtube::{allowed, codecs};
use manifold_protocols::{VideoSearch, VideoSearchRequest};
use manifold_vocab::{RequestKind, SourceRequest};

fn remote() -> Remote {
    let proxy = Proxy::start(allowed()).unwrap();
    let port = proxy.port();
    Remote::start(
        move || {
            let mut command = Command::new(env!("CARGO_BIN_EXE_manifold-youtube-worker"));
            command.env_clear().env("PATH", "/usr/bin:/bin");
            command.env("XDG_RUNTIME_DIR", std::env::temp_dir());
            command.env(PROXY_VARIABLE, port.to_string());
            command
        },
        codecs(),
    )
    .expect("the worker confines itself and starts")
}

fn search(remote: &Remote, text: &str) -> VideoSearch {
    let ask = || {
        remote.source(&SourceRequest {
            kind: RequestKind("video-search".into()),
            payload: Box::new(VideoSearchRequest { text: text.into() }),
        })
    };
    for _ in 0..40 {
        let answer = ask().expect("answered");
        let found = *answer.payload.downcast::<VideoSearch>().unwrap();
        if found != VideoSearch::Searching {
            return found;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    panic!("a search did not finish");
}

#[test]
#[ignore = "needs the network"]
fn a_search_finds_videos_through_the_proxy() {
    let remote = remote();
    let VideoSearch::Found(videos) = search(&remote, "pipes screensaver") else {
        unreachable!()
    };
    println!("found {}", videos.len());
    assert!(!videos.is_empty());
}

#[test]
#[ignore = "needs the network"]
fn the_fallback_program_also_works_confined() {
    // A query the page has nothing for, so `yt-dlp` is asked; it must run (it is
    // Python, reading its libraries, writing nothing, using the proxy) and say
    // there is nothing, not fail.
    let remote = remote();
    let VideoSearch::Found(videos) = search(&remote, "zqxjkvvw qwpzxk 99182736") else {
        unreachable!()
    };
    println!("found {}", videos.len());
}
