//! Searching a site (§4): the typed text, as the address of that site's
//! results. Nothing is fetched to make that; what opens it is whatever opens
//! any address (§4.2). The web search also lists suggested texts, which
//! arrive after the keystroke that asked for them (§7.1).

use manifold_protocols::SuggestRequest;
use manifold_provider::{Provider, SearchResult, SourceAccess, score::Used};
use manifold_vocab::{
    Attribute, AttributeName, AttributeShape, Facet, FacetContract, Item, ItemId, LiveOrdering,
    LiveResultSet, ModifierId, PresentationHints, Registrations, RequestKind, ScopeName, Section,
    SectionId, SourceRequest, SubscriptionName, Unavailable,
};

const URL: &str = "url";
const SUGGESTIONS_SECTION: &str = "web:results";
const SUBSCRIPTION: &str = "search-suggestions";

/// One site that can be searched, under its own scope.
pub struct SearchProvider {
    scope: &'static str,
    /// What the card says before the text: "Search the web".
    label: &'static str,
    glyph: &'static str,
    /// The results address, up to where the encoded text goes.
    results: &'static str,
    suggests: bool,
}

impl SearchProvider {
    pub fn web() -> Self {
        Self {
            scope: "web",
            label: "Search the web",
            glyph: "\u{f0ac}",
            results: "https://duckduckgo.com/?q=",
            suggests: true,
        }
    }

    pub fn youtube() -> Self {
        Self {
            scope: "yt",
            label: "Search YouTube",
            glyph: "\u{f167}",
            results: "https://www.youtube.com/results?search_query=",
            suggests: false,
        }
    }

    /// A card that opens the results for `text`, showing `primary`.
    fn page(&self, identity: String, text: &str, primary: String) -> Item {
        let url = format!("{}{}", self.results, encode(text));
        Item {
            identity: ItemId::from_str(&identity),
            kind: "Page".to_string(),
            facets: [Facet(URL.to_string())].into(),
            attributes: [(AttributeName::new(URL), Attribute::Text(url))].into(),
            provenance: self.scope.to_string(),
            presentation_hints: PresentationHints {
                found_in: None,
                gauges: Default::default(),
                glyph: self.glyph.to_string(),
                primary,
                supporting: Vec::new(),
                bound_slots: Vec::new(),
                trailing: Vec::new(),
                visual: None,
            },
        }
    }
}

fn suggestions(source: &dyn SourceAccess, text: &str) -> Result<Vec<String>, Unavailable> {
    source
        .source(&SourceRequest {
            kind: RequestKind("search-suggest".into()),
            payload: Box::new(SuggestRequest {
                text: text.to_string(),
            }),
        })?
        .payload
        .downcast::<Vec<String>>()
        .map(|suggestions| *suggestions)
        .map_err(|_| Unavailable::Failed)
}

/// Percent-encodes everything but the characters RFC 3986 calls unreserved.
fn encode(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

impl Provider for SearchProvider {
    /// A search is not a thing to find again, and says too much to keep.
    fn usage_key(&self, _: &Item) -> Option<Vec<u8>> {
        None
    }

    fn registrations(&self) -> Registrations {
        Registrations {
            facets: vec![(
                Facet(URL.to_string()),
                FacetContract::RequiresAttribute {
                    name: AttributeName::new(URL),
                    shape: AttributeShape::Text,
                },
            )],
            attribute_names: vec![(AttributeName::new(URL), AttributeShape::Text)],
            scope: Some(ScopeName(self.scope.to_string())),
            scope_card: Some(manifold_vocab::ScopeCard::new(
                self.glyph,
                self.label.strip_prefix("Search ").unwrap_or(self.label),
            )),
            // Any text matches a search of it, so it waits to be asked (§8.5).
            addressed_only: true,
            ..Registrations::default()
        }
    }

    fn sections(&self) -> Vec<Section> {
        if !self.suggests {
            return Vec::new();
        }
        vec![Section {
            id: SectionId(SUGGESTIONS_SECTION.to_string()),
            heading: "Web".to_string(),
            holds_in_search: false,
        }]
    }

    /// The typed text's own card is in the section too, so there is something
    /// to hold the lease before any suggestion exists.
    fn section_for(&self, _: &Item) -> Option<SectionId> {
        self.suggests
            .then(|| SectionId(SUGGESTIONS_SECTION.to_string()))
    }

    fn live_result_sets(&self) -> Vec<LiveResultSet> {
        if !self.suggests {
            return Vec::new();
        }
        // Volatile so that the first card can say what went wrong. The order
        // is the typed text and then the engine's, so no row moves.
        vec![LiveResultSet {
            section: Some(SectionId(SUGGESTIONS_SECTION.to_string())),
            subscription: SubscriptionName(SUBSCRIPTION.to_string()),
            ordering: LiveOrdering::Volatile,
        }]
    }

    fn weight(&self, item: &Item, _: &str, _: Used) -> i64 {
        i64::from(item.identity == ItemId::from_str(&format!("{}:typed", self.scope)))
    }

    fn search(
        &self,
        query: &str,
        modifiers: &[ModifierId],
        source: &dyn SourceAccess,
    ) -> SearchResult {
        let text = query.trim();
        if text.is_empty() || !modifiers.is_empty() {
            return SearchResult::default();
        }
        let mut typed = self.page(
            format!("{}:typed", self.scope),
            text,
            format!("{} for {text}", self.label),
        );
        let found = if self.suggests {
            suggestions(source, text)
        } else {
            Ok(Vec::new())
        };
        let found = found.unwrap_or_else(|reason| {
            typed.presentation_hints.supporting = vec![format!("Suggestions {}", reason.text())];
            Vec::new()
        });
        let mut items = vec![typed];
        items.extend(
            found
                .into_iter()
                .filter(|suggestion| !suggestion.eq_ignore_ascii_case(text))
                .map(|suggestion| {
                    self.page(
                        format!("{}:suggested:{suggestion}", self.scope),
                        &suggestion,
                        suggestion.clone(),
                    )
                }),
        );
        SearchResult {
            items,
            reason: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use manifold_vocab::SourceResponse;

    struct Nothing;

    impl SourceAccess for Nothing {
        fn source(&self, _: &SourceRequest) -> Result<SourceResponse, Unavailable> {
            Err(Unavailable::NotApplicable)
        }
    }

    struct Suggests;

    impl SourceAccess for Suggests {
        fn source(&self, _: &SourceRequest) -> Result<SourceResponse, Unavailable> {
            Ok(SourceResponse {
                payload: Box::new(vec!["Rust".to_string(), "rust lang".to_string()]),
            })
        }
    }

    #[test]
    fn suggestions_follow_the_typed_text_and_a_failure_is_said() {
        let primaries = |source: &dyn SourceAccess| -> Vec<String> {
            SearchProvider::web()
                .search("rust", &[], source)
                .items
                .into_iter()
                .map(|item| item.presentation_hints.primary)
                .collect()
        };
        assert_eq!(
            primaries(&Suggests),
            ["Search the web for rust", "rust lang"]
        );

        let failed = SearchProvider::web().search("rust", &[], &Nothing);
        assert_eq!(
            failed.items[0].presentation_hints.supporting,
            ["Suggestions not applicable"]
        );
        let youtube = SearchProvider::youtube().search("rust", &[], &Suggests);
        assert_eq!(youtube.items.len(), 1);
    }

    #[test]
    fn the_text_is_encoded_into_the_results_address() {
        let found = SearchProvider::web().search(" !w a&b c# é ", &[], &Nothing);
        assert_eq!(
            found.items[0].attributes[&AttributeName::new(URL)],
            Attribute::Text("https://duckduckgo.com/?q=%21w%20a%26b%20c%23%20%C3%A9".to_string())
        );
        assert!(
            SearchProvider::web()
                .search("  ", &[], &Nothing)
                .items
                .is_empty()
        );
    }
}
