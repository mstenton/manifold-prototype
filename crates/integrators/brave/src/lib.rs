//! Search suggestions from Brave (§4, §5.1).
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
use manifold_protocols::{SuggestRequest, search_url};
use manifold_vocab::{
    IntegratorEvent, InvocationRequest, Lease, Outcome, RequestKind, SourceRequest, SourceResponse,
    SubscriptionName, Unavailable,
};

const SUBSCRIPTION: &str = "search-suggestions";
const ENDPOINT: &str = "https://api.search.brave.com/res/v1/suggest/search?q={query}&count=5";
/// How long the text must stand still before it is sent anywhere.
const PAUSE: Duration = Duration::from_millis(150);
const TIME_LIMIT: Duration = Duration::from_secs(2);
const MAX_BODY: usize = 32 * 1024;
/// Answers kept. Typing makes many, the worker outlives every launch, and what
/// was typed is not to be held for longer than it is useful.
const KEPT: usize = 32;
/// How long a failure is believed: the same text asked again after this is
/// tried again, and not told the old failure for as long as the daemon runs.
const FAILURE_STANDS: Duration = Duration::from_secs(30);
const ANSWER_STANDS: Duration = Duration::from_secs(60);

type Answer = Result<Vec<String>, Unavailable>;
type Fetch = dyn Fn(&str) -> Answer + Send + Sync;

#[derive(Default)]
struct State {
    answers: BTreeMap<String, (Instant, Answer)>,
    /// The newest unanswered text. Older ones are abandoned, never queued.
    wanted: Option<(String, Instant)>,
    working: bool,
    leases: BTreeSet<Lease>,
    sender: Option<Sender<IntegratorEvent>>,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    asked: Condvar,
}

pub struct BraveIntegrator {
    shared: Arc<Shared>,
    fetch: Arc<Fetch>,
}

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

fn read_key(file: &File) -> Result<String, Unavailable> {
    let mut key = String::new();
    file.take(1025)
        .read_to_string(&mut key)
        .map_err(|_| Unavailable::Failed)?;
    let trimmed = key.trim();
    if trimmed.is_empty() || key.len() > 1024 || !trimmed.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(Unavailable::Failed);
    }
    Ok(trimmed.to_string())
}

fn client(proxy: u16, key: &str) -> Result<Easy, Unavailable> {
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
    curl.timeout(TIME_LIMIT).map_err(curl_error)?;
    Ok(curl)
}

fn curl_error(error: curl::Error) -> Unavailable {
    if error.is_operation_timedout() {
        Unavailable::TimedOut
    } else {
        Unavailable::Failed
    }
}

fn fetch(curl: &mut Easy, text: &str, retry_at: &mut Option<Instant>) -> Answer {
    if retry_at.is_some_and(|at| Instant::now() < at) {
        return Err(Unavailable::Failed);
    }
    curl.url(&search_url(ENDPOINT, text)).map_err(curl_error)?;
    let mut body = Vec::new();
    let mut retry_after = None;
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
                    && name.eq_ignore_ascii_case("Retry-After")
                {
                    retry_after = value.trim().parse::<u64>().ok();
                }
                true
            })
            .map_err(curl_error)?;
        transfer.perform().map_err(curl_error)?;
    }
    match curl.response_code().map_err(curl_error)? {
        200 => parse(&body),
        429 => {
            let seconds = retry_after.unwrap_or(30).clamp(1, 3600);
            *retry_at = Some(Instant::now() + Duration::from_secs(seconds));
            Err(Unavailable::Failed)
        }
        _ => Err(Unavailable::Failed),
    }
}

/// What crosses to the worker (§4.2).
pub fn codecs() -> Vec<manifold_integrator_sandbox::Codec> {
    vec![manifold_integrator_sandbox::Codec::new::<
        SuggestRequest,
        Vec<String>,
    >("search-suggest")]
}

/// The one host the worker may reach, through the proxy the host runs for it.
pub fn allowed() -> Vec<manifold_integrator_sandbox::Allowed> {
    vec![manifold_integrator_sandbox::Allowed {
        host: "api.search.brave.com",
        port: 443,
    }]
}

/// The TLS trust store and the proxy (§15).
pub fn manifest(proxy: u16) -> manifold_integrator_sandbox::Manifest {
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
        ..Default::default()
    }
}

fn parse(body: &[u8]) -> Answer {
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

fn work(shared: &Shared, fetch: &Fetch) {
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
        if let Some(sender) = &state.sender {
            for lease in &state.leases {
                // A closed channel means the session is over.
                let _ = sender.send(IntegratorEvent::Invalidate(lease.clone()));
            }
        }
    }
}

impl BraveIntegrator {
    pub fn new(proxy: u16, credential: &Path) -> Self {
        // Hold the one file before confinement; read and close it on the
        // first request. The credential directory is outside the ruleset.
        let transport = Mutex::new((Some(open_key(credential)), None, None));
        Self::with(Arc::new(move |text| {
            // Create the handle lazily, after confinement, and keep its
            // connection for the next query instead of starting curl again.
            let mut transport = transport.lock().map_err(|_| Unavailable::Failed)?;
            let (credential, curl, retry_at) = &mut *transport;
            if let Some(file) = credential.take() {
                *curl = Some(file.and_then(|file| client(proxy, &read_key(&file)?)));
            }
            let curl = curl
                .as_mut()
                .ok_or(Unavailable::Failed)?
                .as_mut()
                .map_err(|reason| reason.clone())?;
            fetch(curl, text, retry_at)
        }))
    }

    fn with(fetch: Arc<Fetch>) -> Self {
        Self {
            shared: Arc::default(),
            fetch,
        }
    }

    fn known(&self, text: &str) -> Answer {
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
            return answer;
        }
        if state
            .wanted
            .as_ref()
            .is_some_and(|(wanted, _)| wanted == text)
        {
            return Ok(Vec::new());
        }
        state.wanted = Some((text.to_string(), Instant::now() + PAUSE));
        // No thread until somebody searches: a session that never does pays
        // nothing (§6.2).
        if !state.working {
            state.working = true;
            let shared = Arc::clone(&self.shared);
            let fetch = Arc::clone(&self.fetch);
            std::thread::spawn(move || work(&shared, fetch.as_ref()));
        }
        self.shared.asked.notify_all();
        Ok(Vec::new())
    }
}

impl Integrator for BraveIntegrator {
    fn serves(&self) -> Vec<RequestKind> {
        vec![RequestKind("search-suggest".into())]
    }

    fn invoke(&self, _: &InvocationRequest) -> Result<Outcome, Unavailable> {
        Err(Unavailable::NotApplicable)
    }

    fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        let request = request
            .payload
            .downcast_ref::<SuggestRequest>()
            .ok_or(Unavailable::Failed)?;
        let suggestions = if (2..=400).contains(&request.text.chars().count()) {
            self.known(&request.text)?
        } else {
            if let Ok(mut state) = self.shared.state.lock() {
                state.wanted = None;
            }
            Vec::new()
        };
        Ok(SourceResponse {
            payload: Box::new(suggestions),
        })
    }

    fn subscriptions(&self) -> Vec<SubscriptionName> {
        vec![SubscriptionName(SUBSCRIPTION.to_string())]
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
            if state.leases.is_empty() {
                state.wanted = None;
            }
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
        let integrator = BraveIntegrator::with(Arc::new(move |text: &str| {
            record.lock().unwrap().push(text.to_string());
            Ok(vec![format!("{text} more")])
        }));
        let (sender, events) = mpsc::channel();
        integrator.set_event_sender(sender);
        integrator.grant_lease(&Lease {
            element: LeaseElement::Section(SectionId("s".to_string())),
            subscription: SubscriptionName(SUBSCRIPTION.to_string()),
        });

        for text in ["r", "ru", "rus"] {
            assert_eq!(integrator.known(text), Ok(Vec::new()), "never waits");
        }
        events.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(integrator.known("rus"), Ok(vec!["rus more".to_string()]));
        assert_eq!(*sent.lock().unwrap(), ["rus"]);
    }

    #[test]
    fn a_failure_is_asked_again_once_it_is_old() {
        let integrator = BraveIntegrator::with(Arc::new(|_: &str| Ok(Vec::new())));
        let failed = |age: Duration| {
            (
                Instant::now().checked_sub(age).unwrap(),
                Err(Unavailable::Failed),
            )
        };
        {
            let mut state = integrator.shared.state.lock().unwrap();
            state
                .answers
                .insert("new".to_string(), failed(Duration::ZERO));
            state
                .answers
                .insert("old".to_string(), failed(FAILURE_STANDS));
        }
        assert_eq!(integrator.known("new"), Err(Unavailable::Failed));
        assert_eq!(integrator.known("old"), Ok(Vec::new()), "asked again");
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
