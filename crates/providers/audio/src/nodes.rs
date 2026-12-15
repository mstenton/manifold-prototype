use super::*;
use manifold_protocols::{
    AUDIO_GRAPH, AudioGraph, AudioInventory, AudioNode, FULL_LEVEL, NodeClass,
};

pub(super) fn search(
    query: &str,
    source: &dyn SourceAccess,
    conditions: &Conditions,
) -> SearchResult {
    let graph = if requires(conditions, "audio-setting") {
        source
            .source(&SourceRequest {
                kind: RequestKind(manifold_protocols::AUDIO_SETTINGS.into()),
                payload: Box::new(manifold_protocols::AudioSettingsInventory),
            })
            .and_then(|r| {
                r.payload
                    .downcast::<AudioGraph>()
                    .map_err(|_| Unavailable::Failed)
            })
    } else {
        inventory(source)
    };
    render(graph, conditions, query)
}
pub(super) fn inventory(source: &dyn SourceAccess) -> Result<Box<AudioGraph>, Unavailable> {
    source
        .source(&SourceRequest {
            kind: RequestKind(AUDIO_GRAPH.into()),
            payload: Box::new(AudioInventory),
        })
        .and_then(|r| {
            r.payload
                .downcast::<AudioGraph>()
                .map_err(|_| Unavailable::Failed)
        })
}
fn render(
    graph: Result<Box<AudioGraph>, Unavailable>,
    conditions: &Conditions,
    query: &str,
) -> SearchResult {
    let graph = match graph {
        Ok(g) => g,
        Err(reason) => {
            return SearchResult {
                items: vec![],
                reason: Some(reason),
            };
        }
    };
    if requires(conditions, "audio-setting") {
        return devices::settings(&graph, query);
    }
    if requires(conditions, "audio-path") {
        return paths::list(&graph, query);
    }
    if requires(conditions, "audio-device") {
        return devices::list(&graph.devices, None, query);
    }
    if requires(conditions, "audio-app") {
        return groups(&graph, query);
    }
    if requires(conditions, "audio-meter") {
        return meters(&graph, query, conditions);
    }
    let names: BTreeMap<_, _> = graph
        .nodes
        .iter()
        .map(|n| (n.target.live.serial, n.description.clone()))
        .collect();
    let mut outputs: Vec<_> = graph
        .nodes
        .into_iter()
        .filter(|n| n.class != NodeClass::Processor)
        .collect();
    let mut counts = BTreeMap::new();
    for n in outputs
        .iter()
        .filter(|n| matches!(n.class, NodeClass::Input | NodeClass::Output))
    {
        *counts
            .entry((n.class == NodeClass::Input, n.target.key.0.clone()))
            .or_insert(0) += 1
    }
    outputs.sort_by_key(|n| Some(&n.target.key) != graph.effective_default.as_ref());
    let query = query.to_lowercase();
    let items = outputs
        .into_iter()
        .map(|n| {
            let input = n.class == NodeClass::Input;
            let stream = matches!(n.class, NodeClass::Playback | NodeClass::Capture);
            let unique = stream || counts[&(input, n.target.key.0.clone())] == 1;
            let (effective, configured) = if input {
                (&graph.effective_input, &graph.configured_input)
            } else {
                (&graph.effective_default, &graph.configured_default)
            };
            let default = !stream && unique && Some(&n.target.key) == effective.as_ref();
            let mut extra = Vec::new();
            if !stream && unique && Some(&n.target.key) == configured.as_ref() {
                extra.push("Configured default".into());
            }
            if stream {
                let capture = n.class == NodeClass::Capture;
                extra.push(
                    match (capture, n.monitor, n.running) {
                        (_, true, _) => "Monitor or filter",
                        (true, _, true) => "Active capture",
                        (true, _, false) => "Idle capture",
                        (false, _, true) => "Playing",
                        _ => "Idle playback",
                    }
                    .into(),
                );
                let ends = if capture { &n.sources } else { &n.downstream };
                let destinations = ends
                    .iter()
                    .filter_map(|o| names.get(&o.serial))
                    .cloned()
                    .collect::<Vec<_>>();
                extra.push(if destinations.is_empty() {
                    "No observed endpoint".into()
                } else {
                    destinations.join(", ")
                });
                if let Some(app) = &n.application {
                    extra.push(app.clone());
                }
            }
            if requires(conditions, "audio-diagnostics") {
                extra.push(n.target.key.0.clone());
                if let Some([left, right]) = n.capabilities.stereo_levels {
                    extra.push(format!(
                        "Left {}% · Right {}%",
                        left as f64 / 1000.,
                        right as f64 / 1000.
                    ));
                } else {
                    extra.push("Independent stereo needs front left and front right".into());
                }
                if !n.capabilities.write_level {
                    extra.push("Level control unavailable".into());
                }
                if !n.capabilities.write_mute {
                    extra.push("Mute control unavailable".into());
                }
            }
            item(n, unique, default, extra)
        })
        .filter(|item| {
            let hints = &item.presentation_hints;
            let name = format!("{} {}", hints.primary, hints.supporting.join(" ")).to_lowercase();
            query.split_whitespace().all(|word| {
                name.contains(word)
                    || ["audio", "sound"].contains(&word)
                    || (word == "outputs" && item.kind == "AudioOutput")
            })
        })
        .collect();
    SearchResult {
        items,
        reason: None,
    }
}

fn item(node: AudioNode, unique: bool, default: bool, extra: Vec<String>) -> Item {
    let live = node.target.live;
    let id = node.target.key.0;
    let caps = node.capabilities;
    let (kind, facet, prefix) = match node.class {
        NodeClass::Output => ("AudioOutput", "audio-output", "output"),
        NodeClass::Input => ("AudioInput", "audio-input", "input"),
        NodeClass::Playback => ("PlaybackStream", "audio-stream", "playback"),
        NodeClass::Capture => ("CaptureStream", "audio-stream", "capture"),
        NodeClass::Processor => unreachable!(),
    };
    let stream = facet == "audio-stream";
    let mut facets =
        std::collections::BTreeSet::from([Facet(facet.into()), Facet("audio-diagnostics".into())]);
    if !stream && unique {
        facets.insert(Facet(manifold_vocab::LIVE_FACET.into()));
    }
    if !stream && node.virtual_node {
        facets.insert(Facet("audio-bus".into()));
    }
    if node.class == NodeClass::Capture && node.running && !node.monitor {
        facets.insert(Facet("audio-recording".into()));
    }
    for (cap, name) in [
        (caps.movable, "audio-movable"),
        (caps.write_level, "level"),
        (caps.write_mute, "mute"),
        (caps.make_default, "default"),
    ] {
        if cap && unique {
            facets.insert(Facet(name.into()));
        }
    }
    if caps.stereo_levels.is_some() && unique && caps.write_level && !stream {
        facets.insert(Facet("stereo-level".into()));
    }
    let muted = node.muted == Some(true);
    let state = [
        (default, "default"),
        (muted, "muted"),
        (node.milli_percent.is_some_and(|v| v >= FULL_LEVEL), "full"),
        (node.milli_percent == Some(0), "silent"),
    ]
    .into_iter()
    .filter_map(|(on, s)| on.then_some(s))
    .collect::<Vec<_>>()
    .join(",");
    let mut details = vec![];
    if !unique {
        details.push("Ambiguous endpoint".to_owned())
    }
    if default {
        details.push("In use".to_owned())
    }
    if muted {
        details.push("Muted".to_owned())
    }
    let mut level_label = None;
    if let Some(v) = node.milli_percent {
        let level = format!("{:.3}", v as f64 / 1000.);
        level_label = Some(format!(
            "{}%",
            level.trim_end_matches('0').trim_end_matches('.')
        ));
    } else {
        details.push("Level unavailable".into())
    }
    if !unique && let Some(value) = level_label.as_ref() {
        details.push(value.clone());
    }
    details.extend(
        extra
            .into_iter()
            .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" ")),
    );
    let identity = if unique && !stream {
        format!("{prefix}:{id}")
    } else {
        format!("session-{prefix}:{}:{}", live.generation, live.serial)
    };
    let mut card = Item {
        identity: ItemId::from_str(&identity),
        kind: kind.into(),
        facets,
        attributes: [
            ("output-id", id),
            ("audio-generation", live.generation.to_string()),
            ("audio-serial", live.serial.to_string()),
            ("output-state", state),
        ]
        .map(|(k, v)| (AttributeName::new(k), Attribute::Text(v)))
        .into(),
        provenance: PROVENANCE.into(),
        presentation_hints: PresentationHints {
            primary: node
                .description
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" "),
            supporting: if details.is_empty() {
                vec![]
            } else {
                vec![details.join(" · ")]
            },
            glyph: if muted { "\u{f026}" } else { "\u{f028}" }.into(),
            ..Default::default()
        },
    };
    if let Some(level) = node.milli_percent
        && unique
    {
        let hints = &mut card.presentation_hints;
        hints.trailing.push(level_label.unwrap_or_default());
        card.presentation_hints.gauges.meter = Some(manifold_vocab::Meter {
            permille: (level.min(FULL_LEVEL) / 100) as u16,
            text: 0,
        });
    }
    if unique && !stream {
        card.attributes.insert(
            AttributeName::new("audio-meter-key"),
            Attribute::Text(live.meter_key()),
        );
        if let Some(v) = node.milli_percent {
            card.attributes.insert(
                AttributeName::new("audio-level"),
                Attribute::Text((v.min(FULL_LEVEL) / 100).to_string()),
            );
        }
    }
    if let Some(digest) = node.binding_digest {
        card.attributes.insert(
            AttributeName::new("audio-binding-digest"),
            Attribute::Text(digest),
        );
    }
    if stream && let Some(id) = node.application_id {
        card.attributes.insert(
            AttributeName::new("audio-stream-application"),
            Attribute::Text(id),
        );
    }
    card
}

/// Only explicit audio views decorate output cards. Pin refresh, discovery
/// and microphone cards do not acquire a signal subscription here.
///
/// An output reads as one line (§10.2): its glyph, its name, then on the right
/// its set level and a meter bar with the signal's dB beside it. The bar is the
/// live signal, not the level, so the level stays a word (`72%`) and the dB is
/// the bar's words (§10.4). No graph: a trace is a visual, and an output's
/// subject is the device, not its history.
pub(super) fn dashboard(items: &mut [Item]) {
    use manifold_vocab::{BoundSlot, CardSlot, Meter};
    for item in items.iter_mut().filter(|i| i.kind == "AudioOutput") {
        let Some(Attribute::Text(key)) =
            item.attributes.get(&AttributeName::new("audio-meter-key"))
        else {
            continue;
        };
        let h = &mut item.presentation_hints;
        // The static fallback for a Frontend that cannot redraw part of a card.
        let words = h.trailing.len();
        h.trailing.push("\u{2013} dB".into());
        h.gauges.meter = Some(Meter {
            permille: 0,
            text: words,
        });
        for (slot, field) in [(CardSlot::Marker(words), "db"), (CardSlot::Meter, "peak")] {
            h.bound_slots.push(BoundSlot {
                slot,
                subscription: SubscriptionName(key.clone()),
                field: field.into(),
            });
        }
    }
}

fn meters(graph: &AudioGraph, query: &str, c: &Conditions) -> SearchResult {
    use manifold_vocab::{BoundSlot, CardSlot, Meter};
    let input = requires(c, "audio-input");
    let class = if input {
        NodeClass::Input
    } else {
        NodeClass::Output
    };
    let nodes = graph
        .nodes
        .iter()
        .filter(|n| {
            n.class == class
                && query.to_lowercase().split_whitespace().all(|word| {
                    n.description.to_lowercase().contains(word)
                        || n.target.key.0.to_lowercase().contains(word)
                })
        })
        .collect::<Vec<_>>();
    let permitted = !input || (nodes.len() == 1 && nodes[0].target.key.0 == query.trim());
    let items = nodes
        .into_iter()
        .map(|n| {
            let mut card = item(n.clone(), true, false, vec![]);
            card.identity = ItemId::from_str(&n.target.live.meter_key());
            card.kind = "AudioMeter".into();
            card.facets
                .retain(|f| matches!(f.0.as_str(), "audio-input" | "audio-output" | "audio-bus"));
            card.facets.insert(Facet("audio-meter".into()));
            card.attributes.clear();
            let hints = &mut card.presentation_hints;
            if input {
                hints.supporting.push(n.target.key.0.clone());
            }
            if permitted {
                hints.trailing = vec!["Waiting for signal".into()];
                hints.gauges.meter = Some(Meter {
                    permille: 0,
                    text: 0,
                });
                hints.bound_slots = [(CardSlot::Marker(0), "signal"), (CardSlot::Meter, "peak")]
                    .into_iter()
                    .map(|(slot, field)| BoundSlot {
                        slot,
                        subscription: SubscriptionName(n.target.live.meter_key()),
                        field: field.into(),
                    })
                    .collect();
                if input {
                    hints
                        .supporting
                        .push("Microphone active while visible".into());
                }
            } else {
                hints
                    .supporting
                    .push("Use the exact source key to activate its meter".into());
            }
            card
        })
        .collect();
    SearchResult {
        items,
        reason: None,
    }
}

fn groups(graph: &AudioGraph, query: &str) -> SearchResult {
    let mut apps = BTreeMap::new();
    for n in &graph.nodes {
        if !n.monitor && matches!(n.class, NodeClass::Capture | NodeClass::Playback) {
            let key = n
                .application_id
                .clone()
                .unwrap_or_else(|| format!("session:{}", n.target.live.serial));
            apps.entry((n.class == NodeClass::Capture, key))
                .or_insert_with(Vec::new)
                .push(n);
        }
    }
    let mut items = vec![];
    for ((capture, key), mut members) in apps {
        members.sort_by_key(|n| n.target.live.serial);
        let mut n = members[0].clone();
        let label = n
            .application
            .as_deref()
            .unwrap_or(&n.description)
            .to_owned();
        let words = format!("{label} {key}").to_lowercase();
        if !query
            .to_lowercase()
            .split_whitespace()
            .all(|w| words.contains(w))
        {
            continue;
        }
        n.description = label;
        let identified = n.application_id.is_some();
        n.capabilities.movable = false;
        n.capabilities.write_level =
            identified && members.iter().all(|n| n.capabilities.write_level);
        n.capabilities.write_mute = identified && members.iter().all(|n| n.capabilities.write_mute);
        n.muted = Some(members.iter().all(|n| n.muted == Some(true)));
        n.milli_percent = members.iter().filter_map(|n| n.milli_percent).max();
        let serials = members
            .iter()
            .map(|n| n.target.live.serial.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let direction = if capture { "capture" } else { "playback" };
        let mut details = vec![format!("{} {direction} stream(s)", members.len())];
        if !identified {
            details.push("No application ID".into());
        }
        if n.muted == Some(false) && members.iter().any(|m| m.muted == Some(true)) {
            details.push("Partly muted".into());
        }
        let generation = n.target.live.generation;
        let mut app = item(n, true, false, details);
        app.kind = "AudioApplication".into();
        app.identity = ItemId::from_str(&format!(
            "audio-app:{generation}:{direction}:{key}:{serials}"
        ));
        app.facets.remove(&Facet("audio-stream".into()));
        app.facets.remove(&Facet("audio-recording".into()));
        app.facets
            .extend([Facet("audio-app".into()), Facet("container".into())]);
        app.attributes.insert(
            AttributeName::new("audio-members"),
            Attribute::Text(serials),
        );
        app.attributes.insert(
            AttributeName::new("audio-application"),
            Attribute::Text(key),
        );
        items.push(app);
    }
    SearchResult {
        items,
        reason: None,
    }
}

impl manifold_provider::Browses for AudioProvider {
    fn commit(&self, item: &Item) -> Option<manifold_vocab::CommittedToken> {
        (item.provenance == PROVENANCE
            && matches!(item.kind.as_str(), "AudioApplication" | "AudioDevice"))
        .then(|| manifold_vocab::CommittedToken {
            key: manifold_vocab::CardKey::Item(item.identity.clone()),
            label: item.presentation_hints.primary.clone(),
            glyph: item.presentation_hints.glyph.clone(),
            kind: manifold_vocab::CommittedTokenKind::Container,
        })
    }
    fn search_within(
        &self,
        container: &Item,
        query: &str,
        _: &[ModifierId],
        source: &dyn SourceAccess,
        limit: usize,
    ) -> Option<SearchResult> {
        if container.provenance == PROVENANCE && container.kind == "AudioDevice" {
            return Some(match inventory(source) {
                Ok(graph) => devices::list(&graph.devices, Some(container), query),
                Err(reason) => SearchResult {
                    items: vec![],
                    reason: Some(reason),
                },
            });
        }
        if container.provenance != PROVENANCE || container.kind != "AudioApplication" {
            return None;
        }
        let Attribute::Text(serials) = container
            .attributes
            .get(&AttributeName::new("audio-members"))?
        else {
            return None;
        };
        let generation = AttributeName::new("audio-generation");
        let mut result = search(query, source, &Conditions::default());
        result.items.retain_mut(|item| {
            let Some(Attribute::Text(serial)) =
                item.attributes.get(&AttributeName::new("audio-serial"))
            else {
                return false;
            };
            let member = item.attributes.get(&generation) == container.attributes.get(&generation)
                && serials.split(',').any(|s| s == serial);
            if member {
                item.facets.insert(Facet("audio-app".into()));
            }
            member
        });
        result.items.truncate(limit);
        Some(result)
    }
}

fn resolve(item: &mut Item, results: &SearchResult) {
    if let Some(current) = results
        .items
        .iter()
        .find(|candidate| candidate.identity == item.identity)
    {
        *item = current.clone();
        return;
    }
    item.facets.retain(|f| {
        matches!(
            f.0.as_str(),
            "audio-input" | "audio-output" | manifold_vocab::LIVE_FACET
        )
    });
    item.attributes.clear();
    item.presentation_hints.supporting = vec![
        if results.reason.is_some() {
            "Audio service unavailable"
        } else {
            "Missing or ambiguous endpoint"
        }
        .into(),
    ];
}
pub fn refresh_pins(items: &mut [Item], source: &dyn SourceAccess) {
    let results = search("", source, &Conditions::default());
    for pin in items.iter_mut().filter(|i| i.provenance == PROVENANCE) {
        resolve(pin, &results);
    }
}

pub(super) fn cycle(keys: &[String], query: &str, source: &dyn SourceAccess) -> SearchResult {
    let results = search("", source, &Conditions::default());
    let mut items = vec![];
    for key in keys {
        let Some((kind, name)) = key.split_once(':') else {
            continue;
        };
        let (kind, facet) = match kind {
            "input" => ("AudioInput", "audio-input"),
            "output" => ("AudioOutput", "audio-output"),
            _ => continue,
        };
        let mut item = Item {
            identity: ItemId::from_str(key),
            kind: kind.into(),
            facets: [Facet(facet.into())].into(),
            attributes: Default::default(),
            provenance: PROVENANCE.into(),
            presentation_hints: PresentationHints {
                primary: name.into(),
                ..Default::default()
            },
        };
        resolve(&mut item, &results);
        item.facets.insert(Facet("audio-cycle".into()));
        let words = format!("{key} {}", item.presentation_hints.primary).to_lowercase();
        if query
            .to_lowercase()
            .split_whitespace()
            .all(|w| words.contains(w))
        {
            items.push(item);
        }
    }
    SearchResult {
        items,
        reason: results.reason,
    }
}

impl manifold_provider::Relates for AudioProvider {
    fn relations(&self, player: &Item) -> Vec<manifold_vocab::RelationOffer> {
        if player.provenance != PROVENANCE || player.kind != "MediaPlayer" {
            return vec![];
        }
        vec![manifold_vocab::RelationOffer {
            name: manifold_vocab::RelationName::new("media-volume"),
            label: "Related volume controls".into(),
            volatile: true,
        }]
    }
    fn resolve_relation(
        &self,
        player: &Item,
        name: &manifold_vocab::RelationName,
        source: &dyn SourceAccess,
    ) -> Option<Vec<Item>> {
        if !self
            .relations(player)
            .iter()
            .any(|offer| offer.name == *name)
        {
            return None;
        }
        let value = |key: &str| match player.attributes.get(&AttributeName::new(key)) {
            Some(Attribute::Text(v)) => Some(v.clone()),
            _ => None,
        };
        let association = manifold_protocols::PlayerAssociation {
            id: value(ID_ATTRIBUTE)?,
            owner: value("player-owner")?,
            desktop: value("player-desktop")?,
        };
        if !association.holds(&player_list(source).ok()?) {
            return Some(vec![]);
        }
        let preference = self
            .media_targets
            .get(&association.desktop)
            .map(String::as_str);
        if preference == Some("player") {
            return Some(vec![]);
        }
        let graph = inventory(source).ok()?;
        let explicit = preference.and_then(|p| p.strip_prefix("output:"));
        let targets = if let Some(key) = explicit {
            let found = graph
                .nodes
                .iter()
                .filter(|n| n.class == NodeClass::Output && n.target.key.0 == key)
                .collect::<Vec<_>>();
            if found.len() != 1 {
                return Some(vec![]);
            }
            found
        } else {
            graph.volume_targets(&association.desktop)
        };
        Some(
            targets
                .into_iter()
                .filter(|n| match preference {
                    Some("stream") => n.class == NodeClass::Playback,
                    Some("bus") => n.class == NodeClass::Output,
                    _ => true,
                })
                .map(|n| {
                    let effect = if explicit.is_some() {
                        "Saved output volume affects all streams using it"
                    } else if n.class == NodeClass::Output {
                        "Bus volume affects all streams using this output"
                    } else {
                        "Individual stream volume"
                    };
                    let mut target = item(n.clone(), true, false, vec![effect.into()]);
                    if explicit.is_some() {
                        target.attributes.insert(
                            AttributeName::new("explicit-endpoint"),
                            Attribute::Text(n.target.key.0.clone()),
                        );
                    }
                    target.facets.retain(|f| {
                        !matches!(
                            f.0.as_str(),
                            "default" | "audio-movable" | manifold_vocab::LIVE_FACET
                        )
                    });
                    for (key, v) in [
                        ("related-desktop", &association.desktop),
                        ("related-player", &association.id),
                        ("related-owner", &association.owner),
                    ] {
                        target
                            .attributes
                            .insert(AttributeName::new(key), Attribute::Text(v.clone()));
                    }
                    target
                })
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use manifold_protocols::{AudioCapabilities, AudioTarget, LiveObject, NodeKey};
    use manifold_vocab::SourceResponse;

    struct Fixture(usize);
    impl SourceAccess for Fixture {
        fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
            if request.kind.0 != AUDIO_GRAPH {
                return Err(Unavailable::NotRunning);
            }
            let key = NodeKey("sink".into());
            let nodes = (0..self.0)
                .map(|serial| AudioNode {
                    binding_digest: None,
                    cyclic: false,
                    gain: Some(1_000_000),
                    channels: vec![],
                    target: AudioTarget {
                        key: key.clone(),
                        live: LiveObject {
                            generation: 3,
                            serial: serial as u64,
                        },
                    },
                    description: "Fixture\nSpeaker".into(),
                    class: NodeClass::Output,
                    device: None,
                    virtual_node: true,
                    running: false,
                    monitor: false,
                    application: None,
                    application_id: None,
                    sources: vec![],
                    milli_percent: Some(105_125),
                    muted: Some(false),
                    capabilities: AudioCapabilities {
                        stereo_levels: None,
                        movable: false,
                        write_level: true,
                        write_mute: false,
                        make_default: true,
                    },
                    downstream: vec![],
                })
                .collect();
            Ok(SourceResponse {
                payload: Box::new(AudioGraph {
                    nodes,
                    effective_default: Some(key),
                    ..Default::default()
                }),
            })
        }
    }

    #[test]
    fn a_missing_player_service_does_not_hide_outputs_or_invent_capabilities() {
        let result = AudioProvider::default().search_scoped(
            "",
            &[],
            &Conditions::default(),
            &Fixture(1),
            10,
            true,
        );
        let item = &result.items[0];
        assert_eq!(item.identity, ItemId::from_str("output:sink"));
        assert_eq!(item.presentation_hints.primary, "Fixture Speaker");
        assert_eq!(item.presentation_hints.supporting, ["In use"]);
        let h = &item.presentation_hints;
        assert_eq!(h.trailing[0], "105.125%");
        // The level stays a word; the bar is the live signal, worded by the dB
        // marker, and there is no graph (§10.4).
        assert_eq!(h.trailing.len(), 2);
        let meter = h.gauges.meter.as_ref().unwrap();
        assert_eq!((meter.permille, meter.text), (0, 1));
        assert!(h.gauges.series.is_none());
        let bound = |field| h.bound_slots.iter().any(|slot| slot.field == field);
        assert!(bound("db") && bound("peak") && !bound("history"));
        let mut input = item.clone();
        input.kind = "AudioInput".into();
        input.presentation_hints = PresentationHints::default();
        dashboard(std::slice::from_mut(&mut input));
        assert!(input.presentation_hints.bound_slots.is_empty());
        assert!(!item.facets.contains(&Facet("mute".into())));
        assert!(item.facets.contains(&Facet("level".into())));
        assert!(
            AudioProvider::default()
                .search("", &[], &Fixture(1))
                .items
                .is_empty()
        );
    }

    #[test]
    fn missing_members_keep_their_place_and_ambiguous_pins_lose_controls() {
        let keys = vec!["input:absent".into(), "output:sink".into()];
        let mut list = cycle(&keys, "", &Fixture(1)).items;
        assert_eq!(list[0].identity, ItemId::from_str("input:absent"));
        assert!(list[0].attributes.is_empty());
        assert!(list[1].facets.contains(&Facet("level".into())));
        refresh_pins(&mut list, &Fixture(2));
        assert!(list[1].attributes.is_empty());
        assert!(
            list[1]
                .facets
                .contains(&Facet(manifold_vocab::LIVE_FACET.into()))
        );
        refresh_pins(&mut list, &Fixture(1));
        assert!(list[1].facets.contains(&Facet("level".into())));
    }

    #[test]
    fn duplicate_names_are_distinct_read_only_sessions() {
        let items = search("", &Fixture(2), &Conditions::default()).items;
        assert_ne!(items[0].identity, items[1].identity);
        for item in items {
            assert_ne!(item.identity, ItemId::from_str("output:sink"));
            assert!(!item.facets.contains(&Facet("level".into())));
            assert!(!item.presentation_hints.supporting[0].contains("In use"));
        }
    }

    #[test]
    fn a_browser_with_multiple_streams_needs_one_shared_virtual_bus() {
        let mut graph = inventory(&Fixture(1)).unwrap();
        let bus = graph.nodes[0].clone();
        let mut first = bus.clone();
        first.class = NodeClass::Playback;
        first.target.live.serial = 11;
        first.application_id = Some("org.browser".into());
        first.downstream = vec![bus.target.live];
        graph.nodes.push(first.clone());
        assert_eq!(graph.volume_targets("org.browser").len(), 2);
        assert!(graph.volume_targets("Fixture Speaker").is_empty());
        first.target.live.serial = 12;
        graph.nodes.push(first);
        assert_eq!(graph.volume_targets("org.browser"), [&bus]);
        graph.nodes[0].virtual_node = false;
        assert!(graph.volume_targets("org.browser").is_empty());
        graph.nodes[0].virtual_node = true;
        graph.nodes[2].downstream.clear();
        assert!(graph.volume_targets("org.browser").is_empty());
        graph.nodes[2].downstream.push(LiveObject {
            generation: 3,
            serial: 999,
        });
        assert!(graph.volume_targets("org.browser").is_empty());
    }

    #[test]
    fn paths_distinguish_parallel_channels_shared_nodes_and_cycles() {
        use manifold_protocols::AudioLink;
        let mut g = inventory(&Fixture(1)).unwrap();
        for serial in [21, 22] {
            let mut n = g.nodes[0].clone();
            n.target.live.serial = serial;
            n.class = NodeClass::Processor;
            g.nodes.push(n);
        }
        let [a, b, c] = [0, 1, 2].map(|i| g.nodes[i].target.live);
        g.links = vec![AudioLink { from: a, to: b }, AudioLink { from: a, to: b }];
        assert!(paths::list(&g, "shared").items.is_empty());
        assert_eq!(paths::list(&g, "no observed links").items.len(), 1);
        g.links.push(AudioLink { from: c, to: b });
        g.links.push(AudioLink { from: b, to: a });
        assert_eq!(paths::list(&g, "shared").items.len(), 1);
        g.nodes[0].cyclic = true;
        g.nodes[1].cyclic = true;
        assert_eq!(paths::list(&g, "cycle").items.len(), 2);
        assert!(
            paths::list(&g, "")
                .items
                .iter()
                .all(|i| i.attributes.is_empty() && i.facets.len() == 1)
        );
    }
}
