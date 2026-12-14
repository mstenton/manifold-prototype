//! Search routing through Core without a network connection.

use std::sync::{Arc, Mutex};

use manifold_adapter_clipping::ClippingAdapter;
use manifold_adapter_container::ContainerAdapter;
use manifold_adapter_web::UrlAdapter;
use manifold_core::{Core, Intent};
use manifold_integrator::Integrator;
use manifold_integrator_mpv::MpvIntegrator;
use manifold_protocols::{
    Clipping, ClippingContent, OpenUrlRequest, SearchClippingRequest, WEB_SEARCH, WebResult,
    WebSearch, WebSearchMode, WebSearchRequest, search_url,
};
use manifold_provider::{Provider, SearchResult, SourceAccess};
use manifold_provider_clipboard::ClipboardProvider;
use manifold_provider_web::SearchProvider;
use manifold_vocab::{
    IntegratorEvent, InvocationRequest, Item, ItemId, Lease, LeaseElement, ModifierId, Outcome,
    PresentationHints, RequestKind, SourceRequest, SourceResponse, SubscriptionName, Unavailable,
};

const RESULTS: &str = "https://search.example/?q={query}";

#[derive(Default)]
struct Calls {
    sources: Vec<String>,
    opened: Vec<String>,
    web_queries: Vec<WebSearchRequest>,
    pages_ready: bool,
}

struct WebServices(Arc<Mutex<Calls>>);

impl Integrator for WebServices {
    fn serves(&self) -> Vec<RequestKind> {
        [
            "url-open",
            "search-suggest",
            "clipping-list",
            "clipping-search",
            WEB_SEARCH,
        ]
        .into_iter()
        .map(|kind| RequestKind(kind.into()))
        .collect()
    }

    fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        let mut calls = self.0.lock().unwrap();
        calls.sources.push(request.kind.0.clone());
        let payload: Box<dyn std::any::Any + Send + Sync> = match request.kind.0.as_str() {
            "search-suggest" => Box::new(vec!["rust async".to_string()]),
            WEB_SEARCH => {
                let query = request.payload.downcast_ref::<WebSearchRequest>().unwrap();
                calls.web_queries.push(query.clone());
                Box::new(if calls.pages_ready {
                    WebSearch::Found(vec![
                        WebResult {
                            title: "Rust iterators".into(),
                            url: "https://example.org/iterators".into(),
                            snippet: "An iterator guide with examples of combining adapters, consuming iterators, and borrowing instead of taking ownership of their elements.".into(),
                            site: Some("example.org".into()),
                            thumbnail: Some("/art/preview".into()),
                            favicon: Some("/art/favicon".into()),
                            ..WebResult::default()
                        },
                        WebResult {
                            title: "Rust error handling".into(),
                            url: "https://example.org/errors".into(),
                            ..WebResult::default()
                        },
                        WebResult {
                            title: "Ferris Live".into(),
                            url: "https://youtu.be/ferris".into(),
                            ..WebResult::default()
                        },
                    ])
                } else {
                    WebSearch::Searching
                })
            }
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
        ["search-suggestions", WEB_SEARCH]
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
            Box::new(
                SearchProvider::new(RESULTS.into(), true, video_results).with_inline_results(true),
            ),
        ],
        vec![Box::new(UrlAdapter), Box::new(ContainerAdapter)],
        vec![
            Box::new(WebServices(Arc::clone(calls))),
            Box::new(MpvIntegrator::default()),
        ],
    )
    .unwrap()
}

#[test]
fn an_ordinary_web_result_for_youtube_gets_the_normal_url_play_action() {
    let calls = Arc::new(Mutex::new(Calls {
        pages_ready: true,
        ..Calls::default()
    }));
    let mut core = search_core(&calls, None);
    core.begin("@web");
    core.set_buffer("rust");
    core.handle_intent(Intent::Activate);
    core.set_buffer("Ferris Live");
    core.handle_intent(Intent::CursorDown);
    core.handle_intent(Intent::ShowActions);
    let frame = core.render();
    for label in ["Play", "Open", "Copy URL"] {
        assert!(
            frame.cards.iter().any(|card| card.spec.primary == label),
            "{label}"
        );
    }
}

#[test]
fn enter_submits_the_query_then_results_can_be_filtered_and_opened() {
    let calls = Arc::new(Mutex::new(Calls::default()));
    let mut core = search_core(&calls, None);
    core.begin("@web");
    core.set_buffer("rust");
    assert!(calls.lock().unwrap().web_queries.is_empty());

    core.handle_intent(Intent::Activate);
    let frame = core.render();
    assert_eq!(frame.entry.busy, Some("searching Brave…"));
    assert!(
        frame
            .cards
            .iter()
            .any(|card| card.spec.primary == "Open results in browser")
    );
    let query = WebSearchRequest {
        text: "rust".into(),
        mode: WebSearchMode::Web,
    };
    assert_eq!(
        calls.lock().unwrap().web_queries.as_slice(),
        std::slice::from_ref(&query)
    );

    calls.lock().unwrap().pages_ready = true;
    assert!(core.handle_event(IntegratorEvent::Invalidate(Lease {
        element: LeaseElement::SelectionView,
        subscription: SubscriptionName(WEB_SEARCH.into()),
    })));
    std::thread::sleep(
        core.next_live_rerun()
            .unwrap()
            .saturating_duration_since(std::time::Instant::now()),
    );
    let frame = core.render();
    assert_eq!(frame.entry.busy, None);
    let result = frame
        .cards
        .iter()
        .find(|card| card.spec.primary == "Rust iterators")
        .unwrap();
    assert_eq!(result.spec.supporting.len(), 3);
    assert_eq!(
        result
            .spec
            .visual
            .as_ref()
            .unwrap()
            .badge
            .as_ref()
            .unwrap()
            .image,
        std::path::Path::new("/art/favicon")
    );
    let frame = core.set_buffer("iterators");
    assert!(
        !frame
            .cards
            .iter()
            .any(|card| card.spec.primary == "Rust error handling")
    );
    assert_eq!(calls.lock().unwrap().web_queries, [query.clone(), query]);
    core.handle_intent(Intent::CursorDown);
    core.handle_intent(Intent::Activate);
    assert_eq!(
        calls.lock().unwrap().opened,
        ["https://example.org/iterators"]
    );
}

#[test]
fn leaving_an_outstanding_web_search_restores_the_query_without_its_wait_note() {
    let calls = Arc::new(Mutex::new(Calls::default()));
    let mut core = search_core(&calls, None);
    core.begin("@web");
    core.set_buffer("rust");
    core.handle_intent(Intent::Activate);
    assert_eq!(core.render().entry.busy, Some("searching Brave…"));
    core.handle_intent(Intent::Back);
    let frame = core.render();
    assert_eq!(frame.entry.tail, "rust");
    assert_eq!(frame.entry.busy, None);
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
fn modes_share_autosuggest_but_submit_to_the_selected_vertical() {
    for (modifier, mode, label) in [
        ("#videos", WebSearchMode::Videos, "Search videos for rust"),
        ("#images", WebSearchMode::Images, "Search images for rust"),
        (
            "#youtube",
            WebSearchMode::YouTube,
            "Search YouTube for rust",
        ),
    ] {
        let calls = Arc::new(Mutex::new(Calls::default()));
        let mut core = search_core(&calls, Some("https://video.example/?q={query}"));
        core.begin(&format!("@web {modifier}"));
        let frame = core.set_buffer("rust");
        assert!(
            frame
                .cards
                .iter()
                .any(|card| card.cursor && card.spec.primary == label)
        );
        assert!(
            frame
                .cards
                .iter()
                .any(|card| card.spec.primary == "rust async")
        );
        assert_eq!(calls.lock().unwrap().sources, ["search-suggest"]);
        core.handle_intent(Intent::CursorDown);
        core.handle_intent(Intent::Activate);
        core.render();
        assert_eq!(
            calls.lock().unwrap().web_queries,
            [WebSearchRequest {
                text: "rust async".into(),
                mode
            }]
        );
    }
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
