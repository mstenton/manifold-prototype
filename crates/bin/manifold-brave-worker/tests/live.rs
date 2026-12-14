//! The real worker, confined, reaching the real site through its proxy. Needs
//! the network and a credential file, so it is not run by default:
//! `MANIFOLD_BRAVE_KEY_FILE=... cargo test -p manifold-brave-worker -- --ignored --nocapture`.

use std::{
    process::Command,
    sync::mpsc,
    time::{Duration, Instant},
};

use manifold_integrator::Integrator;
use manifold_integrator_brave::{allowed, codecs};
use manifold_integrator_sandbox::{CREDENTIAL_FILE_VARIABLE, PROXY_VARIABLE, Proxy, Remote};
use manifold_protocols::{
    SuggestRequest, WEB_SEARCH, WebSearch, WebSearchMode, WebSearchRequest, youtube_media,
};
use manifold_vocab::{
    Lease, LeaseElement, RequestKind, SectionId, SourceRequest, SubscriptionName,
};

#[test]
#[ignore = "needs the network and a Brave key file"]
fn suggestions_and_submitted_results_arrive_through_the_proxy() {
    let credential =
        std::env::var_os("MANIFOLD_BRAVE_KEY_FILE").expect("set MANIFOLD_BRAVE_KEY_FILE");
    let proxy = Proxy::start(allowed()).unwrap();
    let port = proxy.port();
    let remote = Remote::start(
        move || {
            let mut command = Command::new(env!("CARGO_BIN_EXE_manifold-brave-worker"));
            command.env_clear().env("PATH", "/usr/bin:/bin");
            command.env(PROXY_VARIABLE, port.to_string());
            command.env(CREDENTIAL_FILE_VARIABLE, &credential);
            command
        },
        codecs(),
    )
    .expect("the worker confines itself and starts");
    let (sender, events) = mpsc::channel();
    remote.set_event_sender(sender);
    remote.grant_lease(&Lease {
        element: LeaseElement::Section(SectionId("suggestions".into())),
        subscription: SubscriptionName("search-suggestions".into()),
    });
    {
        let text = "rust lang";
        let started = Instant::now();
        let request = SourceRequest {
            kind: RequestKind("search-suggest".into()),
            payload: Box::new(SuggestRequest { text: text.into() }),
        };
        let read = || {
            *remote
                .source(&request)
                .unwrap()
                .payload
                .downcast::<Vec<String>>()
                .unwrap()
        };
        assert!(read().is_empty(), "the initial lookup returns immediately");
        let immediate = started.elapsed();
        events
            .recv_timeout(Duration::from_secs(5))
            .expect("worker announces suggestions");
        let found = read();
        assert!(!found.is_empty());
        println!(
            "{} suggestions in {:?}; first response {immediate:?}",
            found.len(),
            started.elapsed()
        );
    }
    remote.grant_lease(&Lease {
        element: LeaseElement::Section(SectionId("results".into())),
        subscription: SubscriptionName(WEB_SEARCH.into()),
    });
    for (mode, text) in [
        (WebSearchMode::Web, "site:github.com rust lang"),
        (WebSearchMode::Videos, "Rust iterators"),
        (WebSearchMode::YouTube, "Rust iterators"),
        (WebSearchMode::Images, "Rust Ferris mascot"),
    ] {
        let started = Instant::now();
        let request = SourceRequest {
            kind: RequestKind(WEB_SEARCH.into()),
            payload: Box::new(WebSearchRequest {
                text: text.into(),
                mode,
            }),
        };
        let read = || {
            *remote
                .source(&request)
                .unwrap()
                .payload
                .downcast::<WebSearch>()
                .unwrap()
        };
        let pages = loop {
            match read() {
                WebSearch::Searching => {
                    events
                        .recv_timeout(Duration::from_secs(5))
                        .expect("worker announces result cards");
                }
                WebSearch::Found(pages) => break pages,
            }
        };
        assert!(!pages.is_empty(), "{mode:?}");
        if mode == WebSearchMode::YouTube {
            assert!(pages.iter().all(|page| youtube_media(&page.url)));
        }
        let pictures: Vec<_> = pages
            .iter()
            .filter_map(|page| page.thumbnail.as_ref())
            .collect();
        let icons: Vec<_> = pages
            .iter()
            .filter_map(|page| page.favicon.as_ref())
            .collect();
        assert!(
            !pictures.is_empty() && !icons.is_empty(),
            "{mode:?} art declarations"
        );
        println!(
            "{} {mode:?} results in {:?}",
            pages.len(),
            started.elapsed()
        );
        while !pictures.iter().any(|path| path.is_file())
            || !icons.iter().any(|path| path.is_file())
        {
            events
                .recv_timeout(Duration::from_secs(5))
                .expect("worker installs local picture and favicon");
        }
    }
}
