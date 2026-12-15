//! Audio composes two independent sources. Each view leases only what it lists (§4.6, §6.2).
mod balance;
mod devices;
mod nodes;
mod paths;
mod scenes;
use manifold_protocols::{OUTPUTS_CHANGED, SETTINGS_CHANGED};
use manifold_provider::{Completes, SigilCandidate};
use manifold_vocab::{Conditions, Meaning, Modifier, Section, SectionId};
use std::collections::BTreeMap;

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

const PROVENANCE: &str = "audio";
const PLAYER_FACET: &str = "media-player";
const ID_ATTRIBUTE: &str = "player-id";
const STATE_ATTRIBUTE: &str = "player-state";

#[derive(Default)]
pub struct AudioProvider {
    pub cycle: Vec<String>,
    pub scenes: BTreeMap<String, Vec<scenes::Goal>>,
    pub media_targets: BTreeMap<String, String>,
}
pub use manifold_protocols::OUTPUTS_CHANGED as AUDIO_SUBSCRIPTION;
pub use nodes::refresh_pins;

fn item(mut player: Player) -> Item {
    for field in [&mut player.name, &mut player.title, &mut player.artist] {
        *field = field.split_whitespace().collect::<Vec<_>>().join(" ");
        field.retain(|c| !c.is_control());
    }
    let state: Vec<&str> = [
        (player.playing, "playing"),
        (player.volume.is_some_and(|v| v < 100000), "volume-up"),
        (player.volume.is_some_and(|v| v > 0), "volume-down"),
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
        let by: Vec<String> = [player.artist, player.name.clone()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect();
        (player.title, vec![by.join(" · ")])
    };
    let mut trailing = Vec::new();
    let mut gauges = manifold_vocab::Gauges::default();
    if let Some(pos) = player.position_us {
        let clock = |us: u64| format!("{}:{:02}", us / 60000000, us / 1000000 % 60);
        if let Some(end) = player.duration_us.filter(|v| *v > 0) {
            trailing.push(format!("{} / {}", clock(pos.min(end)), clock(end)));
            gauges.meter = Some(manifold_vocab::Meter {
                permille: ((pos.min(end) as u128 * 1000) / end as u128) as u16,
                text: 0,
            });
        } else {
            trailing.push(clock(pos));
        }
    }
    if let Some(volume) = player.volume {
        trailing.push(format!("Player {}%", volume / 1000));
    }
    if player.last_started {
        trailing.push("Last playing".into());
    }
    Item {
        identity: ItemId::from_str(&format!("player:{}", player.id)),
        kind: "MediaPlayer".to_string(),
        facets: std::iter::once(Facet(PLAYER_FACET.into()))
            .chain(player.last_started.then(|| Facet("audio-last".into())))
            .chain(player.playing.then(|| Facet("audio-playing".into())))
            .collect(),
        attributes: BTreeMap::from([
            text("player-identity", player.name.clone()),
            text(ID_ATTRIBUTE, player.id),
            text("player-owner", player.owner),
            text("player-desktop", player.desktop),
            text(STATE_ATTRIBUTE, state.join(",")),
        ]),
        provenance: PROVENANCE.to_string(),
        presentation_hints: PresentationHints {
            found_in: None,
            gauges,
            glyph: if player.playing {
                "\u{f04b}"
            } else {
                "\u{f04c}"
            }
            .to_string(),
            primary,
            supporting,
            bound_slots: Vec::new(),
            trailing,
            visual: player.artwork.map(|image| manifold_vocab::CardVisual {
                image,
                prominence: manifold_vocab::VisualProminence::Accessory,
                badge: None,
            }),
        },
    }
}

impl Provider for AudioProvider {
    fn relates(&self) -> Option<&dyn manifold_provider::Relates> {
        Some(self)
    }
    fn browses(&self) -> Option<&dyn manifold_provider::Browses> {
        Some(self)
    }
    fn ranks(&self) -> Option<&dyn manifold_provider::Ranks> {
        Some(self)
    }

    fn arranges(&self) -> Option<&dyn Arranges> {
        Some(self)
    }

    fn completes(&self) -> Option<&dyn Completes> {
        Some(self)
    }

    fn registrations(&self) -> Registrations {
        Registrations {
            facets: [
                PLAYER_FACET,
                "audio-playing",
                "audio-last",
                "audio-output",
                "audio-input",
                "audio-stream",
                "audio-bus",
                "audio-recording",
                "audio-path",
                "audio-diagnostics",
                "audio-choice",
                "audio-scene",
                "scene-ready",
                "audio-balance",
                "audio-setting",
                "audio-preference",
                "audio-device",
                "audio-meter",
                "audio-cycle",
                manifold_vocab::LIVE_FACET,
                "audio-movable",
                "audio-app",
                "container",
                "level",
                "stereo-level",
                "mute",
                "default",
            ]
            .map(|name| (Facet(name.into()), FacetContract::None))
            .into(),
            relation_names: vec![manifold_vocab::RelationName::new("media-volume")],
            attribute_names: [
                "player-desktop",
                "related-player",
                "related-owner",
                "related-desktop",
                "explicit-endpoint",
                "player-owner",
                ID_ATTRIBUTE,
                STATE_ATTRIBUTE,
                "output-id",
                "output-state",
                "audio-generation",
                "audio-serial",
                "audio-application",
                "audio-stream-application",
                "audio-index",
                "audio-port-device",
                "audio-members",
                "scene-changes",
                "balance-binding",
                "balance-target",
            ]
            .map(|name| (AttributeName::new(name), AttributeShape::Text))
            .into(),
            scope: Some(ScopeName(PROVENANCE.into())),
            scope_card: Some(manifold_vocab::ScopeCard::new("\u{f028}", "Audio")),
            ..Default::default()
        }
    }

    fn search(&self, query: &str, mods: &[ModifierId], source: &dyn SourceAccess) -> SearchResult {
        self.search_scoped(
            query,
            mods,
            &Conditions::default(),
            source,
            usize::MAX,
            false,
        )
    }

    fn search_scoped(
        &self,
        query: &str,
        mods: &[ModifierId],
        conditions: &Conditions,
        source: &dyn SourceAccess,
        _: usize,
        addressed: bool,
    ) -> SearchResult {
        if !mods.is_empty() {
            return SearchResult::default();
        }
        let mut result = SearchResult::default();
        if wants(OUTPUTS_CHANGED, conditions, addressed)
            || wants(SETTINGS_CHANGED, conditions, addressed)
        {
            result = if requires(conditions, "audio-balance") {
                balance::search(query, source)
            } else if requires(conditions, "audio-scene") {
                scenes::search(&self.scenes, query, source)
            } else if requires(conditions, "audio-cycle") {
                nodes::cycle(&self.cycle, query, source)
            } else {
                let mut items = nodes::search(query, source, conditions);
                if addressed || requires(conditions, "audio-output") {
                    nodes::dashboard(&mut items.items);
                }
                items
            };
        }
        if wants("players.changed", conditions, addressed) {
            let players = players(query, source, requires(conditions, "audio-playing"));
            result.items.extend(players.items);
            result.reason = result.reason.or(players.reason);
        }
        result
    }
}

fn requires(c: &Conditions, name: &str) -> bool {
    c.facet(&Facet(name.into())) == Some(true)
}
fn wants(name: &str, c: &Conditions, addressed: bool) -> bool {
    if requires(c, "audio-setting") {
        return name == SETTINGS_CHANGED;
    }
    if name == manifold_protocols::BALANCE_CHANGED {
        return requires(c, "audio-balance");
    }
    let outputs = [
        "audio-balance",
        "audio-scene",
        "audio-setting",
        "audio-meter",
        "audio-cycle",
        "audio-device",
        "audio-app",
        "audio-output",
        "audio-input",
        "audio-stream",
        "audio-bus",
        "audio-recording",
        "audio-path",
        "audio-diagnostics",
    ]
    .iter()
    .any(|f| requires(c, f));
    match name {
        OUTPUTS_CHANGED => {
            (addressed || outputs)
                && !requires(c, PLAYER_FACET)
                && !requires(c, "audio-playing")
                && !requires(c, "audio-last")
        }
        "players.changed" => !outputs,
        _ => false,
    }
}

impl Completes for AudioProvider {
    fn modifier_candidates(&self, partial: &str) -> Vec<SigilCandidate> {
        [
            (
                "balance",
                "audio-balance",
                "Balance two independent targets",
            ),
            ("outputs", "audio-output", "Playback destinations"),
            (
                "meters",
                "audio-meter",
                "Visible output meters, add #inputs and a unique name to activate a microphone",
            ),
            ("inputs", "audio-input", "Capture sources"),
            (
                "cycle",
                "audio-cycle",
                "Saved endpoints in configured order",
            ),
            ("paths", "audio-path", "Read-only signal paths"),
            (
                "scenes",
                "audio-scene",
                "Preview named levels and mute states",
            ),
            ("settings", "audio-setting", "Audio policy settings"),
            ("devices", "audio-device", "Profiles and ports"),
            ("apps", "audio-app", "Applications with audio streams"),
            ("streams", "audio-stream", "Playback and capture streams"),
            ("recording", "audio-recording", "Active capture clients"),
            ("buses", "audio-bus", "Virtual endpoints"),
            (
                "diagnostics",
                "audio-diagnostics",
                "Audio status and routing",
            ),
            ("players", PLAYER_FACET, "Media players"),
            (
                "last",
                "audio-last",
                "Last player observed starting or resuming",
            ),
            ("playing", "audio-playing", "Playing now"),
        ]
        .into_iter()
        .filter(|(name, _, _)| name.starts_with(partial))
        .map(|(name, facet, detail)| {
            SigilCandidate::Modifier(
                Modifier::new(
                    ModifierId::from_str(&format!("audio:{name}")),
                    &format!("#{name}"),
                    "\u{f028}",
                )
                .about(detail)
                .meaning(Meaning::Facet {
                    facet: Facet(facet.into()),
                    present: true,
                }),
            )
        })
        .collect()
    }
}

fn player_list(source: &dyn SourceAccess) -> Result<Vec<Player>, Unavailable> {
    source
        .source(&SourceRequest {
            kind: RequestKind("player-list".into()),
            payload: Box::new(PlayerListRequest),
        })
        .and_then(|response| {
            response
                .payload
                .downcast::<Vec<Player>>()
                .map_err(|_| Unavailable::Failed)
        })
        .map(|players| *players)
}
fn players(query: &str, source: &dyn SourceAccess, playing: bool) -> SearchResult {
    let players = match player_list(source) {
        Ok(players) => players,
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
            .filter(|player| !playing || player.playing)
            .filter(|player| {
                let words =
                    format!("{} {} {}", player.name, player.title, player.artist).to_lowercase();
                query.split_whitespace().all(|word| words.contains(word))
            })
            .map(item)
            .collect(),
        reason: None,
    }
}
impl manifold_provider::Ranks for AudioProvider {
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

impl Arranges for AudioProvider {
    fn sections(&self) -> Vec<Section> {
        [
            ("audio-outputs", "Audio outputs"),
            ("audio-paths", "Signal paths"),
            ("audio-balances", "Balance pairs"),
            ("audio-scenes", "Scenes"),
            ("audio-settings", "Settings"),
            ("audio-devices", "Devices"),
            ("audio-inputs", "Inputs"),
            ("audio-streams", "Streams"),
            ("players", "Players"),
        ]
        .map(|(id, heading)| Section {
            id: SectionId(id.into()),
            heading: heading.into(),
            holds_in_search: false,
        })
        .into()
    }
    fn section_for(&self, item: &Item) -> Option<SectionId> {
        Some(SectionId(
            match item.kind.as_str() {
                "AudioOutput" => "audio-outputs",
                "AudioPath" => "audio-paths",
                "AudioBalance" => "audio-balances",
                "AudioScene" => "audio-scenes",
                "AudioSetting" => "audio-settings",
                "AudioDevice" | "AudioProfile" | "AudioPort" => "audio-devices",
                "AudioInput" => "audio-inputs",
                "MediaPlayer" => "players",
                _ => "audio-streams",
            }
            .into(),
        ))
    }
    fn live_result_sets(&self) -> Vec<LiveResultSet> {
        [
            OUTPUTS_CHANGED,
            SETTINGS_CHANGED,
            "players.changed",
            manifold_protocols::BALANCE_CHANGED,
        ]
        .map(|name| LiveResultSet {
            section: None,
            subscription: SubscriptionName(name.into()),
            ordering: LiveOrdering::Stable,
        })
        .into()
    }
    fn watches_listing(
        &self,
        subscription: &SubscriptionName,
        conditions: &Conditions,
        addressed: bool,
        _: Option<&Item>,
    ) -> bool {
        wants(&subscription.0, conditions, addressed)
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
                desktop: String::new(),
                album: String::new(),
                artwork: None,
                art_url: String::new(),
                position_us: None,
                duration_us: None,
                rate_milli: 1000,
                volume: None,
                last_started: false,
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
        let mixed =
            AudioProvider::default().search_scoped("", &[], &Conditions::default(), &Two, 10, true);
        assert_eq!(mixed.items.len(), 2);
        assert!(mixed.reason.is_some());
        assert_eq!(players("", &Two, true).items.len(), 1);
        let found = AudioProvider::default().search("dawn", &[], &Two).items;
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].presentation_hints.primary, "Dawn");
        assert_eq!(found[0].presentation_hints.supporting, ["Aria · vlc"]);
        let all = AudioProvider::default().search("", &[], &Two).items;
        assert_eq!(all[1].presentation_hints.primary, "web");
    }

    #[test]
    fn duplicate_desktops_and_replaced_owners_do_not_steal_transport() {
        let mut players = player_list(&Two).unwrap();
        let link = manifold_protocols::PlayerAssociation {
            id: "vlc".into(),
            owner: ":1.5".into(),
            desktop: "org.example".into(),
        };
        assert!(!link.holds(&players));
        players[0].desktop = link.desktop.clone();
        assert!(link.holds(&players));
        players[1].desktop = link.desktop.clone();
        assert!(!link.holds(&players));
        assert!(players.iter().all(|p| p.can_play_pause));
        players.pop();
        players[0].owner = ":1.99".into();
        assert!(!link.holds(&players));
    }
}
