//! Web search (§4.6): one scope, with a local browser handoff and opt-in
//! source selection. Suggestions and videos arrive through the usual live
//! listing (§7.1).

use std::cell::{Cell, RefCell};

use manifold_protocols::{
    SuggestRequest, Video, VideoSearch, VideoSearchRequest, VideoThumbnail, VideoThumbnailRequest,
    WEB_SEARCH, WebResult, WebSearch, WebSearchRequest, search_url,
};
use manifold_provider::{
    Browses, Completes, Presents, Provider, SearchResult, SigilCandidate, SourceAccess,
    score::{Used, matched},
};
use manifold_vocab::{
    Attribute, AttributeName, AttributeShape, CardKey, CardVisual, CommittedToken,
    CommittedTokenKind, Detail, Facet, FacetContract, Item, ItemId, LiveOrdering, LiveResultSet,
    Modifier, ModifierId, PresentationHints, Registrations, RequestKind, ScopeName, Section,
    SectionId, SourceRequest, SubscriptionName, Unavailable, VisualProminence,
};

const SCOPE: &str = "web";
const WEB_GLYPH: &str = "\u{f0ac}";
const VIDEO_GLYPH: &str = "\u{f167}";
const URL: &str = "url";
const VIDEO_FACET: &str = "video";
const VIDEO_ID: &str = "video-id";
const VIDEO_PICTURE: &str = "video-picture";
const VIDEO_CHANNEL: &str = "video-channel";
const VIDEO_LENGTH: &str = "video-length";
const VIDEO_VIEWS: &str = "video-views";
const VIDEO_PUBLISHED: &str = "video-published";
const OFFER_SECTION: &str = "web:offer";
const SUGGESTIONS_SECTION: &str = "web:suggestions";
const RESULTS_SECTION: &str = "web:pages";
const WEB_QUERY: &str = "web-query";
const WEB_SNIPPET: &str = "web-snippet";
const VIDEO_SECTION: &str = "web:videos";
const SUBSCRIPTION: &str = "search-suggestions";
const VIDEO_SUBSCRIPTION: &str = "video-search";
const PICTURE_SUBSCRIPTION: &str = "video-thumbnail";
/// How much has to be typed before a video search is sent: a search is sent to
/// a site, and not for a letter or two on the way to what was meant.
const VIDEO_MIN_CHARS: usize = 3;

/// Sources are qualifiers within this domain (§8.1).
const SOURCE_CHOICES: [(&str, &str, &str); 2] = [
    ("web:general", "#general-web", "General web"),
    ("web:youtube", "#youtube", "YouTube"),
];

pub struct SearchProvider {
    results: String,
    suggests: bool,
    video_results: Option<&'static str>,
    awaiting_videos: Cell<bool>,
    inline_results: bool,
    web_snapshot: RefCell<Option<WebSnapshot>>,
    awaiting_pages: Cell<bool>,
}

struct WebSnapshot {
    query: String,
    answer: Result<Vec<WebResult>, Unavailable>,
}

impl SearchProvider {
    pub fn new(results: String, suggests: bool, video_results: Option<&'static str>) -> Self {
        Self {
            results,
            suggests,
            video_results,
            awaiting_videos: Cell::default(),
            inline_results: false,
            web_snapshot: RefCell::default(),
            awaiting_pages: Cell::default(),
        }
    }

    pub fn with_inline_results(mut self, enabled: bool) -> Self {
        self.inline_results = enabled;
        self
    }

    /// The browser handoff is a Page, so its default comes from the URL
    /// capability (§4.3), even when offered at the global prompt.
    fn page(identity: &str, url: String, primary: String, glyph: &str) -> Item {
        Item {
            identity: ItemId::from_str(identity),
            kind: "Page".to_string(),
            facets: [Facet(URL.to_string())].into(),
            attributes: [(AttributeName::new(URL), Attribute::Text(url))].into(),
            provenance: SCOPE.to_string(),
            presentation_hints: PresentationHints {
                found_in: None,
                gauges: Default::default(),
                glyph: glyph.to_string(),
                primary,
                supporting: Vec::new(),
                bound_slots: Vec::new(),
                trailing: Vec::new(),
                visual: None,
            },
        }
    }
    fn general_page(&self, id: &str, query: &str, primary: String) -> Item {
        Self::page(id, search_url(&self.results, query), primary, WEB_GLYPH)
    }

    fn general_choice(&self, id: &str, query: &str, primary: String) -> Item {
        let mut item = self.general_page(id, query, primary);
        if self.inline_results {
            item.kind = "Container".into();
            item.facets = [Facet("container".into())].into();
            item.attributes =
                [(AttributeName::new(WEB_QUERY), Attribute::Text(query.into()))].into();
        }
        item
    }

    /// One result as a card: its title, who made it and how long it runs, and
    /// the address that every action that opens an address already takes.
    fn video(&self, video: &Video) -> Item {
        let said_views = video.views.map(views);
        let said_length = video.seconds.map(length);
        let facts: Vec<String> = [
            video.channel.clone(),
            said_views.clone(),
            video.published.clone(),
        ]
        .into_iter()
        .flatten()
        .collect();
        let mut attributes = vec![
            (AttributeName::new(URL), Attribute::Text(video.url.clone())),
            (
                AttributeName::new(VIDEO_ID),
                Attribute::Text(video.id.clone()),
            ),
        ];
        // Each fact is its own attribute, so a panel states each as a row and
        // does not take them back out of the line the card shows.
        for (name, value) in [
            (VIDEO_PICTURE, video.thumbnail.clone()),
            (VIDEO_CHANNEL, video.channel.clone()),
            (VIDEO_LENGTH, said_length.clone()),
            (VIDEO_VIEWS, said_views),
            (VIDEO_PUBLISHED, video.published.clone()),
        ] {
            attributes
                .extend(value.map(|value| (AttributeName::new(name), Attribute::Text(value))));
        }
        Item {
            identity: ItemId::from_str(&format!("web:video:{}", video.id)),
            kind: "Video".to_string(),
            facets: [Facet(URL.to_string()), Facet(VIDEO_FACET.to_string())].into(),
            attributes: attributes.into_iter().collect(),
            provenance: SCOPE.to_string(),
            presentation_hints: PresentationHints {
                found_in: None,
                gauges: Default::default(),
                glyph: "\u{f01d}".to_string(),
                primary: video.title.clone(),
                supporting: if facts.is_empty() {
                    Vec::new()
                } else {
                    vec![facts.join(" · ")]
                },
                bound_slots: Vec::new(),
                trailing: said_length.into_iter().collect(),
                visual: video.picture.clone().map(|image| CardVisual {
                    image,
                    prominence: VisualProminence::Prominent,
                }),
            },
        }
    }
}

/// `754` as `12:34`, and an hour or more as `1:02:03`.
fn length(seconds: u64) -> String {
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// `1234567` as `1.2M views`: a count a person reads at a glance.
fn views(count: u64) -> String {
    let said = match count {
        0..=999 => count.to_string(),
        1_000..=999_999 => format!("{:.1}K", count as f64 / 1e3).replace(".0K", "K"),
        1_000_000..=999_999_999 => format!("{:.1}M", count as f64 / 1e6).replace(".0M", "M"),
        _ => format!("{:.1}B", count as f64 / 1e9).replace(".0B", "B"),
    };
    format!("{said} {}", if count == 1 { "view" } else { "views" })
}

/// What a search for `text` has found so far, and whether more is coming.
fn videos(source: &dyn SourceAccess, text: &str) -> Result<VideoSearch, Unavailable> {
    source
        .source(&SourceRequest {
            kind: RequestKind("video-search".into()),
            payload: Box::new(VideoSearchRequest {
                text: text.to_string(),
            }),
        })?
        .payload
        .downcast::<VideoSearch>()
        .map(|found| *found)
        .map_err(|_| Unavailable::Failed)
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

fn web_pages(source: &dyn SourceAccess, text: &str) -> Result<WebSearch, Unavailable> {
    source
        .source(&SourceRequest {
            kind: RequestKind(WEB_SEARCH.into()),
            payload: Box::new(WebSearchRequest { text: text.into() }),
        })?
        .payload
        .downcast::<WebSearch>()
        .map(|found| *found)
        .map_err(|_| Unavailable::Failed)
}

fn submitted_query(item: &Item) -> Option<&str> {
    if item.provenance != SCOPE {
        return None;
    }
    match item.attributes.get(&AttributeName::new(WEB_QUERY)) {
        Some(Attribute::Text(text)) => Some(text),
        _ => None,
    }
}

/// One destination per query. Conflicting qualifiers don't send the query
/// anywhere. Core forwards the Provider's own qualifier IDs (§4.2).
fn video_route(modifiers: &[ModifierId]) -> Result<bool, Unavailable> {
    if modifiers.is_empty() {
        return Ok(false);
    }
    let general = ModifierId::from_str(SOURCE_CHOICES[0].0);
    let youtube = ModifierId::from_str(SOURCE_CHOICES[1].0);
    if modifiers.iter().all(|id| id == &general) {
        return Ok(false);
    }
    if modifiers.iter().all(|id| id == &youtube) {
        return Ok(true);
    }
    Err(Unavailable::NotApplicable)
}

impl Provider for SearchProvider {
    fn end_launch(&mut self) {
        self.awaiting_videos.set(false);
        self.awaiting_pages.set(false);
        self.web_snapshot.get_mut().take();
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

    fn registrations(&self) -> Registrations {
        Registrations {
            facets: vec![
                (
                    Facet(URL.to_string()),
                    FacetContract::RequiresAttribute {
                        name: AttributeName::new(URL),
                        shape: AttributeShape::Text,
                    },
                ),
                (Facet(VIDEO_FACET.to_string()), FacetContract::None),
                (Facet("container".into()), FacetContract::None),
            ],
            attribute_names: vec![
                (AttributeName::new(URL), AttributeShape::Text),
                (AttributeName::new(VIDEO_ID), AttributeShape::Text),
                (AttributeName::new(VIDEO_PICTURE), AttributeShape::Text),
                (AttributeName::new(VIDEO_CHANNEL), AttributeShape::Text),
                (AttributeName::new(VIDEO_LENGTH), AttributeShape::Text),
                (AttributeName::new(VIDEO_VIEWS), AttributeShape::Text),
                (AttributeName::new(VIDEO_PUBLISHED), AttributeShape::Text),
                (AttributeName::new(WEB_QUERY), AttributeShape::Text),
                (AttributeName::new(WEB_SNIPPET), AttributeShape::Text),
            ],
            scope: Some(ScopeName(SCOPE.to_string())),
            scope_card: Some(manifold_vocab::ScopeCard::new(WEB_GLYPH, "Web Search")),
            // Any text matches a search of it, so it waits to be asked (§8.5).
            addressed_only: true,
            ..Registrations::default()
        }
    }

    fn awaiting(&self, _: &str, _: &dyn SourceAccess) -> Option<String> {
        self.awaiting_videos.get().then(|| "YouTube".to_string())
    }

    fn presents(&self) -> Option<&dyn Presents> {
        Some(self)
    }

    fn search(
        &self,
        query: &str,
        modifiers: &[ModifierId],
        source: &dyn SourceAccess,
    ) -> SearchResult {
        self.awaiting_videos.set(false);
        let text = query.trim();
        if text.is_empty() {
            return SearchResult::default();
        }
        let items = match video_route(modifiers) {
            Ok(false) => self.search_general(text, source),
            Ok(true) => {
                let Some(template) = self.video_results else {
                    return SearchResult {
                        items: Vec::new(),
                        reason: Some(Unavailable::Disabled),
                    };
                };
                self.search_videos(template, text, source)
            }
            Err(reason) => {
                return SearchResult {
                    items: Vec::new(),
                    reason: Some(reason),
                };
            }
        };
        SearchResult {
            items,
            reason: None,
        }
    }
}

impl SearchProvider {
    fn search_general(&self, text: &str, source: &dyn SourceAccess) -> Vec<Item> {
        let mut typed =
            self.general_choice("web:typed", text, format!("Search the web for {text}"));
        let found = if self.suggests {
            suggestions(source, text).unwrap_or_else(|reason| {
                typed.presentation_hints.supporting =
                    vec![format!("Suggestions {}", reason.text())];
                Vec::new()
            })
        } else {
            Vec::new()
        };
        let mut items = vec![typed];
        items.extend(
            found
                .into_iter()
                .filter(|suggestion| !suggestion.eq_ignore_ascii_case(text))
                .map(|suggestion| {
                    self.general_choice(
                        &format!("web:suggested:{suggestion}"),
                        &suggestion,
                        suggestion.clone(),
                    )
                }),
        );
        items
    }

    fn search_videos(&self, template: &str, text: &str, source: &dyn SourceAccess) -> Vec<Item> {
        let mut typed = Self::page(
            "web:video-query",
            search_url(template, text),
            format!("Search YouTube for {text}"),
            VIDEO_GLYPH,
        );
        // The handoff is available immediately, even while the videos arrive (§7.1).
        let found = if text.chars().count() >= VIDEO_MIN_CHARS {
            match videos(source, text) {
                Ok(VideoSearch::Found(found)) => found,
                Ok(VideoSearch::Searching) => {
                    // Report the state of this answer (§7.1) without asking
                    // a second time and racing the result that just arrived.
                    self.awaiting_videos.set(true);
                    Vec::new()
                }
                Err(reason) => {
                    typed.presentation_hints.supporting = vec![format!("Videos {}", reason.text())];
                    Vec::new()
                }
            }
        } else {
            Vec::new()
        };
        std::iter::once(typed)
            .chain(found.iter().map(|video| self.video(video)))
            .collect()
    }
}

impl Browses for SearchProvider {
    fn commit(&self, item: &Item) -> Option<CommittedToken> {
        let query = submitted_query(item)?;
        self.web_snapshot.borrow_mut().take();
        Some(CommittedToken {
            key: CardKey::Item(item.identity.clone()),
            label: query.into(),
            glyph: WEB_GLYPH.into(),
            kind: CommittedTokenKind::Container,
        })
    }

    fn awaiting_children(&self, _: &Item) -> Option<String> {
        self.awaiting_pages.get().then(|| "Brave".into())
    }

    fn search_within(
        &self,
        container: &Item,
        filter: &str,
        _: &[ModifierId],
        source: &dyn SourceAccess,
        limit: usize,
    ) -> Option<SearchResult> {
        let text = submitted_query(container)?;
        self.awaiting_pages.set(false);
        let mut browser = self.general_page("web:browser", text, "Open results in browser".into());
        let mut snapshot = self.web_snapshot.borrow_mut();
        if snapshot.as_ref().is_none_or(|held| held.query != text) {
            let answer = match web_pages(source, text) {
                Ok(WebSearch::Searching) => {
                    self.awaiting_pages.set(true);
                    None
                }
                Ok(WebSearch::Found(pages)) => Some(Ok(pages)),
                Err(reason) => Some(Err(reason)),
            };
            *snapshot = answer.map(|answer| WebSnapshot {
                query: text.into(),
                answer,
            });
        }
        let mut items = Vec::new();
        if let Some(held) = snapshot.as_ref() {
            match &held.answer {
                Ok(pages) => {
                    if pages.is_empty() {
                        browser
                            .presentation_hints
                            .supporting
                            .push("No web results".into());
                    }
                    items.extend(
                        pages
                            .iter()
                            .filter(|page| {
                                filter.is_empty()
                                    || [page.title.as_str(), &page.url, &page.snippet]
                                        .iter()
                                        .any(|value| matched(value, filter) > 0)
                            })
                            .take(limit.saturating_sub(1))
                            .map(|page| {
                                let mut item = Self::page(
                                    &format!("web:page:{}", page.url),
                                    page.url.clone(),
                                    page.title.clone(),
                                    WEB_GLYPH,
                                );
                                item.attributes.insert(
                                    AttributeName::new(WEB_SNIPPET),
                                    Attribute::Text(page.snippet.clone()),
                                );
                                item.presentation_hints.supporting.push(page.url.clone());
                                if !page.snippet.is_empty() {
                                    item.presentation_hints
                                        .supporting
                                        .push(page.snippet.clone());
                                }
                                item
                            }),
                    );
                }
                Err(reason) => browser
                    .presentation_hints
                    .supporting
                    .push(format!("Web results {}", reason.text())),
            }
        }
        items.insert(0, browser);
        Some(SearchResult {
            items,
            reason: None,
        })
    }
}

impl Completes for SearchProvider {
    fn modifier_candidates(&self, partial: &str) -> Vec<SigilCandidate> {
        SOURCE_CHOICES
            .into_iter()
            .filter(|(_, label, _)| label[1..].starts_with(partial))
            .map(|(id, label, title)| {
                let mut modifier = Modifier::new(ModifierId::from_str(id), label, WEB_GLYPH);
                modifier.title = Some(title.to_string());
                SigilCandidate::Modifier(modifier)
            })
            .collect()
    }
}

fn section(id: &str, heading: &str, holds_in_search: bool) -> Section {
    Section {
        id: SectionId(id.to_string()),
        heading: heading.to_string(),
        holds_in_search,
    }
}

fn live(section: &str, subscription: &str) -> LiveResultSet {
    LiveResultSet {
        section: Some(SectionId(section.to_string())),
        subscription: SubscriptionName(subscription.to_string()),
        // The typed card remains first; it can change to report a failure.
        ordering: LiveOrdering::Volatile,
    }
}

impl manifold_provider::Ranks for SearchProvider {
    /// A search is not a thing to find again, and says too much to keep.
    fn usage_key(&self, _: &Item) -> Option<Vec<u8>> {
        None
    }
    fn weight(&self, item: &Item, _: &str, _: Used) -> i64 {
        i64::from(
            item.identity == ItemId::from_str("web:typed")
                || item.identity == ItemId::from_str("web:video-query"),
        )
    }
}

impl manifold_provider::Arranges for SearchProvider {
    fn query_offer(&self, query: &str) -> Option<Item> {
        let query = query.trim();
        (!query.is_empty())
            .then(|| self.general_page("web:offer", query, format!("Search the web for {query}")))
    }

    fn sections(&self) -> Vec<Section> {
        vec![
            section(OFFER_SECTION, "Web Search", true),
            section(SUGGESTIONS_SECTION, "Web", false),
            section(RESULTS_SECTION, "Web results", false),
            section(VIDEO_SECTION, "Videos", false),
        ]
    }

    fn search_failure_section(&self) -> Option<SectionId> {
        Some(SectionId(VIDEO_SECTION.to_string()))
    }

    fn section_for(&self, item: &Item) -> Option<SectionId> {
        let section = if item.identity == ItemId::from_str("web:offer") {
            OFFER_SECTION
        } else if item.identity == ItemId::from_str("web:browser")
            || item
                .attributes
                .contains_key(&AttributeName::new(WEB_SNIPPET))
        {
            RESULTS_SECTION
        } else if item.kind == "Video" || item.identity == ItemId::from_str("web:video-query") {
            VIDEO_SECTION
        } else {
            SUGGESTIONS_SECTION
        };
        Some(SectionId(section.to_string()))
    }

    fn live_result_sets(&self) -> Vec<LiveResultSet> {
        let mut sets = Vec::new();
        if self.suggests {
            sets.push(live(SUGGESTIONS_SECTION, SUBSCRIPTION));
        }
        if self.inline_results {
            sets.push(LiveResultSet {
                section: None,
                subscription: SubscriptionName(WEB_SEARCH.into()),
                ordering: LiveOrdering::Volatile,
            });
        }
        if self.video_results.is_some() {
            sets.push(live(VIDEO_SECTION, VIDEO_SUBSCRIPTION));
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
        subscription.0 == WEB_SEARCH && container.and_then(submitted_query).is_some()
    }
}

impl Presents for SearchProvider {
    /// What a result says of itself beyond the line it is listed on.
    fn details(&self, item: &Item, _: &dyn SourceAccess) -> Vec<Detail> {
        if item.provenance != SCOPE || !item.facets.contains(&Facet(VIDEO_FACET.to_string())) {
            return Vec::new();
        }
        [
            ("Channel", VIDEO_CHANNEL),
            ("Length", VIDEO_LENGTH),
            ("Views", VIDEO_VIEWS),
            ("Published", VIDEO_PUBLISHED),
        ]
        .into_iter()
        .filter_map(
            |(label, name)| match item.attributes.get(&AttributeName::new(name)) {
                Some(Attribute::Text(value)) if !value.is_empty() => Some(Detail {
                    label: label.to_string(),
                    value: value.clone(),
                }),
                _ => None,
            },
        )
        .collect()
    }

    /// The video's picture, as a file. The Integrator answers at once from
    /// what is on disk and fetches what is not, so this never waits: `Err` is
    /// "not yet", and the open panel is told when it lands (§6.2).
    fn picture(
        &self,
        item: &Item,
        source: &dyn SourceAccess,
    ) -> Result<Option<std::path::PathBuf>, Unavailable> {
        let text = |name: &str| match item.attributes.get(&AttributeName::new(name)) {
            Some(Attribute::Text(text)) => Some(text.clone()),
            _ => None,
        };
        if item.provenance != SCOPE {
            return Ok(None);
        }
        let (Some(id), Some(url)) = (text(VIDEO_ID), text(VIDEO_PICTURE)) else {
            return Ok(None);
        };
        source
            .source(&SourceRequest {
                kind: RequestKind("video-thumbnail".into()),
                payload: Box::new(VideoThumbnailRequest { id, url }),
            })?
            .payload
            .downcast::<VideoThumbnail>()
            .map(|picture| Some(picture.path))
            .map_err(|_| Unavailable::Failed)
    }

    fn picture_subscription(&self) -> Option<SubscriptionName> {
        self.video_results
            .map(|_| SubscriptionName(PICTURE_SUBSCRIPTION.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use manifold_vocab::SourceResponse;

    fn provider() -> SearchProvider {
        SearchProvider::new(
            "https://search.brave.com/search?q={query}".into(),
            true,
            Some("https://www.youtube.com/results?search_query={query}"),
        )
    }

    fn youtube() -> [ModifierId; 1] {
        [ModifierId::from_str("web:youtube")]
    }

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
            provider()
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

        let failed = provider().search("rust", &[], &Nothing);
        assert_eq!(
            failed.items[0].presentation_hints.supporting,
            ["Suggestions not applicable"]
        );
        let youtube = provider().search("rust", &youtube(), &Suggests);
        assert_eq!(youtube.items.len(), 1);
    }

    /// A source that has what a video search would say, and counts being asked.
    struct Videos {
        answer: Result<VideoSearch, Unavailable>,
        asked: std::sync::atomic::AtomicUsize,
    }

    impl Videos {
        fn saying(answer: Result<VideoSearch, Unavailable>) -> Self {
            Self {
                answer,
                asked: Default::default(),
            }
        }
    }

    impl SourceAccess for Videos {
        fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
            self.asked
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            match request.kind.0.as_str() {
                "video-search" => Ok(SourceResponse {
                    payload: Box::new(self.answer.clone()?),
                }),
                "video-thumbnail" => {
                    let asked = request
                        .payload
                        .downcast_ref::<VideoThumbnailRequest>()
                        .expect("a thumbnail request");
                    assert_eq!(asked.id, "abc");
                    Ok(SourceResponse {
                        payload: Box::new(VideoThumbnail {
                            path: "/pictures/abc.jpg".into(),
                        }),
                    })
                }
                _ => Err(Unavailable::NotApplicable),
            }
        }
    }

    fn video(id: &str, title: &str) -> Video {
        Video {
            id: id.to_string(),
            title: title.to_string(),
            channel: Some("Chan".to_string()),
            seconds: Some(754),
            views: Some(1_234_567),
            published: Some("2y ago".to_string()),
            url: format!("https://www.youtube.com/watch?v={id}"),
            thumbnail: Some(format!("https://i.ytimg.com/vi/{id}/hq.jpg")),
            picture: Some(format!("/pictures/{id}.jpg").into()),
        }
    }

    fn primaries(found: &SearchResult) -> Vec<&str> {
        found
            .items
            .iter()
            .map(|item| item.presentation_hints.primary.as_str())
            .collect()
    }

    #[test]
    fn a_video_search_that_is_still_going_is_awaited_and_not_taken_for_empty() {
        let provider = provider();
        let source = Videos::saying(Ok(VideoSearch::Searching));
        let found = provider.search("rust", &youtube(), &source);
        // The typed text's own card is there at once, so Enter never waits.
        assert_eq!(primaries(&found), ["Search YouTube for rust"]);
        assert_eq!(
            provider.awaiting("rust", &source),
            Some("YouTube".to_string())
        );

        let source = Videos::saying(Ok(VideoSearch::Found(vec![video("abc", "One")])));
        let found = provider.search("rust", &youtube(), &source);
        assert_eq!(primaries(&found), ["Search YouTube for rust", "One"]);
        assert_eq!(provider.awaiting("rust", &source), None);
        // Found of nothing is an answer, which `awaiting` does not mistake for
        // one that is still coming.
        let nothing = Videos::saying(Ok(VideoSearch::Found(Vec::new())));
        provider.search("rust", &youtube(), &nothing);
        assert_eq!(provider.awaiting("rust", &nothing), None);
    }

    #[test]
    fn nothing_is_sent_for_text_too_short_to_be_worth_a_search() {
        let provider = provider();
        let source = Videos::saying(Ok(VideoSearch::Searching));
        assert_eq!(
            primaries(&provider.search("ru", &youtube(), &source)).len(),
            1
        );
        assert_eq!(provider.awaiting("ru", &source), None);
        assert_eq!(source.asked.load(std::sync::atomic::Ordering::Relaxed), 0);
    }

    #[test]
    fn a_failed_video_search_is_said_on_the_typed_card_and_is_not_awaited() {
        let provider = provider();
        let source = Videos::saying(Err(Unavailable::TimedOut));
        let found = provider.search("rust", &youtube(), &source);
        assert_eq!(found.items.len(), 1);
        assert_eq!(
            found.items[0].presentation_hints.supporting,
            ["Videos timed out"]
        );
        assert_eq!(provider.awaiting("rust", &source), None);
    }

    #[test]
    fn a_video_is_a_card_with_its_facts_an_address_to_open_and_a_picture_to_wait_for() {
        let provider = provider();
        let source = Videos::saying(Ok(VideoSearch::Found(vec![video("abc", "One")])));
        let found = provider.search("rust", &youtube(), &source);
        let card = &found.items[1];
        assert_eq!(card.kind, "Video");
        assert!(card.facets.contains(&Facet(URL.to_string())));
        assert_eq!(
            card.attributes[&AttributeName::new(URL)],
            Attribute::Text("https://www.youtube.com/watch?v=abc".to_string())
        );
        assert_eq!(
            card.presentation_hints.supporting,
            ["Chan · 1.2M views · 2y ago"]
        );
        assert_eq!(card.presentation_hints.trailing, ["12:34"]);
        // The picture was fetched before the answer, so the card is declared
        // with it; one that had none is declared without (§10.5).
        assert_eq!(
            card.presentation_hints
                .visual
                .as_ref()
                .map(|v| v.image.clone()),
            Some("/pictures/abc.jpg".into())
        );
        let mut bare = video("def", "Two");
        bare.picture = None;
        assert!(provider.video(&bare).presentation_hints.visual.is_none());

        let presents = provider.presents().expect("a Provider with a panel");
        let rows: Vec<_> = presents
            .details(card, &source)
            .into_iter()
            .map(|detail| (detail.label, detail.value))
            .collect();
        assert_eq!(
            rows,
            [
                ("Channel".to_string(), "Chan".to_string()),
                ("Length".to_string(), "12:34".to_string()),
                ("Views".to_string(), "1.2M views".to_string()),
                ("Published".to_string(), "2y ago".to_string()),
            ]
        );
        assert_eq!(
            presents.picture(card, &source),
            Ok(Some("/pictures/abc.jpg".into()))
        );
        assert_eq!(
            presents.picture_subscription(),
            Some(SubscriptionName("video-thumbnail".to_string()))
        );
        // The typed text's card has no picture and says nothing of a video.
        assert_eq!(presents.picture(&found.items[0], &source), Ok(None));
        assert!(presents.details(&found.items[0], &source).is_empty());
    }

    #[test]
    fn lengths_and_view_counts_are_said_as_a_person_says_them() {
        assert_eq!(length(0), "0:00");
        assert_eq!(length(59), "0:59");
        assert_eq!(length(754), "12:34");
        assert_eq!(length(3723), "1:02:03");
        assert_eq!(views(1), "1 view");
        assert_eq!(views(999), "999 views");
        assert_eq!(views(1_000), "1K views");
        assert_eq!(views(12_500), "12.5K views");
        assert_eq!(views(1_234_567), "1.2M views");
        assert_eq!(views(2_000_000_000), "2B views");
    }

    #[test]
    fn the_text_is_encoded_into_the_results_address() {
        let found = provider().search(" !w a&b c# é ", &[], &Nothing);
        assert_eq!(
            found.items[0].attributes[&AttributeName::new(URL)],
            Attribute::Text(
                "https://search.brave.com/search?q=%21w%20a%26b%20c%23%20%C3%A9".to_string()
            )
        );
        assert!(provider().search("  ", &[], &Nothing).items.is_empty());
    }
}
