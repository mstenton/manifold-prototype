use super::*;
use manifold_protocols::{AudioDevice, DeviceChoice};
fn card(device: &AudioDevice, choice: Option<&DeviceChoice>) -> Item {
    let live = device.live;
    let key = format!("device:{}:{}", live.generation, live.serial);
    let mut facets = std::collections::BTreeSet::from([Facet("audio-device".into())]);
    let mut attrs = BTreeMap::new();
    let mut put = |key: &str, value: String| {
        attrs.insert(AttributeName::new(key), Attribute::Text(value));
    };
    put("audio-generation", live.generation.to_string());
    put("audio-serial", live.serial.to_string());
    let (id, kind, name, detail) = if let Some(c) = choice {
        let kind = if c.port { "AudioPort" } else { "AudioProfile" };
        if c.command().is_some() {
            facets.insert(Facet("audio-choice".into()));
        }
        put("output-id", c.key.clone());
        put("audio-index", c.index.to_string());
        if let Some(d) = c.device {
            put("audio-port-device", d.to_string());
        }
        let detail = if c.selected {
            "Active"
        } else if c.writable {
            "Available"
        } else {
            "Unavailable"
        };
        (
            format!("{key}:{kind}:{}:{:?}:{}", c.index, c.device, c.key),
            kind,
            &c.description,
            format!("{} · {detail}", if c.port { "Port" } else { "Profile" }),
        )
    } else {
        facets.insert(Facet("container".into()));
        let active = device
            .choices
            .iter()
            .filter(|c| c.selected)
            .map(|c| c.description.as_str())
            .collect::<Vec<_>>()
            .join(" · ");
        (
            key,
            "AudioDevice",
            &device.description,
            if active.is_empty() {
                "No active profile reported".into()
            } else {
                active
            },
        )
    };
    Item {
        identity: ItemId::from_str(&id),
        kind: kind.into(),
        facets,
        attributes: attrs,
        provenance: PROVENANCE.into(),
        presentation_hints: PresentationHints {
            primary: name.split_whitespace().collect::<Vec<_>>().join(" "),
            supporting: vec![detail.split_whitespace().collect::<Vec<_>>().join(" ")],
            glyph: "\u{f1de}".into(),
            ..Default::default()
        },
    }
}
pub(super) fn list(devices: &[AudioDevice], parent: Option<&Item>, query: &str) -> SearchResult {
    let mut items = vec![];
    for device in devices {
        let root = card(device, None);
        match parent {
            None => items.push(root),
            Some(p) if p.identity == root.identity => {
                items.extend(device.choices.iter().map(|c| card(device, Some(c))))
            }
            _ => {}
        }
    }
    items.retain(|i| {
        query
            .to_lowercase()
            .split_whitespace()
            .all(|word| i.presentation_hints.primary.to_lowercase().contains(word))
    });
    SearchResult {
        items,
        reason: None,
    }
}

pub(super) fn settings(graph: &manifold_protocols::AudioGraph, query: &str) -> SearchResult {
    if graph.settings.is_empty() {
        return SearchResult {
            items: vec![],
            reason: Some(Unavailable::NotRunning),
        };
    }
    let items = graph
        .settings
        .iter()
        .filter(|s| {
            let words = format!("{} {} {}", s.name, s.description, s.target.key.0).to_lowercase();
            query
                .to_lowercase()
                .split_whitespace()
                .all(|w| words.contains(w))
        })
        .map(|s| {
            let mut facets = std::collections::BTreeSet::from([Facet("audio-setting".into())]);
            if s.writable {
                facets.insert(Facet("audio-preference".into()));
            }
            let mut state = vec![];
            if s.boolean {
                state.push(if s.current == "true" { "on" } else { "off" });
            } else if s.writable {
                state.push("percentage");
            }
            if s.persistent {
                state.push("persistent");
            }
            if s.saved.is_some() {
                state.push("saved");
            }
            let live = s.target.live;
            let clean = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
            let mut supporting = vec![
                clean(&s.description),
                format!(
                    "Current {} · Default {} · Saved {}",
                    clean(&s.current),
                    clean(&s.default_value),
                    s.saved
                        .as_deref()
                        .map(clean)
                        .unwrap_or_else(|| "none".into())
                ),
            ];
            supporting.push(
                if !s.writable {
                    "Read only · unsupported type, policy or access"
                } else if s.persistent {
                    "Changes last this session unless saved"
                } else {
                    "Session only · saving unavailable"
                }
                .into(),
            );
            Item {
                identity: ItemId::from_str(&format!("audio-setting:{}", s.target.key.0)),
                kind: "AudioSetting".into(),
                facets,
                attributes: [
                    ("audio-generation", live.generation.to_string()),
                    ("audio-serial", live.serial.to_string()),
                    ("output-id", s.target.key.0.clone()),
                    ("output-state", state.join(",")),
                ]
                .map(|(k, v)| (AttributeName::new(k), Attribute::Text(v)))
                .into(),
                provenance: PROVENANCE.into(),
                presentation_hints: PresentationHints {
                    primary: clean(&s.name),
                    supporting,
                    glyph: "\u{f013}".into(),
                    ..Default::default()
                },
            }
        })
        .collect();
    SearchResult {
        items,
        reason: None,
    }
}
