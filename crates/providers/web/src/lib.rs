//! Searching a site (§4): the typed text, as the address of that site's
//! results. Nothing is fetched to make it; what opens it is whatever opens
//! any address (§4.2).

use manifold_provider::{Provider, SearchResult, SourceAccess};
use manifold_vocab::{
    Attribute, AttributeName, AttributeShape, Facet, FacetContract, Item, ItemId, ModifierId,
    PresentationHints, Registrations, ScopeName,
};

const URL: &str = "url";

/// One site that can be searched, under its own scope.
pub struct SearchProvider {
    scope: &'static str,
    /// What the card says before the text: "Search the web".
    label: &'static str,
    glyph: &'static str,
    /// The results address, up to where the encoded text goes.
    results: &'static str,
}

impl SearchProvider {
    pub fn web() -> Self {
        Self {
            scope: "web",
            label: "Search the web",
            glyph: "\u{f0ac}",
            results: "https://duckduckgo.com/?q=",
        }
    }

    pub fn youtube() -> Self {
        Self {
            scope: "yt",
            label: "Search YouTube",
            glyph: "\u{f167}",
            results: "https://www.youtube.com/results?search_query=",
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
            // Any text matches a search of it, so it waits to be asked (§8.5).
            addressed_only: true,
            ..Registrations::default()
        }
    }

    fn search(
        &self,
        query: &str,
        modifiers: &[ModifierId],
        _source: &dyn SourceAccess,
    ) -> SearchResult {
        let text = query.trim();
        if text.is_empty() || !modifiers.is_empty() {
            return SearchResult::default();
        }
        SearchResult {
            items: vec![self.page(
                format!("{}:typed", self.scope),
                text,
                format!("{} for {text}", self.label),
            )],
            reason: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use manifold_vocab::{SourceRequest, SourceResponse, Unavailable};

    struct Nothing;

    impl SourceAccess for Nothing {
        fn source(&self, _: &SourceRequest) -> Result<SourceResponse, Unavailable> {
            Err(Unavailable::NotApplicable)
        }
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
