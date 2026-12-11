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

/// Which processes there are, as `/proc` lists them, with the client in it or
/// not.
fn processes(name: &str, client: bool) -> PathBuf {
    let proc =
        std::env::temp_dir().join(format!("manifold-games-proc-{name}-{}", std::process::id()));
    fs::create_dir_all(proc.join("1")).unwrap();
    fs::write(
        proc.join("1/comm"),
        if client { "steam\n" } else { "bash\n" },
    )
    .unwrap();
    proc
}

fn core_with_client(root: PathBuf, client: bool, name: &str) -> Core {
    Core::new(
        vec![Box::new(GamesProvider::default())],
        vec![
            Box::new(GameAdapter),
            Box::new(ContactAdapter),
            Box::new(GamePlaceAdapter),
            Box::new(ContainerAdapter),
        ],
        vec![Box::new(
            SteamIntegrator::new(Some(root), vec!["true".to_string()])
                .with_processes(processes(name, client)),
        )],
    )
    .unwrap()
}

/// Opens each container in turn from where the cursor is, then returns what
/// is listed inside the last, leaving out the way back.
fn drill(core: &mut Core, path: &[&str]) -> Vec<String> {
    for container in path {
        let cards = core
            .render()
            .cards
            .iter()
            .map(|card| (card.spec.primary.clone(), card.cursor))
            .collect::<Vec<_>>();
        let from = cards.iter().position(|(_, cursor)| *cursor).unwrap();
        let to = cards
            .iter()
            .position(|(name, _)| name == container)
            .unwrap_or_else(|| panic!("{container} is not listed"));
        for _ in from..to {
            core.handle_intent(Intent::CursorDown);
        }
        for _ in to..from {
            core.handle_intent(Intent::CursorUp);
        }
        core.handle_intent(Intent::Activate);
    }
    core.render()
        .cards
        .iter()
        .map(|card| card.spec.primary.clone())
        .filter(|name| name != "Back")
        .collect()
}

fn with_groups(name: &str) -> PathBuf {
    let root = library(name);
    fs::create_dir_all(root.join("userdata/7/config/cloudstorage")).unwrap();
    fs::write(
        root.join("userdata/7/config/localconfig.vdf"),
        "\"UserLocalConfigStore\" { \"friends\" { \"8\" { \"name\" \"Pal\" } } }",
    )
    .unwrap();
    // Each group's value is itself JSON, held as a string.
    let groups = r#"[
        ["user-collections.favorite", {"value": "{\"id\":\"favorite\",\"name\":\"favorite\",\"added\":[10]}"}],
        ["user-collections.uc-a", {"value": "{\"id\":\"uc-a\",\"name\":\"Co-op Night\",\"added\":[10]}"}]
    ]"#;
    fs::write(
        root.join("userdata/7/config/cloudstorage/cloud-storage-namespace-1.json"),
        groups,
    )
    .unwrap();
    root
}

#[test]
fn the_home_screen_is_recent_games_then_the_library_then_the_launcher() {
    let root = with_groups("layout");
    let mut core = core_with_client(root.clone(), true, "layout");
    let home = core.render();
    let headings: Vec<&str> = home
        .sections
        .iter()
        .map(|section| section.heading.as_deref().unwrap_or(""))
        .collect();
    assert_eq!(headings, ["Recently played", "Library", "Launcher"]);
    let names: Vec<&str> = home
        .cards
        .iter()
        .map(|card| card.spec.primary.as_str())
        .collect();
    assert_eq!(
        names,
        ["Made Up", "Favourites", "Installed", "Collections", "Steam"]
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn installed_favourites_and_collections_are_drilled_into_and_games_are_inside() {
    let root = with_groups("drill");
    for path in [
        &["Installed"][..],
        &["Favourites"],
        &["Collections", "Co-op Night"],
    ] {
        let mut core = core_with_client(root.clone(), true, "drill");
        let inside = drill(&mut core, path);
        assert!(
            inside.iter().any(|name| name == "Made Up"),
            "{path:?}: {inside:?}"
        );
    }
    let mut core = core_with_client(root.clone(), true, "drill");
    assert_eq!(drill(&mut core, &["Collections"]), ["Co-op Night"]);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_client_that_is_up_is_a_place_to_go_into_and_one_that_is_down_is_the_thing_to_start() {
    let root = with_groups("client");
    // Up: its people and pages are inside it.
    let mut core = core_with_client(root.clone(), true, "client-up");
    let inside = drill(&mut core, &["Steam"]);
    for expected in ["Friends", "Store", "Library", "Downloads"] {
        assert!(
            inside.iter().any(|name| name == expected),
            "{expected}: {inside:?}"
        );
    }
    assert!(!inside.iter().any(|name| name.starts_with("Start ")));
    let mut core = core_with_client(root.clone(), true, "client-up");
    assert!(
        drill(&mut core, &["Steam", "Friends"])
            .iter()
            .any(|name| name == "Pal")
    );

    // Down: one entry, to start it, and nothing to go into.
    let mut core = core_with_client(root.clone(), false, "client-down");
    let home = core.render();
    let names: Vec<&str> = home
        .cards
        .iter()
        .map(|card| card.spec.primary.as_str())
        .collect();
    assert_eq!(names.last(), Some(&"Start Steam"));
    assert!(!names.contains(&"Steam"));
    let last = home.cards.len() - 1;
    for _ in 0..last {
        core.handle_intent(Intent::CursorDown);
    }
    // Enter opens it, which is leaving.
    assert_eq!(core.handle_intent(Intent::Activate), IntentOutcome::Exited);
    fs::remove_dir_all(root).unwrap();
}

/// The panel Core shows after drilling in, as the heading and its rows.
fn panel(core: &mut Core) -> (String, Vec<(String, String)>) {
    let shown = core.render().panel.expect("a panel is shown here");
    let rows = shown
        .spec
        .fields
        .iter()
        .map(|field| (field.label.clone(), field.value.value.clone()))
        .collect();
    (shown.spec.heading.value.clone(), rows)
}

#[test]
fn drilling_into_a_container_shows_that_place_in_the_panel_and_not_the_library() {
    let root = with_groups("panels");
    let mut core = core_with_client(root.clone(), true, "panels");
    // At home, the library: nothing is running, so not a game.
    assert_eq!(panel(&mut core).0, "Library");

    drill(&mut core, &["Installed"]);
    let (heading, rows) = panel(&mut core);
    assert_eq!(heading, "Installed");
    assert_eq!(rows[0], ("Games".to_string(), "1".to_string()));

    let mut core = core_with_client(root.clone(), true, "panels");
    drill(&mut core, &["Collections", "Co-op Night"]);
    let (heading, rows) = panel(&mut core);
    assert_eq!(heading, "Co-op Night");
    assert_eq!(rows[0], ("Games".to_string(), "1".to_string()));
    fs::remove_dir_all(root).unwrap();
}
