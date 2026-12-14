//! System's Audio container and its individual outputs (§4.6, §8.2).

use std::collections::{BTreeMap, BTreeSet};

use manifold_protocols::{AudioOutput, AudioOutputListRequest};
use manifold_provider::{SearchResult, SourceAccess};
use manifold_vocab::{
    Attribute, AttributeName, Conditions, Facet, Item, ItemId, PresentationHints, RequestKind,
    SourceRequest, Unavailable,
};

use super::{CLASS_ATTRIBUTE, PROVENANCE, QUANTITY_ATTRIBUTE, READING_FACET};

pub(super) const SECTION: &str = "audio-outputs";
pub(super) const CLASS: &str = "audio";
pub(super) const FACET: &str = "audio-output";
pub(super) const ID_ATTRIBUTE: &str = "output-id";
pub(super) const STATE_ATTRIBUTE: &str = "output-state";
pub(super) const CHANGED: &str = "audio.outputs.changed";
pub(super) const CONTAINER_KIND: &str = "Container";
const CONTAINER_ID: &str = "system:audio";
const AUDIO_WORDS: [&str; 3] = ["audio", "sound", "outputs"];

pub(super) fn is_container(item: &Item) -> bool {
    item.provenance == PROVENANCE && item.identity == ItemId::from_str(CONTAINER_ID)
}

pub(super) fn explicitly_requested(conditions: &Conditions) -> bool {
    conditions
        .either(&AttributeName::new(CLASS_ATTRIBUTE))
        .is_some_and(|classes| classes.contains(CLASS))
}

pub(super) fn requested(conditions: &Conditions, addressed: bool) -> bool {
    let classes = conditions.either(&AttributeName::new(CLASS_ATTRIBUTE));
    classes.map_or(addressed, |classes| classes.contains(CLASS))
        && conditions
            .either(&AttributeName::new(QUANTITY_ATTRIBUTE))
            .is_none()
        && conditions.facet(&Facet(READING_FACET.into())) != Some(true)
        && conditions.facet(&Facet(FACET.into())) != Some(false)
}

fn audio_word(word: &str) -> bool {
    AUDIO_WORDS.iter().any(|alias| alias.starts_with(word))
}

pub(super) fn describes_group(query: &str) -> bool {
    query.split_whitespace().all(audio_word)
}

pub(super) fn group(source: &dyn SourceAccess) -> Item {
    let (default, count) = match outputs(source) {
        Ok(outputs) => {
            let count = outputs.len();
            let label = if count == 1 { "output" } else { "outputs" };
            let default = outputs
                .iter()
                .find(|output| output.default)
                .map(|output| format!("Default: {}", output.description));
            (default, format!("{count} {label}"))
        }
        Err(reason) => (None, format!("Unavailable: {}", reason.text())),
    };
    Item {
        identity: ItemId::from_str(CONTAINER_ID),
        kind: CONTAINER_KIND.into(),
        facets: BTreeSet::from([Facet("container".into())]),
        attributes: BTreeMap::from([(
            AttributeName::new(CLASS_ATTRIBUTE),
            Attribute::Text(CLASS.into()),
        )]),
        provenance: PROVENANCE.into(),
        presentation_hints: PresentationHints {
            glyph: "\u{f028}".into(),
            primary: "Audio".into(),
            supporting: default.into_iter().collect(),
            trailing: vec![count],
            ..Default::default()
        },
    }
}

fn item(output: AudioOutput) -> Item {
    let state: Vec<&str> = [
        (output.default, "default"),
        (output.muted, "muted"),
        (output.volume >= 100, "full"),
        (output.volume == 0, "silent"),
    ]
    .into_iter()
    .filter_map(|(holds, name)| holds.then_some(name))
    .collect();
    let text = |name: &str, value: String| (AttributeName::new(name), Attribute::Text(value));
    let mut said = vec![if output.muted {
        "muted".to_string()
    } else {
        format!("{}%", output.volume)
    }];
    if output.default {
        said.insert(0, "In use".to_string());
    }
    Item {
        identity: ItemId::from_str(&format!("output:{}", output.id)),
        kind: "AudioOutput".to_string(),
        facets: BTreeSet::from([Facet(FACET.to_string())]),
        attributes: BTreeMap::from([
            text(CLASS_ATTRIBUTE, CLASS.into()),
            text(ID_ATTRIBUTE, output.id),
            text(STATE_ATTRIBUTE, state.join(",")),
        ]),
        provenance: PROVENANCE.to_string(),
        presentation_hints: PresentationHints {
            found_in: None,
            gauges: Default::default(),
            glyph: if output.muted { "\u{f026}" } else { "\u{f028}" }.to_string(),
            primary: output.description,
            supporting: vec![said.join(" · ")],
            bound_slots: Vec::new(),
            trailing: Vec::new(),
            visual: None,
        },
    }
}

fn outputs(source: &dyn SourceAccess) -> Result<Vec<AudioOutput>, Unavailable> {
    source
        .source(&SourceRequest {
            kind: RequestKind("audio-output-list".into()),
            payload: Box::new(AudioOutputListRequest),
        })
        .and_then(|response| {
            response
                .payload
                .downcast::<Vec<AudioOutput>>()
                .map(|outputs| *outputs)
                .map_err(|_| Unavailable::Failed)
        })
}

pub(super) fn search(query: &str, source: &dyn SourceAccess) -> SearchResult {
    let mut outputs = match outputs(source) {
        Ok(outputs) => outputs,
        Err(reason) => {
            return SearchResult {
                items: Vec::new(),
                reason: Some(reason),
            };
        }
    };
    // A fresh browse leads with the default. Live updates keep existing
    // rows in place (§7.1).
    outputs.sort_by_key(|output| !output.default);
    SearchResult {
        items: outputs
            .into_iter()
            .filter(|output| {
                let name = output.description.to_lowercase();
                query
                    .split_whitespace()
                    .all(|word| name.contains(word) || audio_word(word))
            })
            .map(item)
            .collect(),
        reason: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use manifold_vocab::SourceResponse;

    struct One;

    impl SourceAccess for One {
        fn source(&self, _: &SourceRequest) -> Result<SourceResponse, Unavailable> {
            Ok(SourceResponse {
                payload: Box::new(vec![AudioOutput {
                    id: "sink".into(),
                    description: "Desk Speakers".into(),
                    default: true,
                    muted: false,
                    volume: 40,
                }]),
            })
        }
    }

    #[test]
    fn an_output_says_whether_it_is_used_and_how_loud() {
        let found = search("desk", &One).items;
        assert_eq!(found[0].presentation_hints.supporting, ["In use · 40%"]);
        assert!(search("phones", &One).items.is_empty());
    }
}
