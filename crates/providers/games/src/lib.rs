//! The games domain (§4): what is installed and ready to play, who is known
//! there, and the parts of a library worth going to, whichever library it is.

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, OnceLock},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use manifold_protocols::{Contact, ContactListRequest, Game, GameListRequest};
use manifold_provider::{
    Provider, SearchResult, SigilCandidate, SourceAccess, age,
    score::{Score, Used, matched},
};
use manifold_vocab::{
    Attribute, AttributeName, AttributeShape, CardKey, CardVisual, CommittedToken,
    CommittedTokenKind, Facet, FacetContract, Gauges, IdentityKey, Item, ItemId, Modifier,
    ModifierId, PanelField, PanelSpec, PanelValue, PanelVisual, PresentationHints, Registrations,
    RequestKind, ScopeName, Section, SectionId, Sighting, SourceRequest, Status, StatusLevel,
    Unavailable, Unit, VisualProminence,
};

const PROVENANCE: &str = "games";
const GAME_FACET: &str = "game";
/// Marks the few shown first in an unfiltered list.
const RECENT_FACET: &str = "recently-played";
const SOURCE_ATTRIBUTE: &str = "game-source";
const ID_ATTRIBUTE: &str = "game-id";
const DIRECTORY_ATTRIBUTE: &str = "game-directory";
const PLAYED_ATTRIBUTE: &str = "game-last-played";
const LINK_ATTRIBUTE: &str = "game-link";
/// Marks a game that is running now.
const RUNNING_FACET: &str = "running";
const RUNNING_MODIFIER: &str = "games:running";
const RECENT_MODIFIER: &str = "games:recent";
const FRIENDS_MODIFIER: &str = "games:friends";
const CONTACT_FACET: &str = "contact";
const PLACE_FACET: &str = "game-place";
/// The library as a whole: what its keys act on (§9.5).
const HUB_FACET: &str = "game-hub";
const CONTAINER_FACET: &str = "container";
/// Marks what is listed inside a container, which needs no heading.
const CHILD_FACET: &str = "games-child";
const CONTACT_SOURCE_ATTRIBUTE: &str = "contact-source";
const CONTACT_ID_ATTRIBUTE: &str = "contact-id";
const PLACE_ATTRIBUTE: &str = "game-place";
const CONTAINER_ATTRIBUTE: &str = "games-container";
const RUNNING_SECTION: &str = "games-running";
const RECENT_SECTION: &str = "games-recent";
const LIBRARY_SECTION: &str = "games-library";
const PLACES_SECTION: &str = "games-places";
const RECENT_SHOWN: usize = 3;
const INSTALLED: &str = "installed";
const FRIENDS: &str = "friends";
/// Name, label, glyph.
const PLACES: [(&str, &str, &str); 7] = [
    ("store", "Store", "\u{f07a}"),
    ("library", "Library", "\u{f02d}"),
    ("downloads", "Downloads", "\u{f019}"),
    ("chat", "Friends and chat", "\u{f086}"),
    ("community", "Community", "\u{f0c0}"),
    ("screenshots", "Screenshots", "\u{f03e}"),
    ("settings", "Game settings", "\u{f013}"),
];

#[derive(Default)]
pub struct GamesProvider {
    /// Kept for the panel, which is declared without a source route.
    source: OnceLock<Arc<dyn SourceAccess>>,
}

fn installed_games(source: &dyn SourceAccess) -> Result<Vec<Game>, Unavailable> {
    source
        .source(&SourceRequest {
            kind: RequestKind("game-list".into()),
            payload: Box::new(GameListRequest),
        })?
        .payload
        .downcast::<Vec<Game>>()
        .map(|games| *games)
        .map_err(|_| Unavailable::Failed)
}

fn contacts(source: &dyn SourceAccess) -> Result<Vec<Contact>, Unavailable> {
    source
        .source(&SourceRequest {
            kind: RequestKind("contact-list".into()),
            payload: Box::new(ContactListRequest),
        })?
        .payload
        .downcast::<Vec<Contact>>()
        .map(|contacts| *contacts)
        .map_err(|_| Unavailable::Failed)
}

fn text(name: &str, value: impl Into<String>) -> (AttributeName, Attribute) {
    (AttributeName::new(name), Attribute::Text(value.into()))
}

/// An item that is not a game: no picture but its glyph, unless given one.
fn plain(
    identity: String,
    kind: &str,
    facet: &str,
    attributes: Vec<(AttributeName, Attribute)>,
    (glyph, primary, supporting): (&str, &str, Option<String>),
) -> Item {
    Item {
        identity: ItemId::from_str(&identity),
        kind: kind.to_string(),
        facets: BTreeSet::from([Facet(facet.to_string())]),
        attributes: attributes.into_iter().collect(),
        provenance: PROVENANCE.to_string(),
        presentation_hints: PresentationHints {
            found_in: None,
            gauges: Default::default(),
            glyph: glyph.to_string(),
            primary: primary.to_string(),
            supporting: supporting.into_iter().collect(),
            bound_slots: Vec::new(),
            trailing: Vec::new(),
            visual: None,
        },
    }
}

fn contact_item(contact: Contact) -> Item {
    let mut item = plain(
        format!("contact:{}:{}", contact.source, contact.id),
        "Contact",
        CONTACT_FACET,
        vec![
            text(CONTACT_SOURCE_ATTRIBUTE, contact.source),
            text(CONTACT_ID_ATTRIBUTE, contact.id),
        ],
        ("\u{f007}", &contact.name, Some("Friend".to_string())),
    );
    item.presentation_hints.visual = contact.picture.map(|image| CardVisual {
        image,
        prominence: VisualProminence::Accessory,
    });
    item
}

fn place_items(query: &str) -> impl Iterator<Item = Item> {
    PLACES
        .into_iter()
        .filter(move |(_, label, _)| query.is_empty() || matched(label, query) > 0)
        .map(|(name, label, glyph)| {
            plain(
                format!("game-place:{name}"),
                "Place",
                PLACE_FACET,
                vec![text(PLACE_ATTRIBUTE, name)],
                // Among other domains' results it says whose it is.
                (
                    glyph,
                    label,
                    (!query.is_empty()).then(|| "Games".to_string()),
                ),
            )
        })
}

/// "Directory" is the kind whose default is to open and drill (§7.1).
fn container(name: &str, label: &str, glyph: &str, holds: String) -> Item {
    plain(
        format!("games-container:{name}"),
        "Directory",
        CONTAINER_FACET,
        vec![text(CONTAINER_ATTRIBUTE, name)],
        (glyph, label, Some(holds)),
    )
}

fn child(mut item: Item) -> Item {
    item.facets.insert(Facet(CHILD_FACET.to_string()));
    item
}

fn playtime(minutes: u64) -> String {
    if minutes < 60 {
        format!("{minutes} min played")
    } else {
        format!("{} h played", minutes / 60)
    }
}

fn size(bytes: u64) -> String {
    let gigabytes = bytes as f64 / 1e9;
    if gigabytes >= 1.0 {
        format!("{gigabytes:.1} GB")
    } else {
        format!("{:.0} MB", bytes as f64 / 1e6)
    }
}

fn item(game: Game, recent: bool, now: SystemTime) -> Item {
    let history: Vec<String> = [
        game.playtime_minutes.map(playtime),
        game.last_played.and_then(|time| age(time, now)),
    ]
    .into_iter()
    .flatten()
    .collect();
    let supporting = if game.running {
        "Running".to_string()
    } else if history.is_empty() {
        "Never played".to_string()
    } else {
        history.join(" · ")
    };
    let mut facets = BTreeSet::from([Facet(GAME_FACET.to_string())]);
    if recent {
        facets.insert(Facet(RECENT_FACET.to_string()));
    }
    if game.running {
        facets.insert(Facet(RUNNING_FACET.to_string()));
    }
    let link = game.launch_link.map(|link| text(LINK_ATTRIBUTE, link));
    let played = game.last_played.map(|seconds| {
        (
            AttributeName::new(PLAYED_ATTRIBUTE),
            Attribute::Integer {
                value: seconds,
                unit: Unit::new("seconds"),
            },
        )
    });
    let running = game.running;
    let mut item = Item {
        identity: ItemId::from_str(&format!("game:{}:{}", game.source, game.id)),
        kind: "Game".to_string(),
        facets,
        attributes: BTreeMap::from([
            text(SOURCE_ATTRIBUTE, game.source),
            text(ID_ATTRIBUTE, game.id),
            (
                AttributeName::new(DIRECTORY_ATTRIBUTE),
                Attribute::Path(game.directory),
            ),
        ]),
        provenance: PROVENANCE.to_string(),
        presentation_hints: PresentationHints {
            found_in: None,
            // Only a game that is running has anything to say: an idle one
            // is not "inactive" so much as simply not doing anything.
            gauges: Gauges {
                status: running.then_some(Status {
                    level: StatusLevel::Active,
                    text: 0,
                }),
                ..Gauges::default()
            },
            glyph: "\u{f11b}".to_string(),
            primary: game.name,
            supporting: vec![supporting],
            bound_slots: Vec::new(),
            // The word first, since the status tints the marker that says it.
            trailing: running
                .then(|| "running".to_string())
                .into_iter()
                .chain(game.size_bytes.map(size))
                .collect(),
            visual: game.art.map(|image| CardVisual {
                image,
                prominence: VisualProminence::Prominent,
            }),
        },
    };
    item.attributes.extend(link);
    item.attributes.extend(played);
    item
}

/// Most recently played first; the never played follow by name.
fn ordered(mut games: Vec<Game>, query: &str) -> Vec<Game> {
    games.retain(|game| query.is_empty() || matched(&game.name, query) > 0);
    games.sort_by_cached_key(|game| (Reverse(game.last_played), game.name.to_lowercase()));
    games
}

/// The home screen: what is running, what was played last, and the ways in.
fn home(games: Vec<Game>, friends: usize, now: SystemTime) -> Vec<Item> {
    let installed = games.len();
    let (running, idle): (Vec<Game>, Vec<Game>) = ordered(games, "")
        .into_iter()
        .partition(|game| game.running);
    let mut items: Vec<Item> = running
        .into_iter()
        .map(|game| item(game, false, now))
        .collect();
    items.extend(
        idle.into_iter()
            .filter(|game| game.last_played.is_some())
            .take(RECENT_SHOWN)
            .map(|game| item(game, true, now)),
    );
    items.push(container(
        INSTALLED,
        "Installed games",
        "\u{f11b}",
        format!("{installed} on this machine"),
    ));
    if friends > 0 {
        let people = format!("{friends} people");
        items.push(container(FRIENDS, "Friends", "\u{f0c0}", people));
    }
    items.extend(place_items(""));
    items
}

/// The panel features the running game, or else the one played last.
fn panel(games: Vec<Game>, now: SystemTime) -> Option<PanelSpec> {
    let game = ordered(games, "")
        .into_iter()
        .min_by_key(|game| !game.running)?;
    let fixed = |value: String| PanelValue {
        value,
        binding: None,
    };
    let status = match game.last_played.and_then(|time| age(time, now)) {
        _ if game.running => "Running".to_string(),
        Some(when) => format!("Last played {when}"),
        None => "Never played".to_string(),
    };
    let fields = [
        ("Status", Some(status)),
        ("Played", game.playtime_minutes.map(playtime)),
        ("Size", game.size_bytes.map(size)),
    ]
    .into_iter()
    .filter_map(|(label, value)| {
        Some(PanelField {
            label: label.to_string(),
            value: fixed(value?),
            progress: None,
        })
    })
    .collect();
    let image = game.cover.or(game.art);
    Some(PanelSpec {
        heading: fixed(game.name),
        visual: Some(PanelVisual {
            glyph: "\u{f11b}".to_string(),
            prominence: VisualProminence::Prominent,
            image: fixed(
                image
                    .map(|path| path.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            ),
        }),
        fields,
    })
}

/// Whether a container is one this Provider drills, and so keeps its panel
/// and keys.
fn ours(container: Option<&Item>) -> bool {
    container.is_none_or(|container| container.provenance == PROVENANCE)
}

fn found(result: Result<Vec<Item>, Unavailable>) -> SearchResult {
    match result {
        Ok(items) => SearchResult {
            items,
            reason: None,
        },
        Err(reason) => SearchResult {
            items: Vec::new(),
            reason: Some(reason),
        },
    }
}

impl Provider for GamesProvider {
    fn initialize(&self, source: Arc<dyn SourceAccess>) {
        let _ = self.source.set(source);
    }

    fn registrations(&self) -> Registrations {
        Registrations {
            facets: [
                GAME_FACET,
                RECENT_FACET,
                RUNNING_FACET,
                CONTACT_FACET,
                PLACE_FACET,
                HUB_FACET,
                CONTAINER_FACET,
                CHILD_FACET,
            ]
            .map(|facet| (Facet(facet.to_string()), FacetContract::None))
            .to_vec(),
            attribute_names: [
                SOURCE_ATTRIBUTE,
                ID_ATTRIBUTE,
                LINK_ATTRIBUTE,
                CONTACT_SOURCE_ATTRIBUTE,
                CONTACT_ID_ATTRIBUTE,
                PLACE_ATTRIBUTE,
                CONTAINER_ATTRIBUTE,
            ]
            .map(|name| (AttributeName::new(name), AttributeShape::Text))
            .into_iter()
            .chain([
                (
                    AttributeName::new(PLAYED_ATTRIBUTE),
                    AttributeShape::Integer,
                ),
                (
                    AttributeName::new(DIRECTORY_ATTRIBUTE),
                    AttributeShape::Path,
                ),
            ])
            .collect(),
            scope: Some(ScopeName("games".to_string())),
            scope_card: Some(manifold_vocab::ScopeCard::new("\u{f11b}", "Games")),
            ..Registrations::default()
        }
    }

    fn sections(&self) -> Vec<Section> {
        [
            (RUNNING_SECTION, "Running"),
            (RECENT_SECTION, "Recently played"),
            (LIBRARY_SECTION, "Library"),
            (PLACES_SECTION, "Go to"),
        ]
        .map(|(id, heading)| Section {
            id: SectionId(id.to_string()),
            heading: heading.to_string(),
            holds_in_search: false,
        })
        .to_vec()
    }

    fn section_for(&self, item: &Item) -> Option<SectionId> {
        let has = |facet: &str| item.facets.contains(&Facet(facet.to_string()));
        let section = if has(CHILD_FACET) {
            return None;
        } else if has(RUNNING_FACET) {
            RUNNING_SECTION
        } else if has(RECENT_FACET) {
            RECENT_SECTION
        } else if has(PLACE_FACET) {
            PLACES_SECTION
        } else if has(CONTAINER_FACET) {
            LIBRARY_SECTION
        } else {
            return None;
        };
        Some(SectionId(section.to_string()))
    }

    fn sighting(&self, item: &Item) -> Option<Sighting> {
        match item.attributes.get(&AttributeName::new(LINK_ATTRIBUTE)) {
            Some(Attribute::Text(link)) => {
                Some(Sighting::Recognised(IdentityKey::Link(link.clone())))
            }
            _ => None,
        }
    }

    fn context_panel(&self, container: Option<&Item>) -> Option<PanelSpec> {
        if !ours(container) {
            return None;
        }
        let source = self.source.get()?;
        panel(installed_games(source.as_ref()).ok()?, SystemTime::now())
    }

    fn standing_subject(&self, container: Option<&Item>) -> Option<Item> {
        ours(container).then(|| {
            plain(
                "game-hub".to_string(),
                "Library",
                HUB_FACET,
                Vec::new(),
                ("\u{f11b}", "Games", None),
            )
        })
    }

    fn modifier_candidates(&self, partial: &str) -> Vec<SigilCandidate> {
        [
            (RUNNING_MODIFIER, "running", "\u{f144}", "Open games"),
            (RECENT_MODIFIER, "recent", "\u{f1da}", "Played before"),
            (FRIENDS_MODIFIER, "friends", "\u{f0c0}", "People"),
        ]
        .into_iter()
        .filter(|(_, name, ..)| name.starts_with(partial))
        .map(|(id, name, glyph, detail)| {
            SigilCandidate::Modifier(
                Modifier::new(ModifierId::from_str(id), &format!("#{name}"), glyph)
                    .titled(name)
                    .about(detail),
            )
        })
        .collect()
    }

    fn search(
        &self,
        query: &str,
        modifiers: &[ModifierId],
        source: &dyn SourceAccess,
    ) -> SearchResult {
        let has = |id: &str| modifiers.contains(&ModifierId::from_str(id));
        let (running, recent, friends) = (
            has(RUNNING_MODIFIER),
            has(RECENT_MODIFIER),
            has(FRIENDS_MODIFIER),
        );
        // Another Provider's Modifier is one this cannot honour (§10.1).
        let known = usize::from(running) + usize::from(recent) + usize::from(friends);
        if known != modifiers.len() {
            return SearchResult::default();
        }
        let query = query.trim().to_lowercase();
        let now = SystemTime::now();
        // People are not games: a game filter and `#friends` together are
        // nothing at all.
        if friends {
            if running || recent {
                return SearchResult::default();
            }
            return found(contacts(source).map(|people| {
                people
                    .into_iter()
                    .filter(|person| query.is_empty() || matched(&person.name, &query) > 0)
                    .map(contact_item)
                    .collect()
            }));
        }
        if running || recent {
            return found(installed_games(source).map(|games| {
                ordered(games, &query)
                    .into_iter()
                    .filter(|game| {
                        (!running || game.running) && (!recent || game.last_played.is_some())
                    })
                    .map(|game| item(game, false, now))
                    .collect()
            }));
        }
        found(installed_games(source).map(|games| {
            // People are an extra: a library that cannot list them still
            // lists its games.
            let people = contacts(source).unwrap_or_default();
            if query.is_empty() {
                return home(games, people.len(), now);
            }
            ordered(games, &query)
                .into_iter()
                .map(|game| item(game, false, now))
                .chain(
                    people
                        .into_iter()
                        .filter(|person| matched(&person.name, &query) > 0)
                        .map(contact_item),
                )
                .chain(place_items(&query))
                .collect()
        }))
    }

    fn children(
        &self,
        container: &Item,
        query: &str,
        modifiers: &[ModifierId],
    ) -> Option<SearchResult> {
        if container.provenance != PROVENANCE {
            return None;
        }
        let Some(Attribute::Text(name)) = container
            .attributes
            .get(&AttributeName::new(CONTAINER_ATTRIBUTE))
        else {
            return None;
        };
        if !modifiers.is_empty() {
            return Some(SearchResult::default());
        }
        let source = self.source.get()?.as_ref();
        let query = query.trim().to_lowercase();
        let now = SystemTime::now();
        Some(found(if name == FRIENDS {
            contacts(source).map(|mut people| {
                people.retain(|person| query.is_empty() || matched(&person.name, &query) > 0);
                people.sort_by_cached_key(|person| person.name.to_lowercase());
                people.into_iter().map(contact_item).map(child).collect()
            })
        } else {
            installed_games(source).map(|games| {
                ordered(games, &query)
                    .into_iter()
                    .map(|game| child(item(game, false, now)))
                    .collect()
            })
        }))
    }

    fn commit(&self, item: &Item) -> Option<CommittedToken> {
        (item.provenance == PROVENANCE
            && item
                .attributes
                .contains_key(&AttributeName::new(CONTAINER_ATTRIBUTE)))
        .then(|| CommittedToken {
            key: CardKey::Item(item.identity.clone()),
            label: item.presentation_hints.primary.clone(),
            glyph: item.presentation_hints.glyph.clone(),
            kind: CommittedTokenKind::Container,
        })
    }

    fn weight(&self, item: &Item, query: &str, used: Used) -> i64 {
        let kind = match item.kind.as_str() {
            "Game" => 38,
            "Contact" => 15,
            _ => 12,
        };
        let played = match item.attributes.get(&AttributeName::new(PLAYED_ATTRIBUTE)) {
            Some(Attribute::Integer { value, .. }) => u64::try_from(*value)
                .ok()
                .map(|seconds| UNIX_EPOCH + Duration::from_secs(seconds)),
            _ => None,
        };
        Score::new(query)
            .used(used)
            .name(&item.presentation_hints.primary)
            .kind(kind)
            .recent(played)
            .total()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(name: &str, last_played: Option<i64>) -> Game {
        Game {
            source: "test".to_string(),
            id: name.to_string(),
            name: name.to_string(),
            directory: "/games".into(),
            launch_link: None,
            art: None,
            cover: None,
            installed: true,
            running: false,
            size_bytes: Some(2_100_000_000),
            last_played,
            playtime_minutes: Some(150),
        }
    }

    #[test]
    fn a_running_game_says_so_in_words_and_in_its_status_and_an_idle_one_says_nothing() {
        let now = SystemTime::now();
        let mut running = game("Open", Some(5));
        running.running = true;
        let hints = item(running, false, now).presentation_hints;
        assert_eq!(hints.trailing[0], "running");
        let status = hints.gauges.status.expect("a running game has a status");
        assert_eq!(status.level, StatusLevel::Active);
        // The status names the marker that carries the word.
        assert_eq!(hints.trailing[status.text], "running");
        // Its size follows, still there.
        assert_eq!(hints.trailing.len(), 2);

        let idle = item(game("Closed", Some(5)), false, now).presentation_hints;
        assert!(idle.gauges.status.is_none());
        assert!(!idle.trailing.iter().any(|marker| marker == "running"));
    }

    #[test]
    fn home_leads_with_what_is_running_then_what_was_played_last() {
        let mut running = game("Open", Some(5));
        running.running = true;
        let games = vec![
            game("Never", None),
            running,
            game("Older", Some(10)),
            game("Newer", Some(20)),
        ];

        let listed = home(games.clone(), 0, SystemTime::now());

        let names: Vec<_> = listed
            .iter()
            .map(|item| &*item.presentation_hints.primary)
            .take(4)
            .collect();
        assert_eq!(names, ["Open", "Newer", "Older", "Installed games"]);
        assert_eq!(
            listed[3].presentation_hints.supporting,
            ["4 on this machine"]
        );
        assert!(
            listed
                .iter()
                .all(|item| item.presentation_hints.primary != "Friends")
        );
        let featured = panel(games, SystemTime::now()).unwrap();
        assert_eq!(featured.heading.value, "Open");
    }
}

#[cfg(test)]
mod running_tests {
    use super::*;
    use manifold_vocab::SourceResponse;

    /// A library of games, and nobody to play with.
    struct Library(Vec<Game>);

    impl SourceAccess for Library {
        fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
            match request.kind.0.as_str() {
                "game-list" => Ok(SourceResponse {
                    payload: Box::new(self.0.clone()),
                }),
                _ => Err(Unavailable::NotApplicable),
            }
        }
    }

    fn game(name: &str, running: bool) -> Game {
        Game {
            source: "test".to_string(),
            id: name.to_string(),
            name: name.to_string(),
            directory: "/games".into(),
            launch_link: None,
            art: None,
            cover: None,
            installed: true,
            running,
            size_bytes: None,
            last_played: None,
            playtime_minutes: None,
        }
    }

    fn names(result: SearchResult) -> Vec<String> {
        result
            .items
            .into_iter()
            .map(|item| item.presentation_hints.primary)
            .collect()
    }

    #[test]
    fn running_lists_the_games_that_are_open_and_no_one_else() {
        let library = Library(vec![
            game("Closed", false),
            game("Open", true),
            game("Also open", true),
        ]);
        let running = [ModifierId::from_str(RUNNING_MODIFIER)];
        let provider = GamesProvider::default();
        let mut open = names(provider.search("", &running, &library));
        open.sort();
        assert_eq!(open, ["Also open", "Open"]);
        // Typing still narrows within them.
        assert_eq!(
            names(provider.search("also", &running, &library)),
            ["Also open"]
        );
    }

    #[test]
    fn recent_lists_games_played_before_newest_first_and_friends_lists_only_people() {
        let mut old = game("Old", false);
        old.last_played = Some(100);
        let mut new = game("New", false);
        new.last_played = Some(900);
        let library = Library(vec![game("Never", false), old, new]);
        let provider = GamesProvider::default();
        let recent = [ModifierId::from_str(RECENT_MODIFIER)];
        assert_eq!(
            names(provider.search("", &recent, &library)),
            ["New", "Old"]
        );
        // The library has no people to list; games never appear under it.
        let friends = [ModifierId::from_str(FRIENDS_MODIFIER)];
        assert!(provider.search("", &friends, &library).items.is_empty());
        // People are not games.
        let both = [recent[0].clone(), friends[0].clone()];
        assert!(provider.search("", &both, &library).items.is_empty());
        assert_eq!(provider.modifier_candidates("").len(), 3);
    }

    #[test]
    fn running_is_offered_with_a_short_meaning() {
        let offered = GamesProvider::default().modifier_candidates("run");
        let [SigilCandidate::Modifier(running)] = offered.as_slice() else {
            panic!("one modifier: {offered:?}");
        };
        assert_eq!(running.label, "#running");
        assert_eq!(running.detail.as_deref(), Some("Open games"));
        assert!(GamesProvider::default().modifier_candidates("x").is_empty());
    }

    #[test]
    fn another_providers_modifier_makes_it_contribute_nothing() {
        let other = [ModifierId::from_str("files:hidden")];
        let library = Library(vec![game("Open", true)]);
        let result = GamesProvider::default().search("", &other, &library);
        assert!(result.items.is_empty());
    }
}
