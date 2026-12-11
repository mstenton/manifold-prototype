//! The stdin Provider (§7.2): "reading items from standard input is the
//! model at minimum complexity" — the simplest possible Provider, every
//! line a glyph and a primary and nothing else.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, BufRead, Read};

use manifold_provider::{
    Provider, SearchResult,
    score::{Score, Used},
};
use manifold_vocab::{Item, ItemId, PresentationHints, Registrations, ScopeName};

const PROVENANCE: &str = "stdin";
const GLYPH: &str = "\u{f105}";

/// Reads every line to end of input, once, at construction. §7.2: a pipe
/// left open with lines still arriving would be a live result set with a
/// different event source — deliberately not built here. This provider
/// reads once and holds what it read; `search` never touches the source
/// again.
pub struct StdinProvider {
    items: Vec<Item>,
}

impl StdinProvider {
    pub fn from_reader<R: Read>(reader: R) -> io::Result<Self> {
        let mut items = Vec::new();
        for (position, line) in io::BufReader::new(reader).lines().enumerate() {
            let line = line?;
            items.push(Item {
                // Unique within the provenance (§3.2): two identical lines are
                // two items, and Cursor and Selection anchor by identity
                // (§7.1), so the text alone would make the second the first.
                identity: ItemId::from_str(&format!("{position}\0{line}")),
                kind: "Line".to_string(),
                facets: BTreeSet::new(),
                attributes: BTreeMap::new(),
                provenance: PROVENANCE.to_string(),
                presentation_hints: PresentationHints {
                    found_in: None,
                    gauges: Default::default(),
                    glyph: GLYPH.to_string(),
                    primary: line,
                    supporting: Vec::new(),
                    bound_slots: Vec::new(),
                    trailing: Vec::new(),
                    visual: None,
                },
            });
        }
        Ok(Self { items })
    }

    pub fn from_stdin() -> io::Result<Self> {
        Self::from_reader(io::stdin())
    }
}

impl Provider for StdinProvider {
    /// Piped lines are whatever a script had to hand: none are written down.
    fn usage_key(&self, _: &Item) -> Option<Vec<u8>> {
        None
    }

    fn registrations(&self) -> Registrations {
        Registrations {
            scope: Some(ScopeName("stdin".to_string())),
            scope_card: Some(manifold_vocab::ScopeCard::new("\u{f120}", "Input")),
            ..Default::default()
        }
    }

    fn weight(&self, item: &Item, query: &str, used: Used) -> i64 {
        Score::new(query)
            .used(used)
            .name(&item.presentation_hints.primary)
            .total()
    }

    /// Matches the query against each line's text (§7). §10.6: "A
    /// Provider supplies weight. Match quality is its own business" —
    /// deciding whether a line is a match is exactly that, so it happens
    /// here, not in Core. This is a case-insensitive substring match, a
    /// trivial stand-in for real weight-based matching; there is no
    /// weight yet, only membership. Core still owns final ordering and
    /// placement (§10.6) — this Provider does not sort its results, it
    /// only decides which of them qualify.
    ///
    /// Registers nothing — no facets, no attribute names — which is
    /// correct for this Provider, not an oversight.
    fn search(
        &self,
        query: &str,
        modifiers: &[manifold_vocab::ModifierId],
        _source: &dyn manifold_provider::SourceAccess,
    ) -> SearchResult {
        if !modifiers.is_empty() {
            return SearchResult::default();
        }
        let query = query.to_lowercase();
        let items = self
            .items
            .iter()
            .filter(|item| {
                query.is_empty()
                    || item
                        .presentation_hints
                        .primary
                        .to_lowercase()
                        .contains(&query)
            })
            .cloned()
            .collect();
        SearchResult {
            items,
            reason: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoSource;

    impl manifold_provider::SourceAccess for NoSource {
        fn source(
            &self,
            _request: &manifold_vocab::SourceRequest,
        ) -> Result<manifold_vocab::SourceResponse, manifold_vocab::Unavailable> {
            Err(manifold_vocab::Unavailable::NotApplicable)
        }
    }

    impl StdinProvider {
        fn search(&self, query: &str, modifiers: &[manifold_vocab::ModifierId]) -> SearchResult {
            <Self as Provider>::search(self, query, modifiers, &NoSource)
        }
    }

    #[test]
    fn each_line_becomes_one_item_with_matching_primary() {
        let input = "alpha\nbeta\ngamma\n";
        let provider = StdinProvider::from_reader(input.as_bytes()).unwrap();
        let result = provider.search("", &[]);

        assert_eq!(result.items.len(), 3);
        let primaries: Vec<_> = result
            .items
            .iter()
            .map(|item| item.presentation_hints.primary.as_str())
            .collect();
        assert_eq!(primaries, ["alpha", "beta", "gamma"]);
    }

    #[test]
    fn query_matches_expected_subset_case_insensitively() {
        let input = "Documentation.md\nreadme.txt\nDOCKERFILE\n";
        let provider = StdinProvider::from_reader(input.as_bytes()).unwrap();
        let result = provider.search("doc", &[]);

        let primaries: Vec<_> = result
            .items
            .iter()
            .map(|item| item.presentation_hints.primary.as_str())
            .collect();
        assert_eq!(primaries, ["Documentation.md", "DOCKERFILE"]);
    }

    #[test]
    fn empty_query_matches_everything() {
        let input = "alpha\nbeta\n";
        let provider = StdinProvider::from_reader(input.as_bytes()).unwrap();
        let result = provider.search("", &[]);
        assert_eq!(result.items.len(), 2);
    }
}
