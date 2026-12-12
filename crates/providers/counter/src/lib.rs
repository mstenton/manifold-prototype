use manifold_provider::{Presents, Provider, SearchResult, SourceAccess};
use manifold_vocab::{
    BoundSlot, CardSlot, Item, ItemId, LiveOrdering, LiveResultSet, PanelBinding, PanelField,
    PanelSpec, PanelValue, PresentationHints, Registrations, ScopeName, Section, SectionId,
    SubscriptionName,
};

use std::sync::atomic::{AtomicU64, Ordering};

pub struct CounterProvider {
    searches: AtomicU64,
}

impl CounterProvider {
    pub fn new() -> Self {
        Self {
            searches: AtomicU64::new(0),
        }
    }
}

impl Default for CounterProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl Provider for CounterProvider {
    fn arranges(&self) -> Option<&dyn manifold_provider::Arranges> {
        Some(self)
    }

    fn presents(&self) -> Option<&dyn manifold_provider::Presents> {
        Some(self)
    }

    fn registrations(&self) -> Registrations {
        Registrations {
            scope: Some(ScopeName("counter".to_string())),
            scope_card: Some(manifold_vocab::ScopeCard::new("\u{f1ec}", "Counter")),
            ..Default::default()
        }
    }

    /// Declares no Modifiers, so under one it contributes nothing (§10.1).
    fn search(
        &self,
        _: &str,
        modifiers: &[manifold_vocab::ModifierId],
        _: &dyn SourceAccess,
    ) -> SearchResult {
        if !modifiers.is_empty() {
            return SearchResult::default();
        }
        let count = self.searches.fetch_add(1, Ordering::Relaxed);
        SearchResult {
            items: vec![Item {
                identity: ItemId::from_str("system-counter"),
                kind: "Counter".to_string(),
                facets: Default::default(),
                attributes: Default::default(),
                provenance: "system-counter".to_string(),
                presentation_hints: PresentationHints {
                    found_in: None,
                    gauges: Default::default(),
                    glyph: "\u{f201}".to_string(),
                    primary: format!("Counter {count}"),
                    supporting: Vec::new(),
                    bound_slots: vec![BoundSlot {
                        slot: CardSlot::Primary,
                        subscription: SubscriptionName("system.counter".to_string()),
                        field: "count".to_string(),
                    }],
                    trailing: Vec::new(),
                    visual: None,
                },
            }],
            reason: None,
        }
    }
}

impl manifold_provider::Arranges for CounterProvider {
    fn sections(&self) -> Vec<Section> {
        vec![Section {
            id: SectionId("system-counter".to_string()),
            heading: "Counter".to_string(),
            holds_in_search: false,
        }]
    }
    fn section_for(&self, _: &Item) -> Option<SectionId> {
        Some(SectionId("system-counter".to_string()))
    }
    fn live_result_sets(&self) -> Vec<LiveResultSet> {
        vec![LiveResultSet {
            section: Some(SectionId("system-counter".to_string())),
            subscription: SubscriptionName("system.counter".to_string()),
            ordering: LiveOrdering::Stable,
        }]
    }
}

impl Presents for CounterProvider {
    fn context_panel(&self, container: Option<&Item>) -> Option<PanelSpec> {
        // This domain has no containers, so every one is another's (§9.4).
        if container.is_some() {
            return None;
        }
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
                progress: None,
            }],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use manifold_vocab::{ModifierId, SourceRequest, SourceResponse, Unavailable};

    struct NoSource;

    impl SourceAccess for NoSource {
        fn source(&self, _: &SourceRequest) -> Result<SourceResponse, Unavailable> {
            Err(Unavailable::NotApplicable)
        }
    }

    #[test]
    fn under_a_modifier_it_contributes_nothing() {
        let counter = CounterProvider::new();
        assert!(
            counter
                .search("", &[ModifierId::from_str("files:content")], &NoSource)
                .items
                .is_empty()
        );
        assert_eq!(counter.search("", &[], &NoSource).items.len(), 1);
    }
}
