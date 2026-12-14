//! The Integrator role (§4). Everything about talking to one specific
//! external program: its protocol, its live state, its invocation. The
//! only role permitted to originate events (§5's invariant 7) — nothing
//! built against this trait yet does, because this slice's one operation
//! is a query, not a subscription.

use std::{sync::mpsc::Sender, time::Duration};

use manifold_vocab::{
    IntegratorEvent, InvocationRequest, Lease, Outcome, PremiseRequest, RequestKind, SourceRequest,
    SourceResponse, SubscriptionName, Unavailable,
};

/// Carries out an invocation request Core has already resolved to this
/// Integrator (§4.2). An Integrator never sees a request it does not
/// serve — Core matches on `serves()` before ever calling `invoke`. The
/// erased payload is still downcast by the implementation; a failure means
/// its declaration and body disagree and must return `Unavailable::Failed`.
///
/// **An Integrator cannot reach the Layer stack, the Cursor, or any
/// other Core state.** Not by convention — by construction: no method
/// here takes a `Core` or a Layer stack as a parameter, and this crate
/// does not depend on `manifold-core` at all (see its own `Cargo.toml`),
/// so no implementation, in any crate, could name that type even if it
/// wanted to. An Integrator's only channel back to Core is its return
/// value — `Result<Outcome, Unavailable>` — which is why `Outcome`
/// exists: reporting a structural fact through a typed return is the
/// entire mechanism (§11's last paragraph).
pub trait Integrator: Send + Sync {
    /// Which request kinds this Integrator serves (§4.2) — a static
    /// declaration, the same footing as `Adapter::registrations` and
    /// `Provider::registrations`: no I/O, no connection, known before this
    /// role runs. This is the declaration pattern §4.2 asks for: the
    /// Integrator states a fact about itself, and Core resolves against
    /// that fact — never the reverse, and never a request naming a
    /// concrete Integrator to route to.
    fn serves(&self) -> Vec<RequestKind>;

    /// Carries out `request` (§11: invoked is "fire and forget" from the
    /// caller's side, in duration — not in what happened, which this
    /// return value still reports). `Ok(Outcome)` on success, including a
    /// request that legitimately finds nothing (§11.5: "empty is not
    /// unavailability" — a path outside any repository is this, not an
    /// error) — `Outcome` is the structural fact Core acts on (§11's last
    /// paragraph), not merely "it worked". `Err` is one of §11.5's closed
    /// reasons. A payload downcast mismatch is the one internal failure
    /// represented here, rather than a panic or a widened reason set.
    fn invoke(&self, request: &InvocationRequest) -> Result<Outcome, Unavailable>;

    /// Retrieves domain data for a Provider through Core (§4.2). Core routes
    /// by `serves()` before calling this method; an erased payload mismatch is
    /// an Integrator declaration/body disagreement and returns
    /// `Unavailable::Failed` from an override.
    fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        let _ = request;
        Err(Unavailable::NotApplicable)
    }

    /// Which premise kinds this Integrator can answer (§6.1, §6.2) — the
    /// same declaration shape as `serves`, asked one step earlier in the
    /// pipeline. Default: none. Most Integrators built so far only ever
    /// carry out an invocation; only one so far (`GitIntegrator`) is also
    /// asked to answer a premise ahead of it.
    fn probes(&self) -> Vec<RequestKind> {
        Vec::new()
    }

    /// Answers `request` (§6.1): whether the premise holds, right now.
    /// Core never calls this for a request this Integrator did not
    /// declare in `probes` — the same guarantee `invoke` has via
    /// `serves`. An erased payload mismatch means its declaration and body
    /// disagree and must return `Unavailable::Failed`. The default body
    /// exists only so an Integrator that answers no premises need not
    /// override it.
    fn probe(&self, request: &PremiseRequest) -> Result<bool, Unavailable> {
        let _ = request;
        Err(Unavailable::NotApplicable)
    }

    /// How long an answer to a probe of `kind` may be reused before it
    /// must be asked again (§6.2) — declared by the Integrator, because
    /// only it knows how volatile its own answers are: a worktree check
    /// is stable for a session, a subscription's live state is not,
    /// and a single caller-owned policy would be wrong for one of them.
    /// The default of zero means "never reuse," which is the correct,
    /// conservative answer for an Integrator that declares no premises.
    fn probe_freshness(&self, kind: RequestKind) -> Duration {
        let _ = kind;
        Duration::ZERO
    }

    /// Live-value names this Integrator can lease (§6.2, §10.5). The default
    /// is empty so existing Integrators do not opt into subscriptions.
    fn subscriptions(&self) -> Vec<SubscriptionName> {
        Vec::new()
    }

    /// Whether this serves `name` *now*. Core asks as a lease is granted, so a
    /// family whose members come and go (a device is plugged in while the
    /// program runs) is answered for what exists at that moment and not for
    /// what `subscriptions` listed when Core loaded. The default is that list,
    /// so an Integrator with fixed names need say nothing (§6.2).
    fn serves_subscription(&self, name: &SubscriptionName) -> bool {
        self.subscriptions().contains(name)
    }

    /// Installs Core's one event channel (§6.2). The sender is the only
    /// thread-safe object an Integrator needs to retain.
    fn set_event_sender(&self, sender: Sender<IntegratorEvent>) {
        let _ = sender;
    }

    /// Starts a visible surface element's subscription (§6.2, §10.5).
    fn grant_lease(&self, lease: &Lease) {
        let _ = lease;
    }

    /// Stops a subscription previously granted for this surface element.
    fn release_lease(&self, lease: &Lease) {
        let _ = lease;
    }

    /// A launch is over. What was read for it and kept is dropped, so that
    /// the next one sees the world as it then is: the process outlives many
    /// launches, and "once" never means once per process.
    fn end_launch(&self) {}
}

/// Something read at most once per launch, and only if asked for.
pub struct PerLaunch<T>(std::sync::Mutex<Option<std::sync::Arc<T>>>);

impl<T> Default for PerLaunch<T> {
    fn default() -> Self {
        Self(std::sync::Mutex::new(None))
    }
}

impl<T> PerLaunch<T> {
    /// What this launch read, reading it now if it has not.
    pub fn get_or_read(&self, read: impl FnOnce() -> T) -> std::sync::Arc<T> {
        let mut held = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        std::sync::Arc::clone(held.get_or_insert_with(|| std::sync::Arc::new(read())))
    }

    pub fn forget(&self) {
        *self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }
}

/// The environment programs are started in (§15).
///
/// A daemon's own environment is the user manager's, not the one a key binding
/// gave the launcher: it has no `XDG_DATA_DIRS`, and whatever the compositor
/// exported is not in it. So each session carries the launcher's environment
/// (`Hello`), and every program an Integrator starts for that session is
/// started in it, with the daemon's own variables *replaced* and not merged: a
/// stale variable of the daemon's must not survive into a program the user
/// started from a different environment.
///
/// It is one cell for the process and not a field of each Integrator because
/// exactly one session has the screen at a time (a newer one takes it), and
/// because eighteen spawn sites, several of them free functions, would
/// otherwise each need it threaded through. With no session environment (the
/// in-process launcher, tests) programs inherit the process's own, as before.
pub mod environment {
    use std::ffi::{OsStr, OsString};
    use std::process::Command;
    use std::sync::{Arc, RwLock};

    type Variables = Arc<Vec<(OsString, OsString)>>;

    static SESSION: RwLock<Option<Variables>> = RwLock::new(None);
    /// Bumped by every `set`, so a copy held elsewhere can tell it is stale.
    static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    /// Replaces the session's environment. `None` returns to the process's own.
    pub fn set(variables: Option<Vec<(OsString, OsString)>>) {
        *SESSION.write().expect("environment lock") = variables.map(Arc::new);
        GENERATION.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    /// Which `set` this is the result of. Changes whenever the environment does.
    pub fn generation() -> u64 {
        GENERATION.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// The session's environment, if there is one. For handing to a worker
    /// process, which keeps its own cell.
    pub fn snapshot() -> Option<Vec<(OsString, OsString)>> {
        SESSION
            .read()
            .expect("environment lock")
            .as_ref()
            .map(|variables| variables.as_ref().clone())
    }

    /// A variable as the session sees it.
    pub fn var(name: &str) -> Option<OsString> {
        match SESSION.read().expect("environment lock").as_ref() {
            Some(variables) => variables
                .iter()
                .find(|(key, _)| key == OsStr::new(name))
                .map(|(_, value)| value.clone()),
            None => std::env::var_os(name),
        }
    }

    /// A command for `program`, in the session's environment. Use this and not
    /// `Command::new`, so a program is never started in the daemon's.
    /// How long a program asked for an answer may take. The Core thread waits
    /// for these, so it is well inside the daemon's ten-second watchdog: a
    /// program that hangs costs one reason, not every session (§11.5).
    pub const ANSWER_WITHIN: std::time::Duration = std::time::Duration::from_secs(5);

    /// Children nothing waits for, until they exit.
    static UNWAITED: std::sync::Mutex<Vec<std::process::Child>> = std::sync::Mutex::new(Vec::new());

    /// Lets `child` run as long as it likes and collects it when it has ended.
    /// Every program started and not waited for goes through here: a process
    /// that outlives its launches would otherwise keep one dead entry in the
    /// process table for each, for as long as it lives.
    pub fn detached(child: std::process::Child) {
        static REAPER: std::sync::Once = std::sync::Once::new();
        let held = || {
            UNWAITED
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        };
        held().push(child);
        REAPER.call_once(|| {
            std::thread::spawn(move || {
                loop {
                    std::thread::sleep(std::time::Duration::from_secs(1));
                    held().retain_mut(|child| matches!(child.try_wait(), Ok(None)));
                }
            });
        });
    }

    /// The most of one stream [`finish`] keeps.
    pub const MOST_HEARD: u64 = 16 * 1024 * 1024;

    /// `Child::wait_with_output`, but the child is killed if it has not
    /// finished within [`ANSWER_WITHIN`], and `TimedOut` is returned.
    pub fn finish(child: std::process::Child) -> std::io::Result<std::process::Output> {
        finish_within(child, ANSWER_WITHIN)
    }

    /// The same bounded collection for requests with a shorter deadline.
    pub fn finish_within(
        mut child: std::process::Child,
        limit: std::time::Duration,
    ) -> std::io::Result<std::process::Output> {
        use std::io::Read;
        use std::sync::mpsc::{Receiver, channel};
        use std::time::{Duration, Instant};

        // Drained as it runs, or a child with much to say would never finish.
        fn drain(from: Option<impl Read + Send + 'static>) -> Receiver<Vec<u8>> {
            let (sender, receiver) = channel();
            std::thread::spawn(move || {
                let mut bytes = Vec::new();
                if let Some(mut from) = from {
                    // Kept up to a size nothing asked for here would reach; the
                    // rest is read and thrown away, so the child can finish.
                    let _ = (&mut from).take(MOST_HEARD).read_to_end(&mut bytes);
                    let _ = std::io::copy(&mut from, &mut std::io::sink());
                }
                let _ = sender.send(bytes);
            });
            receiver
        }

        drop(child.stdin.take());
        let stdout = drain(child.stdout.take());
        let stderr = drain(child.stderr.take());
        let deadline = Instant::now() + limit;
        let left = || deadline.saturating_duration_since(Instant::now());
        let mut pause = Duration::from_micros(100);
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if left().is_zero() {
                let _ = child.kill();
                let _ = child.wait();
                return Err(std::io::ErrorKind::TimedOut.into());
            }
            std::thread::sleep(pause);
            pause = (pause * 2).min(Duration::from_millis(5));
        };
        // Something the child started may still hold the pipes open.
        let read = |from: Receiver<Vec<u8>>| {
            from.recv_timeout(left())
                .map_err(|_| std::io::Error::from(std::io::ErrorKind::TimedOut))
        };
        Ok(std::process::Output {
            status,
            stdout: read(stdout)?,
            stderr: read(stderr)?,
        })
    }

    pub fn command(program: impl AsRef<OsStr>) -> Command {
        let mut command = Command::new(program);
        if let Some(variables) = SESSION.read().expect("environment lock").as_ref() {
            command
                .env_clear()
                .envs(variables.iter().map(|(k, v)| (k, v)));
        }
        command
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::sync::Mutex;

        // The cell is the process's, so these tests take turns.
        static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

        fn pairs(of: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
            of.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect()
        }

        #[test]
        fn a_program_is_started_in_the_session_environment_and_not_the_daemons() {
            let _turn = ONE_AT_A_TIME.lock().unwrap();
            // SAFETY: this module's tests are serialised by the lock above and no
            // other test in this crate reads the environment.
            unsafe { std::env::set_var("MANIFOLD_DAEMONS_OWN", "stale") };
            set(Some(pairs(&[
                ("MANIFOLD_FROM_LAUNCHER", "yes"),
                ("PATH", "/usr/bin:/bin"),
            ])));
            let out = command("sh")
                .args([
                    "-c",
                    "echo ${MANIFOLD_FROM_LAUNCHER:-missing} ${MANIFOLD_DAEMONS_OWN:-gone}",
                ])
                .output()
                .unwrap();
            set(None);
            assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "yes gone");
        }

        #[test]
        fn a_program_nothing_waits_for_is_still_collected() {
            use std::time::{Duration, Instant};
            let child = std::process::Command::new("true").spawn().unwrap();
            let entry = std::path::PathBuf::from(format!("/proc/{}", child.id()));
            detached(child);
            let began = Instant::now();
            while entry.exists() {
                assert!(
                    began.elapsed() < Duration::from_secs(10),
                    "left as a zombie"
                );
                std::thread::sleep(Duration::from_millis(50));
            }
        }

        #[test]
        fn a_program_that_hangs_is_killed_and_one_that_talks_is_heard() {
            use std::process::Stdio;
            use std::time::{Duration, Instant};
            let mut shell = std::process::Command::new("sh");
            shell.stdout(Stdio::piped()).stderr(Stdio::null());
            let child = shell.args(["-c", "exec sleep 30"]).spawn().unwrap();
            let began = Instant::now();
            let hung = finish_within(child, Duration::from_millis(100)).unwrap_err();
            assert_eq!(hung.kind(), std::io::ErrorKind::TimedOut);
            assert!(began.elapsed() < Duration::from_secs(5));

            let child = std::process::Command::new("sh")
                .args(["-c", "head -c 1000000 /dev/zero"])
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            assert_eq!(finish(child).unwrap().stdout.len(), 1_000_000);
        }

        #[test]
        fn with_no_session_a_program_inherits_the_process_as_before() {
            let _turn = ONE_AT_A_TIME.lock().unwrap();
            set(None);
            unsafe { std::env::set_var("MANIFOLD_INHERITED", "kept") };
            let out = command("sh")
                .args(["-c", "echo ${MANIFOLD_INHERITED:-missing}"])
                .output()
                .unwrap();
            assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "kept");
            assert_eq!(
                var("MANIFOLD_INHERITED").as_deref(),
                Some(OsStr::new("kept"))
            );
        }

        #[test]
        fn a_variable_is_read_from_the_session_when_there_is_one() {
            let _turn = ONE_AT_A_TIME.lock().unwrap();
            set(Some(pairs(&[("TERMINAL", "foot")])));
            let got = var("TERMINAL");
            let missing = var("HOME");
            set(None);
            assert_eq!(got.as_deref(), Some(OsStr::new("foot")));
            assert_eq!(missing, None, "not borrowed from the daemon");
        }
    }
}
