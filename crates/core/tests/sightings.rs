//! One card per thing (`docs/notes/sightings-and-things.md`): a recognition
//! leads over the raw sightings of the same key, which stay usable from it.

use std::{collections::BTreeMap, fs, path::PathBuf};

use manifold_adapter_application::ApplicationAdapter;
use manifold_adapter_file::FileAdapter;
use manifold_adapter_game::GameAdapter;
use manifold_core::{Core, Intent};
use manifold_desktop_entry::Icons;
use manifold_integrator_filesystem::FilesystemIntegrator;
use manifold_integrator_steam::SteamIntegrator;
use manifold_provider::{Provider, SearchResult, SourceAccess};
use manifold_provider_applications::ApplicationsProvider;
use manifold_provider_files::FilesProvider;
use manifold_provider_games::GamesProvider;
use manifold_vocab::{
    IdentityKey, Item, ItemId, ModifierId, PresentationHints, Registrations, ScopeName, Sighting,
};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("manifold-sight-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Recognises one file as a song, without saying anything about files.
struct Library(PathBuf);

impl Provider for Library {
    fn relates(&self) -> Option<&dyn manifold_provider::Relates> {
        Some(self)
    }

    fn registrations(&self) -> Registrations {
        Registrations {
            scope: Some(ScopeName("songs".to_string())),
            ..Registrations::default()
        }
    }

    fn search(&self, _: &str, _: &[ModifierId], _: &dyn SourceAccess) -> SearchResult {
        SearchResult {
            items: vec![Item {
                identity: ItemId::from_str("song"),
                kind: "Song".to_string(),
                facets: Default::default(),
                attributes: BTreeMap::new(),
                provenance: "songs".to_string(),
                presentation_hints: PresentationHints {
                    primary: "Tune".to_string(),
                    ..PresentationHints::default()
                },
            }],
            reason: None,
        }
    }
}

impl manifold_provider::Relates for Library {
    fn sighting(&self, _: &Item) -> Option<Sighting> {
        Some(Sighting::Recognised(IdentityKey::Path(self.0.clone())))
    }
}

fn shown(core: &mut Core) -> Vec<String> {
    core.render()
        .cards
        .iter()
        .map(|card| card.spec.primary.clone())
        .collect()
}

fn songs_and_files(dir: &std::path::Path) -> Core {
    Core::new(
        vec![
            Box::new(FilesProvider::from_dir(dir).unwrap()),
            Box::new(Library(dir.join("tune.flac"))),
        ],
        vec![Box::new(FileAdapter)],
        vec![Box::new(FilesystemIntegrator::default())],
    )
    .unwrap()
}

#[test]
fn a_song_stands_for_its_file_and_can_still_delete_it() {
    let dir = scratch("song");
    fs::write(dir.join("tune.flac"), b"").unwrap();
    let mut core = songs_and_files(&dir);

    let _ = core.set_buffer("tune");
    assert_eq!(shown(&mut core), ["Tune"]);

    core.handle_intent(Intent::ShowActions);
    let actions = shown(&mut core);
    assert!(actions.contains(&"Delete file".to_string()), "{actions:?}");

    // Typed to, confirmed, and carried out against the file.
    let _ = core.set_buffer("Delete");
    core.handle_intent(Intent::Activate);
    core.render();
    assert!(dir.join("tune.flac").exists(), "deleting asks first");
    core.handle_intent(Intent::CursorDown);
    core.handle_intent(Intent::Activate);
    assert!(!dir.join("tune.flac").exists());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_card_that_stands_for_several_places_says_how_many() {
    let dir = scratch("count");
    fs::write(dir.join("tune.flac"), b"").unwrap();
    let mut core = songs_and_files(&dir);

    let _ = core.set_buffer("tune");
    let markers: Vec<_> = core
        .render()
        .cards
        .iter()
        .map(|card| card.spec.markers.clone())
        .collect();
    // The song, and the file folded into it.
    assert_eq!(markers, [vec!["×2".to_string()]]);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_card_says_where_the_typed_words_are_in_its_name() {
    let dir = scratch("spans");
    fs::write(dir.join("tune.flac"), b"").unwrap();
    let mut core = songs_and_files(&dir);

    // "Tune" is the song's name; the typed word is found at its start.
    let spans: Vec<_> = core
        .set_buffer("tun")
        .cards
        .iter()
        .map(|card| card.spec.primary_matches.clone())
        .collect();
    assert_eq!(spans, [std::iter::once(0..3).collect::<Vec<_>>()]);
    // With nothing typed there is nothing to show.
    let none = core
        .set_buffer("")
        .cards
        .iter()
        .all(|card| card.spec.primary_matches.is_empty());
    assert!(none);
    fs::remove_dir_all(dir).unwrap();
}

/// One item whose second line quotes some text, after a line number.
struct Quoting;

impl Provider for Quoting {
    fn registrations(&self) -> Registrations {
        Registrations {
            scope: Some(ScopeName("quotes".to_string())),
            ..Registrations::default()
        }
    }

    fn search(&self, _: &str, _: &[ModifierId], _: &dyn SourceAccess) -> SearchResult {
        SearchResult {
            items: vec![Item {
                identity: ItemId::from_str("quote"),
                kind: "Quote".to_string(),
                facets: Default::default(),
                attributes: BTreeMap::new(),
                provenance: "quotes".to_string(),
                presentation_hints: PresentationHints {
                    primary: "notes.txt".to_string(),
                    supporting: vec!["12: call the 12th Foo about it".to_string()],
                    found_in: Some(manifold_vocab::FoundIn { line: 0, from: 4 }),
                    ..PresentationHints::default()
                },
            }],
            reason: None,
        }
    }
}

#[test]
fn a_line_that_quotes_what_was_found_says_where_but_not_in_its_line_number() {
    let mut core = Core::new(vec![Box::new(Quoting)], Vec::new(), Vec::new()).unwrap();
    // "12" is in the line number and in the text; only the text was searched.
    let found = core
        .set_buffer("12")
        .cards
        .iter()
        .flat_map(|card| card.spec.supporting_matches.clone())
        .collect::<Vec<_>>();
    // `12: call the 12th Foo`: the number is bytes 0..2 and is skipped; the text's own "12" is at 13..15.
    assert_eq!(found, [(0, 13..15)]);
    // Nothing typed, nothing marked.
    assert!(
        core.set_buffer("")
            .cards
            .iter()
            .all(|card| card.spec.supporting_matches.is_empty())
    );
}

#[test]
fn asking_for_files_shows_the_file() {
    let dir = scratch("scoped");
    fs::write(dir.join("tune.flac"), b"").unwrap();
    let mut core = songs_and_files(&dir);

    let _ = core.set_buffer("@files");
    core.handle_intent(Intent::Complete);
    let _ = core.set_buffer("tune");
    assert_eq!(shown(&mut core), ["tune.flac"]);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_game_stands_for_its_shortcut() {
    let root = scratch("game");
    fs::create_dir_all(root.join("steamapps")).unwrap();
    fs::write(
        root.join("steamapps/appmanifest_10.acf"),
        "\"AppState\" { \"appid\" \"10\" \"name\" \"Made Up\" \"StateFlags\" \"4\" \
         \"installdir\" \"Made Up\" }",
    )
    .unwrap();
    let entries = root.join("applications");
    fs::create_dir_all(&entries).unwrap();
    for (file, name, exec) in [
        ("shortcut", "Made Up", "steam steam://rungameid/10"),
        ("other", "Made Up Editor", "made-up-editor"),
    ] {
        fs::write(
            entries.join(format!("{file}.desktop")),
            format!("[Desktop Entry]\nType=Application\nName={name}\nExec={exec}\n"),
        )
        .unwrap();
    }
    let mut core = Core::new(
        vec![
            Box::new(ApplicationsProvider::new(
                vec![entries],
                Icons::new(Vec::new(), None, Vec::new()),
            )),
            Box::new(GamesProvider::default()),
        ],
        vec![Box::new(ApplicationAdapter), Box::new(GameAdapter)],
        vec![Box::new(SteamIntegrator::new(
            Some(root.clone()),
            vec!["true".to_string()],
        ))],
    )
    .unwrap();

    let _ = core.set_buffer("made");
    let found = shown(&mut core);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found.contains(&"Made Up Editor".to_string()));
    fs::remove_dir_all(root).unwrap();
}
