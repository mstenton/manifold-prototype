//! The games domain (§4): what is installed and ready to play, whichever
//! library holds it.

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    time::SystemTime,
};

use manifold_protocols::{Game, GameListRequest};
use manifold_provider::{Provider, SearchResult, SourceAccess, age, name_tier};
use manifold_vocab::{
    Attribute, AttributeName, AttributeShape, CardVisual, Facet, FacetContract, IdentityKey, Item,
    ItemId, ModifierId, PresentationHints, Registrations, RequestKind, ScopeName, Section,
    SectionId, Sighting, SourceRequest, Unavailable, VisualProminence,
};

const PROVENANCE: &str = "games";
const GAME_FACET: &str = "game";
/// Marks the few shown first in an unfiltered list.
const RECENT_FACET: &str = "recently-played";
const SOURCE_ATTRIBUTE: &str = "game-source";
const ID_ATTRIBUTE: &str = "game-id";
const DIRECTORY_ATTRIBUTE: &str = "game-directory";
const LINK_ATTRIBUTE: &str = "game-link";
const RECENT_SECTION: &str = "games-recent";
const LIBRARY_SECTION: &str = "games-library";
const RECENT_SHOWN: usize = 3;

#[derive(Default)]
pub struct GamesProvider;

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
    let supporting = if history.is_empty() {
        "Never played".to_string()
    } else {
        history.join(" · ")
    };
    let mut facets = BTreeSet::from([Facet(GAME_FACET.to_string())]);
    if recent {
        facets.insert(Facet(RECENT_FACET.to_string()));
    }
    let text = |name: &str, value: String| (AttributeName::new(name), Attribute::Text(value));
    let link = game.launch_link.map(|link| text(LINK_ATTRIBUTE, link));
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
            glyph: "\u{f11b}".to_string(),
            primary: game.name,
            supporting: vec![supporting],
            bound_slots: Vec::new(),
            trailing: game.size_bytes.map(size).into_iter().collect(),
            visual: game.art.map(|image| CardVisual {
                image,
                prominence: VisualProminence::Prominent,
            }),
        },
    };
    item.attributes.extend(link);
    item
}

/// Most recently played first; the never played follow by name.
fn items(mut games: Vec<Game>, query: &str, now: SystemTime) -> Vec<Item> {
    let query = query.trim().to_lowercase();
    games.retain(|game| query.is_empty() || name_tier(&game.name, &query) > 0);
    games.sort_by_cached_key(|game| (Reverse(game.last_played), game.name.to_lowercase()));
    games
        .into_iter()
        .enumerate()
        .map(|(index, game)| {
            let recent = query.is_empty() && index < RECENT_SHOWN && game.last_played.is_some();
            item(game, recent, now)
        })
        .collect()
}

impl Provider for GamesProvider {
    fn registrations(&self) -> Registrations {
        Registrations {
            facets: vec![
                (Facet(GAME_FACET.to_string()), FacetContract::None),
                (Facet(RECENT_FACET.to_string()), FacetContract::None),
            ],
            attribute_names: vec![
                (AttributeName::new(SOURCE_ATTRIBUTE), AttributeShape::Text),
                (AttributeName::new(ID_ATTRIBUTE), AttributeShape::Text),
                (AttributeName::new(LINK_ATTRIBUTE), AttributeShape::Text),
                (
                    AttributeName::new(DIRECTORY_ATTRIBUTE),
                    AttributeShape::Path,
                ),
            ],
            scope: Some(ScopeName("games".to_string())),
            ..Registrations::default()
        }
    }

    fn sections(&self) -> Vec<Section> {
        [
            (RECENT_SECTION, "Recently played"),
            (LIBRARY_SECTION, "Installed"),
        ]
        .map(|(id, heading)| Section {
            id: SectionId(id.to_string()),
            heading: heading.to_string(),
            holds_in_search: false,
        })
        .to_vec()
    }

    fn section_for(&self, item: &Item) -> Option<SectionId> {
        let section = if item.facets.contains(&Facet(RECENT_FACET.to_string())) {
            RECENT_SECTION
        } else {
            LIBRARY_SECTION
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

    /// This Provider declares no Modifiers, so under one it contributes
    /// nothing (§10.1).
    fn search(
        &self,
        query: &str,
        modifiers: &[ModifierId],
        source: &dyn SourceAccess,
    ) -> SearchResult {
        if !modifiers.is_empty() {
            return SearchResult::default();
        }
        match installed_games(source) {
            Ok(games) => SearchResult {
                items: items(games, query, SystemTime::now()),
                reason: None,
            },
            Err(reason) => SearchResult {
                items: Vec::new(),
                reason: Some(reason),
            },
        }
    }

    /// Match tier in tens, as the other Providers weigh (§10.6).
    fn weight(&self, item: &Item, query: &str) -> i64 {
        name_tier(
            &item.presentation_hints.primary,
            &query.trim().to_lowercase(),
        ) * 10
            + 5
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
            size_bytes: Some(2_100_000_000),
            last_played,
            playtime_minutes: Some(150),
        }
    }

    #[test]
    fn the_unfiltered_list_leads_with_what_was_played_last() {
        let games = vec![
            game("Never", None),
            game("Older", Some(10)),
            game("Newer", Some(20)),
        ];
        let listed = items(games.clone(), "", SystemTime::now());
        assert_eq!(
            listed
                .iter()
                .map(|item| &*item.presentation_hints.primary)
                .collect::<Vec<_>>(),
            ["Newer", "Older", "Never"]
        );
        let recent = Facet(RECENT_FACET.to_string());
        assert!(listed[0].facets.contains(&recent));
        assert!(!listed[2].facets.contains(&recent));
        assert_eq!(listed[0].presentation_hints.trailing, ["2.1 GB"]);

        let found = items(games, "old", SystemTime::now());
        assert_eq!(found.len(), 1);
        assert!(!found[0].facets.contains(&recent));
    }
}
