//! The games domain (§4): what is installed and ready to play, who is known
//! there, and the parts of a library worth going to, whichever library it is.

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, OnceLock},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use manifold_protocols::{
    Contact, ContactListRequest, Game, GameCatalog, GameCatalogRequest, GameClient,
    GameClientRequest, GameCollection, GameCollectionsRequest, GameListRequest,
};
use manifold_provider::{
    Presents, Provider, SearchResult, SigilCandidate, SourceAccess, age,
    score::{Score, Used, matched},
};
use manifold_vocab::{
    Attribute, AttributeName, AttributeShape, CardKey, CardVisual, CommittedToken,
    CommittedTokenKind, Detail, Facet, FacetContract, Gauges, IdentityKey, Item, ItemId, Modifier,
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
const PLAYTIME_ATTRIBUTE: &str = "game-playtime";
const SIZE_ATTRIBUTE: &str = "game-size";
const LINK_ATTRIBUTE: &str = "game-link";
/// Marks a game that is running now.
const RUNNING_FACET: &str = "running";
const RUNNING_MODIFIER: &str = "games:running";
const RECENT_MODIFIER: &str = "games:recent";
const FRIENDS_MODIFIER: &str = "games:friends";
const INSTALLED_MODIFIER: &str = "games:installed";
const UNINSTALLED_MODIFIER: &str = "games:uninstalled";
/// Marks a game that is owned and not on this machine.
const UNINSTALLED_FACET: &str = "game-uninstalled";
/// Marks the offer to start the library's client.
const CLIENT_FACET: &str = "game-client";
const CLIENT_SECTION: &str = "games-client";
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
const RECENT_SECTION: &str = "games-recent";
const LIBRARY_SECTION: &str = "games-library";
const PLACES_SECTION: &str = "games-places";
const RECENT_SHOWN: usize = 3;
const INSTALLED: &str = "installed";
const FRIENDS: &str = "friends";
const FAVOURITES: &str = "favourites";
const COLLECTIONS: &str = "collections";
/// The library's client, as somewhere to go into.
const CLIENT: &str = "client";
/// A container for one collection is named by this and the collection's name.
const COLLECTION_PREFIX: &str = "collection:";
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

fn catalog(source: &dyn SourceAccess) -> Result<GameCatalog, Unavailable> {
    source
        .source(&SourceRequest {
            kind: RequestKind("game-catalog".into()),
            payload: Box::new(GameCatalogRequest),
        })?
        .payload
        .downcast::<GameCatalog>()
        .map(|catalog| *catalog)
        .map_err(|_| Unavailable::Failed)
}

/// The library's client, if the library has one that can be told about.
fn client(source: &dyn SourceAccess) -> Option<GameClient> {
    source
        .source(&SourceRequest {
            kind: RequestKind("game-client".into()),
            payload: Box::new(GameClientRequest),
        })
        .ok()
        .and_then(|response| response.payload.downcast::<GameClient>().ok())
        .map(|client| *client)
}

/// The person's groups, which cost far less than the catalog.
fn collections(source: &dyn SourceAccess) -> Result<Vec<GameCollection>, Unavailable> {
    source
        .source(&SourceRequest {
            kind: RequestKind("game-collections".into()),
            payload: Box::new(GameCollectionsRequest),
        })?
        .payload
        .downcast::<Vec<GameCollection>>()
        .map(|collections| *collections)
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
        badge: None,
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
fn container(name: &str, label: &str, glyph: &str, holds: Option<String>) -> Item {
    plain(
        format!("games-container:{name}"),
        "Directory",
        CONTAINER_FACET,
        vec![text(CONTAINER_ATTRIBUTE, name)],
        (glyph, label, holds),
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
    } else if !game.installed {
        std::iter::once("Not installed".to_string())
            .chain(history.iter().cloned())
            .collect::<Vec<_>>()
            .join(" · ")
    } else if history.is_empty() {
        "Never played".to_string()
    } else {
        history.join(" · ")
    };
    let mut facets = BTreeSet::from([Facet(GAME_FACET.to_string())]);
    if !game.installed {
        facets.insert(Facet(UNINSTALLED_FACET.to_string()));
    }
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
    let installed = game.installed;
    let (playtime_minutes, size_bytes) = (game.playtime_minutes, game.size_bytes);
    let mut item = Item {
        identity: ItemId::from_str(&format!("game:{}:{}", game.source, game.id)),
        // What a game affords differs: one here is played, one only owned
        // is installed, and the Adapter keys its default on the kind.
        kind: if installed { "Game" } else { "UninstalledGame" }.to_string(),
        facets,
        attributes: BTreeMap::from([
            text(SOURCE_ATTRIBUTE, game.source),
            text(ID_ATTRIBUTE, game.id),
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
                .chain((!installed).then(|| "not installed".to_string()))
                .chain(game.size_bytes.map(size))
                .collect(),
            visual: game.art.map(|image| CardVisual {
                image,
                prominence: VisualProminence::Prominent,
                badge: None,
            }),
        },
    };
    item.attributes.extend(link);
    item.attributes.extend(played);
    for (name, value, unit) in [
        (PLAYTIME_ATTRIBUTE, playtime_minutes, "minutes"),
        (SIZE_ATTRIBUTE, size_bytes, "bytes"),
    ] {
        if let Some(value) = value {
            item.attributes.insert(
                AttributeName::new(name),
                Attribute::Integer {
                    value: value as i64,
                    unit: Unit::new(unit),
                },
            );
        }
    }
    if installed {
        item.attributes.insert(
            AttributeName::new(DIRECTORY_ATTRIBUTE),
            Attribute::Path(game.directory),
        );
    }
    item
}

/// What a person can narrow by, read from the Modifiers in a request.
#[derive(Default)]
struct Filters {
    running: bool,
    recent: bool,
    friends: bool,
    installed: bool,
    uninstalled: bool,
    /// Each a genre name every game must have.
    genres: Vec<String>,
    /// Each a set of game ids every game must be in.
    collections: Vec<BTreeSet<String>>,
}

impl Filters {
    /// Takes a Modifier that needs no catalog to understand; false if it is
    /// not one.
    fn take_fixed(&mut self, modifier: &ModifierId) -> bool {
        let is = |id: &str| *modifier == ModifierId::from_str(id);
        for (id, flag) in [
            (RUNNING_MODIFIER, &mut self.running),
            (RECENT_MODIFIER, &mut self.recent),
            (FRIENDS_MODIFIER, &mut self.friends),
            (INSTALLED_MODIFIER, &mut self.installed),
            (UNINSTALLED_MODIFIER, &mut self.uninstalled),
        ] {
            if is(id) {
                *flag = true;
                return true;
            }
        }
        false
    }

    /// Takes a genre or a collection, by what the catalog says there is.
    fn take_listed(&mut self, modifier: &ModifierId, catalog: &GameCatalog) -> bool {
        if let Some(collection) = catalog
            .collections
            .iter()
            .find(|collection| collection_modifier(&collection.name) == *modifier)
        {
            self.collections
                .push(collection.ids.iter().cloned().collect());
            return true;
        }
        let genre = catalog
            .genres
            .values()
            .flatten()
            .find(|genre| genre_modifier(genre) == *modifier);
        match genre {
            Some(genre) => {
                self.genres.push(genre.clone());
                true
            }
            None => false,
        }
    }

    fn lists_owned(&self) -> bool {
        !self.installed
            && !self.running
            && (self.uninstalled || !self.genres.is_empty() || !self.collections.is_empty())
    }

    fn admits(&self, game: &Game, genres: &BTreeMap<String, Vec<String>>) -> bool {
        (!self.running || game.running)
            && (!self.recent || game.last_played.is_some())
            && (!self.installed || game.installed)
            && (!self.uninstalled || !game.installed)
            && self.genres.iter().all(|wanted| {
                genres
                    .get(&game.id)
                    .is_some_and(|genres| genres.contains(wanted))
            })
            && self.collections.iter().all(|ids| ids.contains(&game.id))
    }
}

fn genre_modifier(name: &str) -> ModifierId {
    ModifierId::from_str(&format!("games:genre:{name}"))
}

fn collection_modifier(name: &str) -> ModifierId {
    ModifierId::from_str(&format!("games:collection:{name}"))
}

/// A name as it is typed after `#`: lowercase, words joined by dashes.
fn slug(name: &str) -> String {
    name.to_lowercase()
        .split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

/// The library's client, running: somewhere to go into, for the people and
/// pages that are its own.
fn client_container(client: &GameClient, friends: usize) -> Item {
    let holds = if friends > 0 {
        format!("Running · {friends} friends")
    } else {
        "Running".to_string()
    };
    let mut item = container(CLIENT, &client.name, "\u{f1e6}", Some(holds));
    item.facets.insert(Facet(CLIENT_FACET.to_string()));
    item
}

/// The offer to start the library's client, when it is not running. Its
/// default is to start it, which a client that is up has no use for.
fn client_item(client: &GameClient) -> Item {
    let mut item = plain(
        "game-place:client".to_string(),
        "Place",
        PLACE_FACET,
        vec![text(PLACE_ATTRIBUTE, "library")],
        (
            "\u{f1e6}",
            &format!("Start {}", client.name),
            Some("Not running".to_string()),
        ),
    );
    item.facets.insert(Facet(CLIENT_FACET.to_string()));
    item
}

/// Most recently played first; the never played follow by name.
fn ordered(mut games: Vec<Game>, query: &str) -> Vec<Game> {
    games.retain(|game| query.is_empty() || matched(&game.name, query) > 0);
    // What is here before what is only owned, then the most recently played.
    games.sort_by_cached_key(|game| {
        (
            !game.installed,
            Reverse(game.last_played),
            game.name.to_lowercase(),
        )
    });
    games
}

/// The home screen: what is running, what was played last, and the ways in.
fn home(
    games: Vec<Game>,
    collections: &[GameCollection],
    friends: usize,
    now: SystemTime,
    client: Option<GameClient>,
) -> Vec<Item> {
    let installed = games.len();
    let (running, idle): (Vec<Game>, Vec<Game>) = ordered(games, "")
        .into_iter()
        .partition(|game| game.running);
    // The last three played, what is open being the latest of all; more than
    // three open are all shown.
    let missing = RECENT_SHOWN.saturating_sub(running.len());
    let mut items: Vec<Item> = running
        .into_iter()
        .chain(
            idle.into_iter()
                .filter(|game| game.last_played.is_some())
                .take(missing),
        )
        .map(|game| item(game, true, now))
        .collect();
    let favourites = collections
        .iter()
        .any(|collection| collection.favourite && !collection.ids.is_empty());
    let others = collections
        .iter()
        .filter(|collection| !collection.favourite && !collection.ids.is_empty())
        .count();
    if favourites {
        items.push(container(
            FAVOURITES,
            "Favourites",
            "\u{f005}",
            Some("Starred".to_string()),
        ));
    }
    items.push(container(
        INSTALLED,
        "Installed",
        "\u{f11b}",
        Some(format!("{installed} on this machine")),
    ));
    if others > 0 {
        items.push(container(
            COLLECTIONS,
            "Collections",
            "\u{f1b3}",
            Some(format!("{others} groups")),
        ));
    }
    // One entry for the client, which is a place to go into when it is up and
    // the thing to start when it is not.
    items.extend(client.map(|client| {
        if client.running {
            client_container(&client, friends)
        } else {
            client_item(&client)
        }
    }));
    items
}

/// A panel of plain values: a heading, the glyph standing for it (or its
/// picture), and the rows that have something to say. A row with no value is
/// left out and not shown empty.
fn spec(
    heading: &str,
    glyph: &str,
    image: Option<std::path::PathBuf>,
    rows: impl IntoIterator<Item = (&'static str, Option<String>)>,
) -> PanelSpec {
    let fixed = |value: String| PanelValue {
        value,
        binding: None,
    };
    PanelSpec {
        heading: fixed(heading.to_string()),
        visual: Some(PanelVisual {
            arrangement: None,
            glyph: glyph.to_string(),
            prominence: VisualProminence::Prominent,
            image: fixed(
                image
                    .map(|path| path.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            ),
            window: None,
        }),
        fields: rows
            .into_iter()
            .filter_map(|(label, value)| {
                Some(PanelField {
                    label: label.to_string(),
                    value: fixed(value?),
                    progress: None,
                })
            })
            .collect(),
    }
}

/// What a set of installed games adds up to. A sum of nothing is not shown as
/// "0 h played": it is left out.
fn tally(games: &[Game]) -> [(&'static str, Option<String>); 2] {
    let sum = |each: fn(&Game) -> Option<u64>| {
        Some(games.iter().filter_map(each).sum::<u64>()).filter(|sum| *sum > 0)
    };
    [
        ("Played", sum(|game| game.playtime_minutes).map(playtime)),
        ("On disk", sum(|game| game.size_bytes).map(size)),
    ]
}

/// The root panel is about what is happening now: the running game, or, when
/// nothing is, the library as a whole. It never features the game played last,
/// which the first row of *Recently played* already is, one line below.
fn panel(games: Vec<Game>, now: SystemTime) -> Option<PanelSpec> {
    if let Some(game) = games.iter().find(|game| game.running).cloned() {
        // "Running for 42 minutes" when the library can say how long, so that
        // the panel tells of this session and the Played row of all of them.
        let status = match game.running_since.and_then(|since| age(since, now)) {
            Some(elapsed) if elapsed.ends_with(" ago") => {
                format!("Running for {}", elapsed.trim_end_matches(" ago"))
            }
            Some(_) => "Just started".to_string(),
            None => "Running".to_string(),
        };
        return Some(spec(
            &game.name,
            "\u{f11b}",
            game.cover.or(game.art),
            [
                ("Status", Some(status)),
                ("Played", game.playtime_minutes.map(playtime)),
                ("Size", game.size_bytes.map(size)),
            ],
        ));
    }
    if games.is_empty() {
        return None;
    }
    let last = games
        .iter()
        .filter_map(|game| game.last_played)
        .max()
        .and_then(|time| age(time, now));
    let [played, disk] = tally(&games);
    Some(spec(
        "Library",
        "\u{f11b}",
        None,
        [
            ("Installed", Some(games.len().to_string())),
            played,
            disk,
            ("Last session", last),
        ],
    ))
}

/// What the Provider knows of the place a container stands for, for the panel
/// of the Layer drilled into it (§9.4): a panel describes where you are, so
/// each container says what is in it and not what is in the library.
struct Place<'a> {
    games: &'a [Game],
    groups: &'a [GameCollection],
    people: usize,
    client_running: Option<bool>,
}

fn container_panel(name: &str, label: &str, glyph: &str, place: &Place) -> Option<PanelSpec> {
    // A group's games, and the part of them that is installed. Owning a game
    // is not having it, and a group holds both.
    let members = |wanted: &dyn Fn(&GameCollection) -> bool| {
        let ids: BTreeSet<&str> = place
            .groups
            .iter()
            .filter(|group| wanted(group))
            .flat_map(|group| group.ids.iter().map(String::as_str))
            .collect();
        let here: Vec<Game> = place
            .games
            .iter()
            .filter(|game| ids.contains(game.id.as_str()))
            .cloned()
            .collect();
        let [played, disk] = tally(&here);
        spec(
            label,
            glyph,
            None,
            [
                ("Games", Some(ids.len().to_string())),
                ("Installed", Some(here.len().to_string())),
                played,
                disk,
            ],
        )
    };
    Some(match name {
        INSTALLED => {
            let [played, disk] = tally(place.games);
            let unplayed = place
                .games
                .iter()
                .filter(|game| game.last_played.is_none())
                .count();
            spec(
                label,
                glyph,
                None,
                [
                    ("Games", Some(place.games.len().to_string())),
                    played,
                    disk,
                    ("Never played", (unplayed > 0).then(|| unplayed.to_string())),
                ],
            )
        }
        FAVOURITES => members(&|group| group.favourite),
        COLLECTIONS => {
            let groups: Vec<_> = place
                .groups
                .iter()
                .filter(|group| !group.favourite && !group.ids.is_empty())
                .collect();
            let games: BTreeSet<&str> = groups
                .iter()
                .flat_map(|group| group.ids.iter().map(String::as_str))
                .collect();
            spec(
                label,
                glyph,
                None,
                [
                    ("Groups", Some(groups.len().to_string())),
                    ("Games grouped", Some(games.len().to_string())),
                ],
            )
        }
        FRIENDS => spec(
            label,
            glyph,
            None,
            [("People", Some(place.people.to_string()))],
        ),
        CLIENT => spec(
            label,
            glyph,
            None,
            [
                (
                    "Status",
                    place
                        .client_running
                        .map(|up| if up { "Running" } else { "Not running" }.to_string()),
                ),
                (
                    "People",
                    (place.people > 0).then(|| place.people.to_string()),
                ),
            ],
        ),
        other => {
            let group = other.strip_prefix(COLLECTION_PREFIX)?;
            members(&|collection| !collection.favourite && collection.name == group)
        }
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
    fn ranks(&self) -> Option<&dyn manifold_provider::Ranks> {
        Some(self)
    }

    fn completes(&self) -> Option<&dyn manifold_provider::Completes> {
        Some(self)
    }

    fn relates(&self) -> Option<&dyn manifold_provider::Relates> {
        Some(self)
    }

    fn arranges(&self) -> Option<&dyn manifold_provider::Arranges> {
        Some(self)
    }

    fn browses(&self) -> Option<&dyn manifold_provider::Browses> {
        Some(self)
    }

    fn presents(&self) -> Option<&dyn manifold_provider::Presents> {
        Some(self)
    }

    fn initialize(&self, source: Arc<dyn SourceAccess>) {
        let _ = self.source.set(source);
    }

    fn registrations(&self) -> Registrations {
        Registrations {
            facets: [
                GAME_FACET,
                RECENT_FACET,
                RUNNING_FACET,
                UNINSTALLED_FACET,
                CLIENT_FACET,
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
                    AttributeName::new(PLAYTIME_ATTRIBUTE),
                    AttributeShape::Integer,
                ),
                (AttributeName::new(SIZE_ATTRIBUTE), AttributeShape::Integer),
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

    fn search(
        &self,
        query: &str,
        modifiers: &[ModifierId],
        source: &dyn SourceAccess,
    ) -> SearchResult {
        let query = query.trim().to_lowercase();
        let now = SystemTime::now();
        let mut filters = Filters::default();
        let listed: Vec<&ModifierId> = modifiers
            .iter()
            .filter(|modifier| !filters.take_fixed(modifier))
            .collect();
        // The catalog costs more than the list, so it is read only when
        // something needs it: a genre or collection, owned games, or typed
        // text, which is looked for among everything owned.
        let wanted = !listed.is_empty()
            || filters.uninstalled
            || (modifiers.is_empty() && !query.is_empty());
        let catalog = wanted.then(|| catalog(source));
        if !listed.is_empty() {
            let Some(Ok(catalog)) = &catalog else {
                return SearchResult::default();
            };
            // A Modifier that is neither fixed nor listed is another
            // Provider's, and cannot be honoured (§10.1).
            if !listed
                .iter()
                .all(|modifier| filters.take_listed(modifier, catalog))
            {
                return SearchResult::default();
            }
        }
        // People are not games: a game filter and `#friends` together are
        // nothing at all.
        if filters.friends {
            if modifiers.len() > 1 {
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
        if !modifiers.is_empty() {
            let owned = catalog.as_ref().and_then(|catalog| catalog.as_ref().ok());
            let mut games = if filters.uninstalled {
                Vec::new()
            } else {
                match installed_games(source) {
                    Ok(games) => games,
                    Err(reason) => return found(Err(reason)),
                }
            };
            if filters.lists_owned() {
                games.extend(
                    owned
                        .map(|catalog| catalog.uninstalled.clone())
                        .unwrap_or_default(),
                );
            }
            let none = BTreeMap::new();
            let genres = owned.map_or(&none, |catalog| &catalog.genres);
            games.retain(|game| filters.admits(game, genres));
            return found(Ok(ordered(games, &query)
                .into_iter()
                .map(|game| item(game, false, now))
                .collect()));
        }
        let owned = catalog
            .and_then(Result::ok)
            .map(|catalog| catalog.uninstalled)
            .unwrap_or_default();
        found(installed_games(source).map(|games| {
            // People are an extra: a library that cannot list them still
            // lists its games.
            let people = contacts(source).unwrap_or_default();
            if query.is_empty() {
                let groups = collections(source).unwrap_or_default();
                return home(games, &groups, people.len(), now, client(source));
            }
            let games = games.into_iter().chain(owned).collect();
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
}

impl manifold_provider::Ranks for GamesProvider {
    fn weight(&self, item: &Item, query: &str, used: Used) -> i64 {
        let kind = match item.kind.as_str() {
            "Game" => 38,
            // Owned and not here ranks below what is, and above people.
            "UninstalledGame" => 30,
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

impl manifold_provider::Completes for GamesProvider {
    fn modifier_candidates(&self, partial: &str) -> Vec<SigilCandidate> {
        let mut taken = BTreeSet::new();
        let mut offered = Vec::new();
        let mut offer =
            |id: ModifierId, name: String, glyph: &str, title: String, detail: String| {
                if name.starts_with(partial) && taken.insert(name.clone()) {
                    offered.push(SigilCandidate::Modifier(
                        Modifier::new(id, &format!("#{name}"), glyph)
                            .titled(&title)
                            .about(&detail),
                    ));
                }
            };
        for (id, name, glyph, detail) in [
            (RUNNING_MODIFIER, "running", "\u{f144}", "Open games"),
            (RECENT_MODIFIER, "recent", "\u{f1da}", "Played before"),
            (FRIENDS_MODIFIER, "friends", "\u{f0c0}", "People"),
            (
                INSTALLED_MODIFIER,
                "installed",
                "\u{f11b}",
                "On this machine",
            ),
            (
                UNINSTALLED_MODIFIER,
                "uninstalled",
                "\u{f019}",
                "Owned, not installed",
            ),
        ] {
            offer(
                ModifierId::from_str(id),
                name.to_string(),
                glyph,
                name.to_string(),
                detail.to_string(),
            );
        }
        // Collections and genres are the person's and the library's, so they
        // are read, and a name already taken keeps its first meaning.
        let Some(Ok(catalog)) = self.source.get().map(|source| catalog(source.as_ref())) else {
            return offered;
        };
        for collection in &catalog.collections {
            offer(
                collection_modifier(&collection.name),
                slug(&collection.name),
                "\u{f1b3}",
                format!("collection:{}", slug(&collection.name)),
                format!("{} games", collection.ids.len()),
            );
        }
        let genres: BTreeSet<&String> = catalog.genres.values().flatten().collect();
        for genre in genres {
            offer(
                genre_modifier(genre),
                slug(genre),
                "\u{f02b}",
                format!("genre:{}", slug(genre)),
                genre.clone(),
            );
        }
        offered
    }
}

impl manifold_provider::Relates for GamesProvider {
    fn sighting(&self, item: &Item) -> Option<Sighting> {
        match item.attributes.get(&AttributeName::new(LINK_ATTRIBUTE)) {
            Some(Attribute::Text(link)) => {
                Some(Sighting::Recognised(IdentityKey::Link(link.clone())))
            }
            _ => None,
        }
    }
}

impl manifold_provider::Arranges for GamesProvider {
    fn sections(&self) -> Vec<Section> {
        [
            (RECENT_SECTION, "Recently played"),
            (LIBRARY_SECTION, "Library"),
            (CLIENT_SECTION, "Launcher"),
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
        } else if has(CLIENT_FACET) {
            CLIENT_SECTION
        } else if has(RUNNING_FACET) || has(RECENT_FACET) {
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
}

impl manifold_provider::Browses for GamesProvider {
    fn children(
        &self,
        parent: &Item,
        query: &str,
        modifiers: &[ModifierId],
    ) -> Option<SearchResult> {
        if parent.provenance != PROVENANCE {
            return None;
        }
        let Some(Attribute::Text(name)) = parent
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
        // Games by what they are, listed as they are drilled into.
        let games = |ids: Option<BTreeSet<String>>| -> Result<Vec<Item>, Unavailable> {
            let mut games = installed_games(source)?;
            // What is only owned is in a group too, and costs a read of the
            // catalog, which is paid for by going in and not by being shown.
            if ids.is_some() {
                games.extend(
                    catalog(source)
                        .map(|catalog| catalog.uninstalled)
                        .unwrap_or_default(),
                );
            }
            if let Some(ids) = &ids {
                games.retain(|game| ids.contains(&game.id));
            }
            Ok(ordered(games, &query)
                .into_iter()
                .map(|game| child(item(game, false, now)))
                .collect())
        };
        let members = |wanted: &dyn Fn(&GameCollection) -> bool| -> BTreeSet<String> {
            collections(source)
                .unwrap_or_default()
                .into_iter()
                .filter(|collection| wanted(collection))
                .flat_map(|collection| collection.ids)
                .collect()
        };
        Some(found(match name.as_str() {
            FRIENDS => contacts(source).map(|mut people| {
                people.retain(|person| query.is_empty() || matched(&person.name, &query) > 0);
                people.sort_by_cached_key(|person| person.name.to_lowercase());
                people.into_iter().map(contact_item).map(child).collect()
            }),
            FAVOURITES => games(Some(members(&|collection| collection.favourite))),
            COLLECTIONS => collections(source).map(|groups| {
                groups
                    .into_iter()
                    .filter(|group| !group.favourite && !group.ids.is_empty())
                    .filter(|group| query.is_empty() || matched(&group.name, &query) > 0)
                    .map(|group| {
                        child(container(
                            &format!("{COLLECTION_PREFIX}{}", group.name),
                            &group.name,
                            "\u{f1b3}",
                            None,
                        ))
                    })
                    .collect()
            }),
            // The client's own people and pages, now that it is up.
            CLIENT => contacts(source).map(|people| {
                let friends = (!people.is_empty()
                    && (query.is_empty() || matched("friends", &query) > 0))
                    .then(|| {
                        child(container(
                            FRIENDS,
                            "Friends",
                            "\u{f0c0}",
                            Some(format!("{} people", people.len())),
                        ))
                    });
                friends
                    .into_iter()
                    .chain(place_items(&query).map(child))
                    .collect()
            }),
            INSTALLED => games(None),
            other => {
                let group = other.strip_prefix(COLLECTION_PREFIX)?;
                games(Some(members(&|collection| {
                    !collection.favourite && collection.name == group
                })))
            }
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
}

impl Presents for GamesProvider {
    /// What the library says of a game: where it is from, whether it is
    /// here, how long it has been played and how big it is, and its genres and
    /// collections from the catalog (§13.1).
    fn details(&self, item: &Item, source: &dyn SourceAccess) -> Vec<Detail> {
        if !item.facets.contains(&Facet(GAME_FACET.to_string())) {
            return Vec::new();
        }
        let detail = |label: &str, value: String| Detail {
            label: label.to_string(),
            value,
        };
        let text = |name: &str| match item.attributes.get(&AttributeName::new(name)) {
            Some(Attribute::Text(value)) => Some(value.clone()),
            _ => None,
        };
        let integer = |name: &str| match item.attributes.get(&AttributeName::new(name)) {
            Some(Attribute::Integer { value, .. }) => Some(*value),
            _ => None,
        };
        let has = |facet: &str| item.facets.contains(&Facet(facet.to_string()));
        let mut said = Vec::new();
        if let Some(source_name) = text(SOURCE_ATTRIBUTE) {
            let mut letters = source_name.chars();
            let shown: String = letters
                .next()
                .map(|first| first.to_uppercase().chain(letters).collect())
                .unwrap_or_default();
            said.push(detail("Library", shown));
        }
        let status = if has(RUNNING_FACET) {
            "Running"
        } else if has(UNINSTALLED_FACET) {
            "Not installed"
        } else {
            "Installed"
        };
        said.push(detail("Status", status.to_string()));
        if let Some(minutes) = integer(PLAYTIME_ATTRIBUTE).and_then(|m| u64::try_from(m).ok()) {
            said.push(detail(
                "Playtime",
                if minutes < 60 {
                    format!("{minutes} min")
                } else {
                    format!("{:.1} h", minutes as f64 / 60.0)
                },
            ));
        }
        if let Some(when) =
            integer(PLAYED_ATTRIBUTE).and_then(|seconds| age(seconds, SystemTime::now()))
        {
            said.push(detail("Last played", when));
        }
        if let Some(bytes) = integer(SIZE_ATTRIBUTE).and_then(|b| u64::try_from(b).ok()) {
            said.push(detail("Size", size(bytes)));
        }
        if let Some(Attribute::Path(directory)) = item
            .attributes
            .get(&AttributeName::new(DIRECTORY_ATTRIBUTE))
        {
            said.push(detail(
                "Installed at",
                directory.to_string_lossy().into_owned(),
            ));
        }
        // The catalog costs more than the list, so it is asked only here.
        if let (Some(id), Ok(catalog)) = (text(ID_ATTRIBUTE), catalog(source)) {
            if let Some(genres) = catalog.genres.get(&id).filter(|genres| !genres.is_empty()) {
                said.push(detail("Genres", genres.join(", ")));
            }
            let held: Vec<&str> = catalog
                .collections
                .iter()
                .filter(|collection| collection.ids.contains(&id))
                .map(|collection| collection.name.as_str())
                .collect();
            if !held.is_empty() {
                said.push(detail("Collections", held.join(", ")));
            }
        }
        said
    }
    fn context_panel(&self, container: Option<&Item>) -> Option<PanelSpec> {
        if !ours(container) {
            return None;
        }
        let source = self.source.get()?.as_ref();
        let games = installed_games(source).ok()?;
        // The root is the library's own; a container is the place it names.
        let Some(container) = container else {
            return panel(games, SystemTime::now());
        };
        let Some(Attribute::Text(name)) = container
            .attributes
            .get(&AttributeName::new(CONTAINER_ATTRIBUTE))
        else {
            return None;
        };
        // Only what the place needs is read: a group list is cheap, and people
        // and the client are asked after only where they are shown.
        let groups = collections(source).unwrap_or_default();
        let hint = &container.presentation_hints;
        let people = match name.as_str() {
            FRIENDS | CLIENT => contacts(source).map_or(0, |people| people.len()),
            _ => 0,
        };
        let client_running = (name == CLIENT)
            .then(|| client(source).map(|client| client.running))
            .flatten();
        container_panel(
            name,
            &hint.primary,
            &hint.glyph,
            &Place {
                games: &games,
                groups: &groups,
                people,
                client_running,
            },
        )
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
            running_since: None,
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

        let listed = home(games.clone(), &[], 0, SystemTime::now(), None);

        let names: Vec<_> = listed
            .iter()
            .map(|item| &*item.presentation_hints.primary)
            .take(4)
            .collect();
        assert_eq!(names, ["Open", "Newer", "Older", "Installed"]);
        assert_eq!(
            listed[3].presentation_hints.supporting,
            ["4 on this machine"]
        );
        assert!(
            listed
                .iter()
                .all(|item| item.presentation_hints.primary != "Friends")
        );
        let featured = panel(games.clone(), SystemTime::now()).unwrap();
        assert_eq!(featured.heading.value, "Open");
        assert_eq!(featured.fields[0].value.value, "Running");

        // When the library can say when the session began, the panel says how
        // long ago, as live as the panel is read.
        let mut timed = games.clone();
        let now = SystemTime::now();
        let seconds = now.duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        timed.iter_mut().for_each(|game| {
            game.running_since = game.running.then_some(seconds - 42 * 60);
        });
        let featured = panel(timed, now).unwrap();
        assert_eq!(featured.fields[0].value.value, "Running for 42 minutes");

        // With nothing running, the panel is the library, and does not repeat
        // the game played last, which is the first row below it.
        let idle: Vec<Game> = games.into_iter().filter(|game| !game.running).collect();
        let summary = panel(idle, SystemTime::now()).unwrap();
        assert_eq!(summary.heading.value, "Library");
        assert_eq!(summary.fields[0].label, "Installed");
        assert_eq!(summary.fields[0].value.value, "3");
        assert!(panel(Vec::new(), SystemTime::now()).is_none());
    }
}

#[cfg(test)]
mod running_tests {
    use super::*;
    use manifold_provider::Completes;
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
            running_since: None,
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
        assert_eq!(provider.modifier_candidates("").len(), 5);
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

#[cfg(test)]
mod catalog_tests {
    use super::*;
    use manifold_protocols::GameCollection;
    use manifold_provider::{Arranges, Completes, Ranks};
    use manifold_vocab::SourceResponse;

    struct Steam {
        installed: Vec<Game>,
        catalog: GameCatalog,
        client_running: bool,
    }

    impl SourceAccess for Steam {
        fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
            let payload: Box<dyn std::any::Any + Send + Sync> = match request.kind.0.as_str() {
                "game-list" => Box::new(self.installed.clone()),
                "game-catalog" => Box::new(self.catalog.clone()),
                "game-client" => Box::new(GameClient {
                    name: "Steam".to_string(),
                    running: self.client_running,
                }),
                _ => return Err(Unavailable::NotApplicable),
            };
            Ok(SourceResponse { payload })
        }
    }

    fn game(id: &str, name: &str, installed: bool, last_played: Option<i64>) -> Game {
        Game {
            source: "test".to_string(),
            id: id.to_string(),
            name: name.to_string(),
            installed,
            last_played,
            ..Game::default()
        }
    }

    fn library(client_running: bool) -> Steam {
        let owned = game("2", "Owned Rogue", false, Some(50));
        let other = game("3", "Owned Racer", false, None);
        Steam {
            installed: vec![game("1", "Installed Rogue", true, Some(900))],
            catalog: GameCatalog {
                uninstalled: vec![owned, other],
                genres: BTreeMap::from([
                    ("1".into(), vec!["RPG".into(), "Indie".into()]),
                    ("2".into(), vec!["RPG".into()]),
                    ("3".into(), vec!["Racing".into(), "Free to Play".into()]),
                ]),
                collections: vec![GameCollection {
                    favourite: false,
                    name: "Co-op Night".to_string(),
                    ids: vec!["1".into(), "3".into()],
                }],
            },
            client_running,
        }
    }

    fn names(modifiers: &[ModifierId], query: &str, library: &Steam) -> Vec<String> {
        GamesProvider::default()
            .search(query, modifiers, library)
            .items
            .into_iter()
            .map(|item| item.presentation_hints.primary)
            .collect()
    }

    fn provider_with(library: Steam) -> GamesProvider {
        let provider = GamesProvider::default();
        provider.initialize(Arc::new(library));
        provider
    }

    #[test]
    fn typed_text_reaches_owned_games_after_the_installed_ones_and_says_so() {
        let steam = library(true);
        assert_eq!(
            names(&[], "rogue", &steam),
            ["Installed Rogue", "Owned Rogue"]
        );
        let found = GamesProvider::default().search("owned rogue", &[], &steam);
        let owned = &found.items[0];
        assert_eq!(owned.kind, "UninstalledGame");
        assert!(owned.facets.contains(&Facet(UNINSTALLED_FACET.to_string())));
        assert!(owned.presentation_hints.supporting[0].starts_with("Not installed"));
        assert!(
            owned
                .presentation_hints
                .trailing
                .contains(&"not installed".to_string())
        );
        // Nothing of the install folder, which it has none of.
        assert!(
            !owned
                .attributes
                .contains_key(&AttributeName::new(DIRECTORY_ATTRIBUTE))
        );
    }

    #[test]
    fn installed_and_uninstalled_narrow_to_one_side() {
        let steam = library(true);
        let installed = [ModifierId::from_str(INSTALLED_MODIFIER)];
        let uninstalled = [ModifierId::from_str(UNINSTALLED_MODIFIER)];
        assert_eq!(names(&installed, "", &steam), ["Installed Rogue"]);
        // Played ones first, then by name.
        assert_eq!(
            names(&uninstalled, "", &steam),
            ["Owned Rogue", "Owned Racer"]
        );
        let both = [installed[0].clone(), uninstalled[0].clone()];
        assert!(names(&both, "", &steam).is_empty());
    }

    #[test]
    fn a_genre_and_a_collection_are_read_from_the_catalog_and_intersect() {
        let steam = library(true);
        let rpg = [genre_modifier("RPG")];
        // Everything owned that is an RPG, installed or not.
        assert_eq!(names(&rpg, "", &steam), ["Installed Rogue", "Owned Rogue"]);
        let owned_rpg = [
            genre_modifier("RPG"),
            ModifierId::from_str(UNINSTALLED_MODIFIER),
        ];
        assert_eq!(names(&owned_rpg, "", &steam), ["Owned Rogue"]);
        let coop = [collection_modifier("Co-op Night")];
        assert_eq!(names(&coop, "", &steam), ["Installed Rogue", "Owned Racer"]);
        let coop_rpg = [collection_modifier("Co-op Night"), genre_modifier("RPG")];
        assert_eq!(names(&coop_rpg, "", &steam), ["Installed Rogue"]);
        // A genre nothing has, and another Provider's modifier, are nothing.
        assert!(names(&[genre_modifier("Horror")], "", &steam).is_empty());
        assert!(names(&[ModifierId::from_str("files:hidden")], "", &steam).is_empty());
    }

    #[test]
    fn genres_and_collections_are_offered_as_typed_names_and_the_first_claim_stands() {
        let provider = provider_with(library(true));
        let labels = |partial: &str| -> Vec<String> {
            provider
                .modifier_candidates(partial)
                .into_iter()
                .map(|candidate| match candidate {
                    SigilCandidate::Modifier(modifier) => modifier.label,
                    other => panic!("{other:?}"),
                })
                .collect()
        };
        assert_eq!(labels("co"), ["#co-op-night"]);
        assert_eq!(labels("free"), ["#free-to-play"]);
        assert!(labels("").contains(&"#rpg".to_string()));
        assert!(labels("").contains(&"#uninstalled".to_string()));
        // A genre cannot take a name that is already taken.
        let mut steam = library(true);
        steam
            .catalog
            .genres
            .insert("9".into(), vec!["Recent".into()]);
        let provider = provider_with(steam);
        let recent: Vec<_> = provider
            .modifier_candidates("recent")
            .into_iter()
            .map(|candidate| match candidate {
                SigilCandidate::Modifier(modifier) => modifier.id,
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(recent, [ModifierId::from_str(RECENT_MODIFIER)]);
    }

    #[test]
    fn a_client_that_is_down_is_the_thing_to_start_and_one_that_is_up_is_a_place_to_go() {
        let home = |running: bool| -> Vec<String> {
            GamesProvider::default()
                .search("", &[], &library(running))
                .items
                .into_iter()
                .map(|item| item.presentation_hints.primary)
                .collect()
        };
        // Last, in its own section: one entry either way.
        assert_eq!(home(false).last().map(String::as_str), Some("Start Steam"));
        assert_eq!(home(true).last().map(String::as_str), Some("Steam"));
        assert!(!home(true).iter().any(|name| name.starts_with("Start ")));
        assert!(!home(false).iter().any(|name| name == "Steam"));
        let down = GamesProvider::default().search("", &[], &library(false));
        let offer = down.items.last().unwrap();
        assert!(offer.facets.contains(&Facet(CLIENT_FACET.to_string())));
        // It opens the library, which starts the client when it is asked.
        assert_eq!(
            offer.attributes.get(&AttributeName::new(PLACE_ATTRIBUTE)),
            Some(&Attribute::Text("library".to_string()))
        );
        let section = GamesProvider::default().section_for(offer);
        assert_eq!(section, Some(SectionId(CLIENT_SECTION.to_string())));
    }

    #[test]
    fn owned_games_rank_below_installed_ones_and_above_people() {
        let provider = GamesProvider::default();
        let steam = library(true);
        let found = provider.search("rogue", &[], &steam).items;
        let weight = |item: &Item| provider.weight(item, "rogue", Used::default());
        assert!(weight(&found[0]) > weight(&found[1]));
    }

    #[test]
    fn the_first_section_is_the_last_three_played_and_what_is_open_counts_among_them() {
        let played = |id: &str, at: i64, running: bool| {
            let mut game = game(id, id, true, Some(at));
            game.running = running;
            game
        };
        let names = |games: Vec<Game>| -> Vec<String> {
            home(games, &[], 0, SystemTime::now(), None)
                .into_iter()
                .filter(|item| item.facets.contains(&Facet(RECENT_FACET.to_string())))
                .map(|item| item.presentation_hints.primary)
                .collect()
        };
        let idle = |count: i64| (0..count).map(|n| played(&format!("g{n}"), 100 + n, false));
        // Newest first, three of them.
        assert_eq!(names(idle(5).collect()), ["g4", "g3", "g2"]);
        // One open is the latest of the three, so two more, not three.
        let mut with_one = vec![played("open", 1, true)];
        with_one.extend(idle(5));
        assert_eq!(names(with_one), ["open", "g4", "g3"]);
        // More than three open are all shown, and nothing else is.
        let four: Vec<Game> = (0..4)
            .map(|n| played(&format!("o{n}"), n, true))
            .chain(idle(3))
            .collect();
        assert_eq!(names(four).len(), 4);
        // A game never played is not recent.
        assert!(names(vec![game("new", "new", true, None)]).is_empty());
    }

    /// Four games, two of them installed, and a group of three of them.
    fn shelf() -> (Vec<Game>, Vec<GameCollection>) {
        let mut hades = game("1", "Hades", true, Some(900));
        hades.playtime_minutes = Some(600);
        hades.size_bytes = Some(15_000_000_000);
        let mut celeste = game("2", "Celeste", true, None);
        celeste.playtime_minutes = Some(90);
        celeste.size_bytes = Some(1_200_000_000);
        let groups = vec![
            GameCollection {
                favourite: true,
                name: "Favourites".to_string(),
                ids: vec!["1".into()],
            },
            GameCollection {
                favourite: false,
                name: "Co-op".to_string(),
                ids: vec!["1".into(), "3".into(), "4".into()],
            },
        ];
        (vec![hades, celeste], groups)
    }

    fn rows(panel: &PanelSpec) -> Vec<(String, String)> {
        panel
            .fields
            .iter()
            .map(|field| (field.label.clone(), field.value.value.clone()))
            .collect()
    }

    fn row(label: &str, value: &str) -> (String, String) {
        (label.to_string(), value.to_string())
    }

    #[test]
    fn each_container_has_a_panel_that_says_what_is_in_it() {
        let (games, groups) = shelf();
        let place = Place {
            games: &games,
            groups: &groups,
            people: 25,
            client_running: Some(true),
        };
        let panel = |name: &str| container_panel(name, "Label", "g", &place).unwrap();

        // Installed: its own sums, and what was never opened.
        let installed = panel(INSTALLED);
        assert_eq!(installed.heading.value, "Label");
        assert_eq!(
            rows(&installed),
            [
                row("Games", "2"),
                row("Played", "11 h played"),
                row("On disk", "16.2 GB"),
                row("Never played", "1"),
            ]
        );
        // A collection counts what it owns and what of it is here, and sums
        // only the installed part, so it does not claim a size it cannot know.
        assert_eq!(
            rows(&panel("collection:Co-op")),
            [
                row("Games", "3"),
                row("Installed", "1"),
                row("Played", "10 h played"),
                row("On disk", "15.0 GB"),
            ]
        );
        assert_eq!(
            rows(&panel(FAVOURITES)),
            [
                row("Games", "1"),
                row("Installed", "1"),
                row("Played", "10 h played"),
                row("On disk", "15.0 GB"),
            ]
        );
        // The list of groups counts groups and not favourites among them, and
        // a game in two groups once.
        assert_eq!(
            rows(&panel(COLLECTIONS)),
            [row("Groups", "1"), row("Games grouped", "3")]
        );
        assert_eq!(rows(&panel(FRIENDS)), [row("People", "25")]);
        assert_eq!(
            rows(&panel(CLIENT)),
            [row("Status", "Running"), row("People", "25")]
        );
        // A name nobody here made is no place of this Provider's.
        assert!(container_panel("elsewhere", "x", "g", &place).is_none());
        // A group that has gone leaves an empty one, not a borrowed one.
        assert_eq!(rows(&panel("collection:Gone"))[0], row("Games", "0"));
    }

    /// Asked for through the Provider, as Core asks: the container is the one
    /// drilled into, and the panel is that place's and not the library's.
    #[test]
    fn the_panel_follows_the_container_drilled_into() {
        struct Shelf(Vec<Game>, Vec<GameCollection>);
        impl SourceAccess for Shelf {
            fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
                let payload: Box<dyn std::any::Any + Send + Sync> = match request.kind.0.as_str() {
                    "game-list" => Box::new(self.0.clone()),
                    "game-collections" => Box::new(self.1.clone()),
                    _ => return Err(Unavailable::NotApplicable),
                };
                Ok(SourceResponse { payload })
            }
        }
        let (games, groups) = shelf();
        let provider = GamesProvider::default();
        provider.initialize(Arc::new(Shelf(games, groups)));

        let root = provider.context_panel(None).unwrap();
        assert_eq!(root.heading.value, "Library");
        let group = container("collection:Co-op", "Co-op", "\u{f1b3}", None);
        let inside = provider.context_panel(Some(&group)).unwrap();
        assert_eq!(inside.heading.value, "Co-op");
        assert_eq!(inside.fields[0].label, "Games");
        assert_eq!(inside.fields[0].value.value, "3");
        // Something that is not a container of this Provider's has no panel
        // from it.
        let game = item(game("1", "Hades", true, None), false, SystemTime::now());
        assert!(provider.context_panel(Some(&game)).is_none());
    }

    #[test]
    fn favourites_and_collections_are_in_the_library_when_there_are_any() {
        let group = |name: &str, favourite: bool, ids: &[&str]| GameCollection {
            favourite,
            name: name.to_string(),
            ids: ids.iter().map(|id| id.to_string()).collect(),
        };
        let labels = |groups: &[GameCollection]| -> Vec<String> {
            home(Vec::new(), groups, 0, SystemTime::now(), None)
                .into_iter()
                .filter(|item| item.facets.contains(&Facet(CONTAINER_FACET.to_string())))
                .map(|item| item.presentation_hints.primary)
                .collect()
        };
        assert_eq!(labels(&[]), ["Installed"]);
        let some = [
            group("Favourites", true, &["1"]),
            group("Co-op", false, &["1"]),
        ];
        assert_eq!(labels(&some), ["Favourites", "Installed", "Collections"]);
        // Empty groups are nothing to open.
        let empty = [group("Favourites", true, &[]), group("Co-op", false, &[])];
        assert_eq!(labels(&empty), ["Installed"]);
    }

    struct Library;
    impl SourceAccess for Library {
        fn source(&self, _: &SourceRequest) -> Result<manifold_vocab::SourceResponse, Unavailable> {
            Ok(manifold_vocab::SourceResponse {
                payload: Box::new(GameCatalog {
                    uninstalled: Vec::new(),
                    genres: BTreeMap::from([(
                        "Hades".to_string(),
                        vec!["Action".to_string(), "Roguelike".to_string()],
                    )]),
                    collections: vec![manifold_protocols::GameCollection {
                        name: "Favourites".to_string(),
                        favourite: true,
                        ids: vec!["Hades".to_string()],
                    }],
                }),
            })
        }
    }

    #[test]
    fn a_game_states_its_history_size_and_catalog_entries() {
        let mut played = game("Hades", "Hades", true, Some(0));
        played.directory = "/games".into();
        played.playtime_minutes = Some(150);
        played.size_bytes = Some(15_000_000_000);
        let said: Vec<(String, String)> = GamesProvider::default()
            .details(&item(played, false, SystemTime::now()), &Library)
            .into_iter()
            .map(|d| (d.label, d.value))
            .collect();
        let value = |label: &str| {
            said.iter()
                .find(|(l, _)| l == label)
                .map(|(_, v)| v.as_str())
        };
        assert_eq!(value("Library"), Some("Test"));
        assert_eq!(value("Status"), Some("Installed"));
        assert_eq!(value("Playtime"), Some("2.5 h"));
        assert_eq!(value("Size"), Some("15.0 GB"));
        assert_eq!(value("Installed at"), Some("/games"));
        assert_eq!(value("Genres"), Some("Action, Roguelike"));
        assert_eq!(value("Collections"), Some("Favourites"));
    }

    #[test]
    fn a_game_still_states_what_it_knows_when_the_catalog_will_not_answer() {
        let said = GamesProvider::default().details(
            &item(game("Hades", "Hades", true, None), false, SystemTime::now()),
            &manifold_provider::NoSource,
        );
        assert!(said.iter().any(|d| d.label == "Status"));
        assert!(!said.iter().any(|d| d.label == "Genres"));
    }
}
