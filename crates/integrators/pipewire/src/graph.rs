//! One native observation. Proxies and their listeners never leave this thread.
use crate::gain::Controls;
use manifold_protocols::*;
use manifold_vocab::Unavailable;
use pipewire as pw;
use pw::{
    permissions::PermissionFlags as Rights,
    spa::{
        param::{ParamInfoFlags, ParamType},
        pod::{Object, Pod, Value, deserialize::PodDeserializer, serialize::PodSerializer},
    },
    types::ObjectType,
};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    io::Cursor,
    rc::Rc,
    time::{Duration, Instant},
};

#[derive(Default)]
struct Activity {
    profile: Option<String>,
    client: Option<u32>,
    media: Option<String>,
    virtual_node: Option<bool>,
    running: bool,
    monitor: bool,
    application: Option<String>,
    application_id: Option<String>,
}
struct Sink {
    activity: Rc<RefCell<Activity>>,
    _listener: pw::node::NodeListener,
    proxy: pw::node::Node,
    controls: Rc<RefCell<Controls>>,
    writable: bool,
}

#[derive(Default)]
struct Defaults {
    configured_input: Option<NodeKey>,
    effective_input: Option<NodeKey>,
    configured: Option<NodeKey>,
    effective: Option<NodeKey>,
}

struct Metadata {
    _listener: pw::metadata::MetadataListener,
    proxy: pw::metadata::Metadata,
    defaults: Rc<RefCell<Defaults>>,
    writable: bool,
}

struct Node {
    target: AudioTarget,
    class: NodeClass,
    description: String,
    device: Option<u32>,
    virtual_node: bool,
    sink: Option<Sink>,
}

pub(super) fn properties<const N: usize>(
    props: &pw::spa::utils::dict::DictRef,
    keys: [&str; N],
) -> Option<[String; N]> {
    keys.into_iter()
        .map(|k| props.get(k).filter(|s| !s.is_empty()).map(str::to_owned))
        .collect::<Option<Vec<_>>>()?
        .try_into()
        .ok()
}
struct ClientInfo {
    identity: Rc<RefCell<Option<[String; 2]>>>,
    _listener: pw::client::ClientListener,
    _proxy: pw::client::Client,
}
impl ClientInfo {
    fn bind(proxy: pw::client::Client) -> Self {
        let identity = Rc::new(RefCell::new(None));
        let target = identity.clone();
        let listener = proxy
            .add_listener_local()
            .info(move |i| {
                if let Some(p) = i.props() {
                    *target.borrow_mut() =
                        properties(p, ["application.name", "application.process.binary"]);
                }
            })
            .register();
        Self {
            identity,
            _listener: listener,
            _proxy: proxy,
        }
    }
}
#[derive(Default)]
struct State {
    clients: BTreeMap<u32, ClientInfo>,
    settings: manifold_integrator_wireplumber::Settings,
    device_controls: BTreeMap<u32, crate::device::Device>,
    devices: BTreeMap<u32, AudioDevice>,
    nodes: BTreeMap<u32, Node>,
    links: BTreeMap<u32, (u32, u32)>,
    metadata: BTreeMap<u32, Metadata>,
}

impl State {
    fn metadata(&self) -> Option<&Metadata> {
        (self.metadata.len() == 1)
            .then(|| self.metadata.values().next())
            .flatten()
    }

    // Only an opaque index crosses the worker boundary. Never publish a serial
    // or use a partial match when the parent/client information is absent.
    fn binding_digest(&self, node: &Node, a: &Activity) -> Option<String> {
        use sha1::{Digest, Sha1};
        let parts = match node.class {
            NodeClass::Input => {
                let [vendor, product, serial] =
                    self.device_controls.get(&node.device?)?.identity()?;
                vec![vendor, product, serial, a.profile.clone()?]
            }
            NodeClass::Playback => {
                let [app, binary] = self.clients.get(&a.client?)?.identity.borrow().clone()?;
                vec![app, binary, a.media.clone()?, node.target.key.0.clone()]
            }
            _ => return None,
        };
        Some(format!(
            "{:x}",
            Sha1::digest(serde_json::to_vec(&parts).ok()?)
        ))
    }
    fn snapshot(&self) -> AudioGraph {
        let mut graph = AudioGraph {
            settings: self.settings.inventory(),
            devices: self
                .devices
                .iter()
                .map(|(id, device)| {
                    let mut d = device.clone();
                    if let Some(proxy) = self.device_controls.get(id) {
                        d.choices = proxy.choices();
                    }
                    d
                })
                .collect(),
            ..Default::default()
        };
        if let Some(meta) = self.metadata() {
            let d = meta.defaults.borrow();
            graph.configured_input = d.configured_input.clone();
            graph.effective_input = d.effective_input.clone();
            graph.configured_default = d.configured.clone();
            graph.effective_default = d.effective.clone();
        }
        let mut reverse = BTreeMap::<u32, Vec<u32>>::new();
        let mut edges = BTreeMap::<u32, Vec<u32>>::new();
        for &(a, b) in self.links.values() {
            if let (Some(from), Some(to)) = (self.nodes.get(&a), self.nodes.get(&b)) {
                graph.links.push(AudioLink {
                    from: from.target.live,
                    to: to.target.live,
                });
                reverse.entry(b).or_default().push(a);
                edges.entry(a).or_default().push(b);
            }
        }
        let mut counts = BTreeMap::new();
        for node in self
            .nodes
            .values()
            .filter(|n| matches!(n.class, NodeClass::Output | NodeClass::Input))
        {
            *counts
                .entry((node.class == NodeClass::Input, &node.target.key.0))
                .or_insert(0usize) += 1;
        }
        for (&id, node) in &self.nodes {
            let trace = |edges: &BTreeMap<u32, Vec<u32>>, class| {
                let mut seen = BTreeSet::from([id]);
                let mut queue = vec![id];
                let mut downstream = vec![];
                while let Some(at) = queue.pop() {
                    for &next in edges.get(&at).into_iter().flatten() {
                        if seen.insert(next) {
                            if self.nodes[&next].class == class {
                                downstream.push(self.nodes[&next].target.live)
                            } else {
                                queue.push(next);
                            }
                        }
                    }
                }
                downstream
            };
            let mut item = AudioNode {
                binding_digest: None,
                cyclic: cyclic(id, &edges),
                gain: None,
                channels: vec![],
                target: node.target.clone(),
                class: node.class,
                description: node.description.clone(),
                device: node
                    .device
                    .and_then(|d| self.devices.get(&d))
                    .map(|d| d.live),
                virtual_node: node.virtual_node,
                downstream: trace(&edges, NodeClass::Output),
                sources: trace(&reverse, NodeClass::Input),
                running: false,
                monitor: false,
                application: None,
                application_id: None,
                milli_percent: None,
                muted: None,
                capabilities: AudioCapabilities::default(),
            };
            if let Some(sink) = &node.sink {
                let controls = sink.controls.borrow();
                item.channels = controls.layout();
                item.gain = controls.linear_gain();
                item.milli_percent = controls.level();
                item.muted = controls.mute;
                let activity = sink.activity.borrow();
                item.binding_digest = self.binding_digest(node, &activity);
                item.running = activity.running;
                item.virtual_node = activity.virtual_node.unwrap_or(node.virtual_node);
                item.monitor = activity.monitor;
                item.application = activity.application.clone();
                item.application_id = activity.application_id.clone();
                let stream = matches!(node.class, NodeClass::Playback | NodeClass::Capture);
                if stream
                    || counts.get(&(node.class == NodeClass::Input, &node.target.key.0)) == Some(&1)
                {
                    let metadata = self.metadata().is_some_and(|m| m.writable);
                    item.capabilities = AudioCapabilities {
                        stereo_levels: controls.stereo_levels(),
                        write_level: sink.writable
                            && controls.writable
                            && controls.level_writable
                            && item.milli_percent.is_some(),
                        write_mute: sink.writable
                            && controls.writable
                            && controls.mute_writable
                            && controls.mute.is_some(),
                        make_default: !stream && metadata,
                        movable: stream && metadata && !activity.monitor,
                    };
                }
            }
            graph.nodes.push(item);
        }
        graph
    }

    fn apply(&self, request: &AudioRequest) -> Result<(), Unavailable> {
        if settings_command(request) {
            return self.settings.apply(request);
        }
        if let Some(application) = &request.associated_application
            && !self
                .snapshot()
                .volume_targets(application)
                .iter()
                .any(|n| n.target == request.target)
        {
            return Err(Unavailable::NotApplicable);
        }
        if matches!(
            request.command,
            AudioCommand::SetProfile(_) | AudioCommand::SetPort { .. }
        ) && request.group.is_none()
        {
            let (id, _) = self
                .devices
                .iter()
                .find(|(_, d)| d.live == request.target.live)
                .ok_or(Unavailable::NotApplicable)?;
            return self
                .device_controls
                .get(id)
                .ok_or(Unavailable::NotApplicable)?
                .apply(request);
        }
        let (&id, node) = self
            .nodes
            .iter()
            .find(|(_, n)| n.target == request.target)
            .ok_or(Unavailable::NotApplicable)?;
        if let Some(group) = &request.group {
            if !matches!(node.class, NodeClass::Playback | NodeClass::Capture)
                || !matches!(
                    request.command,
                    AudioCommand::SetLevel(_)
                        | AudioCommand::StepLevel(_)
                        | AudioCommand::SetMute(_)
                )
            {
                return Err(Unavailable::NotApplicable);
            }
            let mut members = self
                .nodes
                .values()
                .filter(|n| {
                    n.class == node.class
                        && n.sink.as_ref().is_some_and(|s| {
                            let activity = s.activity.borrow();
                            !activity.monitor
                                && activity.application_id.as_ref() == Some(&group.application)
                        })
                })
                .collect::<Vec<_>>();
            members.sort_by_key(|n| n.target.live.serial);
            if !group.serials.contains(&node.target.live.serial)
                || members
                    .iter()
                    .map(|n| n.target.live.serial)
                    .ne(group.serials.iter().copied())
            {
                return Err(Unavailable::NotApplicable);
            }
            // Validate the entire frozen membership and serialize every change
            // before issuing the first write. PipeWire has no multi-node transaction.
            let changes = members
                .iter()
                .map(|n| {
                    let sink = n.sink.as_ref().ok_or(Unavailable::NotApplicable)?;
                    Ok((sink, prepare(sink, request.command)?))
                })
                .collect::<Result<Vec<_>, Unavailable>>()?;
            for (sink, bytes) in changes {
                write(sink, &bytes)?;
            }
            return Ok(());
        }
        let endpoint = matches!(node.class, NodeClass::Output | NodeClass::Input);
        if endpoint
            && self
                .nodes
                .values()
                .filter(|n| n.class == node.class && n.target.key == node.target.key)
                .count()
                != 1
        {
            return Err(Unavailable::NotApplicable);
        }
        let sink = node.sink.as_ref().ok_or(Unavailable::NotApplicable)?;
        if let AudioCommand::MoveTo(target) = request.command {
            let class = match node.class {
                NodeClass::Playback => NodeClass::Output,
                NodeClass::Capture => NodeClass::Input,
                _ => return Err(Unavailable::NotApplicable),
            };
            if sink.activity.borrow().monitor
                || !self
                    .nodes
                    .values()
                    .any(|n| n.class == class && n.target.live == target)
            {
                return Err(Unavailable::NotApplicable);
            }
            let meta = self
                .metadata()
                .filter(|m| m.writable)
                .ok_or(Unavailable::NotApplicable)?;
            meta.proxy.set_property(
                id,
                "target.object",
                Some("Spa:Id"),
                Some(&target.serial.to_string()),
            );
            return Ok(());
        }
        if request.command == AudioCommand::MakeDefault {
            if !endpoint {
                return Err(Unavailable::NotApplicable);
            }
            let meta = self
                .metadata()
                .filter(|m| m.writable)
                .ok_or(Unavailable::NotApplicable)?;
            let json = serde_json::json!({"name":request.target.key.0}).to_string();
            meta.proxy.set_property(
                0,
                if node.class == NodeClass::Input {
                    "default.configured.audio.source"
                } else {
                    "default.configured.audio.sink"
                },
                Some("Spa:String:JSON"),
                Some(&json),
            );
            return Ok(());
        }
        write(sink, &prepare(sink, request.command)?)
    }
}
fn cyclic(start: u32, edges: &BTreeMap<u32, Vec<u32>>) -> bool {
    let mut pending = vec![start];
    let mut seen = BTreeSet::new();
    while let Some(node) = pending.pop() {
        if !seen.insert(node) {
            continue;
        }
        if let Some(next) = edges.get(&node) {
            if next.contains(&start) {
                return true;
            }
            pending.extend(next.iter().copied());
        }
    }
    false
}

fn prepare(sink: &Sink, command: AudioCommand) -> Result<Vec<u8>, Unavailable> {
    if !sink.writable {
        return Err(Unavailable::NotApplicable);
    }
    let change = sink
        .controls
        .borrow()
        .change(command)
        .ok_or(Unavailable::NotApplicable)?;
    encode(change)
}
fn encode(change: pw::spa::pod::Property) -> Result<Vec<u8>, Unavailable> {
    let props = Value::Object(Object {
        type_: pw::spa::sys::SPA_TYPE_OBJECT_Props,
        id: ParamType::Props.as_raw(),
        properties: vec![change],
    });
    let (bytes, _) = PodSerializer::serialize(Cursor::new(Vec::new()), &props)
        .map_err(|_| Unavailable::Failed)?;
    Pod::from_bytes(bytes.get_ref()).ok_or(Unavailable::Failed)?;
    Ok(bytes.into_inner())
}
fn write(sink: &Sink, bytes: &[u8]) -> Result<(), Unavailable> {
    let pod = Pod::from_bytes(bytes).ok_or(Unavailable::Failed)?;
    sink.proxy.set_param(ParamType::Props, 0, pod);
    Ok(())
}

fn bind_sink(proxy: pw::node::Node, writable: bool) -> Sink {
    let controls = Rc::new(RefCell::new(Controls::default()));
    let activity = Rc::new(RefCell::new(Activity::default()));
    let current = activity.clone();
    let info_controls = controls.clone();
    let params = controls.clone();
    let listener = proxy
        .add_listener_local()
        .info(move |info| {
            let mut a = current.borrow_mut();
            a.running = matches!(info.state(), pw::node::NodeState::Running);
            if let Some(p) = info.props() {
                a.virtual_node = p.get("node.virtual").map(|v| matches!(v, "true" | "1"));
                a.profile = p
                    .get("device.profile.name")
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
                a.media = p
                    .get("media.name")
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
                a.client = p.get("client.id").and_then(|s| s.parse().ok());
                a.application = p.get("application.name").map(str::to_owned);
                a.application_id = p
                    .get("application.desktopFile")
                    .or_else(|| p.get("application.id"))
                    .filter(|v| !v.is_empty())
                    .map(|v| v.strip_suffix(".desktop").unwrap_or(v).to_owned());
                // A loopback the user declared in their own PipeWire config has
                // no application, but its node.name is declared and stable, so
                // it can be named and chosen like one. The link group alone is
                // dynamic (it carries a process id) and is not used.
                if a.application_id.is_none() && p.get("node.link-group").is_some() {
                    a.application_id = p
                        .get("node.name")
                        .filter(|n| !n.is_empty())
                        .map(|n| format!("loopback:{n}"));
                }
                a.monitor = matches!(p.get("stream.monitor"), Some("true" | "1"))
                    || matches!(p.get("media.role"), Some("Monitor" | "DSP" | "Filter"))
                    || matches!(p.get("stream.capture.sink"), Some("true" | "1"));
            }
            if info
                .change_mask()
                .contains(pw::node::NodeChangeMask::PARAMS)
            {
                info_controls.borrow_mut().writable = info.params().iter().any(|p| {
                    p.id() == ParamType::Props && p.flags().contains(ParamInfoFlags::WRITE)
                });
            }
        })
        .param(move |_, kind, _, _, pod| {
            if kind == ParamType::Props
                && let Some(pod) = pod
                && let Ok((_, Value::Object(props))) =
                    PodDeserializer::deserialize_from::<Value>(pod.as_bytes())
            {
                let mut state = params.borrow_mut();
                for prop in props.properties {
                    state.observe(prop);
                }
            }
        })
        .register();
    proxy.subscribe_params(&[ParamType::Props]);
    proxy.enum_params(0, Some(ParamType::Props), 0, u32::MAX);
    Sink {
        activity,
        _listener: listener,
        proxy,
        controls,
        writable,
    }
}

fn bind_defaults(proxy: pw::metadata::Metadata, writable: bool) -> Metadata {
    let defaults = Rc::new(RefCell::new(Defaults::default()));
    let state = defaults.clone();
    let listener = proxy
        .add_listener_local()
        .property(move |subject, key, _, value| {
            if subject != 0 {
                return 0;
            }
            let name = value
                .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
                .and_then(|v| v["name"].as_str().map(|s| NodeKey(s.to_owned())));
            let mut d = state.borrow_mut();
            match key {
                Some("default.configured.audio.sink") => d.configured = name,
                Some("default.audio.source") => d.effective_input = name,
                Some("default.configured.audio.source") => d.configured_input = name,
                Some("default.audio.sink") => d.effective = name,
                None => *d = Defaults::default(),
                _ => {}
            }
            0
        })
        .register();
    Metadata {
        _listener: listener,
        proxy,
        defaults,
        writable,
    }
}

pub fn settings_command(request: &AudioRequest) -> bool {
    matches!(
        request.command,
        AudioCommand::SetPreference(_)
            | AudioCommand::ResetPreference
            | AudioCommand::SavePreference
            | AudioCommand::ForgetPreference
            | AudioCommand::SetDuckLevel(_)
    )
}
pub enum Change<'a> {
    One(&'a AudioRequest),
    Balance(&'a BalanceWrite),
    Scene(&'a SceneRequest),
}
fn scene_node<'a>(graph: &'a AudioGraph, change: &SceneChange) -> Option<&'a AudioNode> {
    let class = if change.input {
        NodeClass::Input
    } else {
        NodeClass::Output
    };
    let mut found = graph
        .nodes
        .iter()
        .filter(|n| n.class == class && n.target.key == change.target.key);
    let node = found.next()?;
    (node.target == change.target && found.next().is_none()).then_some(node)
}
pub fn matches_scene(graph: &AudioGraph, scene: &SceneRequest) -> bool {
    scene.0.iter().all(|change| {
        scene_node(graph, change).is_some_and(|node| {
            change
                .level
                .is_none_or(|(_, to)| node.milli_percent.is_some_and(|v| v.abs_diff(to) <= 1))
                && change.muted.is_none_or(|(_, to)| node.muted == Some(to))
        })
    })
}
impl State {
    fn apply_balance(&self, request: &BalanceWrite) -> Result<(), Unavailable> {
        let graph = self.snapshot();
        let pair = request
            .validate(&graph)
            .map_err(|_| Unavailable::NotApplicable)?;
        let gains = request.record.desired().ok_or(Unavailable::NotApplicable)?;
        let mut changes = vec![];
        for (i, n) in pair.into_iter().enumerate() {
            let sink = self
                .nodes
                .values()
                .find(|v| v.target == n.target)
                .and_then(|v| v.sink.as_ref())
                .ok_or(Unavailable::NotApplicable)?;
            let change = sink
                .controls
                .borrow()
                .balance(&request.record.bases[i], gains[i])
                .ok_or(Unavailable::NotApplicable)?;
            changes.push((sink, encode(change)?));
        }
        for (sink, pod) in changes {
            write(sink, &pod)?
        }
        Ok(())
    }
    fn apply_scene(&self, scene: &SceneRequest) -> Result<(), Unavailable> {
        if !(1..=16).contains(&scene.0.len()) {
            return Err(Unavailable::NotApplicable);
        }
        let graph = self.snapshot();
        let mut seen = BTreeSet::new();
        let mut pending = vec![];
        for change in &scene.0 {
            let node = scene_node(&graph, change).ok_or(Unavailable::NotApplicable)?;
            if !seen.insert(node.target.live.serial)
                || (change.level.is_none() && change.muted.is_none())
            {
                return Err(Unavailable::NotApplicable);
            }
            let sink = self
                .nodes
                .values()
                .find(|n| n.target == node.target)
                .and_then(|n| n.sink.as_ref())
                .ok_or(Unavailable::NotApplicable)?;
            if let Some((from, to)) = change.level {
                if !node.capabilities.write_level
                    || node.milli_percent != Some(from)
                    || to > FULL_LEVEL
                {
                    return Err(Unavailable::NotApplicable);
                }
                if from != to {
                    pending.push((1, sink, prepare(sink, AudioCommand::SetLevel(to))?))
                }
            }
            if let Some((from, to)) = change.muted {
                if !node.capabilities.write_mute || node.muted != Some(from) {
                    return Err(Unavailable::NotApplicable);
                }
                if from != to {
                    pending.push((
                        if to { 0 } else { 2 },
                        sink,
                        prepare(sink, AudioCommand::SetMute(to))?,
                    ))
                }
            }
        }
        // Preflight and encode everything before the first non-atomic write.
        // Mute first, then set levels, then unmute.
        pending.sort_by_key(|p| p.0);
        for (_, sink, bytes) in pending {
            write(sink, &bytes)?
        }
        Ok(())
    }
}

pub fn observe(
    generation: u64,
    settings: bool,
    command: Option<Change<'_>>,
    watch: Option<(pw::channel::Receiver<()>, &dyn Fn())>,
) -> Result<AudioGraph, Unavailable> {
    let fail = |_| Unavailable::Failed;
    pw::init();
    let main = pw::main_loop::MainLoopRc::new(None).map_err(fail)?;
    let properties = pw::properties::properties! {
        "module.client-node"=>"false",
        "module.client-device"=>"false",
        "module.adapter"=>"false",
        "module.session-manager"=>"false",
    };
    let context = pw::context::ContextRc::new(&main, Some(properties)).map_err(fail)?;
    let core = context
        .connect_rc(None)
        .map_err(|_| Unavailable::NotRunning)?;
    let registry = core.get_registry_rc().map_err(fail)?;
    let state = Rc::new(RefCell::new(State::default()));
    let add = state.clone();
    let remove = state.clone();
    let weak = registry.downgrade();
    let _registry = registry
        .add_listener_local()
        .global(move |global| {
            let Some(p) = global.props.as_ref() else {
                return;
            };
            let Some(registry) = weak.upgrade() else {
                return;
            };
            let id = global.id;
            let writable = global.permissions.contains(Rights::W | Rights::X);
            let number = |key| p.get(key).and_then(|v| v.parse::<u32>().ok());
            let mut graph = add.borrow_mut();
            let Some(serial) = p.get("object.serial").and_then(|v| v.parse().ok()) else {
                return;
            };
            let live = LiveObject { generation, serial };
            if settings {
                if global.type_ == ObjectType::Metadata
                    && let Some(name) = p.get("metadata.name")
                    && manifold_integrator_wireplumber::Settings::recognizes(name)
                    && let Ok(proxy) = registry.bind(global)
                {
                    graph.settings.bind(id, name, live, writable, proxy);
                }
                return;
            }
            if global.type_ == ObjectType::Metadata
                && p.get("metadata.name") == Some("default")
                && let Ok(proxy) = registry.bind(global)
            {
                graph.metadata.insert(id, bind_defaults(proxy, writable));
            }
            if global.type_ == ObjectType::Client
                // Inventory connections disappear between registry enumeration and bind.
                // They cannot own a selectable playback stream.
                && p.get("application.name") != Some("manifold-pipewire-worker")
                && let Ok(proxy) = registry.bind(global)
            {
                graph.clients.insert(id, ClientInfo::bind(proxy));
                return;
            }
            if global.type_ == ObjectType::Link
                && let (Some(a), Some(b)) = (number("link.output.node"), number("link.input.node"))
            {
                graph.links.insert(id, (a, b));
            }
            if global.type_ == ObjectType::Device && p.get("media.class") == Some("Audio/Device") {
                if let Ok(proxy) = registry.bind(global) {
                    graph
                        .device_controls
                        .insert(id, crate::device::Device::bind(proxy, writable));
                }
                graph.devices.insert(
                    id,
                    AudioDevice {
                        choices: vec![],
                        live,
                        description: p
                            .get("device.description")
                            .or_else(|| p.get("device.name"))
                            .unwrap_or("")
                            .into(),
                    },
                );
            }
            if global.type_ != ObjectType::Node {
                return;
            }
            let Some(name) = p.get("node.name").filter(|s| !s.is_empty()) else {
                return;
            };
            if name.starts_with("manifold-meter-") {
                return;
            }
            let class = match p.get("media.class") {
                Some("Audio/Sink" | "Audio/Sink/Virtual") => NodeClass::Output,
                Some("Audio/Source" | "Audio/Source/Virtual") => NodeClass::Input,
                Some("Stream/Output/Audio") => NodeClass::Playback,
                Some("Stream/Input/Audio") => NodeClass::Capture,
                Some(c) if c.starts_with("Video/") || c.contains("Midi") => return,
                _ => NodeClass::Processor,
            };
            let sink = if class != NodeClass::Processor {
                registry
                    .bind(global)
                    .ok()
                    .map(|proxy| bind_sink(proxy, writable))
            } else {
                None
            };
            graph.nodes.insert(
                id,
                Node {
                    target: AudioTarget {
                        key: NodeKey(name.into()),
                        live,
                    },
                    class,
                    description: p
                        .get("node.description")
                        .or_else(|| p.get("node.nick"))
                        .unwrap_or(name)
                        .into(),
                    device: number("device.id"),
                    virtual_node: matches!(p.get("node.virtual"), Some("true" | "1"))
                        || matches!(
                            p.get("media.class"),
                            Some("Audio/Sink/Virtual" | "Audio/Source/Virtual")
                        ),
                    sink,
                },
            );
        })
        .global_remove(move |id| {
            let mut graph = remove.borrow_mut();
            graph.clients.remove(&id);
            graph.nodes.remove(&id);
            graph.devices.remove(&id);
            graph.device_controls.remove(&id);
            graph.links.remove(&id);
            graph.metadata.remove(&id);
            graph.settings.remove(id);
        })
        .register();
    let failed = Rc::new(Cell::new(false));
    let error = failed.clone();
    let _errors = core
        .add_listener_local()
        .error(move |_, _, _, _| error.set(true))
        .register();
    let began = Instant::now();
    let sync = || {
        let seq = core.sync(0).map_err(fail)?;
        let done = Rc::new(Cell::new(false));
        let ready = done.clone();
        let _reply = core
            .add_listener_local()
            .done(move |id, s| {
                if id == pw::core::PW_ID_CORE && s == seq {
                    ready.set(true);
                }
            })
            .register();
        while !done.get() {
            if failed.get() {
                return Err(Unavailable::Failed);
            }
            if began.elapsed() > Duration::from_millis(350) {
                return Err(Unavailable::TimedOut);
            }
            main.loop_()
                .iterate(pw::loop_::Timeout::Finite(Duration::from_millis(10)));
        }
        if failed.get() {
            return Err(Unavailable::Failed);
        }
        Ok(())
    };
    sync()?;
    sync()?;
    if let Some(request) = command {
        match request {
            Change::Balance(b) => state.borrow().apply_balance(b)?,
            Change::One(r) => state.borrow().apply(r)?,
            Change::Scene(s) => state.borrow().apply_scene(s)?,
        }
        sync()?;
        sync()?;
    }
    let mut graph = state.borrow().snapshot();
    if let Some((stop, notify)) = watch {
        let stopped = Rc::new(Cell::new(false));
        let flag = stopped.clone();
        let _stop = stop.attach(main.loop_(), move |_| flag.set(true));
        // Close the race between the initial search and the first visible lease.
        notify();
        while !stopped.get() {
            main.loop_().iterate(pw::loop_::Timeout::Infinite);
            if failed.get() {
                return Err(Unavailable::NotRunning);
            }
            if stopped.get() {
                break;
            }
            let next = state.borrow().snapshot();
            if graph != next {
                graph = next;
                notify();
            }
        }
    }
    Ok(graph)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn traversal_handles_feedback_parallel_channels_and_disappearing_nodes() {
        let mut state = State::default();
        let live = |serial| LiveObject {
            generation: 7,
            serial,
        };
        for (id, class) in [
            (1, NodeClass::Playback),
            (2, NodeClass::Processor),
            (3, NodeClass::Output),
        ] {
            state.nodes.insert(
                id,
                Node {
                    target: AudioTarget {
                        key: NodeKey(id.to_string()),
                        live: live(id.into()),
                    },
                    class,
                    description: String::new(),
                    device: None,
                    virtual_node: true,
                    sink: None,
                },
            );
        }
        state.links = [(1, (1, 2)), (2, (2, 1)), (3, (2, 3)), (4, (2, 3))].into();
        let graph = state.snapshot();
        assert_eq!(graph.links.len(), 4);
        assert!(graph.nodes[0].cyclic && graph.nodes[1].cyclic && !graph.nodes[2].cyclic);
        assert_eq!(graph.nodes[0].downstream, [live(3)]);
        state.nodes.remove(&2);
        let graph = state.snapshot();
        assert!(graph.links.is_empty());
        assert!(!graph.nodes[0].cyclic);
        assert!(graph.nodes[0].downstream.is_empty());
    }
}
