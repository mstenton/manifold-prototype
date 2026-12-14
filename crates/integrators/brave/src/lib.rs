//! Search suggestions and web results from Brave (§4, §5.1).
//!
//! A Provider is asked on the keystroke path, so nothing here waits (§1.2): a
//! question is answered from what has already arrived, the asking happens on a
//! worker once typing pauses, and an event says to look again (§7.1).

use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::Read,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, mpsc::Sender},
    time::{Duration, Instant},
};

use curl::easy::{Easy, List};
use manifold_integrator::Integrator;
use manifold_protocols::{
    SuggestRequest, WEB_SEARCH, WebResult, WebSearch, WebSearchMode, WebSearchRequest, search_url,
    youtube_media,
};
use manifold_vocab::{
    IntegratorEvent, InvocationRequest, Lease, Outcome, RequestKind, SourceRequest, SourceResponse,
    SubscriptionName, Unavailable,
};

const SUBSCRIPTION: &str = "search-suggestions";
const ENDPOINT: &str = "https://api.search.brave.com/res/v1/suggest/search?q={query}&count=5";
const WEB_ENDPOINT: &str = "https://api.search.brave.com/res/v1/web/search?q={query}&count=10&result_filter=web&text_decorations=false&extra_snippets=false";
const VIDEO_ENDPOINT: &str =
    "https://api.search.brave.com/res/v1/videos/search?q={query}&count=10&spellcheck=false";
const IMAGE_ENDPOINT: &str = "https://api.search.brave.com/res/v1/images/search?q={query}&count=10";
/// How long the text must stand still before it is sent anywhere.
const PAUSE: Duration = Duration::from_millis(150);
const TIME_LIMIT: Duration = Duration::from_secs(2);
const MAX_BODY: usize = 256 * 1024;
/// Answers kept. Typing makes many, the worker outlives every launch, and what
/// was typed is not to be held for longer than it is useful.
const KEPT: usize = 32;
/// How long a failure is believed: the same text asked again after this is
/// tried again, and not told the old failure for as long as the daemon runs.
const FAILURE_STANDS: Duration = Duration::from_secs(30);
const ANSWER_STANDS: Duration = Duration::from_secs(60);

type Answer<T> = Result<T, Unavailable>;
type Fetch<K, T> = dyn Fn(&K) -> Answer<T> + Send + Sync;

#[derive(Default)]
struct State<K, T> {
    answers: BTreeMap<K, (Instant, Answer<T>)>,
    /// The newest unanswered text. Older ones are abandoned, never queued.
    wanted: Option<(K, Instant)>,
    working: bool,
    leases: BTreeSet<Lease>,
    sender: Option<Sender<IntegratorEvent>>,
}

#[derive(Default)]
struct Shared<K, T> {
    state: Mutex<State<K, T>>,
    asked: Condvar,
}

pub struct BraveIntegrator {
    suggestions: Listing<String, Vec<String>>,
    pages: Listing<WebSearchRequest, Vec<WebResult>>,
}

struct Listing<K, T> {
    shared: Arc<Shared<K, T>>,
    fetch: Arc<Fetch<K, T>>,
    pause: Duration,
}

mod assets;
pub use assets::{directory as asset_directory, prepare as prepare_assets};

fn open_key(path: &Path) -> Result<File, Unavailable> {
    use rustix::fs::{Mode, OFlags, open};
    let file = open(
        path,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map(File::from)
    .map_err(|error| match error {
        rustix::io::Errno::NOENT => Unavailable::NotInstalled,
        _ => Unavailable::Failed,
    })?;
    let metadata = file.metadata().map_err(|_| Unavailable::Failed)?;
    if !metadata.is_file() || metadata.permissions().mode() & 0o077 != 0 {
        return Err(Unavailable::Failed);
    }
    Ok(file)
}

struct Credentials {
    search: String,
    suggestions: Option<String>,
}

fn read_keys(file: &File) -> Result<Credentials, Unavailable> {
    let mut key = String::new();
    file.take(2049)
        .read_to_string(&mut key)
        .map_err(|_| Unavailable::Failed)?;
    let valid = |line: &str| !line.is_empty() && line.bytes().all(|b| b.is_ascii_graphic());
    let mut lines = key.lines().map(str::trim);
    let search = lines
        .next()
        .filter(|line| valid(line))
        .ok_or(Unavailable::Failed)?;
    let suggestions = lines.next();
    if key.len() > 2048 || suggestions.is_some_and(|line| !valid(line)) || lines.next().is_some() {
        return Err(Unavailable::Failed);
    }
    Ok(Credentials {
        search: search.into(),
        suggestions: suggestions
            .filter(|line| *line != search)
            .map(str::to_string),
    })
}

struct Connection {
    curl: Easy,
    next: Option<Instant>,
}

fn client(proxy: u16, key: &str) -> Answer<Connection> {
    let mut curl = Easy::new();
    let mut headers = List::new();
    headers
        .append("Accept: application/json")
        .map_err(curl_error)?;
    headers
        .append(&format!("X-Subscription-Token: {key}"))
        .map_err(curl_error)?;
    curl.http_headers(headers).map_err(curl_error)?;
    curl.proxy(&format!("http://127.0.0.1:{proxy}"))
        .map_err(curl_error)?;
    curl.noproxy("").map_err(curl_error)?;
    curl.accept_encoding("").map_err(curl_error)?;
    curl.timeout(TIME_LIMIT).map_err(curl_error)?;
    Ok(Connection { curl, next: None })
}

fn curl_error(error: curl::Error) -> Unavailable {
    if error.is_operation_timedout() {
        Unavailable::TimedOut
    } else {
        Unavailable::Failed
    }
}

struct HttpResponse {
    status: u32,
    body: Vec<u8>,
    reset: Option<Duration>,
    limited: bool,
}

fn request(curl: &mut Easy, url: &str) -> Answer<HttpResponse> {
    curl.url(url).map_err(curl_error)?;
    let mut body = Vec::new();
    let mut reset = None;
    let mut limited = false;
    {
        let mut transfer = curl.transfer();
        transfer
            .write_function(|chunk| {
                if body.len() + chunk.len() > MAX_BODY {
                    return Ok(0);
                }
                body.extend_from_slice(chunk);
                Ok(chunk.len())
            })
            .map_err(curl_error)?;
        transfer
            .header_function(|line| {
                if let Some((name, value)) = std::str::from_utf8(line)
                    .ok()
                    .and_then(|line| line.split_once(':'))
                {
                    let mut values = value.split(',').map(str::trim);
                    if name.eq_ignore_ascii_case("X-RateLimit-Reset") {
                        reset = values
                            .next()
                            .and_then(|value| value.parse::<u64>().ok())
                            .map(|seconds| Duration::from_secs(seconds.max(1)));
                    } else if name.eq_ignore_ascii_case("X-RateLimit-Remaining") {
                        let first = values.next();
                        let organization = values.nth(1);
                        limited = first == Some("0") || organization == Some("0");
                    }
                }
                true
            })
            .map_err(curl_error)?;
        transfer.perform().map_err(curl_error)?;
    }
    Ok(HttpResponse {
        status: curl.response_code().map_err(curl_error)?,
        body,
        reset,
        limited,
    })
}

fn fetch(
    curl: &mut Easy,
    url: &str,
    next: &mut Option<Instant>,
    submitted: bool,
) -> Answer<Option<Vec<u8>>> {
    for attempt in 0..2 {
        if let Some(wait) = next.and_then(|at| at.checked_duration_since(Instant::now())) {
            if !submitted {
                return Ok(None);
            }
            if wait > TIME_LIMIT {
                return Err(Unavailable::Failed);
            }
            // Only this background worker waits. Speculative suggestions
            // yield to a submitted query on plans that allow one call a second.
            std::thread::sleep(wait);
        }
        let HttpResponse {
            status,
            body,
            reset,
            limited,
        } = request(curl, url)?;
        let pause = reset.unwrap_or(Duration::from_secs(1)).min(TIME_LIMIT);
        if status == 200 {
            *next = limited.then(|| Instant::now() + pause);
            return Ok(Some(body));
        }
        let rate_limited = status == 429
            && serde_json::from_slice::<serde_json::Value>(&body)
                .ok()
                .and_then(|value| {
                    value["error"]["code"]
                        .as_str()
                        .map(|code| code == "RATE_LIMITED")
                })
                .unwrap_or(false);
        if rate_limited {
            *next = Some(Instant::now() + pause);
            if submitted && attempt == 0 {
                continue;
            }
            if !submitted {
                return Ok(None);
            }
        }
        return Err(Unavailable::Failed);
    }
    Err(Unavailable::Failed)
}

/// What crosses to the worker (§4.2).
pub fn codecs() -> Vec<manifold_integrator_sandbox::Codec> {
    use manifold_integrator_sandbox::Codec;
    vec![
        Codec::new::<SuggestRequest, Vec<String>>("search-suggest"),
        Codec::new::<WebSearchRequest, WebSearch>(WEB_SEARCH),
    ]
}

/// The API and Brave's own image proxy, through the host's confined connection.
pub fn allowed() -> Vec<manifold_integrator_sandbox::Allowed> {
    ["api.search.brave.com", assets::IMAGE_HOST]
        .map(|host| manifold_integrator_sandbox::Allowed { host, port: 443 })
        .to_vec()
}

/// The TLS trust store and the proxy (§15).
pub fn manifest(proxy: u16, directory: Option<PathBuf>) -> manifold_integrator_sandbox::Manifest {
    manifold_integrator_sandbox::Manifest {
        read: [
            "/etc/ssl",
            "/etc/pki",
            "/etc/ca-certificates",
            "/usr/share/ca-certificates",
            "/dev/urandom",
        ]
        .map(PathBuf::from)
        .to_vec(),
        connect: vec![proxy],
        write: directory.into_iter().collect(),
        ..Default::default()
    }
}

fn parse(body: &[u8]) -> Answer<Vec<String>> {
    #[derive(serde::Deserialize)]
    struct Response {
        results: Vec<Suggestion>,
    }
    #[derive(serde::Deserialize)]
    struct Suggestion {
        query: String,
    }
    let answer = serde_json::from_slice::<Response>(body).map_err(|_| Unavailable::Failed)?;
    let mut suggestions = Vec::<String>::new();
    for entry in answer.results.into_iter().take(5) {
        let text = entry.query.trim();
        if !text.is_empty()
            && !suggestions
                .iter()
                .any(|held| held.eq_ignore_ascii_case(text))
        {
            suggestions.push(text.to_string());
        }
    }
    Ok(suggestions)
}

fn parse_results(
    body: &[u8],
    mode: WebSearchMode,
    mut asset: impl FnMut(&str) -> Option<PathBuf>,
) -> Answer<Vec<WebResult>> {
    #[derive(serde::Deserialize)]
    struct Response {
        web: Option<Pages>,
        #[serde(default)]
        results: Vec<Page>,
    }
    #[derive(serde::Deserialize)]
    struct Pages {
        results: Vec<Page>,
    }
    #[derive(serde::Deserialize)]
    struct Page {
        title: Option<String>,
        url: String,
        description: Option<String>,
        meta_url: Option<MetaUrl>,
        thumbnail: Option<Thumbnail>,
        video: Option<VideoMetadata>,
        age: Option<String>,
        page_age: Option<String>,
        properties: Option<ImageProperties>,
        profile: Option<Profile>,
    }
    #[derive(serde::Deserialize)]
    struct MetaUrl {
        hostname: Option<String>,
        favicon: Option<String>,
    }
    #[derive(serde::Deserialize)]
    struct Thumbnail {
        src: Option<String>,
    }
    #[derive(serde::Deserialize)]
    struct VideoMetadata {
        creator: Option<String>,
        duration: Option<String>,
        views: Option<u64>,
    }
    #[derive(serde::Deserialize)]
    struct ImageProperties {
        url: Option<String>,
    }
    #[derive(serde::Deserialize)]
    struct Profile {
        img: Option<String>,
    }
    let response: Response = serde_json::from_slice(body).map_err(|_| Unavailable::Failed)?;
    let mut seen = BTreeSet::new();
    Ok(response
        .web
        .map_or(response.results, |web| web.results)
        .into_iter()
        .map(|mut page| {
            if mode == WebSearchMode::Images
                && let Some(url) = page.properties.take().and_then(|properties| properties.url)
                && (url.starts_with("https://") || url.starts_with("http://"))
            {
                page.url = url;
            }
            page
        })
        .filter(|page| {
            (page.url.starts_with("https://") || page.url.starts_with("http://"))
                && (mode != WebSearchMode::YouTube || youtube_media(&page.url))
                && seen.insert(page.url.clone())
        })
        .take(10)
        .map(|page| {
            let thumbnail = page
                .thumbnail
                .and_then(|thumbnail| thumbnail.src)
                .and_then(|url| asset(&url));
            let (site, icon) = page
                .meta_url
                .map_or((None, None), |meta| (meta.hostname, meta.favicon));
            let favicon = icon.and_then(|url| asset(&url)).or_else(|| {
                page.profile
                    .and_then(|profile| profile.img)
                    .and_then(|url| asset(&url))
            });
            let (channel, duration, views) = page.video.map_or((None, None, None), |video| {
                (video.creator, video.duration, video.views)
            });
            WebResult {
                title: page
                    .title
                    .filter(|title| !title.trim().is_empty())
                    .or_else(|| site.clone())
                    .unwrap_or_else(|| page.url.clone()),
                url: page.url,
                snippet: page.description.unwrap_or_default(),
                site,
                thumbnail,
                favicon,
                channel,
                duration,
                views,
                published: page.age.or(page.page_age),
            }
        })
        .collect())
}

fn work<K: Ord + Clone, T>(shared: &Shared<K, T>, fetch: &Fetch<K, T>) {
    let Ok(mut state) = shared.state.lock() else {
        return;
    };
    loop {
        let Some((text, due)) = state.wanted.clone() else {
            let Ok(next) = shared.asked.wait(state) else {
                return;
            };
            state = next;
            continue;
        };
        if let Some(wait) = due.checked_duration_since(Instant::now()) {
            let Ok((next, _)) = shared.asked.wait_timeout(state, wait) else {
                return;
            };
            state = next;
            continue;
        }
        drop(state);
        let answer = fetch(&text);
        let Ok(next) = shared.state.lock() else {
            return;
        };
        state = next;
        if state.answers.len() >= KEPT {
            state.answers.clear();
        }
        state.answers.insert(text.clone(), (Instant::now(), answer));
        if !state
            .wanted
            .as_ref()
            .is_some_and(|(wanted, _)| wanted == &text)
        {
            continue;
        }
        state.wanted = None;
        announce(&state);
    }
}

fn announce<K, T>(state: &State<K, T>) {
    if let Some(sender) = &state.sender {
        for lease in &state.leases {
            let _ = sender.send(IntegratorEvent::Invalidate(lease.clone()));
        }
    }
}

impl BraveIntegrator {
    pub fn new(proxy: u16, credential: &Path, directory: Option<PathBuf>) -> Self {
        // Hold the one file before confinement; read and close it on the
        // first request. The credential directory is outside the ruleset.
        let transport = Arc::new(Mutex::new((Some(open_key(credential)), None)));
        let send = move |endpoint: &str, text: &str, submitted: bool| {
            // Create the handle lazily, after confinement, and keep its
            // connection for the next query instead of starting curl again.
            let mut transport = transport.lock().map_err(|_| Unavailable::Failed)?;
            let (credential, clients) = &mut *transport;
            if let Some(file) = credential.take() {
                *clients = Some(file.and_then(|file| {
                    let keys = read_keys(&file)?;
                    Ok((
                        client(proxy, &keys.search)?,
                        keys.suggestions
                            .as_deref()
                            .map(|key| client(proxy, key))
                            .transpose()?,
                    ))
                }));
            }
            let (search, suggestions) = clients
                .as_mut()
                .ok_or(Unavailable::Failed)?
                .as_mut()
                .map_err(|reason| reason.clone())?;
            let connection = if submitted {
                search
            } else {
                suggestions.as_mut().unwrap_or(search)
            };
            fetch(
                &mut connection.curl,
                &search_url(endpoint, text),
                &mut connection.next,
                submitted,
            )
        };
        let suggest = send.clone();
        let pages = Arc::new(Shared::default());
        let art_updates = Arc::clone(&pages);
        let art_queue = std::sync::OnceLock::new();
        Self {
            suggestions: Listing::new(
                Arc::new(move |text| {
                    suggest(ENDPOINT, text, false)?.map_or(Ok(Vec::new()), |body| parse(&body))
                }),
                PAUSE,
            ),
            pages: Listing {
                shared: pages,
                pause: Duration::ZERO,
                fetch: Arc::new(move |query: &WebSearchRequest| {
                    let endpoint = match query.mode {
                        WebSearchMode::Web => WEB_ENDPOINT,
                        WebSearchMode::Videos | WebSearchMode::YouTube => VIDEO_ENDPOINT,
                        WebSearchMode::Images => IMAGE_ENDPOINT,
                    };
                    let text = if query.mode == WebSearchMode::YouTube {
                        format!("site:youtube.com {}", query.text)
                    } else {
                        query.text.clone()
                    };
                    let body = send(endpoint, &text, true)?.ok_or(Unavailable::Failed)?;
                    let mut queued = BTreeSet::new();
                    parse_results(&body, query.mode, |url| {
                        let asset = assets::Asset::for_url(url, directory.as_deref()?)?;
                        let path = asset.path().to_path_buf();
                        if !path.is_file() && queued.insert(path.clone()) {
                            let queue = art_queue.get_or_init(|| {
                                let updates = Arc::clone(&art_updates);
                                assets::start(proxy, move || {
                                    if let Ok(state) = updates.state.lock() {
                                        announce(&state);
                                    }
                                })
                            });
                            let _ = queue.try_send(asset);
                        }
                        Some(path)
                    })
                }),
            },
        }
    }
}

impl<K: Clone + Default + Ord + Send + 'static, T: Clone + Default + Send + 'static> Listing<K, T> {
    fn new(fetch: Arc<Fetch<K, T>>, pause: Duration) -> Self {
        Self {
            shared: Arc::default(),
            fetch,
            pause,
        }
    }

    fn known(&self, text: &K) -> Answer<Option<T>> {
        let mut state = self.shared.state.lock().map_err(|_| Unavailable::Failed)?;
        let held = state
            .answers
            .get(text)
            .filter(|(when, answer)| {
                when.elapsed()
                    < if answer.is_ok() {
                        ANSWER_STANDS
                    } else {
                        FAILURE_STANDS
                    }
            })
            .map(|(_, answer)| answer.clone());
        if let Some(answer) = held {
            state.wanted = None;
            return answer.map(Some);
        }
        if state
            .wanted
            .as_ref()
            .is_some_and(|(wanted, _)| wanted == text)
        {
            return Ok(None);
        }
        state.wanted = Some((text.clone(), Instant::now() + self.pause));
        // No thread until somebody searches: a session that never does pays
        // nothing (§6.2).
        if !state.working {
            state.working = true;
            let shared = Arc::clone(&self.shared);
            let fetch = Arc::clone(&self.fetch);
            std::thread::spawn(move || work(&shared, fetch.as_ref()));
        }
        self.shared.asked.notify_all();
        Ok(None)
    }
}

fn retain_lease<K, T>(shared: &Shared<K, T>, lease: &Lease, grant: bool) {
    if let Ok(mut state) = shared.state.lock() {
        if grant {
            if state.leases.insert(lease.clone())
                && lease.subscription.0 == WEB_SEARCH
                && state.wanted.is_none()
                && !state.answers.is_empty()
                && let Some(sender) = &state.sender
            {
                // A cached answer or a fast error can finish before the
                // first listing has mounted the section that hears about it.
                let _ = sender.send(IntegratorEvent::Invalidate(lease.clone()));
            }
        } else {
            state.leases.remove(lease);
            if state.leases.is_empty() {
                state.wanted = None;
            }
        }
    }
}

impl Integrator for BraveIntegrator {
    fn serves(&self) -> Vec<RequestKind> {
        vec![
            RequestKind("search-suggest".into()),
            RequestKind(WEB_SEARCH.into()),
        ]
    }

    fn invoke(&self, _: &InvocationRequest) -> Result<Outcome, Unavailable> {
        Err(Unavailable::NotApplicable)
    }

    fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        if let Some(request) = request.payload.downcast_ref::<WebSearchRequest>() {
            if !(1..=400).contains(&request.text.chars().count()) {
                return Err(Unavailable::NotApplicable);
            }
            let response = self
                .pages
                .known(request)?
                .map_or(WebSearch::Searching, WebSearch::Found);
            return Ok(SourceResponse {
                payload: Box::new(response),
            });
        }
        let request = request
            .payload
            .downcast_ref::<SuggestRequest>()
            .ok_or(Unavailable::Failed)?;
        let suggestions = if (2..=400).contains(&request.text.chars().count()) {
            self.suggestions.known(&request.text)?.unwrap_or_default()
        } else {
            if let Ok(mut state) = self.suggestions.shared.state.lock() {
                state.wanted = None;
            }
            Vec::new()
        };
        Ok(SourceResponse {
            payload: Box::new(suggestions),
        })
    }

    fn subscriptions(&self) -> Vec<SubscriptionName> {
        vec![
            SubscriptionName(SUBSCRIPTION.to_string()),
            SubscriptionName(WEB_SEARCH.to_string()),
        ]
    }

    fn set_event_sender(&self, sender: Sender<IntegratorEvent>) {
        if let Ok(mut state) = self.suggestions.shared.state.lock() {
            state.sender = Some(sender.clone());
        }
        if let Ok(mut state) = self.pages.shared.state.lock() {
            state.sender = Some(sender);
        }
    }

    fn grant_lease(&self, lease: &Lease) {
        match lease.subscription.0.as_str() {
            WEB_SEARCH => retain_lease(&self.pages.shared, lease, true),
            SUBSCRIPTION => retain_lease(&self.suggestions.shared, lease, true),
            _ => {}
        }
    }

    fn release_lease(&self, lease: &Lease) {
        match lease.subscription.0.as_str() {
            WEB_SEARCH => retain_lease(&self.pages.shared, lease, false),
            SUBSCRIPTION => retain_lease(&self.suggestions.shared, lease, false),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use manifold_vocab::{LeaseElement, SectionId};
    use std::sync::mpsc;

    #[test]
    fn only_the_text_typing_stopped_at_is_sent_and_its_arrival_is_announced() {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let record = Arc::clone(&sent);
        let listing = Listing::new(
            Arc::new(move |text: &String| {
                record.lock().unwrap().push(text.to_string());
                Ok(vec![format!("{text} more")])
            }),
            PAUSE,
        );
        let (sender, events) = mpsc::channel();
        listing.shared.state.lock().unwrap().sender = Some(sender);
        retain_lease(
            &listing.shared,
            &Lease {
                element: LeaseElement::Section(SectionId("s".to_string())),
                subscription: SubscriptionName(SUBSCRIPTION.to_string()),
            },
            true,
        );

        for text in ["r", "ru", "rus"] {
            assert_eq!(listing.known(&text.to_string()), Ok(None), "never waits");
        }
        events.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(
            listing.known(&"rus".to_string()),
            Ok(Some(vec!["rus more".to_string()]))
        );
        assert_eq!(*sent.lock().unwrap(), ["rus"]);
    }

    #[test]
    fn a_failure_is_asked_again_once_it_is_old() {
        let listing = Listing::new(Arc::new(|_: &String| Ok(Vec::<String>::new())), PAUSE);
        let failed = |age: Duration| {
            (
                Instant::now().checked_sub(age).unwrap(),
                Err(Unavailable::Failed),
            )
        };
        {
            let mut state = listing.shared.state.lock().unwrap();
            state
                .answers
                .insert("new".to_string(), failed(Duration::ZERO));
            state
                .answers
                .insert("old".to_string(), failed(FAILURE_STANDS));
        }
        assert_eq!(listing.known(&"new".to_string()), Err(Unavailable::Failed));
        assert_eq!(listing.known(&"old".to_string()), Ok(None), "asked again");
    }

    #[test]
    fn the_response_is_the_text_and_its_suggestions() {
        assert_eq!(
            parse(br#"{"type":"suggest","query":{"original":"a"},"results":[{"query":"ab"},{"query":"ac"}]}"#),
            Ok(vec!["ab".to_string(), "ac".to_string()])
        );
        assert_eq!(parse(b"<html>"), Err(Unavailable::Failed));
    }
}
