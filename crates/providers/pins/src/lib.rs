//! What the user has kept in view (§4): the pinned Items, as they were when
//! pinned, with their bound values live while shown (§10.5).
//!
//! It keeps nothing of its own. The book is the daemon's, shared by every
//! session, and this only reads it. Addressed only (§8.5): a pin is a copy of
//! something another Provider already finds, so a passing search must not
//! show it twice.

use manifold_provider::{Provider, SearchResult, SourceAccess};
use manifold_vocab::{ModifierId, PinBook, Registrations, ScopeCard, ScopeName};

const SCOPE: &str = "pins";

pub struct PinsProvider {
    book: PinBook,
}

impl PinsProvider {
    pub fn new(book: PinBook) -> Self {
        Self { book }
    }
}

impl Provider for PinsProvider {
    fn registrations(&self) -> Registrations {
        Registrations {
            scope: Some(ScopeName(SCOPE.to_string())),
            scope_card: Some(ScopeCard::new("\u{f08d}", "Pinned")),
            addressed_only: true,
            lists_standing: true,
            ..Registrations::default()
        }
    }

    /// Oldest pin first, so a pin does not move when another is added (§5.12).
    fn search(&self, query: &str, modifiers: &[ModifierId], _: &dyn SourceAccess) -> SearchResult {
        // Declares no Modifiers, so under one it contributes nothing (§10.1).
        if !modifiers.is_empty() {
            return SearchResult::default();
        }
        let query = query.to_lowercase();
        SearchResult {
            items: self
                .book
                .items()
                .into_iter()
                .filter(|item| {
                    query.is_empty()
                        || item
                            .presentation_hints
                            .primary
                            .to_lowercase()
                            .contains(&query)
                })
                .collect(),
            reason: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use manifold_vocab::{Facet, Item, ItemId, LIVE_FACET, PresentationHints};

    fn reading(name: &str) -> Item {
        Item {
            identity: ItemId::from_str(name),
            kind: "Reading".to_string(),
            facets: [Facet(LIVE_FACET.to_string())].into(),
            attributes: Default::default(),
            provenance: "system".to_string(),
            presentation_hints: PresentationHints {
                primary: name.to_string(),
                ..PresentationHints::default()
            },
        }
    }

    #[test]
    fn pins_come_back_in_the_order_they_were_made_and_filter_by_name() {
        let book = PinBook::default();
        book.pin(&reading("Memory"));
        book.pin(&reading("Processor"));
        let provider = PinsProvider::new(book);
        let names = |query: &str| -> Vec<String> {
            provider
                .search(query, &[], &manifold_provider::NoSource)
                .items
                .into_iter()
                .map(|item| item.presentation_hints.primary)
                .collect()
        };
        assert_eq!(names(""), ["Memory", "Processor"]);
        assert_eq!(names("proc"), ["Processor"]);
    }

    #[test]
    fn it_is_addressed_only() {
        assert!(
            PinsProvider::new(PinBook::default())
                .registrations()
                .addressed_only
        );
    }
}
