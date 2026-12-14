//! What a link affords, through Core with the real roles. Nothing is invoked,
//! so no browser or player is started.

use manifold_adapter::Adapter;
use manifold_adapter_clipping::ClippingAdapter;
use manifold_adapter_web::{TabAdapter, UrlAdapter};
use manifold_core::{Core, Intent};
use manifold_integrator::Integrator;
use manifold_integrator_mpv::MpvIntegrator;
use manifold_protocols::{Clipping, ClippingContent};
use manifold_provider::Provider;
use manifold_provider_browser::BrowserProvider;
use manifold_provider_clipboard::ClipboardProvider;
use manifold_vocab::{
    InvocationRequest, Outcome, RequestKind, SourceRequest, SourceResponse, Unavailable,
};

/// The action menu of the first card a query finds.
fn menu(
    providers: Vec<Box<dyn Provider>>,
    extra: Vec<Box<dyn Integrator>>,
    query: &str,
) -> Vec<String> {
    let adapters: Vec<Box<dyn Adapter>> = vec![
        Box::new(ClippingAdapter::default()),
        Box::new(UrlAdapter),
        Box::new(TabAdapter),
    ];
    let mut integrators: Vec<Box<dyn Integrator>> = vec![Box::new(MpvIntegrator::default())];
    integrators.extend(extra);
    let mut core = Core::new(providers, adapters, integrators).expect("roles register");
    for character in query.chars() {
        core.handle_intent(Intent::Insert(character));
    }
    let _ = core.render();
    core.handle_intent(Intent::ShowActions);
    core.render()
        .cards
        .iter()
        .map(|card| card.spec.primary.clone())
        .collect()
}

fn typed(address: &str) -> Vec<String> {
    // With no browser behind it, the Provider still offers a typed address.
    let browser = BrowserProvider::from_environment();
    menu(vec![Box::new(browser)], Vec::new(), address)
}

#[test]
fn only_a_video_address_offers_play() {
    let video = typed("youtu.be/abc");
    assert!(video.contains(&"Open".to_string()), "{video:?}");
    assert!(video.contains(&"Play".to_string()), "{video:?}");

    let page = typed("example.com/abc");
    assert!(page.contains(&"Open".to_string()), "{page:?}");
    assert!(!page.contains(&"Play".to_string()), "{page:?}");
}

/// A history holding one entry, in place of the real one.
struct History(&'static str);

impl Integrator for History {
    fn serves(&self) -> Vec<RequestKind> {
        vec![RequestKind("clipping-list".into())]
    }

    fn invoke(&self, _: &InvocationRequest) -> Result<Outcome, Unavailable> {
        Err(Unavailable::NotApplicable)
    }

    fn source(&self, _: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        Ok(SourceResponse {
            payload: Box::new(vec![Clipping {
                id: "1".to_string(),
                preview: self.0.to_string(),
                content: ClippingContent::Text,
                picture: None,
            }]),
        })
    }
}

fn copied(preview: &'static str) -> Vec<String> {
    menu(
        vec![Box::new(ClipboardProvider)],
        vec![Box::new(History(preview))],
        "",
    )
}

#[test]
fn a_copied_address_opens_and_a_copied_video_also_plays() {
    let offers = |menu: &[String], label: &str| menu.iter().any(|offered| offered == label);

    let page = copied("https://example.com/abc");
    assert!(offers(&page, "Copy") && offers(&page, "Open"), "{page:?}");
    assert!(
        !offers(&page, "Play") && !offers(&page, "Copy URL"),
        "{page:?}"
    );

    let video = copied("https://www.youtube.com/watch?v=abc");
    assert!(
        offers(&video, "Open") && offers(&video, "Play"),
        "{video:?}"
    );

    for text in [
        "see https://youtu.be/abc",
        "https://youtu.be/abc and more",
        "https://youtu.be/ab\u{2026}",
        "youtu.be/abc",
    ] {
        let menu = copied(text);
        assert!(
            !offers(&menu, "Open") && !offers(&menu, "Play"),
            "{text}: {menu:?}"
        );
    }
}
