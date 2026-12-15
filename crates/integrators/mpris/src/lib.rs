//! MPRIS over the session bus: which players there are, what each is doing,
//! and one told to do something (§5.1).

mod artwork;
pub use artwork::surface_raster;
use std::collections::{BTreeSet, HashMap};
use std::sync::{
    Arc, Mutex, OnceLock,
    mpsc::{Sender, channel},
};
use std::time::{Duration, Instant};

use manifold_integrator::Integrator;
use manifold_protocols::{Player, PlayerCommand, PlayerCommandRequest, PlayerListRequest};
use manifold_vocab::{
    IntegratorEvent, InvocationRequest, Lease, Outcome, RequestKind, SourceRequest, SourceResponse,
    SubscriptionName, Unavailable,
};
use zbus::blocking::{Connection, MessageIterator};
use zbus::zvariant::{OwnedValue, Value};

const CHANGED: &str = "players.changed";
const PREFIX: &str = "org.mpris.MediaPlayer2.";
/// Stands for whichever player was last used: it would list that one twice.
const PROXY: &str = "org.mpris.MediaPlayer2.playerctld";
const PATH: &str = "/org/mpris/MediaPlayer2";
const ROOT: &str = "org.mpris.MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
/// A player that does not answer must not hold the Core thread (§1.2).
const ANSWER_WITHIN: Duration = Duration::from_millis(750);

type Properties = HashMap<String, OwnedValue>;

/// Runs `ask` on a thread of its own and waits only so long. One that never
/// returns is left behind.
fn within<T: Send + 'static>(
    limit: Duration,
    ask: impl FnOnce() -> Result<T, Unavailable> + Send + 'static,
) -> Result<T, Unavailable> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    // A timeout does not cancel an already dispatched bus call.
    static PENDING: AtomicUsize = AtomicUsize::new(0);
    PENDING
        .try_update(Ordering::AcqRel, Ordering::Acquire, |n| {
            (n < 4).then_some(n + 1)
        })
        .map_err(|_| Unavailable::TimedOut)?;
    let (answer, answered) = channel();
    std::thread::spawn(move || {
        let result = ask();
        PENDING.fetch_sub(1, Ordering::Release);
        let _ = answer.send(result);
    });
    answered
        .recv_timeout(limit)
        .unwrap_or(Err(Unavailable::TimedOut))
}

fn bus() -> Result<Connection, Unavailable> {
    static BUS: OnceLock<Option<Connection>> = OnceLock::new();
    BUS.get_or_init(|| Connection::session().ok())
        .clone()
        .ok_or(Unavailable::NotRunning)
}

fn properties(bus: &Connection, name: &str, interface: &str) -> Option<Properties> {
    bus.call_method(
        Some(name),
        PATH,
        Some("org.freedesktop.DBus.Properties"),
        "GetAll",
        &(interface),
    )
    .ok()?
    .body()
    .deserialize()
    .ok()
}

fn text(properties: &Properties, key: &str) -> String {
    match properties.get(key).map(|value| &**value) {
        Some(Value::Str(text)) => text.to_string(),
        // `xesam:artist` is a list.
        Some(Value::Array(list)) => list
            .iter()
            .filter_map(|item| match item {
                Value::Str(text) => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(", "),
        _ => String::new(),
    }
}

fn flag(properties: &Properties, key: &str) -> bool {
    matches!(properties.get(key).map(|v| &**v), Some(Value::Bool(true)))
}

/// What a player's two sets of properties say about it.
fn player(id: &str, owner: String, root: &Properties, state: &Properties) -> Player {
    let metadata: Properties = state
        .get("Metadata")
        .and_then(|value| value.try_clone().ok())
        .and_then(|value| Properties::try_from(value).ok())
        .unwrap_or_default();
    let name = text(root, "Identity");
    let micros = |props: &Properties, key: &str| match props.get(key).map(|v| &**v) {
        Some(Value::I64(v)) => u64::try_from(*v).ok(),
        _ => None,
    };
    let number = |key: &str| match state.get(key).map(|v| &**v) {
        Some(Value::F64(v)) if v.is_finite() && *v >= 0. => Some(*v),
        _ => None,
    };
    Player {
        desktop: text(root, "DesktopEntry"),
        artwork: None,
        art_url: text(&metadata, "mpris:artUrl"),
        album: text(&metadata, "xesam:album"),
        position_us: micros(state, "Position"),
        duration_us: micros(&metadata, "mpris:length").filter(|v| *v > 0),
        rate_milli: (number("Rate").unwrap_or(1.) * 1000.).round() as u32,
        volume: number("Volume")
            .filter(|_| flag(state, "CanControl"))
            .map(|v| (v * 100000.).round() as u32),
        last_started: false,
        name: if name.is_empty() {
            id.trim_start_matches(PREFIX).to_string()
        } else {
            name
        },
        id: id.to_string(),
        owner,
        playing: text(state, "PlaybackStatus") == "Playing",
        title: text(&metadata, "xesam:title"),
        artist: text(&metadata, "xesam:artist"),
        can_play_pause: flag(state, "CanControl")
            && flag(
                state,
                if text(state, "PlaybackStatus") == "Playing" {
                    "CanPause"
                } else {
                    "CanPlay"
                },
            ),
        can_next: flag(state, "CanControl") && flag(state, "CanGoNext"),
        can_previous: flag(state, "CanControl") && flag(state, "CanGoPrevious"),
    }
}

fn owner(bus: &Connection, id: &str) -> Option<String> {
    bus.call_method(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        Some("org.freedesktop.DBus"),
        "GetNameOwner",
        &(id,),
    )
    .ok()?
    .body()
    .deserialize()
    .ok()
}

fn players() -> Result<Vec<Player>, Unavailable> {
    let bus = bus()?;
    within(Duration::from_millis(30), move || {
        let names: Vec<String> = bus
            .call_method(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                Some("org.freedesktop.DBus"),
                "ListNames",
                &(),
            )
            .and_then(|reply| reply.body().deserialize())
            .map_err(|_| Unavailable::Failed)?;
        let mut found: Vec<Player> = names
            .iter()
            .filter(|name| name.starts_with(PREFIX) && name.as_str() != PROXY)
            .filter_map(|name| {
                let live = owner(&bus, name)?;
                let state = properties(&bus, &live, PLAYER)?;
                let root = properties(&bus, &live, ROOT).unwrap_or_default();
                Some(player(name, live, &root, &state))
            })
            .collect();
        // What is playing first, and otherwise an order that holds still.
        found.sort_by(|a, b| b.playing.cmp(&a.playing).then_with(|| a.id.cmp(&b.id)));
        Ok(found)
    })
}

fn command(request: &PlayerCommandRequest) -> Result<Outcome, Unavailable> {
    if !request.id.starts_with(PREFIX) {
        return Err(Unavailable::NotApplicable);
    }
    let method = match request.command {
        PlayerCommand::PlayPause => "PlayPause",
        PlayerCommand::Next => "Next",
        PlayerCommand::Previous => "Previous",
        PlayerCommand::AdjustVolume(_) => "Set",
    };
    let (bus, id, live, command) = (
        bus()?,
        request.id.clone(),
        request.owner.clone(),
        request.command,
    );
    within(ANSWER_WITHIN, move || {
        if id == PROXY || owner(&bus, &id).as_ref() != Some(&live) {
            return Ok(Outcome::SubjectGone);
        }
        let state = properties(&bus, &live, PLAYER).ok_or(Unavailable::NotRunning)?;
        let now = player(&id, live.clone(), &Properties::new(), &state);
        let allowed = match command {
            PlayerCommand::PlayPause => now.can_play_pause,
            PlayerCommand::Next => now.can_next,
            PlayerCommand::Previous => now.can_previous,
            PlayerCommand::AdjustVolume(_) => now.volume.is_some(),
        };
        if !allowed {
            return Err(Unavailable::NotApplicable);
        }
        if owner(&bus, &id).as_ref() != Some(&live) {
            return Ok(Outcome::SubjectGone);
        }
        if let PlayerCommand::AdjustVolume(delta) = command {
            let before = now.volume.ok_or(Unavailable::NotApplicable)?;
            if delta > 0 && before >= 100000 {
                return Err(Unavailable::NotApplicable);
            }
            let after = before.saturating_add_signed(delta).min(before.max(100000));
            return bus
                .call_method(
                    Some(live.as_str()),
                    PATH,
                    Some("org.freedesktop.DBus.Properties"),
                    method,
                    &(PLAYER, "Volume", Value::F64(after as f64 / 100000.)),
                )
                .map(|_| Outcome::Succeeded)
                .map_err(|_| Unavailable::NotApplicable);
        }
        bus.call_method(Some(live.as_str()), PATH, Some(PLAYER), method, &())
            .map(|_| Outcome::Succeeded)
            .map_err(|_| Unavailable::NotRunning)
    })
}

/// Who wants to hear that the players changed. One watch for the process,
/// however many Cores there are.
#[derive(Default)]
struct Subscriber {
    // Only watched snapshots can be reused across keystrokes. Never hold
    // this lock over a bus call or publish across an intervening signal.
    snapshot: Mutex<Snapshot>,
    sender: Mutex<Option<Sender<IntegratorEvent>>>,
    leases: Mutex<BTreeSet<Lease>>,
    watch: Mutex<Option<Arc<Sender<()>>>>,
}

#[derive(Default)]
struct Snapshot {
    revision: u64,
    players: Option<Vec<Player>>,
    sampled: Option<Instant>,
    active: BTreeSet<(String, String)>,
    last: Option<(String, String)>,
    seeks: HashMap<String, (Instant, u64)>,
}
impl Snapshot {
    fn store(&mut self, mut list: Vec<Player>, now: Instant) {
        let active: BTreeSet<_> = list
            .iter()
            .filter(|p| p.playing)
            .map(|p| (p.id.clone(), p.owner.clone()))
            .collect();
        let started = active.difference(&self.active).cloned().collect::<Vec<_>>();
        if !started.is_empty() {
            self.last = (started.len() == 1).then(|| started[0].clone());
        }
        self.active = active;
        self.seeks.retain(|owner, (time, _)| {
            now.duration_since(*time) < Duration::from_millis(1250)
                && list.iter().any(|p| &p.owner == owner)
        });
        for p in &mut list {
            p.last_started = self
                .last
                .as_ref()
                .is_some_and(|(id, owner)| id == &p.id && owner == &p.owner);
            if let Some((time, pos)) = self.seeks.get(&p.owner) {
                p.position_us = Some(position(p, *pos, now.duration_since(*time)));
            }
        }
        self.sampled = Some(now);
        self.players = Some(list);
    }
    fn at(&self, now: Instant) -> Option<Vec<Player>> {
        let mut list = self.players.clone()?;
        for p in &mut list {
            if let Some(pos) = p.position_us {
                p.position_us = Some(position(
                    p,
                    pos,
                    now.saturating_duration_since(self.sampled?),
                ));
            }
        }
        Some(list)
    }
}
fn position(p: &Player, pos: u64, elapsed: Duration) -> u64 {
    let delta = if p.playing {
        elapsed.as_micros().saturating_mul(p.rate_milli.into()) / 1000
    } else {
        0
    };
    pos.saturating_add(delta.min(u64::MAX as u128) as u64)
        .min(p.duration_us.unwrap_or(u64::MAX))
}
impl Subscriber {
    fn notify(&self) {
        if let Some(sender) = self.sender.lock().expect("sender").as_ref() {
            for lease in self.leases.lock().expect("leases").iter() {
                let _ = sender.send(IntegratorEvent::Invalidate(lease.clone()));
            }
        }
    }
    fn invalidate(&self) {
        let mut cache = self.snapshot.lock().unwrap();
        cache.revision = cache.revision.wrapping_add(1);
        cache.players = None;
    }
    fn list(&self) -> Result<Vec<Player>, Unavailable> {
        if self.leases.lock().unwrap().is_empty() {
            return players();
        }
        // Registration closes the property/signal race by invalidating once
        // when the watch is ready. Never return an unclassified response
        // across that boundary. Retry one observation, never a command.
        for _ in 0..2 {
            let revision = {
                let cache = self.snapshot.lock().unwrap();
                if let Some(list) = cache.at(Instant::now()) {
                    return Ok(list);
                }
                cache.revision
            };
            let list = players()?;
            let mut cache = self.snapshot.lock().unwrap();
            if cache.revision != revision {
                continue;
            }
            cache.store(list, Instant::now());
            let list = cache.players.clone().unwrap();
            drop(cache);
            if let Some(watch) = self.watch.lock().unwrap().as_ref() {
                let _ = watch.send(());
            }
            return Ok(list);
        }
        Err(Unavailable::TimedOut)
    }
}
static SUBSCRIBERS: Mutex<Vec<std::sync::Weak<Subscriber>>> = Mutex::new(Vec::new());

fn changed(source: &std::sync::Weak<Sender<()>>, seek: Option<(&str, u64)>, tick: bool) -> bool {
    let mut ticking = false;
    SUBSCRIBERS.lock().expect("subscribers").retain(|held| {
        let Some(subscriber) = held.upgrade() else {
            return false;
        };
        // A previous listener can finish registering after the last holder
        // has gone and a new listener has already taken its place.
        let watch = subscriber.watch.lock().unwrap();
        if !watch
            .as_ref()
            .is_some_and(|w| Arc::downgrade(w).ptr_eq(source))
        {
            return true;
        }
        if tick {
            let cache = subscriber.snapshot.lock().unwrap();
            if !cache.players.as_ref().is_some_and(|list| {
                list.iter()
                    .any(|p| p.playing && p.position_us.is_some() && p.rate_milli > 0)
            }) {
                return true;
            }
            ticking = true;
        } else {
            if let Some((owner, position)) = seek {
                let mut cache = subscriber.snapshot.lock().unwrap();
                if cache.seeks.len() < 64 || cache.seeks.contains_key(owner) {
                    cache
                        .seeks
                        .insert(owner.to_owned(), (Instant::now(), position));
                }
            }
            subscriber.invalidate();
        }
        drop(watch);
        subscriber.notify();
        true
    });
    ticking
}

/// What the bus says when a player changes, comes or goes.
const RULES: [&str; 3] = [
    "type='signal',interface='org.mpris.MediaPlayer2.Player',member='Seeked',path='/org/mpris/MediaPlayer2'",
    "type='signal',interface='org.freedesktop.DBus.Properties',member='PropertiesChanged',\
     path='/org/mpris/MediaPlayer2'",
    "type='signal',sender='org.freedesktop.DBus',member='NameOwnerChanged',\
     arg0namespace='org.mpris.MediaPlayer2'",
];

/// The last visible holder dropping its sender closes this dedicated
/// connection, unblocking both signal iterators without polling (§6.2).
fn watch() -> Arc<Sender<()>> {
    static WATCH: Mutex<std::sync::Weak<Sender<()>>> = Mutex::new(std::sync::Weak::new());
    let mut shared = WATCH.lock().unwrap();
    if let Some(existing) = shared.upgrade() {
        return existing;
    }
    let (tx, rx) = channel();
    let tx = Arc::new(tx);
    *shared = Arc::downgrade(&tx);
    let source = shared.clone();
    std::thread::spawn(move || {
        let Ok(bus) = Connection::session() else {
            return;
        };
        for rule in RULES {
            if let Ok(signals) = MessageIterator::for_match_rule(rule, &bus, None) {
                let source = source.clone();
                std::thread::spawn(move || {
                    for message in signals.flatten() {
                        let header = message.header();
                        let seek = if header.member().is_some_and(|m| m.as_str() == "Seeked") {
                            header.sender().and_then(|id| {
                                message
                                    .body()
                                    .deserialize::<i64>()
                                    .ok()
                                    .and_then(|pos| u64::try_from(pos).ok())
                                    .map(|pos| (id.as_str(), pos))
                            })
                        } else {
                            None
                        };
                        changed(&source, seek, false);
                    }
                });
            }
        }
        changed(&source, None, false);
        while rx.recv().is_ok() {
            loop {
                match rx.recv_timeout(Duration::from_secs(1)) {
                    Ok(()) => continue,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                        if changed(&source, None, true) =>
                    {
                        continue;
                    }
                    _ => break,
                }
            }
        }
        let _ = bus.close();
    });
    tx
}

#[derive(Default)]
pub struct MprisIntegrator {
    local_artwork: bool,
    subscriber: Arc<Subscriber>,
}

impl MprisIntegrator {
    pub fn with_local_artwork(enabled: bool) -> Self {
        Self {
            local_artwork: enabled,
            ..Default::default()
        }
    }
}
impl Integrator for MprisIntegrator {
    fn probes(&self) -> Vec<RequestKind> {
        vec![RequestKind("player-associated".into())]
    }
    fn probe(&self, request: &manifold_vocab::PremiseRequest) -> Result<bool, Unavailable> {
        let association = request
            .payload
            .downcast_ref::<manifold_protocols::PlayerAssociation>()
            .ok_or(Unavailable::Failed)?;
        Ok(association.holds(&players()?))
    }
    fn serves(&self) -> Vec<RequestKind> {
        ["player-list", "player-command"]
            .iter()
            .map(|name| RequestKind(name.to_string()))
            .collect()
    }

    fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        if !request.payload.is::<PlayerListRequest>() {
            return Err(Unavailable::Failed);
        }
        let mut list = self.subscriber.list()?;
        for player in &mut list {
            if self.local_artwork {
                player.artwork = artwork::lookup(player, &self.subscriber);
            }
            player.art_url.clear();
        }
        Ok(SourceResponse {
            payload: Box::new(list),
        })
    }

    fn invoke(&self, request: &InvocationRequest) -> Result<Outcome, Unavailable> {
        command(
            request
                .payload
                .downcast_ref::<PlayerCommandRequest>()
                .ok_or(Unavailable::Failed)?,
        )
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
        let mut leases = self.subscriber.leases.lock().unwrap();
        if leases.insert(lease.clone()) && leases.len() == 1 {
            *self.subscriber.watch.lock().unwrap() = Some(watch());
        }
    }

    fn release_lease(&self, lease: &Lease) {
        let mut leases = self.subscriber.leases.lock().unwrap();
        if leases.remove(lease) && leases.is_empty() {
            self.subscriber.watch.lock().unwrap().take();
            self.subscriber.invalidate();
            let mut cache = self.subscriber.snapshot.lock().unwrap();
            cache.seeks.clear();
            cache.active.clear();
            cache.last = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retired_listener_cannot_invalidate_the_replacement() {
        let subscriber = Arc::new(Subscriber::default());
        let old = Arc::new(channel().0);
        let current = Arc::new(channel().0);
        *subscriber.watch.lock().unwrap() = Some(current.clone());
        SUBSCRIBERS
            .lock()
            .unwrap()
            .push(Arc::downgrade(&subscriber));
        changed(&Arc::downgrade(&old), Some(("old", 123)), false);
        assert_eq!(subscriber.snapshot.lock().unwrap().revision, 0);
        changed(&Arc::downgrade(&current), None, false);
        let snapshot = subscriber.snapshot.lock().unwrap();
        assert_eq!(snapshot.revision, 1);
        assert!(snapshot.seeks.is_empty());
    }

    fn properties_of(pairs: Vec<(&str, Value<'static>)>) -> Properties {
        pairs
            .into_iter()
            .map(|(key, value)| (key.to_string(), value.try_into().unwrap()))
            .collect()
    }

    #[test]
    fn a_player_is_read_from_its_properties() {
        let metadata: HashMap<String, Value<'static>> = [
            ("xesam:title".to_string(), Value::from("Song")),
            ("xesam:artist".to_string(), Value::from(vec!["One", "Two"])),
        ]
        .into();
        let read = player(
            "org.mpris.MediaPlayer2.thing",
            ":1.5".into(),
            &Properties::new(),
            &properties_of(vec![
                ("PlaybackStatus", Value::from("Playing")),
                ("CanControl", Value::from(true)),
                ("CanGoNext", Value::from(true)),
                ("Metadata", Value::from(metadata)),
            ]),
        );
        assert_eq!(read.name, "thing");
        assert!(read.playing && read.can_next && !read.can_previous);
        assert_eq!(
            (read.title.as_str(), read.artist.as_str()),
            ("Song", "One, Two")
        );
    }

    #[test]
    fn only_a_player_is_told_anything() {
        let request = PlayerCommandRequest {
            id: "org.freedesktop.systemd1".into(),
            owner: String::new(),
            command: PlayerCommand::PlayPause,
        };
        assert_eq!(command(&request), Err(Unavailable::NotApplicable));
    }

    #[test]
    #[ignore = "needs a session bus"]
    fn the_players_here_are_listed() {
        let found = players().unwrap();
        eprintln!("{} players", found.len());
    }

    #[test]
    #[ignore = "needs a session bus"]
    fn a_player_arriving_is_heard() {
        use manifold_vocab::LeaseElement;
        let integrator = MprisIntegrator::default();
        let (sender, events) = channel();
        integrator.set_event_sender(sender);
        integrator.grant_lease(&Lease {
            element: LeaseElement::SelectionView,
            subscription: SubscriptionName(CHANGED.to_string()),
        });
        // Time for the watch to be listening.
        std::thread::sleep(Duration::from_millis(300));
        let _named = zbus::blocking::connection::Builder::session()
            .unwrap()
            .name("org.mpris.MediaPlayer2.manifoldtest")
            .unwrap()
            .build()
            .unwrap();
        assert!(events.recv_timeout(Duration::from_secs(3)).is_ok());
    }

    #[test]
    #[ignore = "scripts/audio-private --delayed-player only"]
    fn a_timeout_can_precede_a_real_effect_and_owner_churn_does_not_replay_it() {
        let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap());
        assert!(home.to_string_lossy().starts_with("/tmp/mf-audio-"));
        assert_eq!(std::env::var("MONOLITH_MPRIS_DELAY_NEXT").unwrap(), "1.2");
        let calls = home.join("calls");
        assert!(!calls.exists());
        let id = "org.mpris.MediaPlayer2.fixture";
        assert!(
            players()
                .unwrap()
                .iter()
                .any(|p| p.id == id && p.title == "Fixture track")
        );
        assert_eq!(
            command(&PlayerCommandRequest {
                id: id.into(),
                owner: ":1.900000".into(),
                command: PlayerCommand::Next
            }),
            Ok(Outcome::SubjectGone)
        );
        let live = owner(&bus().unwrap(), id).unwrap();
        let start = std::time::Instant::now();
        assert_eq!(
            command(&PlayerCommandRequest {
                id: id.into(),
                owner: live,
                command: PlayerCommand::Next
            }),
            Err(Unavailable::TimedOut)
        );
        eprintln!("Next timed out after {:?}", start.elapsed());
        assert!(home.join("ready.next").is_file());
        assert!(!calls.exists());
        // The fixture is still handling Next. Exercise name turnover on the
        // same private bus while the abandoned request is outstanding.
        for _ in 0..20 {
            let owner = Connection::session().unwrap();
            let name = "org.mpris.MediaPlayer2.churn";
            owner.request_name(name).unwrap();
            assert!(owner.release_name(name).unwrap());
        }
        while !calls.exists() && start.elapsed() < Duration::from_secs(4) {
            std::thread::sleep(Duration::from_millis(10));
        }
        eprintln!("effect observed after {:?}", start.elapsed());
        assert!(
            players()
                .unwrap()
                .iter()
                .any(|p| p.id == id && p.title == "Next track")
        );
        let log = std::fs::read_to_string(calls).unwrap();
        assert_eq!(log.lines().count(), 1);
        assert!(log.contains("Next"));
    }
    #[test]
    fn progress_respects_pause_rate_duration_and_ambiguous_starts() {
        let now = Instant::now();
        let mut a = player("a", ":1.7".into(), &Properties::new(), &Properties::new());
        a.position_us = Some(3_000_000);
        a.duration_us = Some(7_000_000);
        a.rate_milli = 1500;
        assert_eq!(position(&a, 3_000_000, Duration::from_secs(3)), 3_000_000);
        a.playing = true;
        assert_eq!(position(&a, 3_000_000, Duration::from_secs(1)), 4_500_000);
        assert_eq!(position(&a, 3_000_000, Duration::from_secs(3)), 7_000_000);
        let mut b = a.clone();
        b.id = "b".into();
        b.owner = ":1.8".into();
        let mut snap = Snapshot::default();
        snap.store(vec![a.clone(), b.clone()], now);
        assert!(snap.last.is_none());
        b.playing = false;
        snap.store(vec![a.clone(), b.clone()], now);
        b.playing = true;
        snap.store(vec![a.clone(), b], now);
        assert_eq!(snap.last.as_ref().unwrap().0, "b");
        snap.store(vec![a], now);
        assert!(!snap.at(now).unwrap()[0].last_started);
    }

    #[test]
    #[ignore = "scripts/audio-private only, fresh fixture"]
    fn seek_signal_wins_over_stale_get_all() {
        use manifold_vocab::LeaseElement;
        assert!(std::env::var("HOME").unwrap().starts_with("/tmp/mf-audio-"));
        if std::env::var_os("MONOLITH_MPRIS_DELAY_NEXT").is_some() {
            return;
        }
        let integrator = MprisIntegrator::default();
        let (sender, events) = channel();
        integrator.set_event_sender(sender);
        let lease = Lease {
            element: LeaseElement::SelectionView,
            subscription: SubscriptionName(CHANGED.into()),
        };
        integrator.grant_lease(&lease);
        events.recv_timeout(Duration::from_secs(2)).unwrap();
        let initial = integrator.subscriber.list().unwrap();
        assert_eq!(initial[0].position_us, Some(30000000));
        assert_eq!(initial[0].duration_us, Some(120000000));
        bus()
            .unwrap()
            .call_method(
                Some("org.mpris.MediaPlayer2.fixture"),
                PATH,
                Some("org.monolith.TestPlayer"),
                "NaturalTransition",
                &(),
            )
            .unwrap();
        let start = Instant::now();
        loop {
            events.recv_timeout(Duration::from_millis(500)).unwrap();
            let found = integrator.subscriber.list().unwrap();
            if found[0].title == "Natural next track" && found[0].position_us == Some(0) {
                break;
            }
            assert!(start.elapsed() < Duration::from_millis(700));
        }
        integrator.release_lease(&lease);
        assert!(
            integrator
                .subscriber
                .snapshot
                .lock()
                .unwrap()
                .players
                .is_none()
        );
    }
}
