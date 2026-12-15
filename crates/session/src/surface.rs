//! Hardware surfaces own bindings, never launcher state or backend handles.
use crate::server::Host;
use manifold_core::{Core, VisibilityReport};
use manifold_vocab::{
    ActionId, Argument, ArgumentRequirement, CardKey, IntegratorEvent, Item, Outcome, Performer,
    Unavailable,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use std::{
    collections::BTreeMap,
    sync::mpsc::Receiver,
    time::{Duration, Instant},
};

pub const LIMIT: usize = 65536;
type Result<T> = std::result::Result<T, &'static str>;

pub type MeterView = fn(&Item) -> Option<(Core, CardKey)>;
pub type MeterLevel = fn(&Item) -> Option<u16>;
/// Only the host may register a scope, stable identity and permitted bids.
/// The second identity is the live incarnation, never sent to the client.
pub struct Domain {
    pub measurements: bool,
    pub meter: Option<(bool, MeterView, MeterLevel)>,
    /// The measured level a card reports without a live meter feed, for a
    /// control whose bar shows volume rather than signal.
    pub level: Option<MeterLevel>,
    pub open: fn() -> Core,
    pub identify: fn(&Item) -> Option<(String, String)>,
    pub actions: &'static [(&'static str, Schema)],
}

#[derive(Clone, Copy, Serialize, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Schema {
    None,
    Delta,
    Value,
    Boolean,
    Text,
    Confirmation,
    Candidate,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Call {
    pub id: u64,
    #[serde(default)]
    pub epoch: Option<u64>,
    pub op: Operation,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Operation {
    SurfaceHello {
        versions: Vec<u16>,
        features: Vec<String>,
    },
    Discover {
        domain: String,
        continuation: Option<u64>,
    },
    Bind {
        binding: u16,
        candidate: Option<u64>,
        selector: Option<Selector>,
    },
    Watch {
        binding: u16,
        revision: u64,
        fields: Vec<String>,
    },
    Read {
        binding: u16,
        revision: u64,
    },
    Invoke {
        binding: u16,
        revision: u64,
        action: String,
        argument: Value,
    },
    Confirm {
        binding: u16,
        revision: u64,
        challenge: u64,
        accept: bool,
    },
    Release {
        binding: u16,
        revision: u64,
    },
    Image {
        binding: u16,
        revision: u64,
        handle: u64,
    },
    Close,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selector {
    domain: String,
    version: u8,
    key: String,
}

struct View {
    refresh: Instant,
    domain: Domain,
    core: Core,
    events: Option<Receiver<IntegratorEvent>>,
}
impl Drop for View {
    fn drop(&mut self) {
        self.core.reset_session();
    }
}

fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(96).collect()
}
fn key(identity: &str) -> String {
    // Stable index only. Authorization always requires a fresh unique offer.
    format!("{:x}", Sha1::digest(identity.as_bytes()))
}
/// A worker can only populate the declared fields of the matching selector.
#[derive(Deserialize)]
struct Reading {
    source: String,
    #[serde(flatten)]
    sample: Measurement,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "lowercase")]
enum Measurement {
    Warming,
    Unavailable,
    Ok {
        value: serde_json::Number,
        unit: String,
        timestamp: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        maximum: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        process: Option<String>,
    },
}

fn measurement(raw: &str, selector: &str) -> Measurement {
    let Ok(Reading { source, sample }) = serde_json::from_str(raw) else {
        return Measurement::Unavailable;
    };
    if key(&source) != selector {
        return Measurement::Unavailable;
    }
    if let Measurement::Ok {
        ref value,
        ref unit,
        ref process,
        ..
    } = sample
        && (value.is_f64()
            || unit.len() > 24
            || unit.chars().any(char::is_control)
            || process
                .as_ref()
                .is_some_and(|p| p.len() > 192 || p.chars().any(char::is_control)))
    {
        return Measurement::Unavailable;
    }
    sample
}

fn card(item: &Item, progress: bool) -> Value {
    let h = &item.presentation_hints;
    json!({"title":clean(&h.primary),"glyph":clean(&h.glyph),
        "details":h.supporting.iter().chain(h.trailing.iter()).take(4).map(|s| clean(s)).collect::<Vec<_>>(),
        "progress":h.gauges.meter.as_ref().filter(|_|progress).map(|m|m.permille)})
}
fn reason(u: Unavailable) -> &'static str {
    match u {
        Unavailable::NotRunning | Unavailable::NotInstalled => "Offline",
        Unavailable::NotApplicable => "Stale",
        Unavailable::TimedOut => "TimedOut",
        Unavailable::Disabled => "Denied",
        Unavailable::Failed => "UnknownOutcome",
    }
}
fn argument(schema: Schema, v: &Value) -> Result<Option<String>> {
    match schema {
        Schema::None | Schema::Confirmation if v.is_null() => Ok(None),
        Schema::Text => v
            .as_str()
            .filter(|s| s.len() <= 256 && !s.contains(char::is_control))
            .map(|s| Some(s.into()))
            .ok_or("InvalidArgument"),
        Schema::Boolean => v
            .as_bool()
            .map(|b| Some(b.to_string()))
            .ok_or("InvalidArgument"),
        Schema::Delta | Schema::Value => {
            let n = v
                .as_i64()
                .filter(|v| (-100000..=100000).contains(v))
                .ok_or("InvalidArgument")?;
            let sign = match schema {
                Schema::Delta if n > 0 => "+",
                Schema::Delta if n < 0 => "-",
                Schema::Value if n >= 0 => "",
                _ => return Err("InvalidArgument"),
            };
            Ok(Some(format!(
                "{sign}{}.{:03}",
                n.abs() / 1000,
                n.abs() % 1000
            )))
        }
        _ => Err("InvalidArgument"),
    }
}
struct Feed {
    core: Core,
    events: Receiver<IntegratorEvent>,
    card: CardKey,
}
impl Drop for Feed {
    fn drop(&mut self) {
        self.core.reset_session();
    }
}
impl Feed {
    fn open(mut core: Core, card: CardKey) -> Option<Self> {
        let events = core.take_event_receiver()?;
        core.report_visibility(VisibilityReport {
            cards: [card.clone()].into(),
            context_panel: false,
        });
        Some(Self { core, events, card })
    }
    fn sample(&mut self) -> Option<Value> {
        for event in self.events.try_iter().take(64) {
            self.core.handle_event(event);
        }
        let Ok(window) = self.core.take_surface_field(&self.card, "window")? else {
            return Some(Value::Null);
        };
        let mut parts = window.split_whitespace().map(str::parse::<u16>);
        let (rms, peak, clip) = (
            parts.next()?.ok()?,
            parts.next()?.ok()?,
            parts.next()?.ok()?,
        );
        (rms <= 1000 && peak <= 1000 && clip <= 1 && parts.next().is_none())
            .then(|| json!([rms, peak, clip == 1]))
    }
}
struct Binding {
    meter: Option<(MeterView, MeterLevel)>,
    feed: Option<Feed>,

    selector: Selector,
    revision: u64,
    live: Option<String>,
    measure: bool,
    watch: bool,
    image: Option<(u64, std::path::PathBuf)>,
    challenge: Option<(u64, Instant, String)>,
}
struct Candidate(Instant, Selector, String);
#[derive(Default)]
pub(crate) struct Surface {
    epoch: u64,
    last: u64,
    serial: u64,
    progress: bool,
    images: bool,
    measurements: bool,
    meters: bool,
    next_sample: Option<Instant>,
    views: BTreeMap<String, View>,
    bindings: BTreeMap<u16, Binding>,
    candidates: BTreeMap<u64, Candidate>,
    more: Option<(u64, String, usize, Instant)>,
}
impl Surface {
    pub fn new(epoch: u64) -> Self {
        Self {
            epoch,
            ..Default::default()
        }
    }
    fn view(&mut self, host: &dyn Host, name: &str) -> Result<&mut View> {
        if !self.views.contains_key(name) {
            let domain = host.surface(name).ok_or("Denied")?;
            let mut core = (domain.open)();
            let events = core.take_event_receiver();
            self.views.insert(
                name.into(),
                View {
                    refresh: Instant::now(),
                    domain,
                    core,
                    events,
                },
            );
        }
        Ok(self.views.get_mut(name).unwrap())
    }
    fn binding(&mut self, id: u16, revision: u64) -> Result<&mut Binding> {
        self.bindings
            .get_mut(&id)
            .filter(|b| b.revision == revision)
            .ok_or("Stale")
    }
    fn resolve(&mut self, host: &dyn Host, s: &Selector) -> Result<(Item, String)> {
        let view = self.view(host, &s.domain)?;
        let mut hits = view.core.surface_items().into_iter().filter_map(|item| {
            let (stable, live) = (view.domain.identify)(&item)?;
            (key(&stable) == s.key).then_some((item, live))
        });
        let first = hits.next().ok_or("Missing")?;
        if hits.next().is_some() {
            return Err("Ambiguous");
        }
        Ok(first)
    }
    fn snapshot(&mut self, host: &dyn Host, id: u16, rev: u64, read: bool) -> Result<Value> {
        let selector = self.binding(id, rev)?.selector.clone();
        let resolved = self.resolve(host, &selector);
        let images = self.images;
        self.serial += 1;
        let handle = self.serial;
        let b = self.binding(id, rev)?;
        let mut result = json!({"binding":id,"revision":rev,"selector":selector});
        let (item, live) = match resolved {
            Ok(pair) => pair,
            Err(e) => {
                b.feed = None;
                b.live = None;
                b.challenge = None;
                b.image = None;
                result["status"] = json!(e);
                return Ok(result);
            }
        };
        if b.live.as_ref() != Some(&live) {
            b.feed = None;
            b.challenge = None;
            b.live = None;
        }
        if read {
            b.live = Some(live)
        }
        result["status"] = json!(if b.live.is_some() {
            "Ready"
        } else {
            "ReadRequired"
        });
        if b.meter.is_none()
            && b.live.is_some()
            && let Some(level) = host.surface(&b.selector.domain).and_then(|d| d.level)
        {
            result["level"] = json!(level(&item));
        }
        if let Some((open, level)) = b.meter
            && b.live.is_some()
        {
            if b.feed.is_none()
                && let Some((core, card)) = open(&item)
            {
                b.feed = Feed::open(core, card);
            }
            if b.feed.is_some() {
                result["level"] = json!(level(&item));
            }
        }
        if images && let Some(v) = &item.presentation_hints.visual {
            if b.image.as_ref().is_none_or(|(_, path)| *path != v.image) {
                b.image = Some((handle, v.image.clone()));
            }
            result["image"] = json!(b.image.as_ref().map(|v| v.0));
        } else {
            b.image = None;
        }
        let measuring = b.measure;
        result["card"] = card(&item, self.progress);
        let view = self.view(host, &selector.domain)?;
        if measuring {
            let sample = view
                .core
                .surface_field(&CardKey::Item(item.identity.clone()), "measure")
                .map(|raw| measurement(raw, &selector.key))
                .unwrap_or(Measurement::Warming);
            result["measure"] = json!(sample);
        }
        let offers = view.core.actions_for(&[item]);
        let mut actions = vec![];
        for &(name, schema) in view.domain.actions {
            let Some(a) = offers.iter().find(|a| {
                a.id == ActionId::from_str(name) && matches!(a.performer, Performer::Integrator)
            }) else {
                continue;
            };
            if !matches!(
                (&a.argument, schema),
                (None, Schema::None)
                    | (
                        Some(ArgumentRequirement::Selection { .. }),
                        Schema::Candidate
                    )
                    | (
                        Some(ArgumentRequirement::Confirmation),
                        Schema::Confirmation
                    )
                    | (
                        Some(ArgumentRequirement::Text { .. }),
                        Schema::Text | Schema::Boolean | Schema::Delta | Schema::Value
                    )
            ) {
                continue;
            }
            let mut action = json!({"id":name,"label":clean(&a.label),"glyph":clean(&a.glyph),"schema":schema,"reason":a.unavailable.clone().map(reason)});
            if matches!(schema, Schema::Delta | Schema::Value) {
                action["limits"] = json!({"min":if matches!(schema,Schema::Delta){-100000}else{0},"max":100000,"unit":"%","scale":1000});
            }
            actions.push(action);
        }
        result["actions"] = json!(actions);
        Ok(result)
    }
    fn invoke(
        &mut self,
        host: &dyn Host,
        id: u16,
        rev: u64,
        name: String,
        value: Value,
        confirmed: bool,
    ) -> Result<Value> {
        let snapshot = self.snapshot(host, id, rev, false)?;
        let b = self.binding(id, rev)?;
        let live = b.live.clone().ok_or("Stale")?;
        let selector = b.selector.clone();
        let offer = snapshot["actions"]
            .as_array()
            .and_then(|a| a.iter().find(|a| a["id"] == name))
            .ok_or("Unsupported")?;
        if !offer["reason"].is_null() {
            return Err("Denied");
        }
        let view = self.view(host, &selector.domain)?;
        let schema = view
            .domain
            .actions
            .iter()
            .find(|a| a.0 == name)
            .ok_or("Denied")?
            .1;
        let selected = if matches!(schema, Schema::Candidate) {
            let token = value.as_u64().ok_or("InvalidArgument")?;
            let Candidate(_, s, live) = self
                .candidates
                .remove(&token)
                .filter(|c| c.0.elapsed() < Duration::from_secs(30))
                .ok_or("Stale")?;
            let (item, current) = self.resolve(host, &s)?;
            if live != current {
                return Err("Stale");
            }
            Some(item)
        } else {
            None
        };
        let text = if selected.is_some() {
            None
        } else {
            argument(schema, &value)?
        };
        if matches!(schema, Schema::Confirmation) && !confirmed {
            self.serial += 1;
            let challenge = self.serial;
            self.binding(id, rev)?.challenge = Some((challenge, Instant::now(), name));
            return Ok(json!({"challenge":challenge}));
        }
        let view = self.view(host, &selector.domain)?;
        let identify = view.domain.identify;
        let outcome = view
            .core
            .surface_invoke(
                |item| identify(item).is_some_and(|(stable, _)| key(&stable) == selector.key),
                |item| identify(item).is_some_and(|(_, current)| current == live),
                &ActionId::from_str(&name),
                selected
                    .as_ref()
                    .map(Argument::Item)
                    .or_else(|| text.as_deref().map(Argument::Text)),
                confirmed,
            )
            .map_err(reason)?;
        match outcome {
            Outcome::Succeeded => Ok(json!({"status":"Succeeded"})),
            Outcome::SubjectGone => Err("Stale"),
            _ => Err("UnknownOutcome"),
        }
    }
    fn apply(&mut self, host: &dyn Host, call: Call) -> Result<Value> {
        use Operation::*;
        let first = self.last == 0;
        if call.id <= self.last {
            return Err("InvalidRequest");
        }
        self.last = call.id;
        if first {
            let SurfaceHello { versions, features } = call.op else {
                return Err("HandshakeRequired");
            };
            if call.epoch.is_some() || !versions.contains(&1) {
                return Err("UnsupportedVersion");
            }
            self.progress = features.iter().any(|s| s == "progress");
            self.meters = features.iter().any(|s| s == "meter");
            self.images = features.iter().any(|s| s == "rgba64");
            let mut accepted = vec![];
            self.measurements = features.iter().any(|s| s == "measure");
            if self.measurements {
                accepted.push("measure");
            }
            if self.meters {
                accepted.push("meter")
            }
            if self.images {
                accepted.push("rgba64")
            }
            if self.progress {
                accepted.push("progress")
            }
            return Ok(json!({"version":1,"epoch":self.epoch,"features":accepted}));
        }
        if call.epoch != Some(self.epoch) {
            return Err("Stale");
        }
        match call.op {
            SurfaceHello { .. } => Err("InvalidRequest"),
            Discover {
                domain,
                continuation,
            } => {
                let offset = if let Some(token) = continuation {
                    self.more
                        .take()
                        .filter(|(id, d, _, t)| {
                            *id == token && d == &domain && t.elapsed() < Duration::from_secs(30)
                        })
                        .ok_or("Stale")?
                        .2
                } else {
                    0
                };
                let view = self.view(host, &domain)?;
                let measurements = view.domain.measurements;
                let identify = view.domain.identify;
                let items = view.core.surface_items();
                let mut list = vec![];
                self.candidates
                    .retain(|_, c| c.0.elapsed() < Duration::from_secs(30));
                self.more = None;
                for (position, item) in items.iter().enumerate().skip(offset) {
                    self.serial += 1;
                    if list.len() == 32 {
                        self.more = Some((self.serial, domain.clone(), position, Instant::now()));
                        break;
                    }
                    let Some((stable, live)) = identify(item) else {
                        continue;
                    };
                    let selector = Selector {
                        domain: domain.clone(),
                        version: 1,
                        key: key(&stable),
                    };
                    if self.candidates.len() >= 256 {
                        self.candidates.pop_first();
                    }
                    let mut row = json!({"candidate":self.serial,"persistent":true,"card":card(item,self.progress)});
                    if measurements && self.measurements {
                        // The same opaque selector as Bind. Avoid reopening the whole
                        // catalogue once for each picker row. Bind still re-resolves it.
                        row["selector"] = json!(selector);
                        for field in ["category", "device"] {
                            let name =
                                manifold_vocab::AttributeName::new(format!("measurement-{field}"));
                            if let Some(manifold_vocab::Attribute::Text(text)) =
                                item.attributes.get(&name)
                            {
                                row[field] = json!(clean(text));
                            }
                        }
                    }
                    self.candidates
                        .insert(self.serial, Candidate(Instant::now(), selector, live));
                    list.push(row);
                }
                Ok(json!({"items":list,"continuation":self.more.as_ref().map(|v|v.0)}))
            }
            Bind {
                binding,
                candidate,
                selector,
            } => {
                if self.bindings.len() >= 64 && !self.bindings.contains_key(&binding) {
                    return Err("Busy");
                }
                let selector = match (candidate, selector) {
                    (Some(c), None) => {
                        let Candidate(_, s, live) = self
                            .candidates
                            .remove(&c)
                            .filter(|v| v.0.elapsed() < Duration::from_secs(30))
                            .ok_or("Stale")?;
                        if self.resolve(host, &s)?.1 != live {
                            return Err("Stale");
                        }
                        s
                    }
                    (None, Some(s))
                        if s.version == 1
                            && s.key.len() == 40
                            && s.key.bytes().all(|b| b.is_ascii_hexdigit())
                            && host.surface(&s.domain).is_some() =>
                    {
                        s
                    }
                    _ => return Err("InvalidArgument"),
                };
                self.serial += 1;
                self.bindings.insert(
                    binding,
                    Binding {
                        selector,
                        revision: self.serial,
                        live: None,
                        watch: false,
                        measure: false,
                        meter: None,
                        feed: None,
                        image: None,
                        challenge: None,
                    },
                );
                self.snapshot(host, binding, self.serial, true)
            }
            Watch {
                binding,
                revision,
                fields,
            } => {
                if fields.iter().any(|s| {
                    s != "card"
                        && (s != "measure" || !self.measurements)
                        && (s != "progress" || !self.progress)
                        && (!self.meters || !matches!(s.as_str(), "meter" | "mic-meter"))
                }) {
                    return Err("Unsupported");
                }
                let output = fields.iter().any(|s| s == "meter");
                let input = fields.iter().any(|s| s == "mic-meter");
                let b = self.binding(binding, revision)?;
                let meter = if output || input {
                    let (mic, open, level) = host
                        .surface(&b.selector.domain)
                        .and_then(|d| d.meter)
                        .ok_or("Denied")?;
                    if input != mic || input == output {
                        return Err("Denied");
                    }
                    Some((open, level))
                } else {
                    None
                };
                if meter.is_none() {
                    b.feed = None;
                }
                let measure = fields.iter().any(|s| s == "measure");
                if measure
                    && !host
                        .surface(&b.selector.domain)
                        .is_some_and(|d| d.measurements)
                {
                    return Err("Denied");
                }
                b.measure = measure;
                b.meter = meter;
                b.watch = !fields.is_empty();
                self.snapshot(host, binding, revision, false)
            }
            Read { binding, revision } => self.snapshot(host, binding, revision, true),
            Invoke {
                binding,
                revision,
                action,
                argument,
            } => self.invoke(host, binding, revision, action, argument, false),
            Confirm {
                binding,
                revision,
                challenge,
                accept,
            } => {
                let (_, _, name) = self
                    .binding(binding, revision)?
                    .challenge
                    .take()
                    .filter(|(c, t, _)| *c == challenge && t.elapsed() < Duration::from_secs(15))
                    .ok_or("Stale")?;
                if !accept {
                    return Ok(json!({"status":"Cancelled"}));
                }
                self.invoke(host, binding, revision, name, Value::Null, true)
            }
            Release { binding, revision } => {
                if self.bindings.contains_key(&binding) {
                    self.binding(binding, revision)?;
                    self.bindings.remove(&binding);
                }
                Ok(json!({"status":"Released"}))
            }
            Image {
                binding,
                revision,
                handle,
            } => {
                let (_, path) = self
                    .binding(binding, revision)?
                    .image
                    .as_ref()
                    .filter(|v| v.0 == handle)
                    .ok_or("Stale")?;
                let pixels = host
                    .raster(path)
                    .filter(|p| p.len() == 64 * 64 * 4)
                    .ok_or("Missing")?;
                let hex = pixels
                    .iter()
                    .fold(String::with_capacity(32768), |mut s, b| {
                        use std::fmt::Write;
                        let _ = write!(s, "{b:02x}");
                        s
                    });
                Ok(json!({"rgba":hex}))
            }
            Close => Ok(json!({"status":"Closed"})),
        }
    }
    pub fn call(&mut self, host: &dyn Host, call: Call) -> (Value, bool) {
        let id = call.id;
        let opening = self.last == 0;
        let close = matches!(call.op, Operation::Close);
        let result = self.apply(host, call);
        self.views.retain(|name, view| {
            let mut cards = std::collections::BTreeSet::new();
            let mut keep = false;
            for b in self
                .bindings
                .values()
                .filter(|b| b.watch && b.selector.domain == *name)
            {
                keep = true;
                for i in view.core.top_layer().items() {
                    // A card snapshot never subscribes to live graph or meter
                    // data. The negotiated meter watch owns its own visible lease.
                    if !b.measure
                        && i.presentation_hints.bound_slots.iter().any(|b| {
                            matches!(
                                b.slot,
                                manifold_vocab::CardSlot::Series | manifold_vocab::CardSlot::Meter
                            )
                        })
                    {
                        continue;
                    }
                    if (view.domain.identify)(i).is_some_and(|(s, _)| key(&s) == b.selector.key) {
                        cards.insert(CardKey::Item(i.identity.clone()));
                    }
                }
            }
            if keep {
                view.core.report_visibility(VisibilityReport {
                    cards,
                    context_panel: false,
                })
            }
            keep
        });
        match result {
            Ok(data) => (json!({"id":id,"result":data}), close),
            Err(error) => (
                json!({"id":id,"error":error}),
                opening || error == "InvalidRequest",
            ),
        }
    }
    pub fn sampling(&self) -> bool {
        self.bindings.values().any(|b| b.feed.is_some())
    }
    pub fn samples(&mut self) -> Option<Value> {
        let now = Instant::now();
        if !self.sampling() || self.next_sample.is_some_and(|t| t > now) {
            return None;
        }
        self.next_sample = Some(now + Duration::from_millis(40));
        let rows: Vec<_> = self
            .bindings
            .iter_mut()
            .filter_map(|(id, b)| {
                let values = b.feed.as_mut()?.sample()?;
                Some(json!([id, b.revision, values]))
            })
            .collect();
        (!rows.is_empty()).then(|| json!({"meters":rows}))
    }
    pub fn changes(&mut self) -> Vec<(u16, u64)> {
        let mut changed = vec![];
        for (name, view) in &mut self.views {
            // A missing measurement has no event producer. Re-resolve on
            // the inventory cadence even if every watched device is gone.
            let mut dirty =
                view.domain.measurements && view.refresh.elapsed() >= Duration::from_secs(60);
            if dirty {
                view.refresh = Instant::now();
            }
            if let Some(events) = &view.events {
                for event in events.try_iter().take(64) {
                    dirty |= view.core.handle_event(event)
                }
            }
            dirty |= view.core.run_due_live_reruns();
            if dirty {
                changed.extend(
                    self.bindings
                        .iter()
                        .filter(|(_, b)| b.watch && b.selector.domain == *name)
                        .map(|(id, b)| (*id, b.revision)),
                );
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measurement_never_follows_a_reused_slot() {
        let raw = r#"{"source":"old","status":"ok","value":0,"timestamp":42,"unit":"B","extra":"secret"}"#;
        assert!(matches!(
            measurement(raw, &key("new")),
            Measurement::Unavailable
        ));
        let public = json!(measurement(raw, &key("old")));
        assert_eq!(
            public,
            json!({"status":"ok","value":0,"timestamp":42,"unit":"B"})
        );
    }

    #[test]
    fn argument_domains_are_disjoint_and_bounded() {
        assert_eq!(
            argument(Schema::Delta, &json!(-1)).unwrap().as_deref(),
            Some("-0.001")
        );
        assert_eq!(
            argument(Schema::Value, &json!(100000)).unwrap().as_deref(),
            Some("100.000")
        );
        assert!(argument(Schema::Delta, &json!(0)).is_err());
        assert!(argument(Schema::Value, &json!(-1)).is_err());
        assert!(argument(Schema::Boolean, &json!("true")).is_err());
        assert!(argument(Schema::Boolean, &json!(true)).is_ok());
        assert!(argument(Schema::Text, &json!("x".repeat(257))).is_err());
        assert!(argument(Schema::Text, &json!("\n")).is_err());
        assert!(argument(Schema::None, &json!(false)).is_err());
    }

    #[test]
    fn unknown_fields_and_duplicate_keys_never_enter_the_session() {
        for input in [
            r#"{"id":1,"id":2,"op":"Close"}"#,
            r#"{"id":1,"op":{"SurfaceHello":{"versions":[1],"features":[],"environment":[]}}}"#,
            r#"{"id":1,"op":{"Discover":{"domain":"counter","provider":"counter"}}}"#,
        ] {
            assert!(serde_json::from_str::<Call>(input).is_err());
        }
    }
}
