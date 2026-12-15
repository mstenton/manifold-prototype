use super::*;
use manifold_protocols::{
    AUDIO_GRAPH, AudioGraph, AudioInventory, AudioNode, FULL_LEVEL, NodeClass,
};

pub(super) fn search(
    query: &str,
    source: &dyn SourceAccess,
    conditions: &Conditions,
) -> SearchResult {
    let graph = source
        .source(&SourceRequest {
            kind: RequestKind(AUDIO_GRAPH.into()),
            payload: Box::new(AudioInventory),
        })
        .and_then(|r| {
            r.payload
                .downcast::<AudioGraph>()
                .map_err(|_| Unavailable::Failed)
        });
    let graph = match graph {
        Ok(g) => g,
        Err(reason) => {
            return SearchResult {
                items: vec![],
                reason: Some(reason),
            };
        }
    };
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
    for n in &outputs {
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
    if let Some(v) = node.milli_percent {
        let level = format!("{:.3}", v as f64 / 1000.);
        details.push(format!(
            "{}%",
            level.trim_end_matches('0').trim_end_matches('.')
        ));
    } else {
        details.push("Level unavailable".into())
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
    Item {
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
            supporting: vec![details.join(" · ")],
            glyph: if muted { "\u{f026}" } else { "\u{f028}" }.into(),
            ..Default::default()
        },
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
        let result =
            AudioProvider.search_scoped("", &[], &Conditions::default(), &Fixture(1), 10, true);
        let item = &result.items[0];
        assert_eq!(item.identity, ItemId::from_str("output:sink"));
        assert_eq!(item.presentation_hints.primary, "Fixture Speaker");
        assert_eq!(item.presentation_hints.supporting, ["In use · 105.125%"]);
        assert!(!item.facets.contains(&Facet("mute".into())));
        assert!(item.facets.contains(&Facet("level".into())));
        assert!(AudioProvider.search("", &[], &Fixture(1)).items.is_empty());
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
}
