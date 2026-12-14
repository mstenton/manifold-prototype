//! Web search (§4.6): suggestions while typing, results after submission.

use std::cell::{Cell, RefCell};

use manifold_protocols::{
    SuggestRequest, WEB_SEARCH, WebResult, WebSearch, WebSearchMode, WebSearchRequest, search_url,
    youtube_media,
};
use manifold_provider::{
    Browses, Completes, Presents, Provider, SearchResult, SigilCandidate, SourceAccess,
    score::{Used, matched},
};
use manifold_vocab::{
    Attribute, AttributeName, AttributeShape, CardBadge, CardKey, CardVisual, CommittedToken,
    CommittedTokenKind, Detail, Facet, FacetContract, Item, ItemId, LiveOrdering, LiveResultSet,
    Modifier, ModifierId, PresentationHints, Registrations, RequestKind, ScopeName, Section,
    SectionId, SourceRequest, SubscriptionName, Unavailable, VisualProminence,
};

const SCOPE: &str = "web";
const URL: &str = "url";
const QUERY: &str = "web-query";
const MODE: &str = "web-search-mode";
const SNIPPET: &str = "web-snippet";
const SITE: &str = "web-site";
const CHANNEL: &str = "web-channel";
const DURATION: &str = "web-duration";
const VIEWS: &str = "web-views";
const PUBLISHED: &str = "web-published";
const WEB_GLYPH: &str = "\u{f0ac}";
const VIDEO_GLYPH: &str = "\u{f01d}";
const IMAGE_GLYPH: &str = "\u{f03e}";
const YOUTUBE_GLYPH: &str = "\u{f167}";
const OFFER_SECTION: &str = "web:offer";
const SUGGESTIONS_SECTION: &str = "web:suggestions";
const RESULTS_SECTION: &str = "web:pages";
const SUGGESTIONS: &str = "search-suggestions";

/// Source and content qualifiers within Web Search (§8.1).
const CHOICES: [(WebSearchMode, &str, &str, &str); 4] = [
    (WebSearchMode::Web, "#general-web", "General web", WEB_GLYPH),
    (WebSearchMode::Videos, "#videos", "Videos", VIDEO_GLYPH),
    (WebSearchMode::Images, "#images", "Images", IMAGE_GLYPH),
    (WebSearchMode::YouTube, "#youtube", "YouTube", YOUTUBE_GLYPH),
];

fn choice(mode: WebSearchMode) -> (&'static str, &'static str, &'static str) {
    CHOICES
        .into_iter()
        .find_map(|(candidate, label, name, glyph)| {
            (mode == candidate).then_some((label, name, glyph))
        })
        .expect("every web search mode has a choice")
}

fn mode_for(modifiers: &[ModifierId]) -> Option<WebSearchMode> {
    let Some(first) = modifiers.first() else {
        return Some(WebSearchMode::Web);
    };
    let youtube = ModifierId::from_str("web:#youtube");
    let videos = ModifierId::from_str("web:#videos");
    if modifiers.contains(&youtube) && modifiers.iter().all(|id| id == &youtube || id == &videos) {
        return Some(WebSearchMode::YouTube);
    }
    CHOICES.into_iter().find_map(|(mode, label, _, _)| {
        let id = ModifierId::from_str(&format!("web:{label}"));
        (first == &id && modifiers.iter().all(|modifier| modifier == &id)).then_some(mode)
    })
}

fn query_label(mode: WebSearchMode) -> &'static str {
    match mode {
        WebSearchMode::Web => "Search the web for",
        WebSearchMode::Videos => "Search videos for",
        WebSearchMode::Images => "Search images for",
        WebSearchMode::YouTube => "Search YouTube for",
    }
}

pub struct SearchProvider {
    results: String,
    suggests: bool,
    youtube: Option<&'static str>,
    inline_results: bool,
    snapshot: RefCell<Option<Snapshot>>,
    awaiting: Cell<bool>,
}

struct Snapshot {
    request: WebSearchRequest,
    answer: Result<Vec<WebResult>, Unavailable>,
}

impl SearchProvider {
    pub fn new(results: String, suggests: bool, youtube: Option<&'static str>) -> Self {
        Self {
            results,
            suggests,
            youtube,
            inline_results: false,
            snapshot: RefCell::default(),
            awaiting: Cell::default(),
        }
    }

    pub fn with_inline_results(mut self, enabled: bool) -> Self {
        self.inline_results = enabled;
        self
    }

    fn browser(&self, id: &str, mode: WebSearchMode, query: &str, label: String) -> Item {
        let template = match mode {
            WebSearchMode::Web => &self.results,
            WebSearchMode::Videos => "https://search.brave.com/videos?q={query}",
            WebSearchMode::Images => "https://search.brave.com/images?q={query}",
            WebSearchMode::YouTube => self.youtube.unwrap_or(&self.results),
        };
        let mut item = item(id, "Page", label, choice(mode).2);
        put_url(&mut item, search_url(template, query));
        item
    }

    fn query_card(&self, id: &str, request: &WebSearchRequest, label: String) -> Item {
        if !self.inline_results {
            return self.browser(id, request.mode, &request.text, label);
        }
        let mut item = item(id, "Container", label, choice(request.mode).2);
        item.facets.insert(Facet("container".into()));
        put_text(&mut item, QUERY, request.text.clone());
        put_text(&mut item, MODE, choice(request.mode).0.into());
        item
    }
}

fn item(id: &str, kind: &str, primary: String, glyph: &str) -> Item {
    Item {
        identity: ItemId::from_str(id),
        kind: kind.into(),
        facets: Default::default(),
        attributes: Default::default(),
        provenance: SCOPE.into(),
        presentation_hints: PresentationHints {
            primary,
            glyph: glyph.into(),
            ..Default::default()
        },
    }
}

fn text<'a>(item: &'a Item, name: &str) -> Option<&'a str> {
    match item.attributes.get(&AttributeName::new(name)) {
        Some(Attribute::Text(value)) => Some(value),
        _ => None,
    }
}

fn put_text(item: &mut Item, name: &str, value: String) {
    item.attributes
        .insert(AttributeName::new(name), Attribute::Text(value));
}

fn put_url(item: &mut Item, url: String) {
    item.facets.insert(Facet(URL.into()));
    put_text(item, URL, url);
}

fn submitted(item: &Item) -> Option<WebSearchRequest> {
    if item.provenance != SCOPE {
        return None;
    }
    let label = text(item, MODE)?;
    let mode = CHOICES
        .iter()
        .find_map(|&(mode, name, _, _)| (name == label).then_some(mode))?;
    Some(WebSearchRequest {
        text: text(item, QUERY)?.into(),
        mode,
    })
}

fn suggestions(source: &dyn SourceAccess, text: &str) -> Result<Vec<String>, Unavailable> {
    source
        .source(&SourceRequest {
            kind: RequestKind("search-suggest".into()),
            payload: Box::new(SuggestRequest { text: text.into() }),
        })?
        .payload
        .downcast::<Vec<String>>()
        .map(|found| *found)
        .map_err(|_| Unavailable::Failed)
}

fn pages(source: &dyn SourceAccess, request: &WebSearchRequest) -> Result<WebSearch, Unavailable> {
    source
        .source(&SourceRequest {
            kind: RequestKind(WEB_SEARCH.into()),
            payload: Box::new(request.clone()),
        })?
        .payload
        .downcast::<WebSearch>()
        .map(|found| *found)
        .map_err(|_| Unavailable::Failed)
}

/// Supporting lines are text-safe (§10.4). The full excerpt is also available
/// in the item's details; the row gives it two short lines.
fn snippet_lines(snippet: &str) -> Vec<String> {
    const CHARS: usize = 62;
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in snippet.split_whitespace() {
        if !line.is_empty() && line.chars().count() + word.chars().count() >= CHARS {
            lines.push(std::mem::take(&mut line));
            if lines.len() == 2 {
                lines[1].push('…');
                return lines;
            }
        }
        if !line.is_empty() {
            line.push(' ');
        }
        if word.chars().count() > CHARS {
            line.extend(word.chars().take(CHARS - 1));
            line.push('…');
        } else {
            line.push_str(word);
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

fn result_card(result: &WebResult, mode: WebSearchMode) -> Item {
    let (kind, glyph) = if youtube_media(&result.url) {
        ("Video", YOUTUBE_GLYPH)
    } else {
        ("Page", choice(mode).2)
    };
    let mut item = item(
        &format!("web:result:{}", result.url),
        kind,
        result.title.clone(),
        glyph,
    );
    put_url(&mut item, result.url.clone());
    put_text(&mut item, SNIPPET, result.snippet.clone());
    for (name, value) in [
        (SITE, result.site.clone()),
        (CHANNEL, result.channel.clone()),
        (DURATION, result.duration.clone()),
        (VIEWS, result.views.map(|n| format!("{n}"))),
        (PUBLISHED, result.published.clone()),
    ] {
        if let Some(value) = value {
            put_text(&mut item, name, value);
        }
    }
    let site = result
        .site
        .as_deref()
        .or_else(|| result.url.split("://").nth(1)?.split('/').next());
    let hints = &mut item.presentation_hints;
    let source: Vec<_> = site.into_iter().chain(result.channel.as_deref()).collect();
    if !source.is_empty() {
        hints.supporting.push(source.join(" · "));
    }
    hints.supporting.extend(snippet_lines(&result.snippet));
    hints.trailing.extend(result.duration.clone());
    hints.visual = match (&result.thumbnail, &result.favicon) {
        (Some(image), favicon) => Some(CardVisual {
            image: image.clone(),
            prominence: if mode == WebSearchMode::Images {
                VisualProminence::Dominant
            } else {
                VisualProminence::Prominent
            },
            badge: favicon.clone().map(|image| CardBadge { image }),
        }),
        (None, Some(image)) => Some(CardVisual {
            image: image.clone(),
            prominence: VisualProminence::Accessory,
            badge: None,
        }),
        _ => None,
    };
    item
}

impl Provider for SearchProvider {
    fn end_launch(&mut self) {
        self.awaiting.set(false);
        self.snapshot.get_mut().take();
    }

    fn ranks(&self) -> Option<&dyn manifold_provider::Ranks> {
        Some(self)
    }
    fn arranges(&self) -> Option<&dyn manifold_provider::Arranges> {
        Some(self)
    }
    fn completes(&self) -> Option<&dyn Completes> {
        Some(self)
    }
    fn browses(&self) -> Option<&dyn Browses> {
        self.inline_results.then_some(self)
    }
    fn presents(&self) -> Option<&dyn Presents> {
        Some(self)
    }

    fn registrations(&self) -> Registrations {
        Registrations {
            facets: vec![
                (
                    Facet(URL.into()),
                    FacetContract::RequiresAttribute {
                        name: AttributeName::new(URL),
                        shape: AttributeShape::Text,
                    },
                ),
                (Facet("container".into()), FacetContract::None),
            ],
            attribute_names: [
                URL, QUERY, MODE, SNIPPET, SITE, CHANNEL, DURATION, VIEWS, PUBLISHED,
            ]
            .into_iter()
            .map(|name| (AttributeName::new(name), AttributeShape::Text))
            .collect(),
            scope: Some(ScopeName(SCOPE.into())),
            scope_card: Some(manifold_vocab::ScopeCard::new(WEB_GLYPH, "Web Search")),
            addressed_only: true,
            ..Default::default()
        }
    }

    fn search(
        &self,
        query: &str,
        modifiers: &[ModifierId],
        source: &dyn SourceAccess,
    ) -> SearchResult {
        let query = query.trim();
        if query.is_empty() {
            return SearchResult::default();
        }
        let Some(mode) = mode_for(modifiers) else {
            return SearchResult {
                items: Vec::new(),
                reason: Some(Unavailable::NotApplicable),
            };
        };
        if mode == WebSearchMode::YouTube && self.youtube.is_none() {
            return SearchResult {
                items: Vec::new(),
                reason: Some(Unavailable::Disabled),
            };
        }
        let request = WebSearchRequest {
            text: query.into(),
            mode,
        };
        let mut typed = self.query_card(
            "web:typed",
            &request,
            format!("{} {query}", query_label(mode)),
        );
        let suggestions = if self.suggests {
            suggestions(source, query).unwrap_or_else(|reason| {
                typed
                    .presentation_hints
                    .supporting
                    .push(format!("Suggestions {}", reason.text()));
                Vec::new()
            })
        } else {
            Vec::new()
        };
        let items = std::iter::once(typed)
            .chain(
                suggestions
                    .into_iter()
                    .filter(|suggestion| !suggestion.eq_ignore_ascii_case(query))
                    .map(|suggestion| {
                        let request = WebSearchRequest {
                            text: suggestion.clone(),
                            mode,
                        };
                        self.query_card(
                            &format!("web:suggested:{suggestion}"),
                            &request,
                            suggestion,
                        )
                    }),
            )
            .collect();
        SearchResult {
            items,
            reason: None,
        }
    }
}

impl Browses for SearchProvider {
    fn commit(&self, item: &Item) -> Option<CommittedToken> {
        let request = submitted(item)?;
        self.snapshot.borrow_mut().take();
        Some(CommittedToken {
            key: CardKey::Item(item.identity.clone()),
            label: request.text,
            glyph: choice(request.mode).2.into(),
            kind: CommittedTokenKind::Container,
        })
    }

    fn awaiting_children(&self, _: &Item) -> Option<String> {
        self.awaiting.get().then(|| "Brave".into())
    }

    fn search_within(
        &self,
        container: &Item,
        filter: &str,
        _: &[ModifierId],
        source: &dyn SourceAccess,
        limit: usize,
    ) -> Option<SearchResult> {
        let request = submitted(container)?;
        let filter = filter.trim().to_lowercase();
        self.awaiting.set(false);
        let mut browser = self.browser(
            "web:browser",
            request.mode,
            &request.text,
            "Open results in browser".into(),
        );
        let mut snapshot = self.snapshot.borrow_mut();
        if snapshot.as_ref().is_none_or(|held| held.request != request) {
            let answer = match pages(source, &request) {
                Ok(WebSearch::Searching) => {
                    self.awaiting.set(true);
                    None
                }
                Ok(WebSearch::Found(found)) => Some(Ok(found)),
                Err(reason) => Some(Err(reason)),
            };
            *snapshot = answer.map(|answer| Snapshot {
                request: request.clone(),
                answer,
            });
        }
        let mut results = Vec::new();
        if let Some(held) = snapshot.as_ref() {
            match &held.answer {
                Ok(found) if found.is_empty() => browser
                    .presentation_hints
                    .supporting
                    .push("No results".into()),
                Ok(found) => results.extend(
                    found
                        .iter()
                        .filter(|page| {
                            filter.is_empty()
                                || [
                                    page.title.as_str(),
                                    &page.url,
                                    &page.snippet,
                                    page.site.as_deref().unwrap_or_default(),
                                    page.channel.as_deref().unwrap_or_default(),
                                ]
                                .iter()
                                .any(|value| matched(value, &filter) > 0)
                        })
                        .take(limit.saturating_sub(1))
                        .map(|result| result_card(result, request.mode)),
                ),
                Err(reason) => browser
                    .presentation_hints
                    .supporting
                    .push(format!("Results {}", reason.text())),
            }
        }
        results.insert(0, browser);
        Some(SearchResult {
            items: results,
            reason: None,
        })
    }
}

impl Completes for SearchProvider {
    fn modifier_candidates(&self, partial: &str) -> Vec<SigilCandidate> {
        CHOICES
            .into_iter()
            .filter(|(_, label, _, _)| label[1..].starts_with(partial))
            .map(|(_, label, title, glyph)| {
                let mut modifier =
                    Modifier::new(ModifierId::from_str(&format!("web:{label}")), label, glyph);
                modifier.title = Some(title.into());
                SigilCandidate::Modifier(modifier)
            })
            .collect()
    }
}

impl manifold_provider::Ranks for SearchProvider {
    fn usage_key(&self, _: &Item) -> Option<Vec<u8>> {
        None
    }
    fn weight(&self, item: &Item, _: &str, _: Used) -> i64 {
        i64::from(item.identity == ItemId::from_str("web:typed"))
    }
}

impl manifold_provider::Arranges for SearchProvider {
    fn query_offer(&self, query: &str) -> Option<Item> {
        let query = query.trim();
        (!query.is_empty()).then(|| {
            self.browser(
                "web:offer",
                WebSearchMode::Web,
                query,
                format!("Search the web for {query}"),
            )
        })
    }

    fn sections(&self) -> Vec<Section> {
        [
            (OFFER_SECTION, "Web Search", true),
            (SUGGESTIONS_SECTION, "Suggestions", false),
            (RESULTS_SECTION, "Results", false),
        ]
        .into_iter()
        .map(|(id, heading, holds_in_search)| Section {
            id: SectionId(id.into()),
            heading: heading.into(),
            holds_in_search,
        })
        .collect()
    }

    fn section_for(&self, item: &Item) -> Option<SectionId> {
        let section = if item.identity == ItemId::from_str("web:offer") {
            OFFER_SECTION
        } else if item.identity == ItemId::from_str("web:browser") || text(item, SNIPPET).is_some()
        {
            RESULTS_SECTION
        } else {
            SUGGESTIONS_SECTION
        };
        Some(SectionId(section.into()))
    }

    fn live_result_sets(&self) -> Vec<LiveResultSet> {
        let mut sets = Vec::new();
        if self.suggests {
            sets.push(LiveResultSet {
                section: Some(SectionId(SUGGESTIONS_SECTION.into())),
                subscription: SubscriptionName(SUGGESTIONS.into()),
                ordering: LiveOrdering::Volatile,
            });
        }
        if self.inline_results {
            sets.push(LiveResultSet {
                section: None,
                subscription: SubscriptionName(WEB_SEARCH.into()),
                ordering: LiveOrdering::Volatile,
            });
        }
        sets
    }

    fn watches_listing(
        &self,
        subscription: &SubscriptionName,
        _: &manifold_vocab::Conditions,
        _: bool,
        container: Option<&Item>,
    ) -> bool {
        subscription.0 == WEB_SEARCH && container.and_then(submitted).is_some()
    }
}

impl Presents for SearchProvider {
    fn details(&self, item: &Item, _: &dyn SourceAccess) -> Vec<Detail> {
        if item.provenance != SCOPE || text(item, SNIPPET).is_none() {
            return Vec::new();
        }
        [
            ("Site", SITE),
            ("URL", URL),
            ("Channel", CHANNEL),
            ("Duration", DURATION),
            ("Views", VIEWS),
            ("Published", PUBLISHED),
            ("Excerpt", SNIPPET),
        ]
        .into_iter()
        .filter_map(|(label, name)| {
            let value = text(item, name)?.trim();
            (!value.is_empty()).then(|| Detail {
                label: label.into(),
                value: value.into(),
            })
        })
        .collect()
    }
}
