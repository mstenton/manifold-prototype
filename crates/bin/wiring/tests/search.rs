//! The search scopes through Core, with suggestions arriving late. Reaches
//! the network only in the test marked as doing so.

use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use manifold_adapter_clipping::ClippingAdapter;
use manifold_adapter_web::UrlAdapter;
use manifold_core::{Core, Intent};
use manifold_integrator::Integrator;
use manifold_integrator_duckduckgo::DuckDuckGoIntegrator;
use manifold_protocols::{
    Clipping, ClippingContent, OpenUrlRequest, SearchClippingRequest, VideoSearch, search_url,
};
use manifold_provider::{Provider, SearchResult, SourceAccess};
use manifold_provider_clipboard::ClipboardProvider;
use manifold_provider_web::SearchProvider;
use manifold_vocab::{
    InvocationRequest, Item, ItemId, ModifierId, Outcome, PresentationHints, RequestKind,
    SourceRequest, SourceResponse, SubscriptionName, Unavailable,
};

const RESULTS: &str = "https://search.example/?q={query}";

#[derive(Default)]
struct Calls {
    sources: Vec<String>,
    opened: Vec<String>,
}

struct WebServices(Arc<Mutex<Calls>>);

impl Integrator for WebServices {
    fn serves(&self) -> Vec<RequestKind> {
        [
            "url-open",
            "search-suggest",
            "video-search",
            "clipping-list",
            "clipping-search",
        ]
        .into_iter()
        .map(|kind| RequestKind(kind.into()))
        .collect()
    }

    fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        let mut calls = self.0.lock().unwrap();
        calls.sources.push(request.kind.0.clone());
        let payload: Box<dyn std::any::Any + Send + Sync> = match request.kind.0.as_str() {
            "search-suggest" => Box::new(Vec::<String>::new()),
            "video-search" => Box::new(VideoSearch::Found(Vec::new())),
            "clipping-list" => Box::new(vec![Clipping {
                id: "1".into(),
                preview: "Rust error…".into(),
                content: ClippingContent::Text,
                picture: None,
            }]),
            _ => return Err(Unavailable::NotApplicable),
        };
        Ok(SourceResponse { payload })
    }

    fn subscriptions(&self) -> Vec<SubscriptionName> {
        ["search-suggestions", "video-search", "video-thumbnail"]
            .into_iter()
            .map(|name| SubscriptionName(name.into()))
            .collect()
    }

    fn invoke(&self, request: &InvocationRequest) -> Result<Outcome, Unavailable> {
        if let Some(open) = request.payload.downcast_ref::<OpenUrlRequest>() {
            self.0.lock().unwrap().opened.push(open.url.clone());
            return Ok(Outcome::Succeeded);
        }
        if let Some(search) = request.payload.downcast_ref::<SearchClippingRequest>() {
            assert_eq!(search.id, "1");
            return Ok(Outcome::OpenUrl(search_url(
                &search.template,
                "Rust error & full details",
            )));
        }
        Err(Unavailable::NotApplicable)
    }
}

struct Local;

impl Provider for Local {
    fn search(&self, query: &str, _: &[ModifierId], _: &dyn SourceAccess) -> SearchResult {
        SearchResult {
            items: vec![Item {
                identity: ItemId::from_str("local"),
                kind: "Local".into(),
                facets: Default::default(),
                attributes: Default::default(),
                provenance: "local".into(),
                presentation_hints: PresentationHints {
                    primary: query.into(),
                    ..Default::default()
                },
            }],
            reason: None,
        }
    }
}

fn search_core(calls: &Arc<Mutex<Calls>>, video_results: Option<&'static str>) -> Core {
    Core::new(
        vec![
            Box::new(Local),
            Box::new(SearchProvider::new(RESULTS.into(), true, video_results)),
        ],
        vec![Box::new(UrlAdapter)],
        vec![Box::new(WebServices(Arc::clone(calls)))],
    )
    .unwrap()
}

#[test]
fn the_global_offer_opens_the_encoded_query_once_with_no_search_traffic() {
    let calls = Arc::new(Mutex::new(Calls::default()));
    let mut core = search_core(&calls, None);
    let query = "borrow & café";
    let frame = core.set_buffer(query);
    let labels: Vec<_> = frame
        .cards
        .iter()
        .map(|card| card.spec.primary.as_str())
        .collect();
    assert_eq!(labels, [query, "Search the web for borrow & café"]);
    assert!(frame.cards[0].cursor);
    assert!(calls.lock().unwrap().sources.is_empty());
    core.handle_intent(Intent::CursorDown);
    core.handle_intent(Intent::Activate);
    let calls = calls.lock().unwrap();
    assert_eq!(
        calls.opened,
        ["https://search.example/?q=borrow%20%26%20caf%C3%A9"]
    );
    assert!(calls.sources.is_empty());
}

#[test]
fn explicit_sources_never_send_a_query_to_the_other_service() {
    let calls = Arc::new(Mutex::new(Calls::default()));
    let mut core = search_core(&calls, Some("https://video.example/?q={query}"));
    core.begin("@web");
    core.set_buffer("rust");
    assert_eq!(calls.lock().unwrap().sources, ["search-suggest"]);

    core.reset_session();
    calls.lock().unwrap().sources.clear();
    core.begin("@web #youtube");
    core.set_buffer("rust");
    assert_eq!(calls.lock().unwrap().sources, ["video-search"]);
}

#[test]
fn a_disabled_video_source_does_not_fall_through_to_suggestions() {
    let calls = Arc::new(Mutex::new(Calls::default()));
    let mut core = search_core(&calls, None);
    core.begin("@web #youtube");
    let frame = core.set_buffer("rust");
    assert!(frame.cards.is_empty());
    assert!(
        frame
            .sections
            .iter()
            .any(|section| section.unavailable == Some(Unavailable::Disabled))
    );
    assert!(calls.lock().unwrap().sources.is_empty());
}

#[test]
fn searching_a_clipping_opens_the_address_produced_from_its_full_text() {
    let calls = Arc::new(Mutex::new(Calls::default()));
    let mut core = Core::new(
        vec![Box::new(ClipboardProvider)],
        vec![Box::new(ClippingAdapter::new(Some(RESULTS)))],
        vec![Box::new(WebServices(Arc::clone(&calls)))],
    )
    .unwrap();
    core.begin("@clipboard");
    core.render();
    core.handle_intent(Intent::ShowActions);
    let frame = core.set_buffer("Search the web");
    assert!(
        frame
            .cards
            .iter()
            .any(|card| card.cursor && card.spec.primary == "Search the web")
    );
    assert!(calls.lock().unwrap().opened.is_empty());
    core.handle_intent(Intent::Activate);
    assert_eq!(
        calls.lock().unwrap().opened,
        ["https://search.example/?q=Rust%20error%20%26%20full%20details"],
    );
}

/// Needs the network, so it is run by hand:
/// `cargo test -p manifold-wiring --test search -- --ignored --nocapture`
#[test]
#[ignore = "asks DuckDuckGo"]
fn suggestions_arrive_under_the_typed_card_without_blocking_a_keystroke() {
    let mut core = Core::new(
        vec![Box::new(SearchProvider::new(
            "https://duckduckgo.com/?q={query}".into(),
            true,
            None,
        ))],
        Vec::new(),
        vec![Box::new(DuckDuckGoIntegrator::default())],
    )
    .expect("roles register");
    let events = core.take_event_receiver().expect("one receiver");

    let mut slowest = Duration::ZERO;
    for character in "rust borrow".chars() {
        let started = Instant::now();
        core.handle_intent(Intent::Insert(character));
        let _ = core.render();
        slowest = slowest.max(started.elapsed());
    }
    let typed = Instant::now();
    let event = events
        .recv_timeout(Duration::from_secs(5))
        .expect("suggestions are announced");
    assert!(core.handle_event(event), "the lease is held");
    std::thread::sleep(Duration::from_millis(120));
    let presentation = core.render();

    println!(
        "slowest keystroke {slowest:?}; {} cards {:?} after typing",
        presentation.cards.len(),
        typed.elapsed()
    );
    assert!(presentation.cards.len() > 1);
    assert!(presentation.cards[0].cursor, "the Cursor stays put");
}
