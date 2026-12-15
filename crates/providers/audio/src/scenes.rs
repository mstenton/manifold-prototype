//! Manual previews compare only explicitly included parameters.
use super::*;
use manifold_protocols::{AudioGraph, NodeClass, SceneChange, SceneRequest};

pub type Goal = (String, Option<u32>, Option<bool>);

fn resolve(graph: &AudioGraph, goal: &Goal) -> Result<SceneChange, &'static str> {
    let (kind, name) = goal.0.split_once(':').ok_or("Invalid selector")?;
    let input = kind == "input";
    let class = if input {
        NodeClass::Input
    } else if kind == "output" {
        NodeClass::Output
    } else {
        return Err("Invalid selector");
    };
    let mut matched = graph
        .nodes
        .iter()
        .filter(|n| n.class == class && n.target.key.0 == name);
    let node = matched.next().ok_or("Missing")?;
    if matched.next().is_some() {
        return Err("Ambiguous");
    }
    let level = match goal.1 {
        Some(v) if node.capabilities.write_level => {
            Some((node.milli_percent.ok_or("Unknown level")?, v))
        }
        Some(_) => return Err("Level unavailable"),
        None => None,
    };
    let muted = match goal.2 {
        Some(v) if node.capabilities.write_mute => {
            Some((node.muted.ok_or("Unknown mute state")?, v))
        }
        Some(_) => return Err("Mute unavailable"),
        None => None,
    };
    Ok(SceneChange {
        target: node.target.clone(),
        input,
        level,
        muted,
    })
}
fn preview(graph: &AudioGraph, name: &str, goals: &[Goal]) -> Item {
    let mut changes = vec![];
    let mut supporting = vec![];
    let mut matched = 0;
    for (index, goal) in goals.iter().enumerate() {
        let mut label = format!("Target {}", index + 1);
        let detail = match resolve(graph, goal) {
            Err(why) => why.to_string(),
            Ok(change) => {
                if let Some(node) = graph.nodes.iter().find(|n| n.target == change.target) {
                    label = node
                        .description
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ");
                }
                let mut parts = vec![];
                let mut same = true;
                if let Some((from, to)) = change.level {
                    parts.push(format!("{}% → {}%", from as f64 / 1000., to as f64 / 1000.));
                    same &= from == to;
                }
                if let Some((from, to)) = change.muted {
                    let label = |on| if on { "muted" } else { "unmuted" };
                    parts.push(format!("{} → {}", label(from), label(to)));
                    same &= from == to;
                }
                matched += usize::from(same);
                changes.push(change);
                parts.join(" · ")
            }
        };
        supporting.push(format!("{label} · {detail}"));
    }
    let ready = changes.len() == goals.len() && matched < goals.len();
    let mut facets = std::collections::BTreeSet::from([Facet("audio-scene".into())]);
    let mut attributes = BTreeMap::new();
    if ready {
        facets.insert(Facet("scene-ready".into()));
        attributes.insert(
            AttributeName::new("scene-changes"),
            Attribute::Text(
                serde_json::to_string(&SceneRequest(changes)).expect("scalar scene data"),
            ),
        );
    }
    let state = if matched == goals.len() {
        "Applied"
    } else if !ready {
        "Unavailable"
    } else if matched > 0 {
        "Partial match"
    } else {
        "Preview"
    };
    supporting.insert(
        0,
        format!("{state} · {matched}/{} targets match", goals.len()),
    );
    Item {
        identity: ItemId::from_str(&format!("audio-scene:{name}")),
        kind: "AudioScene".into(),
        provenance: PROVENANCE.into(),
        facets,
        attributes,
        presentation_hints: PresentationHints {
            primary: name.into(),
            supporting,
            glyph: "\u{f1de}".into(),
            ..Default::default()
        },
    }
}
pub(super) fn search(
    scenes: &BTreeMap<String, Vec<Goal>>,
    query: &str,
    source: &dyn SourceAccess,
) -> SearchResult {
    if scenes.is_empty() {
        return SearchResult::default();
    }
    let graph = match nodes::inventory(source) {
        Ok(g) => g,
        Err(reason) => {
            return SearchResult {
                items: vec![],
                reason: Some(reason),
            };
        }
    };
    SearchResult {
        items: scenes
            .iter()
            .filter(|(name, _)| name.to_lowercase().contains(&query.to_lowercase()))
            .map(|(name, goals)| preview(&graph, name, goals))
            .collect(),
        reason: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unresolved_scene_never_offers_a_partial_write() {
        let goals = vec![("output:absent".into(), Some(50000), None)];
        let item = preview(&AudioGraph::default(), "Meeting", &goals);
        assert!(item.presentation_hints.supporting[1].contains("Missing"));
        assert!(!item.facets.contains(&Facet("scene-ready".into())));
        assert!(item.attributes.is_empty());
    }
}
