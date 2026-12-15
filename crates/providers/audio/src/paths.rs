//! Node adjacency in one snapshot. Parallel channel links count as one neighbour.
use super::*;
use manifold_protocols::{AudioGraph, LiveObject};
use std::collections::BTreeSet;

type Id = (u64, u64);
fn id(live: LiveObject) -> Id {
    (live.generation, live.serial)
}
type Edges = BTreeMap<Id, BTreeSet<Id>>;
fn cyclic(start: Id, edges: &Edges) -> bool {
    let mut pending = vec![start];
    let mut seen = BTreeSet::new();
    while let Some(node) = pending.pop() {
        if !seen.insert(node) {
            continue;
        }
        if let Some(next) = edges.get(&node) {
            if next.contains(&start) {
                return true;
            }
            pending.extend(next.iter().copied());
        }
    }
    false
}

pub(super) fn list(graph: &AudioGraph, query: &str) -> SearchResult {
    let mut incoming = Edges::new();
    let mut outgoing = Edges::new();
    let names: BTreeMap<_, _> = graph
        .nodes
        .iter()
        .map(|n| {
            (
                id(n.target.live),
                format!("{} [{}]", n.description, n.target.live.serial),
            )
        })
        .collect();
    for link in &graph.links {
        let (a, b) = (id(link.from), id(link.to));
        if names.contains_key(&a) && names.contains_key(&b) {
            incoming.entry(b).or_default().insert(a);
            outgoing.entry(a).or_default().insert(b);
        }
    }
    let query = query.to_lowercase();
    let items = graph
        .nodes
        .iter()
        .filter_map(|n| {
            let key = id(n.target.live);
            let primary = names[&key].clone();
            let mut supporting = vec![format!("{:?} · {}", n.class, n.target.key.0)];
            for (label, edges) in [("From", &incoming), ("To", &outgoing)] {
                if let Some(adjacent) = edges.get(&key) {
                    let mut labels = adjacent
                        .iter()
                        .take(16)
                        .map(|k| names[k].clone())
                        .collect::<Vec<_>>();
                    if adjacent.len() > 16 {
                        labels.push(format!("+{} more", adjacent.len() - 16))
                    }
                    supporting.push(format!("{label} {}", labels.join(", ")));
                }
            }
            if supporting.len() == 1 {
                supporting.push("No observed links".into())
            }
            if incoming.get(&key).is_some_and(|v| v.len() > 1) {
                supporting.push("Shared destination".into())
            }
            if cyclic(key, &outgoing) {
                supporting.push("Cycle observed".into())
            }
            let words = format!("{} {}", primary, supporting.join(" ")).to_lowercase();
            query
                .split_whitespace()
                .all(|word| words.contains(word))
                .then(|| Item {
                    identity: ItemId::from_str(&format!("audio-path:{}:{}", key.0, key.1)),
                    kind: "AudioPath".into(),
                    facets: [Facet("audio-path".into())].into(),
                    attributes: Default::default(),
                    provenance: PROVENANCE.into(),
                    presentation_hints: PresentationHints {
                        primary,
                        supporting,
                        ..Default::default()
                    },
                })
        })
        .collect();
    SearchResult {
        items,
        reason: None,
    }
}
