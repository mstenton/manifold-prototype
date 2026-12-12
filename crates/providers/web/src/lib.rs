//! Searching a site (§4): the typed text, as the address of that site's
//! results. Nothing is fetched to make that; what opens it is whatever opens
//! any address (§4.2). The web search also lists suggested texts, which
//! arrive after the keystroke that asked for them (§7.1).

use manifold_protocols::{
    SuggestRequest, Video, VideoSearch, VideoSearchRequest, VideoThumbnail, VideoThumbnailRequest,
};
use manifold_provider::{Presents, Provider, SearchResult, SourceAccess, score::Used};
use manifold_vocab::{
    Attribute, AttributeName, AttributeShape, CardVisual, Detail, Facet, FacetContract, Item,
    ItemId, LiveOrdering, LiveResultSet, ModifierId, PresentationHints, Registrations, RequestKind,
    ScopeName, Section, SectionId, SourceRequest, SubscriptionName, Unavailable, VisualProminence,
};

const URL: &str = "url";
const VIDEO_FACET: &str = "video";
const VIDEO_ID: &str = "video-id";
const VIDEO_PICTURE: &str = "video-picture";
const VIDEO_CHANNEL: &str = "video-channel";
const VIDEO_LENGTH: &str = "video-length";
const VIDEO_VIEWS: &str = "video-views";
const VIDEO_PUBLISHED: &str = "video-published";
const SUGGESTIONS_SECTION: &str = "web:results";
const SUBSCRIPTION: &str = "search-suggestions";
const VIDEO_SUBSCRIPTION: &str = "video-search";
const PICTURE_SUBSCRIPTION: &str = "video-thumbnail";
/// How much has to be typed before a video search is sent: a search is sent to
/// a site, and not for a letter or two on the way to what was meant.
const VIDEO_MIN_CHARS: usize = 3;

/// One site that can be searched, under its own scope.
pub struct SearchProvider {
    scope: &'static str,
    /// What the card says before the text: "Search the web".
    label: &'static str,
    glyph: &'static str,
    /// The results address, up to where the encoded text goes.
    results: &'static str,
    suggests: bool,
    /// Lists videos under the typed text, as they arrive.
    videos: bool,
}

impl SearchProvider {
    pub fn web() -> Self {
        Self {
            scope: "web",
            label: "Search the web",
            glyph: "\u{f0ac}",
            results: "https://duckduckgo.com/?q=",
            suggests: true,
            videos: false,
        }
    }

    pub fn youtube() -> Self {
        Self {
            scope: "yt",
            label: "Search YouTube",
            glyph: "\u{f167}",
            results: "https://www.youtube.com/results?search_query=",
            suggests: false,
            videos: true,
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

impl SearchProvider {
    /// Whether the typed text is worth sending to the site.
    fn worth_asking(&self, text: &str) -> bool {
        self.videos && text.chars().count() >= VIDEO_MIN_CHARS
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
            identity: ItemId::from_str(&format!("{}:video:{}", self.scope, video.id)),
            kind: "Video".to_string(),
            facets: [Facet(URL.to_string()), Facet(VIDEO_FACET.to_string())].into(),
            attributes: attributes.into_iter().collect(),
            provenance: self.scope.to_string(),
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
    fn ranks(&self) -> Option<&dyn manifold_provider::Ranks> {
        Some(self)
    }

    fn arranges(&self) -> Option<&dyn manifold_provider::Arranges> {
        Some(self)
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
            ],
            attribute_names: vec![
                (AttributeName::new(URL), AttributeShape::Text),
                (AttributeName::new(VIDEO_ID), AttributeShape::Text),
                (AttributeName::new(VIDEO_PICTURE), AttributeShape::Text),
                (AttributeName::new(VIDEO_CHANNEL), AttributeShape::Text),
                (AttributeName::new(VIDEO_LENGTH), AttributeShape::Text),
                (AttributeName::new(VIDEO_VIEWS), AttributeShape::Text),
                (AttributeName::new(VIDEO_PUBLISHED), AttributeShape::Text),
            ],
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

    fn awaiting(&self, query: &str, source: &dyn SourceAccess) -> Option<String> {
        let text = query.trim();
        (self.worth_asking(text) && matches!(videos(source, text), Ok(VideoSearch::Searching)))
            .then(|| "YouTube".to_string())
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
        // Videos are asked for only once enough is typed to be worth sending,
        // and are what has arrived: a search that is still going is said by
        // `awaiting` and not by an empty list (§5.10).
        let listed = if self.worth_asking(text) {
            match videos(source, text) {
                Ok(VideoSearch::Found(found)) => found,
                Ok(VideoSearch::Searching) => Vec::new(),
                Err(reason) => {
                    typed.presentation_hints.supporting = vec![format!("Videos {}", reason.text())];
                    Vec::new()
                }
            }
        } else {
            Vec::new()
        };
        let mut items = vec![typed];
        items.extend(listed.iter().map(|video| self.video(video)));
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

impl manifold_provider::Ranks for SearchProvider {
    /// A search is not a thing to find again, and says too much to keep.
    fn usage_key(&self, _: &Item) -> Option<Vec<u8>> {
        None
    }
    fn weight(&self, item: &Item, _: &str, _: Used) -> i64 {
        i64::from(item.identity == ItemId::from_str(&format!("{}:typed", self.scope)))
    }
}

impl manifold_provider::Arranges for SearchProvider {
    fn sections(&self) -> Vec<Section> {
        if !self.suggests && !self.videos {
            return Vec::new();
        }
        vec![Section {
            id: SectionId(SUGGESTIONS_SECTION.to_string()),
            heading: if self.videos { "Videos" } else { "Web" }.to_string(),
            holds_in_search: false,
        }]
    }
    /// The typed text's own card is in the section too, so there is something
    /// to hold the lease before any suggestion exists.
    fn section_for(&self, _: &Item) -> Option<SectionId> {
        (self.suggests || self.videos).then(|| SectionId(SUGGESTIONS_SECTION.to_string()))
    }
    fn live_result_sets(&self) -> Vec<LiveResultSet> {
        if !self.suggests && !self.videos {
            return Vec::new();
        }
        // Volatile so that the first card can say what went wrong. The order
        // is the typed text and then the site's, so no row moves.
        vec![LiveResultSet {
            section: Some(SectionId(SUGGESTIONS_SECTION.to_string())),
            subscription: SubscriptionName(
                if self.videos {
                    VIDEO_SUBSCRIPTION
                } else {
                    SUBSCRIPTION
                }
                .to_string(),
            ),
            ordering: LiveOrdering::Volatile,
        }]
    }
}

impl Presents for SearchProvider {
    /// What a result says of itself beyond the line it is listed on.
    fn details(&self, item: &Item, _: &dyn SourceAccess) -> Vec<Detail> {
        if item.provenance != self.scope || !item.facets.contains(&Facet(VIDEO_FACET.to_string())) {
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
        if item.provenance != self.scope {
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
        self.videos
            .then(|| SubscriptionName(PICTURE_SUBSCRIPTION.to_string()))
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
        let provider = SearchProvider::youtube();
        let source = Videos::saying(Ok(VideoSearch::Searching));
        let found = provider.search("rust", &[], &source);
        // The typed text's own card is there at once, so Enter never waits.
        assert_eq!(primaries(&found), ["Search YouTube for rust"]);
        assert_eq!(
            provider.awaiting("rust", &source),
            Some("YouTube".to_string())
        );

        let source = Videos::saying(Ok(VideoSearch::Found(vec![video("abc", "One")])));
        let found = provider.search("rust", &[], &source);
        assert_eq!(primaries(&found), ["Search YouTube for rust", "One"]);
        assert_eq!(provider.awaiting("rust", &source), None);
        // Found of nothing is an answer, which `awaiting` does not mistake for
        // one that is still coming.
        let nothing = Videos::saying(Ok(VideoSearch::Found(Vec::new())));
        assert_eq!(provider.awaiting("rust", &nothing), None);
    }

    #[test]
    fn nothing_is_sent_for_text_too_short_to_be_worth_a_search() {
        let provider = SearchProvider::youtube();
        let source = Videos::saying(Ok(VideoSearch::Searching));
        assert_eq!(primaries(&provider.search("ru", &[], &source)).len(), 1);
        assert_eq!(provider.awaiting("ru", &source), None);
        assert_eq!(source.asked.load(std::sync::atomic::Ordering::Relaxed), 0);
        // Only the video search is asked of the source by the web search too.
        let web = SearchProvider::web();
        assert_eq!(web.awaiting("rust", &source), None);
    }

    #[test]
    fn a_failed_video_search_is_said_on_the_typed_card_and_is_not_awaited() {
        let provider = SearchProvider::youtube();
        let source = Videos::saying(Err(Unavailable::TimedOut));
        let found = provider.search("rust", &[], &source);
        assert_eq!(found.items.len(), 1);
        assert_eq!(
            found.items[0].presentation_hints.supporting,
            ["Videos timed out"]
        );
        assert_eq!(provider.awaiting("rust", &source), None);
    }

    #[test]
    fn a_video_is_a_card_with_its_facts_an_address_to_open_and_a_picture_to_wait_for() {
        let provider = SearchProvider::youtube();
        let source = Videos::saying(Ok(VideoSearch::Found(vec![video("abc", "One")])));
        let found = provider.search("rust", &[], &source);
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
