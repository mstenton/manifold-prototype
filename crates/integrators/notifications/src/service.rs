//! `org.freedesktop.Notifications` on the session bus, and the one history
//! every Core in the daemon shares.
//!
//! This is a process-wide service and not a field of an Integrator, because it
//! must be up when no session is open (a notification arrives while the
//! launcher is closed) and because the daemon builds a Core for each set of
//! Providers and again whenever the config changes: only one process can own a
//! bus name.

use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use manifold_vocab::{IntegratorEvent, Lease};
use zbus::fdo::RequestNameFlags;
use zbus::zvariant::Value;

use crate::store::{History, Incoming};
use crate::vault::{KEY_NAME, KernelKeyring};

const NAME: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";

/// What a sender may make of the history. A same-user program is not hostile,
/// but a loop in one is not rare.
const SUMMARY_MAX: usize = 200;
const BODY_MAX: usize = 2_000;
const ACTIONS_MAX: usize = 8;

/// A Core's interest in the history changing: its event channel, and the leases
/// it holds for it.
#[derive(Default)]
pub struct Subscriber {
    pub sender: Mutex<Option<Sender<IntegratorEvent>>>,
    pub leases: Mutex<std::collections::BTreeSet<Lease>>,
}

pub struct Hub {
    pub history: Mutex<History>,
    subscribers: Mutex<Vec<Arc<Subscriber>>>,
    connection: OnceLock<zbus::blocking::Connection>,
    /// Wakes the toast timer when something that changes its deadline happens.
    timer: (Mutex<()>, Condvar),
    /// Where vetted pictures are kept, if there is a runtime directory.
    images: OnceLock<std::path::PathBuf>,
}

static HUB: OnceLock<Arc<Hub>> = OnceLock::new();

/// The service, if it was started.
pub fn hub() -> Option<Arc<Hub>> {
    HUB.get().cloned()
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// Text from a stranger, made safe to show on a card: markup tags removed (the
/// spec allows a little), the escapes it uses undone, control characters gone
/// (an escape sequence must not reach a terminal Frontend, §10.4), and cut.
pub fn plain(text: &str, max: usize) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for character in text.chars() {
        match character {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if in_tag => {}
            c if c.is_control() && c != '\n' => {}
            c => out.push(c),
        }
    }
    let out = out
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&amp;", "&");
    out.chars().take(max).collect()
}

impl Hub {
    pub fn new(history: History) -> Arc<Self> {
        Arc::new(Self {
            history: Mutex::new(history),
            subscribers: Mutex::new(Vec::new()),
            connection: OnceLock::new(),
            timer: (Mutex::new(()), Condvar::new()),
            images: OnceLock::new(),
        })
    }

    pub fn subscribe(&self, subscriber: Arc<Subscriber>) {
        self.subscribers
            .lock()
            .expect("subscribers")
            .push(subscriber);
    }

    /// Tells every Core holding a lease that the history changed. A Core that
    /// has gone (the config changed and it was rebuilt) is dropped here, by its
    /// channel having no receiver.
    pub fn changed(&self) {
        self.subscribers
            .lock()
            .expect("subscribers")
            .retain(|subscriber| {
                let Some(sender) = subscriber.sender.lock().expect("sender").clone() else {
                    return true;
                };
                for lease in subscriber.leases.lock().expect("leases").iter() {
                    if sender
                        .send(IntegratorEvent::Invalidate(lease.clone()))
                        .is_err()
                    {
                        return false;
                    }
                }
                true
            });
        if let Some(dir) = self.images.get() {
            let keep = self.history.lock().expect("history").images();
            crate::image::sweep(dir, &keep);
        }
        // The next deadline may have moved.
        self.timer.1.notify_all();
    }

    fn signal(&self, name: &str, body: &(u32, u32)) {
        if let Some(connection) = self.connection.get() {
            let _ = connection.emit_signal(None::<&str>, PATH, NAME, name, body);
        }
    }

    /// A sender sent one.
    pub fn notify(&self, incoming: Incoming) -> u32 {
        let id = self
            .history
            .lock()
            .expect("history")
            .insert(incoming, now_ms());
        self.changed();
        id
    }

    pub fn dismiss(&self, id: u32) -> bool {
        let was = self.history.lock().expect("history").dismiss(id);
        if was {
            // Reason 2: dismissed by the user.
            self.signal("NotificationClosed", &(id, 2));
            self.changed();
        }
        was
    }

    pub fn clear(&self) {
        let ids: Vec<u32> = self
            .history
            .lock()
            .expect("history")
            .list()
            .iter()
            .map(|n| n.id)
            .collect();
        self.history.lock().expect("history").clear();
        for id in ids {
            self.signal("NotificationClosed", &(id, 2));
        }
        self.changed();
    }

    /// The user chose one of a notification's actions: the sender is told, and
    /// the notification is closed, as the specification has it.
    pub fn invoke(&self, id: u32, key: &str) -> bool {
        let offered = self
            .history
            .lock()
            .expect("history")
            .get(id)
            .is_some_and(|record| record.actions.iter().any(|(offered, _)| offered == key));
        if !offered {
            return false;
        }
        if let Some(connection) = self.connection.get() {
            let _ = connection.emit_signal(None::<&str>, PATH, NAME, "ActionInvoked", &(id, key));
        }
        self.dismiss(id);
        true
    }

    /// The toast timer: ends a toast when its time comes.
    fn run_timer(self: &Arc<Self>) {
        let (lock, wake) = &self.timer;
        let mut guard = lock.lock().expect("timer");
        loop {
            let next = self.history.lock().expect("history").next_expiry();
            let wait = match next {
                Some(at) => Duration::from_millis(at.saturating_sub(now_ms())),
                None => Duration::from_secs(3600),
            };
            guard = wake.wait_timeout(guard, wait).expect("timer").0;
            let ended = self
                .history
                .lock()
                .expect("history")
                .expire_toasts(now_ms());
            if !ended.is_empty() {
                for id in &ended {
                    // Reason 1: expired.
                    self.signal("NotificationClosed", &(*id, 1));
                }
                self.changed();
            }
        }
    }
}

struct Server(Arc<Hub>);

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Server {
    fn get_capabilities(&self) -> Vec<String> {
        vec!["body".into(), "actions".into(), "persistence".into()]
    }

    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        app_name: String,
        replaces_id: u32,
        app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        hints: HashMap<String, Value<'_>>,
        expire_timeout: i32,
    ) -> u32 {
        let urgency = match hints.get("urgency") {
            Some(Value::U8(level)) => *level,
            _ => 1,
        };
        // Pairs of (key, label), however many were sent and however odd.
        let actions = actions
            .as_chunks::<2>()
            .0
            .iter()
            .take(ACTIONS_MAX)
            .map(|[key, label]| (plain(key, 64), plain(label, 64)))
            .collect();
        // The picture: the `image-path` hint, else `app_icon` when it is a file.
        let named = match hints.get("image-path") {
            Some(Value::Str(path)) => crate::image::named(path),
            _ => None,
        }
        .or_else(|| crate::image::named(&app_icon));
        let image = named
            .zip(self.0.images.get())
            .and_then(|(source, dir)| crate::image::intake(&source, dir));
        self.0.notify(Incoming {
            app: plain(&app_name, 64),
            replaces: replaces_id,
            summary: plain(&summary, SUMMARY_MAX),
            body: plain(&body, BODY_MAX),
            urgency,
            actions,
            timeout_ms: expire_timeout,
            image,
        })
    }

    fn close_notification(&self, id: u32) {
        let removed = self.0.history.lock().expect("history").end_toast(id);
        if removed {
            // Reason 3: closed by a call. It stays in the history.
            self.0.signal("NotificationClosed", &(id, 3));
            self.0.changed();
        }
    }

    fn get_server_information(&self) -> (String, String, String, String) {
        (
            "manifold".into(),
            "manifold".into(),
            env!("CARGO_PKG_VERSION").into(),
            "1.2".into(),
        )
    }
}

/// Opens the history (sealed under the kernel keyring), takes the name, and
/// starts the toast timer. The name is queued for, not taken: another server
/// that owns it keeps it until it exits, and Manifold then has it. Nothing
/// here stops or replaces a program the user is running.
pub fn start(state_file: std::path::PathBuf) -> zbus::Result<Arc<Hub>> {
    let history = History::at(
        state_file,
        Box::new(KernelKeyring(KEY_NAME)),
        now_ms() / 1000,
    );
    let hub = Hub::new(history);
    if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") {
        let _ = hub
            .images
            .set(std::path::PathBuf::from(runtime).join("manifold/notification-images"));
    }
    let connection = zbus::blocking::connection::Builder::session()?
        .serve_at(PATH, Server(Arc::clone(&hub)))?
        .build()?;
    connection.request_name_with_flags(NAME, RequestNameFlags::AllowReplacement.into())?;
    let _ = hub.connection.set(connection);
    let timer = Arc::clone(&hub);
    std::thread::Builder::new()
        .name("notification-toasts".into())
        .spawn(move || timer.run_timer())
        .map_err(|error| zbus::Error::Failure(error.to_string()))?;
    let _ = HUB.set(Arc::clone(&hub));
    Ok(hub)
}

/// A hub with no bus, for tests and for a process that is not the daemon.
pub fn install_offline(hub: Arc<Hub>) {
    let _ = HUB.set(hub);
}
