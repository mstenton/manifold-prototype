//! The stdin Provider (§7.2): "reading items from standard input is the
//! model at minimum complexity" — the simplest possible Provider, every
//! line a glyph and a primary and nothing else.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, BufRead, Read};
use std::sync::Mutex;

use manifold_protocols::{
    STDIN_LINES_REQUEST, STDIN_LINES_SUBSCRIPTION, StdinLines, StdinLinesRequest,
};
use manifold_provider::{
    Provider, SearchResult,
    score::{Score, Used},
};
use manifold_vocab::{
    Attribute, AttributeName, AttributeShape, Item, ItemId, LiveOrdering, LiveResultSet,
    PresentationHints, Registrations, RequestKind, ScopeName, SourceRequest, SubscriptionName,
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

/// What choosing a line answers with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Format {
    /// The line itself.
    #[default]
    Line,
    /// Its position in the input, from zero; typed text is -1.
    Index,
}

/// Lines handed in. Either all read up front (`from_reader`), or streamed:
/// then `search` asks its Integrator for what has arrived since it last
/// looked, and the listing re-runs when more does (§7.1, §7.2). A Provider
/// holds no connection (§5.1), so the descriptor is never here.
pub struct StdinProvider {
    /// Every line so far, as an Item. Behind a lock because `search` takes
    /// `&self` and a streamed listing grows between searches.
    items: Mutex<Vec<Item>>,
    /// Whether more lines can still arrive from an Integrator.
    streaming: bool,
    /// Whether what was typed is itself an acceptable answer. dmenu's
    /// behaviour, so on by default; a script that must be given one of its
    /// own lines turns it off.
    free_text: bool,
    /// What the chip that names this session says. A prompt (`dmenu -p`) is
    /// not a new mechanism: it is the scope's card, whose name is what a
    /// committed scope shows (§8.3, §10.1).
    prompt: String,
    format: Format,
    /// Which tab-separated fields a line shows (`MANIFOLD_COLUMNS`), counted
    /// from one. `None` shows the line whole.
    columns: Option<Vec<usize>>,
    /// The lines of a listing read up front, kept so that choosing a format or
    /// columns afterwards can state each Item again. Empty when streamed: those
    /// builders run before any line has arrived.
    raw: Vec<String>,
}

/// One piped line as an Item. Its identity is unique within the provenance
/// (§3.2): two identical lines are two items, and Cursor and Selection anchor
/// by identity (§7.1), so the text alone would make the second the first.
///
/// With columns, the line is what the listing shows of it and not what it is:
/// the first shown field is its primary text and the others its supporting
/// text, and the line itself is what choosing it answers, unless the format
/// says otherwise (§13.1: a Provider states what an Item is).
fn line_item(position: usize, line: String, format: Format, columns: Option<&[usize]>) -> Item {
    let mut attributes = BTreeMap::new();
    if format == Format::Index {
        attributes.insert(
            AttributeName::new(ANSWER),
            Attribute::Text(position.to_string()),
        );
    }
    let identity = ItemId::from_str(&format!("{position}\0{line}"));
    let mut shown = columns.map(|columns| {
        let fields: Vec<&str> = line.split('\t').collect();
        columns
            .iter()
            .filter_map(|column| fields.get(column - 1))
            .map(|field| field.to_string())
            .collect::<Vec<_>>()
    });
    // A line with none of the asked-for fields is still a line: show it whole.
    if shown.as_ref().is_some_and(Vec::is_empty) {
        shown = None;
    }
    let (primary, supporting) = match shown {
        Some(mut fields) => {
            let primary = fields.remove(0);
            fields.retain(|field| !field.is_empty());
            attributes
                .entry(AttributeName::new(ANSWER))
                .or_insert_with(|| Attribute::Text(line.clone()));
            (primary, fields)
        }
        None => (line, Vec::new()),
    };
    Item {
        identity,
        kind: "Line".to_string(),
        facets: BTreeSet::new(),
        attributes,
        provenance: PROVENANCE.to_string(),
        presentation_hints: PresentationHints {
            glyph: GLYPH.to_string(),
            primary,
            supporting,
            ..Default::default()
        },
    }
}

/// Whether `query` (already lowercased) is in anything the line shows.
fn shows(item: &Item, query: &str) -> bool {
    let hints = &item.presentation_hints;
    query.is_empty()
        || std::iter::once(&hints.primary)
            .chain(&hints.supporting)
            .any(|text| text.to_lowercase().contains(query))
}

impl StdinProvider {
    /// Every line of `reader`, read now to its end.
    pub fn from_reader<R: Read>(reader: R) -> io::Result<Self> {
        let mut lines = Vec::new();
        for line in io::BufReader::new(reader).lines() {
            lines.push(line?);
        }
        let mut provider = Self::streaming();
        provider.streaming = false;
        provider.raw = lines;
        provider.restate();
        Ok(provider)
    }

    /// Lines that arrive while the session is open, from an Integrator that
    /// serves `stdin-lines` (§7.2). Nothing is listed until they do.
    pub fn streaming() -> Self {
        Self {
            items: Mutex::new(Vec::new()),
            streaming: true,
            free_text: true,
            prompt: DEFAULT_PROMPT.to_string(),
            format: Format::Line,
            columns: None,
            raw: Vec::new(),
        }
    }

    /// What choosing a line answers with (`rofi -format i`).
    pub fn with_format(mut self, format: Format) -> Self {
        // Stated on each line: the Adapter prints whatever a line says its
        // answer is, and knows nothing of formats.
        self.format = format;
        self.restate();
        self
    }

    /// Shows only these tab-separated fields of each line, counted from one:
    /// the first as its text and the rest beneath it. Typing matches any of
    /// them. What choosing answers is unchanged unless the format says so.
    pub fn with_columns(mut self, mut columns: Vec<usize>) -> Self {
        // Counted from one, so there is no column zero.
        columns.retain(|column| *column > 0);
        self.columns = Some(columns).filter(|columns| !columns.is_empty());
        self.restate();
        self
    }

    /// States every line read up front again, after a setting changed.
    fn restate(&mut self) {
        let (format, columns) = (self.format, self.columns.as_deref());
        *self.items.get_mut().unwrap() = self
            .raw
            .iter()
            .enumerate()
            .map(|(position, line)| line_item(position, line.clone(), format, columns))
            .collect();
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
    fn ranks(&self) -> Option<&dyn manifold_provider::Ranks> {
        Some(self)
    }

    fn arranges(&self) -> Option<&dyn manifold_provider::Arranges> {
        Some(self)
    }

    fn registrations(&self) -> Registrations {
        Registrations {
            attribute_names: vec![(AttributeName::new(ANSWER), AttributeShape::Text)],
            scope: Some(ScopeName("stdin".to_string())),
            scope_card: Some(manifold_vocab::ScopeCard::new("\u{f120}", &self.prompt)),
            ..Default::default()
        }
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
    /// A streamed listing first takes what has arrived since the last
    /// search, so every search sees every line so far.
    fn search(
        &self,
        query: &str,
        modifiers: &[manifold_vocab::ModifierId],
        source: &dyn manifold_provider::SourceAccess,
    ) -> SearchResult {
        if !modifiers.is_empty() {
            return SearchResult::default();
        }
        let mut all = self.items.lock().unwrap();
        if self.streaming {
            self.take_arrivals(&mut all, source);
        }
        let typed_text = query;
        let query = query.to_lowercase();
        let mut items: Vec<Item> = all
            .iter()
            .filter(|item| shows(item, &query))
            .cloned()
            .collect();
        // Offered unless it is blank, or already exactly one of the lines
        // (choosing that line is the same answer).
        if self.free_text
            && !typed_text.trim().is_empty()
            && !all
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

impl manifold_provider::Ranks for StdinProvider {
    /// Piped lines are whatever a script had to hand: none are written down.
    fn usage_key(&self, _: &Item) -> Option<Vec<u8>> {
        None
    }
    fn weight(&self, item: &Item, query: &str, used: Used) -> i64 {
        // Below every match, which weighs at least a step (§10.6): what was
        // typed is the last resort, reached by moving past the matches, and
        // the only card when nothing matched, so the Cursor lands on it.
        if item.identity == typed_id(&item.presentation_hints.primary) {
            return -1;
        }
        item.presentation_hints
            .supporting
            .iter()
            .fold(
                Score::new(query)
                    .used(used)
                    .name(&item.presentation_hints.primary),
                |score, field| score.also(field),
            )
            .total()
    }
}

impl manifold_provider::Arranges for StdinProvider {
    /// The whole listing re-runs when lines arrive (§7.1). It is not a
    /// section: nothing may have arrived yet, and the lines carry no heading.
    fn live_result_sets(&self) -> Vec<LiveResultSet> {
        if !self.streaming {
            return Vec::new();
        }
        vec![LiveResultSet {
            section: None,
            subscription: SubscriptionName(STDIN_LINES_SUBSCRIPTION.to_string()),
            ordering: LiveOrdering::Stable,
        }]
    }
}

impl StdinProvider {
    /// Appends what has arrived since the last look. An Integrator that is
    /// absent or fails leaves the listing as it was: lines already shown are
    /// still lines.
    fn take_arrivals(&self, all: &mut Vec<Item>, source: &dyn manifold_provider::SourceAccess) {
        let request = SourceRequest {
            kind: RequestKind(STDIN_LINES_REQUEST.to_string()),
            payload: Box::new(StdinLinesRequest { from: all.len() }),
        };
        let Ok(response) = source.source(&request) else {
            return;
        };
        let Ok(arrived) = response.payload.downcast::<StdinLines>() else {
            return;
        };
        let first = all.len();
        all.extend(arrived.lines.into_iter().enumerate().map(|(offset, line)| {
            line_item(first + offset, line, self.format, self.columns.as_deref())
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use manifold_provider::{Arranges, Ranks};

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

    /// An Integrator stand-in that has `lines` so far and hands over what
    /// is past the asker's `from`, as the real one does.
    struct Arrivals(Mutex<Vec<String>>);

    impl manifold_provider::SourceAccess for Arrivals {
        fn source(
            &self,
            request: &manifold_vocab::SourceRequest,
        ) -> Result<manifold_vocab::SourceResponse, manifold_vocab::Unavailable> {
            let from = request
                .payload
                .downcast_ref::<StdinLinesRequest>()
                .unwrap()
                .from;
            Ok(manifold_vocab::SourceResponse {
                payload: Box::new(StdinLines {
                    lines: self.0.lock().unwrap()[from..].to_vec(),
                    ended: false,
                }),
            })
        }
    }

    #[test]
    fn a_streamed_listing_starts_empty_and_grows_as_lines_arrive() {
        let provider = StdinProvider::streaming();
        let source = Arrivals(Mutex::new(Vec::new()));
        let search = |query| <StdinProvider as Provider>::search(&provider, query, &[], &source);
        assert!(search("").items.is_empty());
        source
            .0
            .lock()
            .unwrap()
            .extend(["alpha".to_string(), "beta".to_string()]);
        assert_eq!(primaries(&search("")), ["alpha", "beta"]);
        source.0.lock().unwrap().push("gamma".to_string());
        assert_eq!(primaries(&search("")), ["alpha", "beta", "gamma"]);
        assert_eq!(primaries(&search("gam")), ["gamma", "gam"]);
    }

    #[test]
    fn lines_already_listed_keep_their_identity_when_more_arrive() {
        let provider = StdinProvider::streaming();
        let source = Arrivals(Mutex::new(vec!["x".to_string(), "x".to_string()]));
        let before = <StdinProvider as Provider>::search(&provider, "", &[], &source).items;
        source.0.lock().unwrap().push("y".to_string());
        let after = <StdinProvider as Provider>::search(&provider, "", &[], &source).items;
        assert_eq!(before[0].identity, after[0].identity);
        assert_eq!(before[1].identity, after[1].identity);
        assert_ne!(after[0].identity, after[1].identity);
    }

    #[test]
    fn streamed_lines_follow_the_index_format_too() {
        let provider = StdinProvider::streaming().with_format(Format::Index);
        let source = Arrivals(Mutex::new(vec!["a".to_string()]));
        let _ = <StdinProvider as Provider>::search(&provider, "", &[], &source);
        source.0.lock().unwrap().push("b".to_string());
        let items = <StdinProvider as Provider>::search(&provider, "", &[], &source).items;
        assert_eq!(answer(&items[1]), Some("1"));
    }

    #[test]
    fn only_a_streamed_listing_declares_itself_live_as_a_whole() {
        let streamed = StdinProvider::streaming().live_result_sets();
        assert_eq!(streamed.len(), 1);
        assert_eq!(streamed[0].section, None);
        assert!(
            StdinProvider::from_reader(&b""[..])
                .unwrap()
                .live_result_sets()
                .is_empty()
        );
    }

    #[test]
    fn a_missing_integrator_leaves_the_listing_as_it_was() {
        let provider = StdinProvider::streaming();
        assert!(provider.search("", &[]).items.is_empty());
    }

    fn supporting(item: &Item) -> Vec<&str> {
        item.presentation_hints
            .supporting
            .iter()
            .map(String::as_str)
            .collect()
    }

    const TABLE: &[u8] = b"1\talpha\tfirst one\n2\tbeta\tsecond one\n3\tgamma\t\n";

    #[test]
    fn columns_show_the_first_field_and_put_the_others_beneath_it() {
        let provider = StdinProvider::from_reader(TABLE)
            .unwrap()
            .with_columns(vec![2, 3]);
        let items = provider.search("", &[]).items;
        assert_eq!(
            primaries(&provider.search("", &[])),
            ["alpha", "beta", "gamma"]
        );
        assert_eq!(supporting(&items[0]), ["first one"]);
        // An empty field is nothing to show.
        assert!(supporting(&items[2]).is_empty());
    }

    #[test]
    fn choosing_a_line_with_columns_answers_the_whole_line() {
        let provider = StdinProvider::from_reader(TABLE)
            .unwrap()
            .with_columns(vec![2]);
        let items = provider.search("", &[]).items;
        assert_eq!(answer(&items[1]), Some("2\tbeta\tsecond one"));
    }

    #[test]
    fn the_index_format_wins_over_the_whole_line() {
        let provider = StdinProvider::from_reader(TABLE)
            .unwrap()
            .with_columns(vec![2])
            .with_format(Format::Index);
        assert_eq!(answer(&provider.search("", &[]).items[1]), Some("1"));
        // Either order of asking for them says the same thing.
        let other = StdinProvider::from_reader(TABLE)
            .unwrap()
            .with_format(Format::Index)
            .with_columns(vec![2]);
        assert_eq!(answer(&other.search("", &[]).items[1]), Some("1"));
    }

    #[test]
    fn typing_matches_a_shown_field_and_not_one_that_is_hidden() {
        let provider = StdinProvider::from_reader(TABLE)
            .unwrap()
            .with_columns(vec![2, 3])
            .without_free_text();
        // `second` is a shown field beneath `beta`.
        assert_eq!(primaries(&provider.search("second", &[])), ["beta"]);
        // `2` is only the hidden first field.
        assert!(provider.search("2", &[]).items.is_empty());
    }

    #[test]
    fn a_line_without_the_asked_for_fields_is_shown_whole() {
        let provider = StdinProvider::from_reader(&b"no tabs here\n"[..])
            .unwrap()
            .with_columns(vec![2]);
        let items = provider.search("", &[]).items;
        assert_eq!(items[0].presentation_hints.primary, "no tabs here");
        assert_eq!(answer(&items[0]), None);
    }

    #[test]
    fn a_match_in_the_name_outweighs_the_same_match_beneath_it() {
        let provider = StdinProvider::from_reader(&b"x\tone\tbeta\ny\tbeta\tone\n"[..])
            .unwrap()
            .with_columns(vec![2, 3])
            .without_free_text();
        let items = provider.search("beta", &[]).items;
        let weigh = |item: &Item| provider.weight(item, "beta", Used::default());
        assert!(weigh(&items[1]) > weigh(&items[0]));
    }

    #[test]
    fn column_zero_is_ignored_and_streamed_lines_follow_the_columns() {
        let provider = StdinProvider::streaming().with_columns(vec![0, 2]);
        let source = Arrivals(Mutex::new(vec!["1\tone".to_string()]));
        let items = <StdinProvider as Provider>::search(&provider, "", &[], &source).items;
        assert_eq!(items[0].presentation_hints.primary, "one");
    }
}
