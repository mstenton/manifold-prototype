//! The stdin Provider (§7.2): "reading items from standard input is the
//! model at minimum complexity" — the simplest possible Provider, every
//! line a glyph and a primary and nothing else.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, BufRead, Read};

use manifold_provider::{
    Provider, SearchResult,
    score::{Score, Used},
};
use manifold_vocab::{
    Attribute, AttributeName, AttributeShape, Item, ItemId, PresentationHints, Registrations,
    ScopeName,
};

const PROVENANCE: &str = "stdin";
const GLYPH: &str = "\u{f105}";
const ANSWER: &str = "answer";
const DEFAULT_PROMPT: &str = "Input";
const TYPED_GLYPH: &str = "\u{f040}";

fn typed_id(text: &str) -> ItemId {
    ItemId::from_str(&format!("typed\0{text}"))
}

/// The line that offers whatever was typed as the answer. Unique within the
/// provenance (§3.2) because a piped line's identity starts with its number.
fn typed(text: &str, format: Format) -> Item {
    let mut attributes = BTreeMap::new();
    if format == Format::Index {
        attributes.insert(
            AttributeName::new(ANSWER),
            Attribute::Text("-1".to_string()),
        );
    }
    Item {
        identity: typed_id(text),
        kind: "Line".to_string(),
        facets: BTreeSet::new(),
        attributes,
        provenance: PROVENANCE.to_string(),
        presentation_hints: PresentationHints {
            glyph: TYPED_GLYPH.to_string(),
            primary: text.to_string(),
            supporting: vec!["as typed".to_string()],
            ..Default::default()
        },
    }
}

/// Reads every line to end of input, once, at construction. §7.2: a pipe
/// left open with lines still arriving would be a live result set with a
/// different event source — deliberately not built here. This provider
/// reads once and holds what it read; `search` never touches the source
/// again.
/// What choosing a line answers with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Format {
    /// The line itself.
    #[default]
    Line,
    /// Its position in the input, from zero; typed text is -1.
    Index,
}

pub struct StdinProvider {
    items: Vec<Item>,
    /// Whether what was typed is itself an acceptable answer. dmenu's
    /// behaviour, so on by default; a script that must be given one of its
    /// own lines turns it off.
    free_text: bool,
    /// What the chip that names this session says. A prompt (`dmenu -p`) is
    /// not a new mechanism: it is the scope's card, whose name is what a
    /// committed scope shows (§8.3, §10.1).
    prompt: String,
    format: Format,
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
        Ok(Self {
            items,
            free_text: true,
            prompt: DEFAULT_PROMPT.to_string(),
            format: Format::Line,
        })
    }

    /// What choosing a line answers with (`rofi -format i`).
    pub fn with_format(mut self, format: Format) -> Self {
        if format == Format::Index {
            // Stated once, here: the Adapter prints whatever a line says its
            // answer is, and knows nothing of formats.
            for (position, item) in self.items.iter_mut().enumerate() {
                item.attributes.insert(
                    AttributeName::new(ANSWER),
                    Attribute::Text(position.to_string()),
                );
            }
        }
        self.format = format;
        self
    }

    /// Names the session, as the chip beside the Entry says.
    pub fn with_prompt(mut self, prompt: &str) -> Self {
        self.prompt = prompt.to_string();
        self
    }

    /// Only the piped lines may be chosen; typing narrows them and never
    /// becomes an answer of its own.
    pub fn without_free_text(mut self) -> Self {
        self.free_text = false;
        self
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
            attribute_names: vec![(AttributeName::new(ANSWER), AttributeShape::Text)],
            scope: Some(ScopeName("stdin".to_string())),
            scope_card: Some(manifold_vocab::ScopeCard::new("\u{f120}", &self.prompt)),
            ..Default::default()
        }
    }

    fn weight(&self, item: &Item, query: &str, used: Used) -> i64 {
        // Below every match, which weighs at least a step (§10.6): what was
        // typed is the last resort, reached by moving past the matches, and
        // the only card when nothing matched, so the Cursor lands on it.
        if item.identity == typed_id(&item.presentation_hints.primary) {
            return -1;
        }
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
        let typed_text = query;
        let query = query.to_lowercase();
        let mut items: Vec<Item> = self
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
        // Offered unless it is blank, or already exactly one of the lines
        // (choosing that line is the same answer).
        if self.free_text
            && !typed_text.trim().is_empty()
            && !self
                .items
                .iter()
                .any(|item| item.presentation_hints.primary == typed_text)
        {
            items.push(typed(typed_text, self.format));
        }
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
        // Strict, because this is about which lines match, not the typed one.
        let provider = StdinProvider::from_reader(input.as_bytes())
            .unwrap()
            .without_free_text();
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

    fn primaries(result: &SearchResult) -> Vec<&str> {
        result
            .items
            .iter()
            .map(|item| item.presentation_hints.primary.as_str())
            .collect()
    }

    #[test]
    fn what_was_typed_is_offered_after_the_matches() {
        let provider = StdinProvider::from_reader(&b"alpha\nbeta\n"[..]).unwrap();
        assert_eq!(primaries(&provider.search("al", &[])), ["alpha", "al"]);
        assert_eq!(primaries(&provider.search("zzz", &[])), ["zzz"]);
    }

    #[test]
    fn typed_text_weighs_less_than_any_match() {
        let provider = StdinProvider::from_reader(&b"alpha\n"[..]).unwrap();
        let result = provider.search("al", &[]);
        let weights: Vec<i64> = result
            .items
            .iter()
            .map(|item| provider.weight(item, "al", Used::default()))
            .collect();
        assert!(weights[0] > 0 && weights[1] < 0, "{weights:?}");
    }

    #[test]
    fn typing_exactly_a_line_does_not_offer_it_twice() {
        let provider = StdinProvider::from_reader(&b"alpha\nbeta\n"[..]).unwrap();
        assert_eq!(primaries(&provider.search("alpha", &[])), ["alpha"]);
    }

    #[test]
    fn nothing_is_offered_for_an_empty_or_blank_query() {
        let provider = StdinProvider::from_reader(&b"alpha\n"[..]).unwrap();
        assert_eq!(primaries(&provider.search("", &[])), ["alpha"]);
        assert_eq!(primaries(&provider.search("  ", &[])), Vec::<&str>::new());
    }

    #[test]
    fn a_strict_provider_never_offers_what_was_typed() {
        let provider = StdinProvider::from_reader(&b"alpha\n"[..])
            .unwrap()
            .without_free_text();
        assert_eq!(primaries(&provider.search("zzz", &[])), Vec::<&str>::new());
    }

    #[test]
    fn the_prompt_is_what_the_scope_card_says() {
        let provider = StdinProvider::from_reader(&b""[..]).unwrap();
        assert_eq!(provider.registrations().scope_card.unwrap().name, "Input");
        let named = provider.with_prompt("Run:");
        assert_eq!(named.registrations().scope_card.unwrap().name, "Run:");
    }

    fn answer(item: &Item) -> Option<&str> {
        match item.attributes.get(&AttributeName::new(ANSWER)) {
            Some(Attribute::Text(answer)) => Some(answer),
            _ => None,
        }
    }

    #[test]
    fn by_default_a_line_states_no_answer_of_its_own() {
        let provider = StdinProvider::from_reader(&b"alpha\n"[..]).unwrap();
        assert_eq!(answer(&provider.search("", &[]).items[0]), None);
    }

    #[test]
    fn index_format_answers_with_the_position_in_the_input_even_when_filtered() {
        let provider = StdinProvider::from_reader(&b"alpha\nbeta\ngamma\n"[..])
            .unwrap()
            .with_format(Format::Index);
        let found = provider.search("gam", &[]);
        assert_eq!(answer(&found.items[0]), Some("2"));
        // What was typed is not any line.
        assert_eq!(answer(&found.items[1]), Some("-1"));
    }
}
