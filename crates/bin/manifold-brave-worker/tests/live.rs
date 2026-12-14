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
use manifold_protocols::{SuggestRequest, WEB_SEARCH, WebSearch, WebSearchRequest};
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
    let started = Instant::now();
    let request = SourceRequest {
        kind: RequestKind(WEB_SEARCH.into()),
        payload: Box::new(WebSearchRequest {
            text: "Rust iterators".into(),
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
    assert_eq!(read(), WebSearch::Searching);
    events
        .recv_timeout(Duration::from_secs(5))
        .expect("worker announces result cards");
    let WebSearch::Found(pages) = read() else {
        panic!("web search did not settle");
    };
    assert!(!pages.is_empty());
    println!("{} pages in {:?}", pages.len(), started.elapsed());
}
