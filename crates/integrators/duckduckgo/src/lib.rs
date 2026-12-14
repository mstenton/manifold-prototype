//! Search suggestions from DuckDuckGo (§4, §5.1). The endpoint is unofficial,
//! so it can change without notice.
//!
//! A Provider is asked on the keystroke path, so nothing here waits (§1.2): a
//! question is answered from what has already arrived, the asking happens on a
//! worker once typing pauses, and an event says to look again (§7.1).

use std::{
    collections::{BTreeMap, BTreeSet},
    io::{ErrorKind, Write},
    process::Stdio,
    sync::{Arc, Condvar, Mutex, mpsc::Sender},
    time::{Duration, Instant},
};

use manifold_integrator::Integrator;
use manifold_protocols::SuggestRequest;
use manifold_vocab::{
    IntegratorEvent, InvocationRequest, Lease, Outcome, RequestKind, SourceRequest, SourceResponse,
    SubscriptionName, Unavailable,
};

const SUBSCRIPTION: &str = "search-suggestions";
/// How long the text must stand still before it is sent anywhere.
const PAUSE: Duration = Duration::from_millis(150);
const TIME_LIMIT_SECONDS: &str = "2";
/// Answers kept. Typing makes many, the worker outlives every launch, and what
/// was typed is not to be held for longer than it is useful.
const KEPT: usize = 32;
/// How long a failure is believed: the same text asked again after this is
/// tried again, and not told the old failure for as long as the daemon runs.
const FAILURE_STANDS: Duration = Duration::from_secs(30);

type Answer = Result<Vec<String>, Unavailable>;
type Fetch = dyn Fn(&str) -> Answer + Send + Sync;

#[derive(Default)]
struct State {
    answers: BTreeMap<String, (Instant, Answer)>,
    /// The newest unanswered text. Older ones are abandoned, never queued.
    wanted: Option<String>,
    working: bool,
    leases: BTreeSet<Lease>,
    sender: Option<Sender<IntegratorEvent>>,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    asked: Condvar,
}

pub struct DuckDuckGoIntegrator {
    shared: Arc<Shared>,
    fetch: Arc<Fetch>,
}

impl Default for DuckDuckGoIntegrator {
    fn default() -> Self {
        Self::with(Arc::new(fetch))
    }
}

/// The text goes in on standard input, not the argument list other users can
/// read.
fn fetch(text: &str) -> Answer {
    let mut child = manifold_integrator::environment::command("curl")
        .args(["-q", "--silent", "--fail", "--max-time", TIME_LIMIT_SECONDS])
        .args(proxy_argument())
        .args(["--get", "--data", "type=list", "--data-urlencode", "q@-"])
        .arg("https://duckduckgo.com/ac/")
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
        .write_all(text.as_bytes())
        .map_err(|_| Unavailable::Failed)?;
    let output = child.wait_with_output().map_err(|_| Unavailable::Failed)?;
    match output.status.code() {
        Some(0) => parse(&output.stdout),
        // curl's code for running out of time.
        Some(28) => Err(Unavailable::TimedOut),
        _ => Err(Unavailable::Failed),
    }
}

/// `--proxy <address>` for `curl` started in the worker, which has no way out but
/// the proxy the host gave it. Without one (run in a test, in this process) it
/// adds nothing.
fn proxy_argument() -> Vec<String> {
    manifold_integrator_sandbox::proxy_port()
        .map(|port| vec!["--proxy".to_string(), format!("http://127.0.0.1:{port}")])
        .unwrap_or_default()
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
        host: "duckduckgo.com",
        port: 443,
    }]
}

/// What the worker may touch (§15): the system's programs to read and run, no
/// place to write, and its proxy. `None` without a proxy: a worker with no way to
/// reach its site is not started.
pub fn manifest() -> Option<manifold_integrator_sandbox::Manifest> {
    Some(manifold_integrator_sandbox::Manifest {
        read: [
            "/usr", "/bin", "/sbin", "/lib", "/lib64", "/etc", "/proc", "/dev",
        ]
        .map(std::path::PathBuf::from)
        .to_vec(),
        write: vec![std::path::PathBuf::from("/dev/null")],
        connect: vec![manifold_integrator_sandbox::proxy_port()?],
        sockets: Vec::new(),
    })
}

/// `["the text", ["one suggestion", "another"]]`
fn parse(body: &[u8]) -> Answer {
    serde_json::from_slice::<(String, Vec<String>)>(body)
        .map(|(_, suggestions)| suggestions)
        .map_err(|_| Unavailable::Failed)
}

fn work(shared: &Shared, fetch: &Fetch) {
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
        let answer = fetch(&text);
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
        if let Some(sender) = &state.sender {
            for lease in &state.leases {
                // A closed channel means the session is over.
                let _ = sender.send(IntegratorEvent::Invalidate(lease.clone()));
            }
        }
    }
}

impl DuckDuckGoIntegrator {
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
            .filter(|(when, answer)| answer.is_ok() || when.elapsed() < FAILURE_STANDS)
            .map(|(_, answer)| answer.clone());
        if let Some(answer) = held {
            state.wanted = None;
            return answer;
        }
        state.wanted = Some(text.to_string());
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

impl Integrator for DuckDuckGoIntegrator {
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
        Ok(SourceResponse {
            payload: Box::new(self.known(&request.text)?),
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
        let integrator = DuckDuckGoIntegrator::with(Arc::new(move |text: &str| {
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
        let integrator = DuckDuckGoIntegrator::with(Arc::new(|_: &str| Ok(Vec::new())));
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
            parse(br#"["a",["ab","ac"]]"#),
            Ok(vec!["ab".to_string(), "ac".to_string()])
        );
        assert_eq!(parse(b"<html>"), Err(Unavailable::Failed));
    }
}
