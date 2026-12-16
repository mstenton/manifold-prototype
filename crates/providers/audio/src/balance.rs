use super::*;
use manifold_protocols::{BALANCE_LIST, BalanceTarget, BalanceView, UNITY};

fn percent(gain: u32) -> String {
    format!("{:.2}%", (gain as f64 / UNITY as f64).cbrt() * 100.)
}
fn card(view: BalanceView) -> Item {
    let mut supporting = vec![view.status];
    // Which device is which: a pair's name says neither.
    if let Some([left, right]) = &view.names {
        supporting.push(format!("Left {left} · Right {right}"));
    }
    let mut attributes = BTreeMap::new();
    let mut trailing = vec![];
    let mut gauges = manifold_vocab::Gauges::default();
    let mut levels = Vec::new();
    if let Some(record) = &view.saved {
        trailing.push(format!("{}%", record.position as f64 / 1000.));
        gauges.meter = Some(manifold_vocab::Meter {
            permille: ((record.position + 100000) / 200) as u16,
            text: 0,
        });
        supporting.push(format!(
            "Position {}% · Bases {} / {}",
            record.position as f64 / 1000.,
            percent(record.bases[0].gain),
            percent(record.bases[1].gain)
        ));
        if let Some([left, right]) = record.desired() {
            levels.push(format!("Desired {} / {}", percent(left), percent(right)));
        }
    }
    if let Some([left, right]) = view.levels {
        levels.push(format!("Observed {} / {}", percent(left), percent(right)));
    }
    // Keep the comparison together so both readings fit the four-detail surface.
    if !levels.is_empty() {
        supporting.push(levels.join(" · "));
    }
    if let Some(target) = view.target.or_else(|| {
        view.saved.map(|saved| BalanceTarget {
            name: view.name.clone(),
            keys: saved.keys,
            revision: saved.revision,
            live: None,
        })
    }) {
        let binding = serde_json::to_string(&(&target.keys, target.live)).expect("pair identity");
        attributes.insert(
            AttributeName::new("balance-binding"),
            Attribute::Text(binding),
        );
        attributes.insert(
            AttributeName::new("balance-target"),
            Attribute::Text(serde_json::to_string(&target).expect("balance identity")),
        );
    }
    Item {
        identity: ItemId::from_str(&format!("audio-balance:{}", view.name)),
        kind: "AudioBalance".into(),
        provenance: PROVENANCE.into(),
        facets: [Facet("audio-balance".into())].into(),
        attributes,
        presentation_hints: PresentationHints {
            primary: view.name,
            trailing,
            gauges,
            supporting,
            glyph: "\u{f24e}".into(),
            ..Default::default()
        },
    }
}
pub(super) fn search(query: &str, source: &dyn SourceAccess) -> SearchResult {
    match source
        .source(&SourceRequest {
            kind: RequestKind(BALANCE_LIST.into()),
            payload: Box::new(()),
        })
        .and_then(|r| {
            r.payload
                .downcast::<Vec<BalanceView>>()
                .map_err(|_| Unavailable::Failed)
        }) {
        Err(reason) => SearchResult {
            items: vec![],
            reason: Some(reason),
        },
        Ok(views) => SearchResult {
            items: views
                .into_iter()
                .filter(|v| v.name.to_lowercase().contains(&query.to_lowercase()))
                .map(card)
                .collect(),
            reason: None,
        },
    }
}
