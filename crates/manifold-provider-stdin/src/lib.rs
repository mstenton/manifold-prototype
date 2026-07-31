//! The stdin Provider (§7.2): "reading items from standard input is the
//! model at minimum complexity" — the simplest possible Provider, every
//! line a glyph and a primary and nothing else.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, BufRead, Read};

use manifold_provider::{Provider, SearchResult};
use manifold_vocab::{Item, PresentationHints};

const PROVENANCE: &str = "stdin";
const GLYPH: &str = ">";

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
        for line in io::BufReader::new(reader).lines() {
            let line = line?;
            items.push(Item {
                identity: line.clone(),
                kind: "Line".to_string(),
                facets: BTreeSet::new(),
                attributes: BTreeMap::new(),
                provenance: PROVENANCE.to_string(),
                presentation_hints: PresentationHints {
                    glyph: GLYPH.to_string(),
                    primary: line,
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
    /// Arrival only (§7). The query is unused here: Core's query path is
    /// where the (currently trivial) filter standing in for §10.6's
    /// ranking is applied, so this just hands back everything that
    /// arrived. Registers nothing — no facets, no attribute names — which
    /// is correct for this Provider, not an oversight.
    fn search(&self, _query: &str) -> SearchResult {
        SearchResult {
            items: self.items.clone(),
            reason: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_line_becomes_one_item_with_matching_primary() {
        let input = "alpha\nbeta\ngamma\n";
        let provider = StdinProvider::from_reader(input.as_bytes()).unwrap();
        let result = provider.search("");

        assert_eq!(result.items.len(), 3);
        let primaries: Vec<_> = result
            .items
            .iter()
            .map(|item| item.presentation_hints.primary.as_str())
            .collect();
        assert_eq!(primaries, ["alpha", "beta", "gamma"]);
    }
}
