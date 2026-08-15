use manifold_provider::{Provider, SearchResult, SourceAccess};
use manifold_vocab::{
    BoundSlot, CardSlot, Item, ItemId, PanelBinding, PanelField, PanelSpec, PanelValue,
    PresentationHints, SubscriptionName,
};

pub struct CounterProvider;

impl Provider for CounterProvider {
    fn context_panel(&self, _: Option<&Item>) -> Option<PanelSpec> {
        Some(PanelSpec {
            heading: PanelValue {
                value: "Counter".to_string(),
                binding: None,
            },
            visual: None,
            fields: vec![PanelField {
                label: "Value".to_string(),
                value: PanelValue {
                    value: "0".to_string(),
                    binding: Some(PanelBinding {
                        subscription: SubscriptionName("system.counter".to_string()),
                        field: "count".to_string(),
                    }),
                },
            }],
        })
    }

    fn search(
        &self,
        _: &str,
        _: &[manifold_vocab::ModifierId],
        _: &dyn SourceAccess,
    ) -> SearchResult {
        SearchResult {
            items: vec![Item {
                identity: ItemId::from_str("system-counter"),
                kind: "Counter".to_string(),
                facets: Default::default(),
                attributes: Default::default(),
                provenance: "system-counter".to_string(),
                presentation_hints: PresentationHints {
                    glyph: "#".to_string(),
                    primary: "0".to_string(),
                    supporting: Vec::new(),
                    bound_slots: vec![BoundSlot {
                        slot: CardSlot::Primary,
                        subscription: SubscriptionName("system.counter".to_string()),
                        field: "count".to_string(),
                    }],
                },
            }],
            reason: None,
        }
    }
}
