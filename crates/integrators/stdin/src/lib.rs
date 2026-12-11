//! Lines arriving on the process's own standard input (§7.2). It is an
//! Integrator because it is the one role that may run on its own thread and
//! originate events (§5.7): lines keep arriving after the first frame, and
//! each batch wakes the listing through the lease it holds (§7.1).
//!
//! The descriptor is the process's own, not another program's, so this holds no
//! connection (§5.1), the same standing as the stdout Integrator.

use std::{
    collections::BTreeSet,
    io::{BufRead, BufReader, Read},
    sync::{Arc, Condvar, Mutex, mpsc::Sender},
    thread,
    time::{Duration, Instant},
};

use manifold_integrator::Integrator;
use manifold_protocols::{
    STDIN_LINES_REQUEST, STDIN_LINES_SUBSCRIPTION, StdinLines, StdinLinesRequest,
};
use manifold_vocab::{
    IntegratorEvent, InvocationRequest, Lease, Outcome, RequestKind, SourceRequest, SourceResponse,
    SubscriptionName, Unavailable,
};

/// How long a burst of lines is allowed to gather before the listing is told.
/// Core holds its own floor on re-runs (§7.1); this keeps the channel from
/// carrying one event per line of a large input.
const GATHER: Duration = Duration::from_millis(30);

#[derive(Default)]
struct State {
    lines: Vec<String>,
    /// The end of input, or a read that failed: nothing more will arrive.
    ended: bool,
    /// Lines the Provider has been given. Lines past this are news.
    served: usize,
    /// Something arrived since the listing was last told.
    unannounced: bool,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    leases: Mutex<BTreeSet<Lease>>,
    sender: Mutex<Option<Sender<IntegratorEvent>>>,
}

pub struct StdinIntegrator {
    shared: Arc<Shared>,
}

impl StdinIntegrator {
    /// Reads the process's standard input on a thread of its own.
    pub fn from_stdin() -> Self {
        Self::from_reader(std::io::stdin())
    }

    pub fn from_reader(reader: impl Read + Send + 'static) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(State::default()),
            changed: Condvar::new(),
            leases: Mutex::new(BTreeSet::new()),
            sender: Mutex::new(None),
        });
        let reading = Arc::clone(&shared);
        thread::spawn(move || read(reader, &reading));
        let announcing = Arc::clone(&shared);
        thread::spawn(move || announce(&announcing));
        Self { shared }
    }

    /// Waits for the input to end, but no longer than `grace`. A pipe from a
    /// fast producer, or a file, ends in well under a frame, so the first
    /// listing is whole and nothing flashes in afterwards; a slow producer
    /// costs the first frame only `grace` and the rest arrives live (§1.2,
    /// §7.1). Returns whether the input had ended.
    pub fn wait_for_end(&self, grace: Duration) -> bool {
        let deadline = Instant::now() + grace;
        let mut state = self.shared.state.lock().unwrap();
        while !state.ended {
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            state = self.shared.changed.wait_timeout(state, left).unwrap().0;
        }
        state.ended
    }
}

fn read(reader: impl Read, shared: &Shared) {
    for line in BufReader::new(reader).lines() {
        // A line that is not text ends the input as an error would: what was
        // read stays, and nothing more is claimed.
        let Ok(line) = line else { break };
        let mut state = shared.state.lock().unwrap();
        state.lines.push(line);
        state.unannounced = true;
        shared.changed.notify_all();
    }
    let mut state = shared.state.lock().unwrap();
    state.ended = true;
    state.unannounced = true;
    shared.changed.notify_all();
}

/// Tells every held lease that there is more, once per burst.
fn announce(shared: &Shared) {
    loop {
        let ended = {
            let mut state = shared.state.lock().unwrap();
            while !state.unannounced {
                state = shared.changed.wait(state).unwrap();
            }
            state.unannounced = false;
            state.ended
        };
        invalidate(shared);
        if ended {
            return;
        }
        thread::sleep(GATHER);
    }
}

fn invalidate(shared: &Shared) {
    let Some(sender) = shared.sender.lock().unwrap().clone() else {
        return;
    };
    for lease in shared.leases.lock().unwrap().iter() {
        let _ = sender.send(IntegratorEvent::Invalidate(lease.clone()));
    }
}

impl Integrator for StdinIntegrator {
    fn serves(&self) -> Vec<RequestKind> {
        vec![RequestKind(STDIN_LINES_REQUEST.into())]
    }

    fn invoke(&self, _: &InvocationRequest) -> Result<Outcome, Unavailable> {
        Err(Unavailable::NotApplicable)
    }

    fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        let request = request
            .payload
            .downcast_ref::<StdinLinesRequest>()
            .ok_or(Unavailable::Failed)?;
        let mut state = self.shared.state.lock().unwrap();
        let lines = state.lines.get(request.from..).unwrap_or_default().to_vec();
        state.served = state.served.max(request.from + lines.len());
        Ok(SourceResponse {
            payload: Box::new(StdinLines {
                lines,
                ended: state.ended,
            }),
        })
    }

    fn subscriptions(&self) -> Vec<SubscriptionName> {
        vec![SubscriptionName(STDIN_LINES_SUBSCRIPTION.to_string())]
    }

    fn set_event_sender(&self, sender: Sender<IntegratorEvent>) {
        *self.shared.sender.lock().unwrap() = Some(sender);
    }

    fn grant_lease(&self, lease: &Lease) {
        self.shared.leases.lock().unwrap().insert(lease.clone());
        // Lines may have arrived between the last search and this grant, when
        // nothing was listening: say so now rather than at the next line.
        let behind = {
            let state = self.shared.state.lock().unwrap();
            state.lines.len() > state.served
        };
        if behind {
            invalidate(&self.shared);
        }
    }

    fn release_lease(&self, lease: &Lease) {
        self.shared.leases.lock().unwrap().remove(lease);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use manifold_vocab::LeaseElement;
    use std::{io, sync::mpsc};

    fn lease() -> Lease {
        Lease {
            element: LeaseElement::SelectionView,
            subscription: SubscriptionName(STDIN_LINES_SUBSCRIPTION.to_string()),
        }
    }

    fn lines_from(integrator: &StdinIntegrator, from: usize) -> StdinLines {
        let response = integrator
            .source(&SourceRequest {
                kind: RequestKind(STDIN_LINES_REQUEST.into()),
                payload: Box::new(StdinLinesRequest { from }),
            })
            .ok()
            .unwrap();
        *response.payload.downcast::<StdinLines>().ok().unwrap()
    }

    /// A reader the test feeds line by line, as a slow producer would.
    struct Pipe(mpsc::Receiver<Vec<u8>>, Vec<u8>);

    impl Read for Pipe {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            if self.1.is_empty() {
                match self.0.recv() {
                    Ok(more) => self.1 = more,
                    Err(_) => return Ok(0),
                }
            }
            let n = out.len().min(self.1.len());
            out[..n].copy_from_slice(&self.1[..n]);
            self.1.drain(..n);
            Ok(n)
        }
    }

    #[test]
    fn a_finite_input_is_whole_inside_the_grace_and_marked_ended() {
        let integrator = StdinIntegrator::from_reader(&b"a\nb\nc\n"[..]);
        assert!(integrator.wait_for_end(Duration::from_secs(2)));
        let all = lines_from(&integrator, 0);
        assert_eq!(all.lines, ["a", "b", "c"]);
        assert!(all.ended);
        // Only what is new is handed over again.
        assert_eq!(lines_from(&integrator, 2).lines, ["c"]);
        assert!(lines_from(&integrator, 3).lines.is_empty());
    }

    #[test]
    fn a_slow_producer_costs_the_first_frame_only_the_grace() {
        let (feed, pipe) = mpsc::channel();
        let integrator = StdinIntegrator::from_reader(Pipe(pipe, Vec::new()));
        let started = Instant::now();
        assert!(!integrator.wait_for_end(Duration::from_millis(40)));
        assert!(started.elapsed() < Duration::from_millis(500));
        feed.send(b"late\n".to_vec()).unwrap();
        thread::sleep(Duration::from_millis(60));
        let seen = lines_from(&integrator, 0);
        assert_eq!(seen.lines, ["late"]);
        assert!(!seen.ended);
    }

    #[test]
    fn a_held_lease_is_told_when_lines_arrive_and_when_input_ends() {
        let (feed, pipe) = mpsc::channel();
        let integrator = StdinIntegrator::from_reader(Pipe(pipe, Vec::new()));
        let (events, heard) = mpsc::channel();
        integrator.set_event_sender(events);
        integrator.grant_lease(&lease());
        feed.send(b"one\n".to_vec()).unwrap();
        assert_eq!(
            heard.recv_timeout(Duration::from_secs(2)),
            Ok(IntegratorEvent::Invalidate(lease()))
        );
        drop(feed);
        // The end of input is news too: the listing learns it is complete.
        assert_eq!(
            heard.recv_timeout(Duration::from_secs(2)),
            Ok(IntegratorEvent::Invalidate(lease()))
        );
    }

    #[test]
    fn lines_that_arrived_before_the_lease_are_announced_when_it_is_granted() {
        let (feed, pipe) = mpsc::channel();
        let integrator = StdinIntegrator::from_reader(Pipe(pipe, Vec::new()));
        let (events, heard) = mpsc::channel();
        integrator.set_event_sender(events);
        feed.send(b"early\n".to_vec()).unwrap();
        thread::sleep(Duration::from_millis(80));
        assert!(heard.try_recv().is_err(), "no lease yet, nobody to tell");
        integrator.grant_lease(&lease());
        assert_eq!(
            heard.recv_timeout(Duration::from_secs(2)),
            Ok(IntegratorEvent::Invalidate(lease()))
        );
        drop(feed);
    }

    #[test]
    fn a_released_lease_is_not_told() {
        let (feed, pipe) = mpsc::channel();
        let integrator = StdinIntegrator::from_reader(Pipe(pipe, Vec::new()));
        let (events, heard) = mpsc::channel();
        integrator.set_event_sender(events);
        integrator.grant_lease(&lease());
        integrator.release_lease(&lease());
        feed.send(b"x\n".to_vec()).unwrap();
        assert!(heard.recv_timeout(Duration::from_millis(150)).is_err());
        drop(feed);
    }
}
