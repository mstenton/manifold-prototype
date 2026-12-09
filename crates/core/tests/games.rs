//! The games roles together: Provider, Adapter and Integrator, joined only by
//! Core (§4). The library is made up and `true` stands in for the program, so
//! nothing is started.

use std::{fs, path::PathBuf};

use manifold_adapter_container::ContainerAdapter;
use manifold_adapter_game::{ContactAdapter, GameAdapter, GamePlaceAdapter};
use manifold_core::{Core, Intent, IntentOutcome};
use manifold_integrator_steam::SteamIntegrator;
use manifold_provider_games::GamesProvider;

fn library(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("manifold-games-{name}-{}", std::process::id()));
    let apps = root.join("steamapps");
    fs::create_dir_all(&apps).unwrap();
    fs::write(
        apps.join("appmanifest_10.acf"),
        "\"AppState\" { \"appid\" \"10\" \"name\" \"Made Up\" \"StateFlags\" \"4\" \
         \"installdir\" \"Made Up\" \"LastPlayed\" \"100\" }",
    )
    .unwrap();
    root
}

fn core(root: PathBuf) -> Core {
    Core::new(
        vec![Box::new(GamesProvider::default())],
        vec![
            Box::new(GameAdapter),
            Box::new(ContactAdapter),
            Box::new(GamePlaceAdapter),
            Box::new(ContainerAdapter),
        ],
        vec![Box::new(SteamIntegrator::new(
            Some(root),
            vec!["true".to_string()],
        ))],
    )
    .unwrap()
}

#[test]
fn enter_plays_the_game_and_leaves() {
    let root = library("enter");
    let mut core = core(root.clone());

    let listed = core.render();
    assert_eq!(listed.cards[0].spec.primary, "Made Up");
    assert_eq!(
        listed.sections[0].heading.as_deref(),
        Some("Recently played")
    );

    assert_eq!(core.handle_intent(Intent::Activate), IntentOutcome::Exited);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_game_removed_since_listing_is_not_launched() {
    let root = library("removed");
    let mut core = core(root.clone());
    core.render();
    fs::remove_file(root.join("steamapps/appmanifest_10.acf")).unwrap();

    assert_eq!(
        core.handle_intent(Intent::Activate),
        IntentOutcome::Continue
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_game_offers_its_actions() {
    let root = library("actions");
    let mut core = core(root.clone());
    core.render();
    core.handle_intent(Intent::ShowActions);

    let labels: Vec<String> = core
        .render()
        .cards
        .iter()
        .map(|card| card.spec.primary.clone())
        .collect();
    for label in ["Play", "Library page", "Store page", "Install folder"] {
        assert!(labels.iter().any(|shown| shown == label), "{label}");
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_typed_search_is_one_ranked_list_without_section_headings() {
    let root = library("search");
    let mut core = core(root.clone());

    let found = core.set_buffer("made");
    assert_eq!(found.cards[0].spec.primary, "Made Up");
    assert!(
        found
            .sections
            .iter()
            .all(|section| section.heading.is_none())
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn installed_games_and_friends_are_drilled_into() {
    let root = library("drill");
    fs::create_dir_all(root.join("userdata/7/config")).unwrap();
    fs::write(
        root.join("userdata/7/config/localconfig.vdf"),
        "\"UserLocalConfigStore\" { \"friends\" { \"8\" { \"name\" \"Pal\" } } }",
    )
    .unwrap();
    assert!(
        !core(root.clone()).render().hints.is_empty(),
        "the library has keys of its own"
    );

    for (container, inside) in [("Installed games", "Made Up"), ("Friends", "Pal")] {
        let mut core = core(root.clone());
        let at = core
            .render()
            .cards
            .iter()
            .position(|card| card.spec.primary == container)
            .unwrap();
        for _ in 0..at {
            core.handle_intent(Intent::CursorDown);
        }
        core.handle_intent(Intent::Activate);
        let drilled = core.render();
        assert!(drilled.cards.iter().any(|card| card.spec.primary == inside));
    }
    fs::remove_dir_all(root).unwrap();
}
