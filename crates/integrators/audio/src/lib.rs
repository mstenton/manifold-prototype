//! Audio outputs through `pactl`, which speaks to PipeWire or PulseAudio
//! alike (§5.1).

use std::collections::BTreeSet;
use std::io::{BufRead, BufReader};
use std::os::unix::process::CommandExt;
use std::process::Stdio;
use std::sync::{Arc, Mutex, mpsc::Sender};
use std::time::{Duration, Instant};

use manifold_integrator::{Integrator, environment};
use manifold_protocols::{
    AudioOutput, AudioOutputCommand, AudioOutputListRequest, AudioOutputRequest,
};
use manifold_vocab::{
    IntegratorEvent, InvocationRequest, Lease, Outcome, RequestKind, SourceRequest, SourceResponse,
    SubscriptionName, Unavailable,
};
use serde_json::Value;

const CHANGED: &str = "audio.outputs.changed";
/// Keep the two reads within the listing's share of the first frame (§1.2).
const LIST_BUDGET: Duration = Duration::from_millis(30);
/// Reuse listings across keystrokes. Events clear them sooner (§6.2).
const LIST_FRESHNESS: Duration = Duration::from_millis(250);
/// One step of louder or quieter.
const STEP: u32 = 5;

/// What `pactl` says to `arguments`.
fn pactl(arguments: &[&str], within: Duration) -> Result<String, Unavailable> {
    let child = environment::command("pactl")
        .args(arguments)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => Unavailable::NotInstalled,
            _ => Unavailable::Failed,
        })?;
    let done = environment::finish_within(child, within).map_err(|error| match error.kind() {
        std::io::ErrorKind::TimedOut => Unavailable::TimedOut,
        _ => Unavailable::Failed,
    })?;
    // It fails when there is no sound server to answer.
    if !done.status.success() {
        return Err(Unavailable::NotRunning);
    }
    String::from_utf8(done.stdout).map_err(|_| Unavailable::Failed)
}

/// The loudest channel, which is what a volume control shows.
fn volume(sink: &Value) -> u32 {
    sink["volume"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(_, channel)| {
            channel["value_percent"]
                .as_str()?
                .trim_end_matches('%')
                .parse()
                .ok()
        })
        .max()
        .unwrap_or(0)
}

fn outputs(listed: &str, default: &str) -> Result<Vec<AudioOutput>, Unavailable> {
    let sinks: Vec<Value> = serde_json::from_str(listed).map_err(|_| Unavailable::Failed)?;
    Ok(sinks
        .iter()
        .filter_map(|sink| {
            let id = sink["name"].as_str()?.to_string();
            Some(AudioOutput {
                description: sink["description"].as_str().unwrap_or(&id).to_string(),
                default: id == default.trim(),
                muted: sink["mute"].as_bool().unwrap_or(false),
                volume: volume(sink),
                id,
            })
        })
        .collect())
}

fn list(budget: Duration) -> Result<Vec<AudioOutput>, Unavailable> {
    let started = Instant::now();
    let listed = pactl(&["-f", "json", "list", "sinks"], budget)?;
    let left = budget.saturating_sub(started.elapsed());
    if left.is_zero() {
        return Err(Unavailable::TimedOut);
    }
    outputs(&listed, &pactl(&["get-default-sink"], left)?)
}

fn command(request: &AudioOutputRequest) -> Result<Outcome, Unavailable> {
    // Found again now (§6.1). It also keeps anything that is not an output's
    // name from reaching the command line.
    let found = list(environment::ANSWER_WITHIN)?
        .into_iter()
        .find(|output| output.id == request.id)
        .ok_or(Unavailable::NotApplicable)?;
    let id = found.id.as_str();
    let run = |args: &[&str]| pactl(args, environment::ANSWER_WITHIN);
    match request.command {
        AudioOutputCommand::MakeDefault => run(&["set-default-sink", id]),
        AudioOutputCommand::ToggleMute => run(&["set-sink-mute", id, "toggle"]),
        // To an amount and not by one, so it never passes full.
        AudioOutputCommand::Louder => {
            let to = format!("{}%", (found.volume + STEP).min(100).max(found.volume));
            run(&["set-sink-volume", id, &to])
        }
        AudioOutputCommand::Quieter => {
            let to = format!("{}%", found.volume.saturating_sub(STEP));
            run(&["set-sink-volume", id, &to])
        }
    }
    .map(|_| Outcome::Succeeded)
}

struct Snapshot {
    read_at: Instant,
    outputs: Result<Vec<AudioOutput>, Unavailable>,
}

#[derive(Default)]
struct Subscriber {
    sender: Mutex<Option<Sender<IntegratorEvent>>>,
    leases: Mutex<BTreeSet<Lease>>,
    listing: Mutex<Option<Snapshot>>,
}

static SUBSCRIBERS: Mutex<Vec<std::sync::Weak<Subscriber>>> = Mutex::new(Vec::new());

fn changed() {
    SUBSCRIBERS.lock().expect("subscribers").retain(|held| {
        let Some(subscriber) = held.upgrade() else {
            return false;
        };
        *subscriber.listing.lock().expect("audio listing") = None;
        if let Some(sender) = subscriber.sender.lock().expect("sender").as_ref() {
            for lease in subscriber.leases.lock().expect("leases").iter() {
                let _ = sender.send(IntegratorEvent::Invalidate(lease.clone()));
            }
        }
        true
    });
}

/// Whether a line of `pactl subscribe` is about the outputs or which is
/// default. A stream starting on one (`sink-input`) is not.
fn concerns_outputs(line: &str) -> bool {
    line.contains("on sink #") || line.contains("on server")
}

/// Listens while anything holds a lease, started with the first.
fn watch() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        std::thread::spawn(|| {
            let mut listen = environment::command("pactl");
            listen
                .arg("subscribe")
                .env("LC_ALL", "C")
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
            // It never ends by itself, and the daemon's unit stops only the
            // daemon: without this one would be left behind at each restart.
            // SAFETY: the closure makes one system call and allocates nothing,
            // which is what may be done between fork and exec.
            unsafe {
                listen.pre_exec(|| {
                    rustix::process::set_parent_process_death_signal(Some(
                        rustix::process::Signal::TERM,
                    ))
                    .map_err(Into::into)
                });
            }
            let child = listen.spawn();
            let Ok(mut child) = child else {
                return;
            };
            if let Some(said) = child.stdout.take() {
                for line in BufReader::new(said).lines().map_while(Result::ok) {
                    if concerns_outputs(&line) {
                        changed();
                    }
                }
            }
            let _ = child.wait();
        });
    });
}

#[derive(Default)]
pub struct AudioIntegrator {
    subscriber: Arc<Subscriber>,
}

impl Integrator for AudioIntegrator {
    fn serves(&self) -> Vec<RequestKind> {
        ["audio-output-list", "audio-output-command"]
            .iter()
            .map(|name| RequestKind(name.to_string()))
            .collect()
    }

    fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        if !request.payload.is::<AudioOutputListRequest>() {
            return Err(Unavailable::Failed);
        }
        let mut listing = self.subscriber.listing.lock().expect("audio listing");
        if listing
            .as_ref()
            .is_none_or(|seen| seen.read_at.elapsed() >= LIST_FRESHNESS)
        {
            let outputs = list(LIST_BUDGET);
            *listing = Some(Snapshot {
                read_at: Instant::now(),
                outputs,
            });
        }
        let outputs = listing.as_ref().expect("just read").outputs.clone()?;
        Ok(SourceResponse {
            payload: Box::new(outputs),
        })
    }

    fn invoke(&self, request: &InvocationRequest) -> Result<Outcome, Unavailable> {
        let outcome = command(
            request
                .payload
                .downcast_ref::<AudioOutputRequest>()
                .ok_or(Unavailable::Failed)?,
        );
        *self.subscriber.listing.lock().expect("audio listing") = None;
        outcome
    }

    fn end_launch(&self) {
        *self.subscriber.listing.lock().expect("audio listing") = None;
    }

    fn subscriptions(&self) -> Vec<SubscriptionName> {
        vec![SubscriptionName(CHANGED.to_string())]
    }

    fn set_event_sender(&self, sender: Sender<IntegratorEvent>) {
        *self.subscriber.sender.lock().expect("sender") = Some(sender);
    }

    fn grant_lease(&self, lease: &Lease) {
        if lease.subscription.0 != CHANGED {
            return;
        }
        {
            let mut all = SUBSCRIBERS.lock().expect("subscribers");
            let mine = Arc::downgrade(&self.subscriber);
            if !all.iter().any(|held| held.ptr_eq(&mine)) {
                all.push(mine);
            }
        }
        self.subscriber
            .leases
            .lock()
            .expect("leases")
            .insert(lease.clone());
        watch();
    }

    fn release_lease(&self, lease: &Lease) {
        self.subscriber.leases.lock().expect("leases").remove(lease);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outputs_are_read_from_what_pactl_lists() {
        let listed = r#"[{"name":"a","description":"Speakers","mute":true,
            "volume":{"front-left":{"value_percent":"40%"},"front-right":{"value_percent":"45%"}}},
            {"name":"b","mute":false,"volume":{}}]"#;
        let found = outputs(listed, "b\n").unwrap();
        assert_eq!(found[0].volume, 45);
        assert!(found[0].muted && !found[0].default);
        assert_eq!(
            (found[1].description.as_str(), found[1].default),
            ("b", true)
        );
    }

    #[test]
    fn only_outputs_and_the_server_are_listened_for() {
        assert!(concerns_outputs("Event 'change' on sink #52"));
        assert!(concerns_outputs("Event 'change' on server #0"));
        assert!(!concerns_outputs("Event 'new' on sink-input #9"));
    }

    #[test]
    #[ignore = "needs a sound server"]
    fn the_outputs_here_are_listed() {
        let found = list(LIST_BUDGET).unwrap();
        eprintln!(
            "{} outputs, {} default",
            found.len(),
            found.iter().filter(|output| output.default).count()
        );
    }
}
