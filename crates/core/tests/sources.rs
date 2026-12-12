//! §10.6: a thing found in several places ranks above its best place, and a
//! container's contents rank by match as search results do.

use std::{fs, time::Duration};

use manifold_adapter_container::ContainerAdapter;
use manifold_adapter_file::FileAdapter;
use manifold_core::{Core, Intent};
use manifold_integrator_filesystem::FilesystemIntegrator;
use manifold_provider::{Provider, SearchResult, SourceAccess};
use manifold_provider_files::FilesProvider;
use manifold_vocab::{
    IdentityKey, Item, ItemId, ModifierId, PresentationHints, Registrations, ScopeName, Sighting,
};

/// Fixed items with fixed weights, some of them found in several places.
struct Fixed(Vec<(&'static str, i64, usize, Option<Sighting>)>);

impl Provider for Fixed {
    fn ranks(&self) -> Option<&dyn manifold_provider::Ranks> {
        Some(self)
    }

    fn relates(&self) -> Option<&dyn manifold_provider::Relates> {
        Some(self)
    }

    fn registrations(&self) -> Registrations {
        Registrations {
            scope: Some(ScopeName("fixed".to_string())),
            ..Registrations::default()
        }
    }

    fn search(&self, _: &str, _: &[ModifierId], _: &dyn SourceAccess) -> SearchResult {
        SearchResult {
            items: self
                .0
                .iter()
                .map(|(name, ..)| Item {
                    identity: ItemId::from_str(name),
                    kind: "Thing".to_string(),
                    facets: Default::default(),
                    attributes: Default::default(),
                    provenance: "fixed".to_string(),
                    presentation_hints: PresentationHints {
                        glyph: "t".to_string(),
                        primary: name.to_string(),
                        ..PresentationHints::default()
                    },
                })
                .collect(),
            reason: None,
        }
    }
}

impl manifold_provider::Ranks for Fixed {
    fn weight(&self, item: &Item, _: &str, _: manifold_provider::score::Used) -> i64 {
        self.0
            .iter()
            .find(|(name, ..)| item.identity == ItemId::from_str(name))
            .map_or(0, |(_, weight, ..)| *weight)
    }
    fn sources(&self, item: &Item) -> usize {
        self.0
            .iter()
            .find(|(name, ..)| item.identity == ItemId::from_str(name))
            .map_or(1, |(_, _, sources, _)| *sources)
    }
}

impl manifold_provider::Relates for Fixed {
    fn sighting(&self, item: &Item) -> Option<Sighting> {
        self.0
            .iter()
            .find(|(name, ..)| item.identity == ItemId::from_str(name))
            .and_then(|(.., sighting)| sighting.clone())
    }
}

fn shown(things: Vec<(&'static str, i64, usize, Option<Sighting>)>) -> Vec<String> {
    let mut core = Core::new(vec![Box::new(Fixed(things))], Vec::new(), Vec::new()).unwrap();
    core.set_buffer("x")
        .cards
        .iter()
        .map(|card| card.spec.primary.clone())
        .collect()
}

#[test]
fn a_thing_found_twice_beats_a_slightly_better_single_place() {
    let found = shown(vec![("single", 100, 1, None), ("twice", 97, 2, None)]);
    assert_eq!(found, ["twice", "single"]);
    let found = shown(vec![("single", 100, 1, None), ("twice", 94, 2, None)]);
    assert_eq!(found, ["single", "twice"]);
}

#[test]
fn a_third_place_adds_more_but_not_without_limit() {
    let found = shown(vec![("twice", 100, 2, None), ("thrice", 98, 3, None)]);
    assert_eq!(found, ["thrice", "twice"]);
    let found = shown(vec![("twice", 100, 2, None), ("many", 90, 30, None)]);
    assert_eq!(found, ["twice", "many"]);
}

#[test]
fn folded_sightings_lend_their_weight_and_count_as_places() {
    let key = IdentityKey::Path("/n".into());
    let found = shown(vec![
        ("plain", 123, 1, None),
        ("card", 10, 1, Some(Sighting::Recognised(key.clone()))),
        ("seen", 120, 1, Some(Sighting::Raw(key))),
    ]);
    // The card takes the best of its sightings, 120, and five for the second.
    assert_eq!(found, ["card", "plain"]);
}

#[test]
fn what_is_inside_a_container_ranks_by_match_once_something_is_typed() {
    let root = std::env::temp_dir().join(format!("manifold-inside-{}", std::process::id()));
    fs::create_dir_all(root.join("sub/deep/deeper")).unwrap();
    fs::write(root.join("sub/deep/deeper/plan-nested"), b"").unwrap();
    fs::write(root.join("plan-outside"), b"").unwrap();
    for name in ["plan-old", "my-plan"] {
        fs::write(root.join("sub").join(name), b"").unwrap();
    }
    // Starting with the query, so the listing's own order would put it first.
    let old = fs::File::open(root.join("sub/plan-old")).unwrap();
    let _ = old.set_modified(std::time::SystemTime::now() - Duration::from_secs(3 * 365 * 86_400));
    let mut core = Core::new(
        vec![Box::new(FilesProvider::from_dir(&root).unwrap())],
        vec![Box::new(FileAdapter), Box::new(ContainerAdapter)],
        vec![Box::new(FilesystemIntegrator::default())],
    )
    .unwrap();
    core.set_buffer("sub");
    core.handle_intent(Intent::Activate);
    core.render();

    let names = |core: &mut Core, typed: &str| -> Vec<String> {
        core.set_buffer(typed)
            .cards
            .iter()
            .map(|card| card.spec.primary.clone())
            // The way back is not one of the contents.
            .filter(|name| name != "..")
            .collect()
    };
    let typed = names(&mut core, "plan");
    // Both start a word; the newer one is worth more.
    // Typing reaches into subdirectories, never outside the directory.
    assert_eq!(typed, ["my-plan", "plan-nested", "plan-old"], "{typed:?}");
    // Nothing typed, the listing keeps its own order.
    assert_eq!(names(&mut core, ""), ["deep", "my-plan", "plan-old"]);
    fs::remove_dir_all(root).unwrap();
}
