//! What a link affords, through Core with the real roles. Nothing is invoked,
//! so no browser or player is started.

use manifold_adapter::Adapter;
use manifold_adapter_web::{TabAdapter, UrlAdapter};
use manifold_core::{Core, Intent};
use manifold_integrator::Integrator;
use manifold_integrator_mpv::MpvIntegrator;
use manifold_provider::Provider;
use manifold_provider_browser::BrowserProvider;

/// The action menu of the first card a query finds.
fn menu(
    providers: Vec<Box<dyn Provider>>,
    extra: Vec<Box<dyn Integrator>>,
    query: &str,
) -> Vec<String> {
    let adapters: Vec<Box<dyn Adapter>> = vec![Box::new(UrlAdapter), Box::new(TabAdapter)];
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
