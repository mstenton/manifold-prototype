//! The media players running now (§4), each its own card. What is playing in
//! one of them is that card's, apart from any library (§4.1).

use std::collections::{BTreeMap, BTreeSet};

use manifold_protocols::{Player, PlayerListRequest};
use manifold_provider::{
    Arranges, Provider, SearchResult, SourceAccess,
    score::{Score, Used},
};
use manifold_vocab::{
    Attribute, AttributeName, AttributeShape, Facet, FacetContract, Item, ItemId, LiveOrdering,
    LiveResultSet, ModifierId, PresentationHints, Registrations, RequestKind, ScopeName,
    SourceRequest, SubscriptionName, Unavailable,
};

const PROVENANCE: &str = "players";
const PLAYER_FACET: &str = "media-player";
const ID_ATTRIBUTE: &str = "player-id";
const STATE_ATTRIBUTE: &str = "player-state";

pub struct PlayersProvider;

fn item(player: Player) -> Item {
    let state: Vec<&str> = [
        (player.playing, "playing"),
        (player.can_play_pause, "toggle"),
        (player.can_next, "next"),
        (player.can_previous, "previous"),
    ]
    .into_iter()
    .filter_map(|(holds, name)| holds.then_some(name))
    .collect();
    let text = |name: &str, value: String| (AttributeName::new(name), Attribute::Text(value));
    // The song is what is looked for; the player says whose it is.
    let (primary, supporting) = if player.title.is_empty() {
        (player.name.clone(), Vec::new())
    } else {
        let by: Vec<String> = [player.artist, player.name]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect();
        (player.title, vec![by.join(" · ")])
    };
    Item {
        identity: ItemId::from_str(&format!("player:{}", player.id)),
        kind: "MediaPlayer".to_string(),
        facets: BTreeSet::from([Facet(PLAYER_FACET.to_string())]),
        attributes: BTreeMap::from([
            text(ID_ATTRIBUTE, player.id),
            text("player-owner", player.owner),
            text(STATE_ATTRIBUTE, state.join(",")),
        ]),
        provenance: PROVENANCE.to_string(),
        presentation_hints: PresentationHints {
            found_in: None,
            gauges: Default::default(),
            glyph: if player.playing {
                "\u{f04b}"
            } else {
                "\u{f04c}"
            }
            .to_string(),
            primary,
            supporting,
            bound_slots: Vec::new(),
            trailing: Vec::new(),
            visual: None,
        },
    }
}

impl Provider for PlayersProvider {
    fn ranks(&self) -> Option<&dyn manifold_provider::Ranks> {
        Some(self)
    }

    fn arranges(&self) -> Option<&dyn Arranges> {
        Some(self)
    }

    fn registrations(&self) -> Registrations {
        Registrations {
            facets: vec![(Facet(PLAYER_FACET.to_string()), FacetContract::None)],
            attribute_names: vec![
                (AttributeName::new("player-owner"), AttributeShape::Text),
                (AttributeName::new(ID_ATTRIBUTE), AttributeShape::Text),
                (AttributeName::new(STATE_ATTRIBUTE), AttributeShape::Text),
            ],
            scope: Some(ScopeName(PROVENANCE.to_string())),
            scope_card: Some(manifold_vocab::ScopeCard::new("\u{f025}", "Players")),
            // Asked for by name: a passing search is for things to open (§8.5).
            addressed_only: true,
            ..Registrations::default()
        }
    }

    fn search(
        &self,
        query: &str,
        modifiers: &[ModifierId],
        source: &dyn SourceAccess,
    ) -> SearchResult {
        // None are declared, so any forwarded one cannot be honoured.
        if !modifiers.is_empty() {
            return SearchResult::default();
        }
        let players = source
            .source(&SourceRequest {
                kind: RequestKind("player-list".into()),
                payload: Box::new(PlayerListRequest),
            })
            .and_then(|response| {
                response
                    .payload
                    .downcast::<Vec<Player>>()
                    .map_err(|_| Unavailable::Failed)
            });
        let players = match players {
            Ok(players) => *players,
            Err(reason) => {
                return SearchResult {
                    items: Vec::new(),
                    reason: Some(reason),
                };
            }
        };
        let query = query.to_lowercase();
        SearchResult {
            items: players
                .into_iter()
                .filter(|player| {
                    let words = format!("{} {} {}", player.name, player.title, player.artist)
                        .to_lowercase();
                    query.split_whitespace().all(|word| words.contains(word))
                })
                .map(item)
                .collect(),
            reason: None,
        }
    }
}

impl manifold_provider::Ranks for PlayersProvider {
    /// A player's name is new each time it starts, so there is nothing to learn.
    fn usage_key(&self, _: &Item) -> Option<Vec<u8>> {
        None
    }
    fn weight(&self, item: &Item, query: &str, used: Used) -> i64 {
        Score::new(query)
            .used(used)
            .name(&item.presentation_hints.primary)
            .kind(10)
            .total()
    }
}

impl Arranges for PlayersProvider {
    fn live_result_sets(&self) -> Vec<LiveResultSet> {
        vec![LiveResultSet {
            section: None,
            subscription: SubscriptionName("players.changed".into()),
            ordering: LiveOrdering::Stable,
        }]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use manifold_vocab::SourceResponse;

    struct Two;

    impl SourceAccess for Two {
        fn source(&self, _: &SourceRequest) -> Result<SourceResponse, Unavailable> {
            let player = |id: &str, title: &str, playing| Player {
                id: id.to_string(),
                owner: ":1.5".into(),
                can_play_pause: true,
                name: id.to_string(),
                playing,
                title: title.to_string(),
                artist: "Aria".to_string(),
                can_next: true,
                can_previous: false,
            };
            Ok(SourceResponse {
                payload: Box::new(vec![player("vlc", "Dawn", true), player("web", "", false)]),
            })
        }
    }

    #[test]
    fn a_player_is_found_by_its_song_or_its_name() {
        let found = PlayersProvider.search("dawn", &[], &Two).items;
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].presentation_hints.primary, "Dawn");
        assert_eq!(found[0].presentation_hints.supporting, ["Aria · vlc"]);
        let all = PlayersProvider.search("", &[], &Two).items;
        assert_eq!(all[1].presentation_hints.primary, "web");
    }
}
