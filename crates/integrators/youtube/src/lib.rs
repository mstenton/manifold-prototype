//! YouTube results and their pictures, through `yt-dlp` and `curl` (§4, §5.1).
//! Neither is an official interface, so either can change without notice.
//!
//! A search takes seconds, and a Provider is asked on the keystroke path, so
//! nothing here waits (§1.2): a question is answered from what has arrived, the
//! asking happens on a worker once typing has paused, and an event says to look
//! again (§7.1). What is still coming is said in the answer (`Searching`), and
//! is never the same as nothing found (§5.10).

use std::{
    collections::{BTreeMap, BTreeSet},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc::Sender,
    },
    time::{Duration, Instant},
};

use manifold_integrator::Integrator;
use manifold_protocols::{
    Video, VideoSearch, VideoSearchRequest, VideoThumbnail, VideoThumbnailRequest,
};
use manifold_vocab::{
    IntegratorEvent, InvocationRequest, Lease, Outcome, RequestKind, SourceRequest, SourceResponse,
    SubscriptionName, Unavailable,
};

pub const SEARCH_SUBSCRIPTION: &str = "video-search";
pub const THUMBNAIL_SUBSCRIPTION: &str = "video-thumbnail";

/// How long the text must stand still before it is sent anywhere. Longer than a
/// suggestion's: a search costs seconds and is sent to a site, so it is for text
/// that has stopped changing and not for each letter on the way.
const PAUSE: Duration = Duration::from_millis(250);
/// How many results to ask for. More cost more time.
const RESULTS: usize = 8;
/// How long `yt-dlp` has before it is stopped.
const SEARCH_LIMIT: Duration = Duration::from_secs(12);
const PICTURE_LIMIT_SECONDS: &str = "4";
/// Searches kept. A session of typing makes many, and each holds its results.
const KEPT: usize = 32;
/// How long a failed search is believed: the same text asked again after this
/// is tried again, and not told the old failure for the rest of the session.
const FAILURE_STANDS: Duration = Duration::from_secs(30);

pub type Answer = Result<Vec<Video>, Unavailable>;
pub type Search = dyn Fn(&str) -> Answer + Send + Sync;
/// Fetches an address to a file; whether it did.
pub type Download = dyn Fn(&str, &Path) -> bool + Send + Sync;

#[derive(Default)]
struct State {
    answers: BTreeMap<String, (Instant, Answer)>,
    /// The newest unanswered text. Older ones are abandoned, never queued.
    wanted: Option<String>,
    working: bool,
    /// Pictures being fetched, by video, so one is never fetched twice at once.
    fetching: BTreeSet<String>,
    leases: BTreeSet<Lease>,
    sender: Option<Sender<IntegratorEvent>>,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    asked: Condvar,
}

pub struct YoutubeIntegrator {
    shared: Arc<Shared>,
    search: Arc<Search>,
    fetcher: Arc<Fetcher>,
}

/// Fetches pictures into a directory, each once at a time, and says when one
/// lands. The search worker and the open panel both ask it.
struct Fetcher {
    shared: Arc<Shared>,
    download: Arc<Download>,
    directory: PathBuf,
}

impl Fetcher {
    /// Where a video's picture is, or will be.
    fn path(&self, id: &str) -> PathBuf {
        self.directory.join(format!("{id}.jpg"))
    }

    /// Starts fetching a picture unless it is there or already coming. It
    /// returns at once; the landing is announced to the cards that declared it
    /// and to a panel that is waiting for it (§6.2).
    fn start(&self, id: &str, url: &str) {
        if self.path(id).is_file() {
            return;
        }
        let Ok(mut state) = self.shared.state.lock() else {
            return;
        };
        if !state.fetching.insert(id.to_string()) {
            return;
        }
        drop(state);
        let shared = Arc::clone(&self.shared);
        let download = Arc::clone(&self.download);
        let directory = self.directory.clone();
        let (id, url) = (id.to_string(), url.to_string());
        std::thread::spawn(move || {
            let landed = fetch(download.as_ref(), &directory, &id, &url).is_some();
            if let Ok(mut state) = shared.state.lock() {
                state.fetching.remove(&id);
                if landed {
                    announce(&state, SEARCH_SUBSCRIPTION);
                    announce(&state, THUMBNAIL_SUBSCRIPTION);
                }
            }
        });
    }
}

impl Default for YoutubeIntegrator {
    fn default() -> Self {
        Self::with(Arc::new(search), Arc::new(download), picture_directory())
    }
}

/// Where pictures are kept: runtime files, gone with the session.
pub fn picture_directory() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("manifold/youtube")
}

/// What the site says to a search. The results page answers in about a
/// second, with everything a card shows; `yt-dlp` takes two. So the page is
/// asked first, and `yt-dlp` only if the page could not be read or had nothing
/// in it, which is what a change to the page looks like from here.
fn search(text: &str) -> Answer {
    match page(text) {
        Some(found) if !found.is_empty() => Ok(found),
        _ => ytdlp(text),
    }
}

/// The search goes in on standard input, not the argument list other users can
/// read. A line of that form is how `yt-dlp` is told to search.
fn ytdlp(text: &str) -> Answer {
    let proxy = proxy_argument();
    let line = format!("ytsearch{RESULTS}:{}\n", text.replace(['\n', '\r'], " "));
    let mut child = manifold_integrator::environment::command("yt-dlp")
        .args([
            "--flat-playlist",
            "--no-warnings",
            "--no-cache-dir",
            "-J",
            "-a",
            "-",
        ])
        .args(&proxy)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| match error.kind() {
            ErrorKind::NotFound => Unavailable::NotInstalled,
            _ => Unavailable::Failed,
        })?;
    child
        .stdin
        .take()
        .ok_or(Unavailable::Failed)?
        .write_all(line.as_bytes())
        .map_err(|_| Unavailable::Failed)?;
    // Read as it arrives: a full pipe would stop the child, and the wait below
    // would then be for something that cannot finish.
    let mut out = child.stdout.take().ok_or(Unavailable::Failed)?;
    let reader = std::thread::spawn(move || {
        let mut body = Vec::new();
        let _ = out.read_to_end(&mut body);
        body
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < SEARCH_LIMIT => {
                std::thread::sleep(Duration::from_millis(40));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader.join();
                return Err(Unavailable::TimedOut);
            }
        }
    };
    let body = reader.join().map_err(|_| Unavailable::Failed)?;
    if status.success() {
        parse(&body)
    } else {
        Err(Unavailable::Failed)
    }
}

/// A video's id as the site writes it: letters, digits, `-` and `_`. It is
/// joined into an address and a file name, so nothing else is let through.
fn plain_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 32
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

/// What `yt-dlp -J` says of a flat search: `{"entries": [{id, title, channel,
/// duration, view_count, thumbnails: [{url}]}]}`.
fn parse(body: &[u8]) -> Answer {
    let found: serde_json::Value = serde_json::from_slice(body).map_err(|_| Unavailable::Failed)?;
    let entries = found
        .get("entries")
        .and_then(serde_json::Value::as_array)
        .ok_or(Unavailable::Failed)?;
    Ok(entries
        .iter()
        .filter_map(|entry| {
            let id = entry.get("id")?.as_str()?;
            let title = entry.get("title")?.as_str()?;
            if !plain_id(id) || title.is_empty() {
                return None;
            }
            let text = |key: &str| {
                entry
                    .get(key)
                    .and_then(serde_json::Value::as_str)
                    .filter(|text| !text.is_empty())
                    .map(str::to_string)
            };
            Some(Video {
                id: id.to_string(),
                title: title.to_string(),
                channel: text("channel").or_else(|| text("uploader")),
                seconds: entry
                    .get("duration")
                    .and_then(serde_json::Value::as_f64)
                    .filter(|seconds| *seconds >= 0.0)
                    .map(|seconds| seconds as u64),
                views: entry.get("view_count").and_then(serde_json::Value::as_u64),
                url: format!("https://www.youtube.com/watch?v={id}"),
                // The last is the largest, which a panel can use and a list
                // can scale down.
                picture: None,
                published: None,
                thumbnail: entry
                    .get("thumbnails")
                    .and_then(serde_json::Value::as_array)
                    .and_then(|all| all.iter().rev().find_map(|one| one.get("url")?.as_str()))
                    .map(str::to_string),
            })
        })
        .collect())
}

/// The results page for `text`, read for its videos. It is a page for people
/// with the data inside it, so it can change without notice; a page that
/// cannot be read is `None`, and the caller has another way.
fn page(text: &str) -> Option<Vec<Video>> {
    let mut child = manifold_integrator::environment::command("curl")
        .args(["-q", "--silent", "--fail", "--max-time", "8"])
        .args(proxy_argument())
        .args(["-A", "Mozilla/5.0", "-H", "Accept-Language: en"])
        // The text is read from standard input, off the argument list.
        .args(["--get", "--data-urlencode", "search_query@-"])
        .arg("https://www.youtube.com/results")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let _ = child
        .stdin
        .take()?
        .write_all(text.replace(['\n', '\r'], " ").as_bytes());
    let out = child
        .wait_with_output()
        .ok()
        .filter(|out| out.status.success())?;
    parse_page(&out.stdout)
}

/// The text of a field the page writes either as `simpleText` or as runs.
fn said(field: Option<&serde_json::Value>) -> Option<String> {
    let field = field?;
    let text = field
        .get("simpleText")
        .and_then(|text| text.as_str())
        .map(str::to_string)
        .or_else(|| {
            field.get("runs")?.as_array().map(|runs| {
                runs.iter()
                    .filter_map(|run| run.get("text")?.as_str())
                    .collect()
            })
        })?;
    (!text.is_empty()).then_some(text)
}

/// `13:59:10` as seconds. A live stream has no length and so no text.
fn seconds_of(length: &str) -> Option<u64> {
    length.split(':').try_fold(0_u64, |total, part| {
        total.checked_mul(60)?.checked_add(part.parse().ok()?)
    })
}

/// `1,368,359 views` as a count; "No views" and a live stream's "watching" are
/// not one.
fn count_of(said: &str) -> Option<u64> {
    let (number, rest) = said.split_once(' ')?;
    matches!(rest, "view" | "views")
        .then(|| number.replace(',', "").parse().ok())
        .flatten()
}

/// The videos in the results page's data, in the order they are listed. An
/// advertisement or a channel is not one, and a page without the data is not a
/// page of no videos: it is `None`.
fn parse_page(page: &[u8]) -> Option<Vec<Video>> {
    const START: &[u8] = b"var ytInitialData = ";
    let from = page
        .windows(START.len())
        .position(|window| window == START)?
        + START.len();
    // One value, so whatever follows it on the line is not read.
    let data: serde_json::Value = serde_json::Deserializer::from_slice(&page[from..])
        .into_iter()
        .next()?
        .ok()?;
    let mut renderers = Vec::new();
    collect(&data, &mut renderers);
    Some(
        renderers
            .into_iter()
            .filter_map(|renderer| {
                let id = renderer.get("videoId")?.as_str()?;
                let title = said(renderer.get("title"))?;
                if !plain_id(id) {
                    return None;
                }
                Some(Video {
                    id: id.to_string(),
                    title,
                    channel: said(renderer.get("ownerText"))
                        .or_else(|| said(renderer.get("longBylineText"))),
                    seconds: said(renderer.get("lengthText")).and_then(|said| seconds_of(&said)),
                    views: said(renderer.get("viewCountText")).and_then(|said| count_of(&said)),
                    published: said(renderer.get("publishedTimeText")),
                    url: format!("https://www.youtube.com/watch?v={id}"),
                    // The 16:9 one: the others have bars, or cost more to
                    // fetch for a picture this size.
                    thumbnail: Some(format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg")),
                    picture: None,
                })
            })
            .take(RESULTS)
            .collect(),
    )
}

/// Every `videoRenderer` under `value`, in document order.
fn collect<'a>(value: &'a serde_json::Value, found: &mut Vec<&'a serde_json::Value>) {
    match value {
        serde_json::Value::Object(object) => {
            if let Some(renderer) = object.get("videoRenderer") {
                found.push(renderer);
            }
            object.values().for_each(|inner| collect(inner, found));
        }
        serde_json::Value::Array(all) => all.iter().for_each(|inner| collect(inner, found)),
        _ => {}
    }
}

/// The site's image hosts: the only ones the worker may reach besides the site.
const PICTURE_HOSTS: [&str; 10] = [
    "i.ytimg.com",
    "i1.ytimg.com",
    "i2.ytimg.com",
    "i3.ytimg.com",
    "i4.ytimg.com",
    "i5.ytimg.com",
    "i6.ytimg.com",
    "i7.ytimg.com",
    "i8.ytimg.com",
    "i9.ytimg.com",
];

/// An address this will fetch a picture from: https, and a host that is the
/// site's own image host and nothing that merely contains it. The address came
/// out of a program's output, and it goes to `curl`.
fn picture_address(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    PICTURE_HOSTS.contains(&host)
        && !host.contains(['@', ':', '\\'])
        && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// The picture as a file in `directory`: already there, or fetched now.
fn fetch(download: &Download, directory: &Path, id: &str, url: &str) -> Option<PathBuf> {
    static PARTS: AtomicU64 = AtomicU64::new(0);
    let path = directory.join(format!("{id}.jpg"));
    if path.is_file() {
        return Some(path);
    }
    std::fs::create_dir_all(directory).ok()?;
    // Written aside and then renamed, so a half-written file is never taken for
    // a picture, and two fetches of one picture never write the same file.
    let part = directory.join(format!(
        "{id}.{}.part",
        PARTS.fetch_add(1, Ordering::Relaxed)
    ));
    let done = download(url, &part) && std::fs::rename(&part, &path).is_ok();
    if !done {
        let _ = std::fs::remove_file(&part);
    }
    done.then_some(path)
}

fn download(url: &str, to: &Path) -> bool {
    manifold_integrator::environment::command("curl")
        .args([
            "-q",
            "--silent",
            "--fail",
            "--max-time",
            PICTURE_LIMIT_SECONDS,
        ])
        .args(proxy_argument())
        .arg("--output")
        .arg(to)
        .arg("--")
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// Tells each lease on `subscription` to look again.
fn announce(state: &State, subscription: &str) {
    if let Some(sender) = &state.sender {
        for lease in state
            .leases
            .iter()
            .filter(|lease| lease.subscription.0 == subscription)
        {
            // A closed channel means the session is over.
            let _ = sender.send(IntegratorEvent::Invalidate(lease.clone()));
        }
    }
}

fn work(fetcher: &Fetcher, search: &Search) {
    let shared = &fetcher.shared;
    let Ok(mut state) = shared.state.lock() else {
        return;
    };
    loop {
        let Some(text) = state.wanted.clone() else {
            let Ok(next) = shared.asked.wait(state) else {
                return;
            };
            state = next;
            continue;
        };
        // Newer text restarts the pause.
        let Ok((next, pause)) = shared.asked.wait_timeout(state, PAUSE) else {
            return;
        };
        state = next;
        if !pause.timed_out() || state.wanted.as_ref() != Some(&text) {
            continue;
        }
        drop(state);
        // Each card is told where its picture will be, so it is the shape it
        // will stay (§10.5), and the answer is said without waiting for them.
        let answer = search(&text).map(|mut videos| {
            for video in &mut videos {
                video.picture = video
                    .thumbnail
                    .as_deref()
                    .filter(|url| picture_address(url))
                    .map(|_| fetcher.path(&video.id));
            }
            videos
        });
        let coming: Vec<(String, String)> = answer
            .iter()
            .flatten()
            .filter(|video| video.picture.is_some())
            .filter_map(|video| Some((video.id.clone(), video.thumbnail.clone()?)))
            .collect();
        let Ok(next) = shared.state.lock() else {
            return;
        };
        state = next;
        if state.answers.len() >= KEPT {
            state.answers.clear();
        }
        state.answers.insert(text.clone(), (Instant::now(), answer));
        if state.wanted.as_ref() == Some(&text) {
            state.wanted = None;
        }
        announce(&state, SEARCH_SUBSCRIPTION);
        drop(state);
        // All at once, after the cards are up. Each one that lands says so.
        for (id, url) in &coming {
            fetcher.start(id, url);
        }
        let Ok(next) = shared.state.lock() else {
            return;
        };
        state = next;
    }
}

impl YoutubeIntegrator {
    /// An Integrator that searches and fetches with what it is given, so that
    /// the rest can be tested without a network.
    pub fn with(search: Arc<Search>, download: Arc<Download>, pictures: PathBuf) -> Self {
        let shared = Arc::<Shared>::default();
        Self {
            shared: Arc::clone(&shared),
            search,
            fetcher: Arc::new(Fetcher {
                shared,
                download,
                directory: pictures,
            }),
        }
    }

    /// What is known of the search for `text`, and, if nothing, a note to ask.
    fn known(&self, text: &str) -> Result<VideoSearch, Unavailable> {
        let mut state = self.shared.state.lock().map_err(|_| Unavailable::Failed)?;
        let held = state
            .answers
            .get(text)
            .filter(|(when, answer)| answer.is_ok() || when.elapsed() < FAILURE_STANDS)
            .map(|(_, answer)| answer.clone());
        if let Some(answer) = held {
            state.wanted = None;
            return answer.map(VideoSearch::Found);
        }
        state.answers.remove(text);
        state.wanted = Some(text.to_string());
        // No thread until somebody searches: a session that never does pays
        // nothing (§6.2).
        if !state.working {
            state.working = true;
            let fetcher = Arc::clone(&self.fetcher);
            let search = Arc::clone(&self.search);
            std::thread::spawn(move || work(&fetcher, search.as_ref()));
        }
        self.shared.asked.notify_all();
        Ok(VideoSearch::Searching)
    }

    /// The picture as a file if it is already there. If not, it is fetched, and
    /// this says it ran out of time: the panel waits for the lease to be told
    /// (§6.2), and reopening finds the file.
    fn picture(&self, request: &VideoThumbnailRequest) -> Result<VideoThumbnail, Unavailable> {
        if !plain_id(&request.id) || !picture_address(&request.url) {
            return Err(Unavailable::NotApplicable);
        }
        let path = self.fetcher.path(&request.id);
        if path.is_file() {
            return Ok(VideoThumbnail { path });
        }
        self.fetcher.start(&request.id, &request.url);
        Err(Unavailable::TimedOut)
    }
}

impl Integrator for YoutubeIntegrator {
    fn serves(&self) -> Vec<RequestKind> {
        vec![
            RequestKind("video-search".into()),
            RequestKind("video-thumbnail".into()),
        ]
    }

    fn invoke(&self, _: &InvocationRequest) -> Result<Outcome, Unavailable> {
        Err(Unavailable::NotApplicable)
    }

    fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        if let Some(request) = request.payload.downcast_ref::<VideoSearchRequest>() {
            return Ok(SourceResponse {
                payload: Box::new(self.known(&request.text)?),
            });
        }
        if let Some(request) = request.payload.downcast_ref::<VideoThumbnailRequest>() {
            return Ok(SourceResponse {
                payload: Box::new(self.picture(request)?),
            });
        }
        Err(Unavailable::Failed)
    }

    fn subscriptions(&self) -> Vec<SubscriptionName> {
        [SEARCH_SUBSCRIPTION, THUMBNAIL_SUBSCRIPTION]
            .map(|name| SubscriptionName(name.to_string()))
            .to_vec()
    }

    fn set_event_sender(&self, sender: Sender<IntegratorEvent>) {
        if let Ok(mut state) = self.shared.state.lock() {
            state.sender = Some(sender);
        }
    }

    fn grant_lease(&self, lease: &Lease) {
        if let Ok(mut state) = self.shared.state.lock() {
            state.leases.insert(lease.clone());
        }
    }

    fn release_lease(&self, lease: &Lease) {
        if let Ok(mut state) = self.shared.state.lock() {
            state.leases.remove(lease);
        }
    }
}

/// `--proxy <address>` for a program started in the worker, which has no way out
/// but the proxy the host gave it (`manifold_integrator_sandbox::proxy_port`).
/// Without one (the Integrator run in a test, in this process) it adds nothing.
fn proxy_argument() -> Vec<String> {
    manifold_integrator_sandbox::proxy_port()
        .map(|port| vec!["--proxy".to_string(), format!("http://127.0.0.1:{port}")])
        .unwrap_or_default()
}

/// What crosses to the worker (§4.2): the two kinds this Integrator serves.
pub fn codecs() -> Vec<manifold_integrator_sandbox::Codec> {
    use manifold_integrator_sandbox::Codec;
    vec![
        Codec::new::<VideoSearchRequest, VideoSearch>("video-search"),
        Codec::new::<VideoThumbnailRequest, VideoThumbnail>("video-thumbnail"),
    ]
}

/// Where the worker may connect to, and nowhere else (§15): the site, and its
/// image hosts. Reached through the proxy the host runs for it, which holds this
/// list; the worker itself may connect to that one port and make no UDP socket.
pub fn allowed() -> Vec<manifold_integrator_sandbox::Allowed> {
    use manifold_integrator_sandbox::Allowed;
    std::iter::once("www.youtube.com")
        .chain(PICTURE_HOSTS)
        .map(|host| Allowed { host, port: 443 })
        .collect()
}

/// Everything the worker may touch (§15). It runs `yt-dlp` and `curl`, so it may
/// read and run what the system provides, write only where pictures are kept,
/// and connect only to its proxy. Not the home directory, not the runtime
/// directory beyond its own, not any other port. `None` if the host did not give
/// it a proxy: a worker with no way to reach its sites is not started.
pub fn manifest() -> Option<manifold_integrator_sandbox::Manifest> {
    let list = |paths: &[&str]| paths.iter().map(PathBuf::from).collect();
    Some(manifold_integrator_sandbox::Manifest {
        read: list(&[
            "/usr", "/bin", "/sbin", "/lib", "/lib64", "/etc", "/proc", "/dev",
        ]),
        write: vec![picture_directory(), PathBuf::from("/dev/null")],
        connect: vec![manifold_integrator_sandbox::proxy_port()?],
        sockets: Vec::new(),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests;
