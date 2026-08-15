use manifold_provider::{Provider, SearchResult, SourceAccess};
use manifold_vocab::{BoundSlot, CardSlot, Item, ItemId, PresentationHints, SubscriptionName};

pub struct CounterProvider;

impl Provider for CounterProvider {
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
