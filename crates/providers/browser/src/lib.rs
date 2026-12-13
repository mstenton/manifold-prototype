//! The browser domain (§4): open tabs, saved and visited pages, and what has
//! been downloaded.

use std::{
    cmp::Reverse,
    collections::{BTreeSet, HashSet},
    path::PathBuf,
    sync::{Arc, OnceLock},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use manifold_protocols::{
    BrowserHistoryRequest, BrowserPages, BrowserPagesRequest, BrowserPrepareRequest, Page, Tab,
    Window, WindowListRequest,
};
use manifold_provider::{
    Presents, Provider, SearchResult, SigilCandidate, SourceAccess, age,
    score::{Score, USE, Used},
};
use manifold_vocab::{
    Attachment, Attribute, AttributeName, AttributeShape, CommittedToken, CommittedTokenKind,
    Conditions, Detail, Facet, FacetContract, Item, ItemId, Meaning, Modifier, ModifierId,
    PresentationHints, Registrations, RequestKind, ScopeName, SourceRequest, Unavailable, Unit,
};

const PROVENANCE: &str = "browser";
const URL: &str = "url";
const TAB: &str = "tab";
const HOST: &str = "browser-host";
const SOLE_WINDOW: &str = "sole-window";
const TAB_INDEX: &str = "tab-index";
const WINDOW_ID: &str = "window-id";
const PATH: &str = "path";
const CONTAINER: &str = "container";
const OPENABLE: &str = "openable";
const VISITED: &str = "visited";
const FOUND_IN: &str = "found-in";
const DOWNLOADS_ID: &str = "browser:downloads";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Tabs,
    Quickmarks,
    Bookmarks,
    History,
}

/// Where a page was found, as the attribute `#tabs`, `#bookmarks` and the rest
/// are declared over (§10.1).
const SOURCE_ATTRIBUTE: &str = "source";

const SOURCES: [(&str, Source); 4] = [
    ("tabs", Source::Tabs),
    ("quickmarks", Source::Quickmarks),
    ("bookmarks", Source::Bookmarks),
    ("history", Source::History),
];

pub struct BrowserProvider {
    downloads: PathBuf,
    /// Lower-cased once, since every keystroke searches all of it.
    history: OnceLock<Vec<(String, Page)>>,
    /// The window the session was invoked from, when it is one of ours.
    attached: OnceLock<String>,
    /// Addresses chosen before.
    chosen: OnceLock<HashSet<String>>,
}

impl BrowserProvider {
    pub fn from_environment() -> Self {
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        Self::new(home.join("Downloads"))
    }

    pub fn new(downloads: PathBuf) -> Self {
        Self {
            downloads,
            history: OnceLock::new(),
            attached: OnceLock::new(),
            chosen: OnceLock::new(),
        }
    }
}

fn ask<T: 'static>(
    source: &dyn SourceAccess,
    kind: &str,
    payload: impl std::any::Any + Send + Sync,
) -> Result<T, Unavailable> {
    source
        .source(&SourceRequest {
            kind: RequestKind(kind.into()),
            payload: Box::new(payload),
        })?
        .payload
        .downcast::<T>()
        .map(|answer| *answer)
        .map_err(|_| Unavailable::Failed)
}

fn haystack(page: &Page) -> String {
    format!("{} {}", page.title, page.url).to_lowercase()
}

fn matches(haystack: &str, words: &[&str]) -> bool {
    words.iter().all(|word| haystack.contains(word))
}

fn facets(names: &[&str]) -> BTreeSet<Facet> {
    names.iter().map(|name| Facet(name.to_string())).collect()
}

fn hints(glyph: &str, primary: String) -> PresentationHints {
    PresentationHints {
        found_in: None,
        gauges: Default::default(),
        glyph: glyph.to_string(),
        primary,
        supporting: Vec::new(),
        bound_slots: Vec::new(),
        trailing: Vec::new(),
        visual: None,
    }
}

/// The address without what every address has, so a title can share its line.
fn short(url: &str) -> &str {
    let url = url.split_once("://").map_or(url, |(_, rest)| rest);
    url.strip_prefix("www.")
        .unwrap_or(url)
        .trim_end_matches('/')
}

/// The host an address is on, without `www.` and without a port or login.
fn site_of(url: &str) -> Option<&str> {
    let rest = url.split_once("://")?.1;
    let host = rest.split(['/', '?', '#']).next()?;
    let host = host.rsplit('@').next()?;
    let host = host.split(':').next()?;
    let host = host.strip_prefix("www.").unwrap_or(host);
    (!host.is_empty()).then_some(host)
}

/// The title, with the address beneath it unless the title is the address.
fn described(glyph: &str, page: &Page) -> PresentationHints {
    if page.title == page.url {
        return hints(glyph, short(&page.url).to_string());
    }
    PresentationHints {
        supporting: vec![short(&page.url).to_string()],
        ..hints(glyph, page.title.clone())
    }
}

fn page_item(identity: &str, glyph: &str, page: &Page) -> Item {
    let mut item = Item {
        identity: ItemId::from_str(identity),
        kind: "Page".to_string(),
        facets: facets(&[URL]),
        attributes: [(AttributeName::new(URL), Attribute::Text(page.url.clone()))].into(),
        provenance: PROVENANCE.to_string(),
        presentation_hints: PresentationHints {
            trailing: page
                .visited
                .and_then(|when| age(when, SystemTime::now()))
                .into_iter()
                .collect(),
            ..described(glyph, page)
        },
    };
    if let Some(visited) = page.visited {
        item.attributes.insert(
            AttributeName::new(VISITED),
            Attribute::Integer {
                value: visited,
                unit: Unit::new("seconds"),
            },
        );
    }
    item
}

/// How a page matches: by its title, or less by its address.
fn page_score(query: &str, page: &Page, visited: Option<i64>) -> Score {
    let when = visited
        .and_then(|seconds| u64::try_from(seconds).ok())
        .map(|seconds| UNIX_EPOCH + Duration::from_secs(seconds));
    Score::new(query)
        .name(&page.title)
        .also(short(&page.url))
        .recent(when)
}

/// The compositor window showing a browser window. With one of each there is
/// nothing to decide; otherwise the title says which tab each is showing.
fn compositor_window<'a>(
    tab: &Tab,
    all: &[Tab],
    open: &[&'a Window],
    browser_windows: usize,
) -> Option<&'a Window> {
    if browser_windows == 1 && open.len() == 1 {
        return Some(open[0]);
    }
    let showing = all
        .iter()
        .find(|other| other.window == tab.window && other.current)?;
    open.iter()
        .find(|window| window.title.contains(&showing.page.title))
        .copied()
}

fn tab_item(tab: &Tab, window: Option<&Window>, sole: bool) -> Item {
    let mut item = page_item(
        &format!("tab:{}:{}", tab.window, tab.index),
        "\u{f2d0}",
        &tab.page,
    );
    item.kind = "Tab".to_string();
    item.facets.insert(Facet(TAB.to_string()));
    item.attributes.insert(
        AttributeName::new(TAB_INDEX),
        Attribute::Integer {
            value: tab.index.into(),
            unit: Unit::new("position"),
        },
    );
    if let Some(window) = window {
        item.attributes.insert(
            AttributeName::new(WINDOW_ID),
            Attribute::Text(window.id.clone()),
        );
    }
    if sole {
        item.facets.insert(Facet(SOLE_WINDOW.to_string()));
    }
    item
}

fn downloads_item() -> Item {
    Item {
        identity: ItemId::from_str(DOWNLOADS_ID),
        kind: "Directory".to_string(),
        facets: facets(&[CONTAINER]),
        attributes: Default::default(),
        provenance: PROVENANCE.to_string(),
        presentation_hints: hints("\u{f019}", "Downloads".to_string()),
    }
}

fn host_item() -> Item {
    Item {
        identity: ItemId::from_str("browser:host"),
        kind: "BrowserHost".to_string(),
        facets: facets(&[HOST]),
        attributes: Default::default(),
        provenance: PROVENANCE.to_string(),
        presentation_hints: hints("\u{f0ac}", "Start browser".to_string()),
    }
}

/// Typed text that reads as an address: a host with a dot, and no spaces.
fn typed_address(query: &str) -> Option<Page> {
    if query.contains(char::is_whitespace) {
        return None;
    }
    let url = if query.contains("://") {
        query.to_string()
    } else {
        let host = query.split(['/', '?']).next()?;
        let (name, ending) = host.rsplit_once('.')?;
        if name.is_empty() || ending.len() < 2 || !ending.chars().all(char::is_alphabetic) {
            return None;
        }
        format!("https://{query}")
    };
    Some(Page {
        visited: None,
        title: url.clone(),
        url,
    })
}

impl BrowserProvider {
    fn history(&self, source: &dyn SourceAccess) -> &[(String, Page)] {
        self.history.get_or_init(|| {
            ask::<Arc<Vec<Page>>>(source, "browser-history", BrowserHistoryRequest)
                .map(|pages| {
                    pages
                        .iter()
                        .map(|page| (haystack(page), page.clone()))
                        .collect()
                })
                .unwrap_or_default()
        })
    }
}

/// `item`, saying which source it came from.
fn sourced(mut item: Item, source: Source) -> Item {
    let name = SOURCES
        .iter()
        .find(|(_, held)| *held == source)
        .map_or("", |(name, _)| name);
    item.attributes.insert(
        AttributeName::new(SOURCE_ATTRIBUTE),
        Attribute::Text(name.to_string()),
    );
    item
}

fn modifier_id(name: &str) -> ModifierId {
    ModifierId::from_str(&format!("{PROVENANCE}:{name}"))
}

impl Provider for BrowserProvider {
    fn end_launch(&mut self) {
        self.history.take();
        // The next launch may be from another window.
        self.attached.take();
        self.chosen.take();
    }

    fn ranks(&self) -> Option<&dyn manifold_provider::Ranks> {
        Some(self)
    }

    fn completes(&self) -> Option<&dyn manifold_provider::Completes> {
        Some(self)
    }

    fn browses(&self) -> Option<&dyn manifold_provider::Browses> {
        Some(self)
    }

    fn presents(&self) -> Option<&dyn manifold_provider::Presents> {
        Some(self)
    }

    /// Asks for the open tabs to be recorded before anyone wants them.
    fn initialize(&self, source: Arc<dyn SourceAccess>) {
        let _ = ask::<()>(source.as_ref(), "browser-prepare", BrowserPrepareRequest);
    }

    /// Ours if the window declares one of the browser's identities (§8.3).
    fn attach(&self, attachment: &Attachment, source: &dyn SourceAccess) -> bool {
        let ours = ask::<Arc<BrowserPages>>(source, "browser-pages", BrowserPagesRequest)
            .is_ok_and(|pages| pages.window_applications.contains(&attachment.application));
        if ours {
            let _ = self.attached.set(attachment.window.clone());
        }
        ours
    }

    fn registrations(&self) -> Registrations {
        let requires = |name: &str, shape| FacetContract::RequiresAttribute {
            name: AttributeName::new(name),
            shape,
        };
        Registrations {
            facets: vec![
                (Facet(URL.to_string()), requires(URL, AttributeShape::Text)),
                (
                    Facet(TAB.to_string()),
                    requires(TAB_INDEX, AttributeShape::Integer),
                ),
                (Facet(HOST.to_string()), FacetContract::None),
                (Facet(SOLE_WINDOW.to_string()), FacetContract::None),
                (Facet(OPENABLE.to_string()), FacetContract::None),
                (Facet(CONTAINER.to_string()), FacetContract::None),
                (
                    Facet(PATH.to_string()),
                    requires(PATH, AttributeShape::Path),
                ),
            ],
            attribute_names: vec![
                (AttributeName::new(URL), AttributeShape::Text),
                (AttributeName::new(TAB_INDEX), AttributeShape::Integer),
                (AttributeName::new(WINDOW_ID), AttributeShape::Text),
                (AttributeName::new(PATH), AttributeShape::Path),
                (AttributeName::new(VISITED), AttributeShape::Integer),
                (AttributeName::new(FOUND_IN), AttributeShape::Integer),
                (AttributeName::new(SOURCE_ATTRIBUTE), AttributeShape::Text),
            ],
            scope: Some(ScopeName(PROVENANCE.to_string())),
            scope_card: Some(manifold_vocab::ScopeCard::new("\u{f0ac}", "Browser")),
            ..Registrations::default()
        }
    }

    fn search(
        &self,
        query: &str,
        modifiers: &[ModifierId],
        source: &dyn SourceAccess,
    ) -> SearchResult {
        self.search_limited(query, modifiers, source, usize::MAX)
    }

    /// Tabs, then chosen pages, then visited ones, each address once.
    fn search_limited(
        &self,
        query: &str,
        modifiers: &[ModifierId],
        source: &dyn SourceAccess,
        limit: usize,
    ) -> SearchResult {
        self.search_under(query, modifiers, &Conditions::default(), source, limit)
    }

    /// The sources named are declared, so Core composes `#tabs #history` as
    /// either and this reads only those sources, which is also what keeps a page
    /// that is open and saved from being listed under the one not asked for.
    fn search_under(
        &self,
        query: &str,
        modifiers: &[ModifierId],
        conditions: &Conditions,
        source: &dyn SourceAccess,
        limit: usize,
    ) -> SearchResult {
        // Anything still forwarded is another Provider's, and cannot be honoured.
        if !modifiers.is_empty() {
            return SearchResult::default();
        }
        let named = conditions.either(&AttributeName::new(SOURCE_ATTRIBUTE));
        let wanted: Vec<Source> = SOURCES
            .iter()
            .filter(|(name, _)| named.is_some_and(|named| named.contains(*name)))
            .map(|(_, from)| *from)
            .collect();
        let wants = |from| wanted.is_empty() || wanted.contains(&from);
        let (pages, reason) =
            match ask::<Arc<BrowserPages>>(source, "browser-pages", BrowserPagesRequest) {
                Ok(pages) => (pages, None),
                Err(reason) => (Arc::default(), Some(reason)),
            };
        let typed = query.trim();
        let query = typed.to_lowercase();
        let words: Vec<&str> = query.split_whitespace().collect();
        let mut items = Vec::new();
        let mut seen: HashSet<&str> = HashSet::new();

        if wants(Source::Tabs) {
            let windows: Vec<Window> = if pages.tabs.is_empty() {
                Vec::new()
            } else {
                ask(source, "window-list", WindowListRequest).unwrap_or_default()
            };
            let ours: Vec<&Window> = windows
                .iter()
                .filter(|window| pages.window_applications.contains(&window.application))
                .collect();
            let browser_windows = pages
                .tabs
                .iter()
                .map(|tab| tab.window)
                .collect::<BTreeSet<_>>()
                .len();
            for tab in &pages.tabs {
                if matches(&haystack(&tab.page), &words) {
                    seen.insert(&tab.page.url);
                    let window = compositor_window(tab, &pages.tabs, &ours, browser_windows);
                    let mut item =
                        sourced(tab_item(tab, window, browser_windows == 1), Source::Tabs);
                    // The page in front of the person leads (§8.3).
                    let here = tab.current
                        && window.is_some_and(|window| self.attached.get() == Some(&window.id));
                    if here {
                        item.presentation_hints.trailing = vec!["this page".to_string()];
                        items.insert(0, item);
                    } else {
                        items.push(item);
                    }
                }
            }
        }
        for (from, marks, name, glyph) in [
            (
                Source::Quickmarks,
                &pages.quickmarks,
                "quickmark",
                "\u{f0e7}",
            ),
            (Source::Bookmarks, &pages.bookmarks, "bookmark", "\u{f02e}"),
        ] {
            let from_source = from;
            if !wants(from_source) {
                continue;
            }
            for page in marks {
                if matches(&haystack(page), &words) && seen.insert(&page.url) {
                    items.push(sourced(
                        page_item(&format!("{name}:{}", page.url), glyph, page),
                        from_source,
                    ));
                }
            }
        }
        if wanted.is_empty() && matches("downloads", &words) {
            items.push(downloads_item());
        }
        if wants(Source::History) {
            let room = limit.saturating_sub(items.len());
            let mut found: Vec<&Page> = self
                .history(source)
                .iter()
                .filter(|(text, page)| matches(text, &words) && !seen.contains(&*page.url))
                .map(|(_, page)| page)
                .collect();
            // More matches than fit: keep the best, not just the latest.
            // Stable, so equals stay newest first.
            if !query.is_empty() && found.len() > room {
                found.sort_by_cached_key(|page| {
                    let chosen = self
                        .chosen
                        .get()
                        .is_some_and(|urls| urls.contains(&page.url));
                    let habit = if chosen { USE } else { 0 };
                    Reverse(page_score(&query, page, page.visited).total() + habit)
                });
            }
            items.extend(found.into_iter().take(room).map(|page| {
                sourced(
                    page_item(&format!("history:{}", page.url), "\u{f1da}", page),
                    Source::History,
                )
            }));
        }
        items.truncate(limit);
        // A page open, saved and visited is one card, and says it is three
        // places, which Core counts without knowing what a page is.
        let history = wants(Source::History).then(|| self.history(source));
        let places = |url: &str| {
            let saved = |marks: &[Page]| marks.iter().any(|page| page.url == url);
            [
                pages.tabs.iter().any(|tab| tab.page.url == url),
                saved(&pages.quickmarks),
                saved(&pages.bookmarks),
                history.is_some_and(|history| history.iter().any(|(_, page)| page.url == url)),
            ]
            .into_iter()
            .filter(|found| *found)
            .count()
        };
        for item in &mut items {
            let count = places(url_of(item));
            if count > 1 {
                item.attributes.insert(
                    AttributeName::new(FOUND_IN),
                    Attribute::Integer {
                        value: count as i64,
                        unit: Unit::new("places"),
                    },
                );
            }
        }

        if wanted.is_empty() {
            if let Some(page) = typed_address(typed) {
                items.truncate(limit.saturating_sub(1));
                items.push(page_item("typed", "\u{f0ac}", &page));
            }
            if !pages.running && reason.is_none() && matches("start browser", &words) {
                items.truncate(limit.saturating_sub(1));
                items.insert(0, host_item());
            }
        }
        SearchResult { items, reason }
    }
}

impl manifold_provider::Ranks for BrowserProvider {
    /// A page is the same page whether it was open, saved or visited.
    fn usage_key(&self, item: &Item) -> Option<Vec<u8>> {
        match url_of(item) {
            "" => Some(item.identity.recorded().to_vec()),
            url => Some(url.as_bytes().to_vec()),
        }
    }
    fn remember(&self, keys: &[Vec<u8>]) {
        let urls = keys
            .iter()
            .filter_map(|key| String::from_utf8(key.clone()).ok());
        let _ = self.chosen.set(urls.collect());
    }
    /// What a person chose ranks above what they merely visited.
    fn weight(&self, item: &Item, query: &str, used: Used) -> i64 {
        let url = url_of(item);
        let is = |source: &str| item.identity == ItemId::from_str(&format!("{source}:{url}"));
        let kind = match item.kind.as_str() {
            "Tab" => 35,
            "BrowserHost" => 38,
            "Directory" => 20,
            _ if is("quickmark") => 30,
            _ if is("history") => 0,
            _ => 25,
        };
        let visited = match item.attributes.get(&AttributeName::new(VISITED)) {
            Some(Attribute::Integer { value, .. }) => Some(*value),
            _ => None,
        };
        let page = Page {
            title: item.presentation_hints.primary.clone(),
            url: url.to_string(),
            visited,
        };
        page_score(query, &page, visited)
            .kind(kind)
            .used(used)
            .total()
    }
    fn sources(&self, item: &Item) -> usize {
        match item.attributes.get(&AttributeName::new(FOUND_IN)) {
            Some(Attribute::Integer { value, .. }) => usize::try_from(*value).unwrap_or(1),
            _ => 1,
        }
    }
}

impl manifold_provider::Completes for BrowserProvider {
    fn modifier_candidates(&self, partial: &str) -> Vec<SigilCandidate> {
        SOURCES
            .iter()
            .filter(|(name, _)| name.starts_with(partial))
            .map(|(name, _)| {
                SigilCandidate::Modifier(
                    Modifier::new(modifier_id(name), &format!("#{name}"), "\u{f02b}")
                        .titled(&format!("from:{name}"))
                        .about(&format!("Your {name}"))
                        .meaning(Meaning::Is {
                            attribute: AttributeName::new(SOURCE_ATTRIBUTE),
                            word: (*name).to_string(),
                        }),
                )
            })
            .collect()
    }
}

impl manifold_provider::Browses for BrowserProvider {
    /// What has been downloaded, newest first (§8.2). Files only: a folder
    /// here is usually something unpacked, which the files domain browses.
    fn children(
        &self,
        container: &Item,
        query: &str,
        modifiers: &[ModifierId],
    ) -> Option<SearchResult> {
        self.children_limited(container, query, modifiers, usize::MAX)
    }
    fn children_limited(
        &self,
        container: &Item,
        query: &str,
        modifiers: &[ModifierId],
        limit: usize,
    ) -> Option<SearchResult> {
        if container.identity != ItemId::from_str(DOWNLOADS_ID) {
            return None;
        }
        if !modifiers.is_empty() {
            return Some(SearchResult::default());
        }
        let Ok(listing) = std::fs::read_dir(&self.downloads) else {
            return Some(SearchResult {
                items: Vec::new(),
                reason: Some(Unavailable::Failed),
            });
        };
        let query = query.to_lowercase();
        let words: Vec<&str> = query.split_whitespace().collect();
        let mut files: Vec<(SystemTime, PathBuf, String)> = listing
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') || !matches(&name.to_lowercase(), &words) {
                    return None;
                }
                let file = entry.metadata().ok().filter(|file| file.is_file())?;
                Some((file.modified().ok()?, entry.path(), name))
            })
            .collect();
        files.sort_by_key(|(modified, ..)| std::cmp::Reverse(*modified));
        Some(SearchResult {
            items: files
                .into_iter()
                .take(limit)
                .map(|(_, path, name)| Item {
                    identity: ItemId::from_str(&format!("download:{}", path.display())),
                    kind: "Download".to_string(),
                    facets: facets(&[PATH, OPENABLE]),
                    attributes: [(AttributeName::new(PATH), Attribute::Path(path))].into(),
                    provenance: PROVENANCE.to_string(),
                    presentation_hints: hints("\u{f15b}", name),
                })
                .collect(),
            reason: None,
        })
    }
    fn commit(&self, item: &Item) -> Option<CommittedToken> {
        (item.identity == ItemId::from_str(DOWNLOADS_ID)).then(|| CommittedToken {
            key: manifold_vocab::CardKey::Item(item.identity.clone()),
            label: item.presentation_hints.primary.clone(),
            glyph: item.presentation_hints.glyph.clone(),
            kind: CommittedTokenKind::Container,
        })
    }
}

impl Presents for BrowserProvider {
    fn details(&self, item: &Item, _source: &dyn SourceAccess) -> Vec<Detail> {
        if item.provenance != PROVENANCE || !matches!(item.kind.as_str(), "Page" | "Tab") {
            return Vec::new();
        }
        let mut details = Vec::new();
        if let Some(Attribute::Text(url)) = item.attributes.get(&AttributeName::new(URL)) {
            // The site beside the address, since the address alone is long
            // and its host is what a person recognises it by.
            if let Some(site) = site_of(url) {
                details.push(Detail {
                    label: "Site".to_string(),
                    value: site.to_string(),
                });
            }
            details.push(Detail {
                label: "Address".to_string(),
                value: url.clone(),
            });
        }
        if let Some(Attribute::Integer { value, .. }) =
            item.attributes.get(&AttributeName::new(VISITED))
            && let Some(when) = age(*value, SystemTime::now())
        {
            details.push(Detail {
                label: "Visited".to_string(),
                value: when,
            });
        }
        details
    }
}

fn url_of(item: &Item) -> &str {
    match item.attributes.get(&AttributeName::new(URL)) {
        Some(Attribute::Text(url)) => url,
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use manifold_provider::{Browses, Ranks};
    use manifold_vocab::SourceResponse;

    fn page(title: &str, url: &str) -> Page {
        Page {
            visited: None,
            title: title.to_string(),
            url: url.to_string(),
        }
    }

    /// Two windows, each showing one of two tabs.
    struct Browser {
        running: bool,
    }

    impl SourceAccess for Browser {
        fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
            let tab = |window, index, current, title: &str| Tab {
                window,
                index,
                current,
                page: page(title, &format!("https://{title}.example/")),
            };
            let payload: Box<dyn std::any::Any + Send + Sync> = match request.kind.0.as_str() {
                "browser-pages" => Box::new(Arc::new(BrowserPages {
                    running: self.running,
                    window_applications: vec!["web".to_string()],
                    tabs: if self.running {
                        vec![tab(0, 1, true, "alpha"), tab(1, 1, true, "beta")]
                    } else {
                        Vec::new()
                    },
                    quickmarks: vec![page("docs", "https://docs.example/")],
                    bookmarks: vec![page("Docs again", "https://docs.example/")],
                })),
                "browser-history" => Box::new(Arc::new(vec![
                    page("alpha", "https://alpha.example/"),
                    page("visited", "https://visited.example/"),
                ])),
                "window-list" => Box::new(vec![Window {
                    id: "0xb".to_string(),
                    title: "beta - web".to_string(),
                    application: "web".to_string(),
                    workspace: "1".to_string(),
                }]),
                _ => Box::new(()),
            };
            Ok(SourceResponse { payload })
        }
    }

    fn search(query: &str, modifiers: &[ModifierId], running: bool) -> Vec<Item> {
        BrowserProvider::new("/nonexistent".into())
            .search_limited(query, modifiers, &Browser { running }, 50)
            .items
    }

    /// Searched as Core searches when sources are named: declared, composed
    /// once, and handed over as conditions.
    fn search_from(query: &str, sources: &[&str], running: bool) -> Vec<Item> {
        let (conditions, _) = Conditions::compose(
            sources.iter().map(|name| manifold_vocab::Predicate::Is {
                attribute: AttributeName::new(SOURCE_ATTRIBUTE),
                word: (*name).to_string(),
            }),
            None,
        );
        BrowserProvider::new("/nonexistent".into())
            .search_under(query, &[], &conditions, &Browser { running }, 50)
            .items
    }

    fn primaries(items: &[Item]) -> Vec<&str> {
        items
            .iter()
            .map(|item| item.presentation_hints.primary.as_str())
            .collect()
    }

    #[test]
    fn the_attached_windows_page_leads_and_says_so() {
        let browser = BrowserProvider::new("/nonexistent".into());
        let window = |id: &str, application: &str| Attachment {
            window: id.to_string(),
            application: application.to_string(),
            area: manifold_vocab::Area {
                x: 0,
                y: 0,
                width: 1,
                height: 1,
            },
            output: (1, 1),
        };
        let source = Browser { running: true };
        assert!(!browser.attach(&window("0xa", "term"), &source));
        assert!(browser.attach(&window("0xb", "web"), &source));
        let items = browser.search_limited("", &[], &source, 50).items;
        assert_eq!(primaries(&items)[..2], ["beta", "alpha"]);
        assert_eq!(items[0].presentation_hints.trailing, ["this page"]);
    }

    #[test]
    fn a_page_open_and_visited_says_how_many_places_it_is_in() {
        let items = search("", &[], true);
        let browser = BrowserProvider::new("/nonexistent".into());
        let places = |title: &str| {
            let item = items
                .iter()
                .find(|item| item.presentation_hints.primary == title)
                .unwrap();
            browser.sources(item)
        };
        // Open and in the history.
        assert_eq!(places("alpha"), 2);
        // Open only.
        assert_eq!(places("beta"), 1);
        // Saved as a quickmark and again as a bookmark.
        assert_eq!(places("docs"), 2);
    }

    #[test]
    fn each_address_appears_once_tabs_first() {
        assert_eq!(
            primaries(&search("example", &[], true)),
            ["alpha", "beta", "docs", "visited"]
        );
    }

    #[test]
    fn a_tab_knows_its_window_by_what_the_window_is_showing() {
        let items = search_from("", &["tabs"], true);
        assert!(!items[0].facets.contains(&Facet(SOLE_WINDOW.to_string())));
        let window = AttributeName::new(WINDOW_ID);
        assert_eq!(items[0].attributes.get(&window), None);
        assert_eq!(
            items[1].attributes.get(&window),
            Some(&Attribute::Text("0xb".to_string()))
        );
    }

    #[test]
    fn a_closed_browser_can_be_started_and_an_address_can_be_typed() {
        assert_eq!(primaries(&search("", &[], false))[0], "Start browser");
        let typed = search("rust-lang.org/learn", &[], true);
        assert_eq!(url_of(&typed[0]), "https://rust-lang.org/learn");
        assert!(search("not an address", &[], true).is_empty());
    }

    #[test]
    fn downloads_are_files_newest_first() {
        let dir = std::env::temp_dir().join(format!("manifold-dl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("unpacked")).unwrap();
        for (name, age) in [("old.zip", 60), ("new.pdf", 0), (".part", 0)] {
            let file = std::fs::File::create(dir.join(name)).unwrap();
            file.set_modified(SystemTime::now() - std::time::Duration::from_secs(age))
                .unwrap();
        }
        let provider = BrowserProvider::new(dir.clone());
        let found = provider.children(&downloads_item(), "", &[]).unwrap();
        assert_eq!(primaries(&found.items), ["new.pdf", "old.zip"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_page_states_its_full_address_and_when_it_was_visited() {
        let page = Page {
            title: "Title".into(),
            url: "https://www.example.org/a/b".into(),
            visited: Some(0),
        };
        let item = page_item("history:https://www.example.org/a/b", "g", &page);
        let said: Vec<_> = BrowserProvider::new("/nonexistent".into())
            .details(&item, &manifold_provider::NoSource)
            .into_iter()
            .map(|detail| detail.label)
            .collect();
        assert_eq!(said, ["Site", "Address", "Visited"]);
    }

    #[test]
    fn the_site_is_the_host_alone() {
        assert_eq!(
            site_of("https://www.example.org/a?b=1"),
            Some("example.org")
        );
        assert_eq!(site_of("http://user@host.net:8080/x"), Some("host.net"));
        assert_eq!(site_of("about:blank"), None);
    }
}
