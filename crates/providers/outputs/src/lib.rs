//! Where sound can go (§4): one card for each output.

use std::collections::{BTreeMap, BTreeSet};

use manifold_protocols::{AudioOutput, AudioOutputListRequest};
use manifold_provider::{
    Arranges, Provider, SearchResult, SourceAccess,
    score::{Score, Used},
};
use manifold_vocab::{
    Attribute, AttributeName, AttributeShape, Facet, FacetContract, Item, ItemId, LiveOrdering,
    LiveResultSet, ModifierId, PresentationHints, Registrations, RequestKind, ScopeName,
    SourceRequest, SubscriptionName, Unavailable,
};

const PROVENANCE: &str = "outputs";
const OUTPUT_FACET: &str = "audio-output";
const ID_ATTRIBUTE: &str = "output-id";
const STATE_ATTRIBUTE: &str = "output-state";

pub struct OutputsProvider;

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
        facets: BTreeSet::from([Facet(OUTPUT_FACET.to_string())]),
        attributes: BTreeMap::from([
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

impl Provider for OutputsProvider {
    fn ranks(&self) -> Option<&dyn manifold_provider::Ranks> {
        Some(self)
    }

    fn arranges(&self) -> Option<&dyn Arranges> {
        Some(self)
    }

    fn registrations(&self) -> Registrations {
        Registrations {
            facets: vec![(Facet(OUTPUT_FACET.to_string()), FacetContract::None)],
            attribute_names: vec![
                (AttributeName::new(ID_ATTRIBUTE), AttributeShape::Text),
                (AttributeName::new(STATE_ATTRIBUTE), AttributeShape::Text),
            ],
            scope: Some(ScopeName(PROVENANCE.to_string())),
            scope_card: Some(manifold_vocab::ScopeCard::new("\u{f028}", "Outputs")),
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
        if !modifiers.is_empty() {
            return SearchResult::default();
        }
        let outputs = source
            .source(&SourceRequest {
                kind: RequestKind("audio-output-list".into()),
                payload: Box::new(AudioOutputListRequest),
            })
            .and_then(|response| {
                response
                    .payload
                    .downcast::<Vec<AudioOutput>>()
                    .map_err(|_| Unavailable::Failed)
            });
        let outputs = match outputs {
            Ok(outputs) => *outputs,
            Err(reason) => {
                return SearchResult {
                    items: Vec::new(),
                    reason: Some(reason),
                };
            }
        };
        let query = query.to_lowercase();
        SearchResult {
            items: outputs
                .into_iter()
                .filter(|output| {
                    let words = output.description.to_lowercase();
                    query.split_whitespace().all(|word| words.contains(word))
                })
                .map(item)
                .collect(),
            reason: None,
        }
    }
}

impl manifold_provider::Ranks for OutputsProvider {
    /// Choosing an output says nothing about which is wanted next.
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

impl Arranges for OutputsProvider {
    fn live_result_sets(&self) -> Vec<LiveResultSet> {
        vec![LiveResultSet {
            section: None,
            subscription: SubscriptionName("audio.outputs.changed".into()),
            ordering: LiveOrdering::Stable,
        }]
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
        let found = OutputsProvider.search("desk", &[], &One).items;
        assert_eq!(found[0].presentation_hints.supporting, ["In use · 40%"]);
        assert!(OutputsProvider.search("phones", &[], &One).items.is_empty());
    }
}
