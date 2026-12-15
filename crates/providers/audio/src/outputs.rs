use super::*;
use manifold_protocols::{
    AUDIO_GRAPH, AudioGraph, AudioInventory, AudioNode, FULL_LEVEL, NodeClass,
};

pub(super) fn search(query: &str, source: &dyn SourceAccess) -> SearchResult {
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
    let mut outputs: Vec<_> = graph
        .nodes
        .into_iter()
        .filter(|n| n.class == NodeClass::Output)
        .collect();
    let mut counts = BTreeMap::new();
    for n in &outputs {
        *counts.entry(n.target.key.0.clone()).or_insert(0) += 1
    }
    outputs.sort_by_key(|n| Some(&n.target.key) != graph.effective_default.as_ref());
    let query = query.to_lowercase();
    let items = outputs
        .into_iter()
        .filter(|n| {
            let name = n.description.to_lowercase();
            query
                .split_whitespace()
                .all(|word| name.contains(word) || ["audio", "sound", "outputs"].contains(&word))
        })
        .map(|n| {
            let unique = counts[&n.target.key.0] == 1;
            let default = unique && Some(&n.target.key) == graph.effective_default.as_ref();
            item(n, unique, default)
        })
        .collect();
    SearchResult {
        items,
        reason: None,
    }
}

fn item(node: AudioNode, unique: bool, default: bool) -> Item {
    let live = node.target.live;
    let id = node.target.key.0;
    let caps = node.capabilities;
    let mut facets = std::collections::BTreeSet::from([Facet("audio-output".into())]);
    for (cap, name) in [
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
        details.push("Ambiguous output".to_owned())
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
    let identity = if unique {
        format!("output:{id}")
    } else {
        format!("session-output:{}:{}", live.generation, live.serial)
    };
    Item {
        identity: ItemId::from_str(&identity),
        kind: "AudioOutput".into(),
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
                    milli_percent: Some(105_125),
                    muted: Some(false),
                    capabilities: AudioCapabilities {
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
        let items = search("", &Fixture(2)).items;
        assert_ne!(items[0].identity, items[1].identity);
        for item in items {
            assert_ne!(item.identity, ItemId::from_str("output:sink"));
            assert_eq!(item.facets, [Facet("audio-output".into())].into());
            assert!(!item.presentation_hints.supporting[0].contains("In use"));
        }
    }
}
