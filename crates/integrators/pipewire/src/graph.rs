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

struct Sink {
    _listener: pw::node::NodeListener,
    proxy: pw::node::Node,
    controls: Rc<RefCell<Controls>>,
    writable: bool,
}

#[derive(Default)]
struct Defaults {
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

#[derive(Default)]
struct State {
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

    fn snapshot(&self) -> AudioGraph {
        let mut graph = AudioGraph {
            devices: self.devices.values().cloned().collect(),
            ..Default::default()
        };
        if let Some(meta) = self.metadata() {
            let d = meta.defaults.borrow();
            graph.configured_default = d.configured.clone();
            graph.effective_default = d.effective.clone();
        }
        let mut edges = BTreeMap::<u32, Vec<u32>>::new();
        for &(a, b) in self.links.values() {
            if let (Some(from), Some(to)) = (self.nodes.get(&a), self.nodes.get(&b)) {
                graph.links.push(AudioLink {
                    from: from.target.live,
                    to: to.target.live,
                });
                edges.entry(a).or_default().push(b);
            }
        }
        let mut counts = BTreeMap::new();
        for node in self.nodes.values().filter(|n| n.class == NodeClass::Output) {
            *counts.entry(&node.target.key.0).or_insert(0usize) += 1;
        }
        for (&id, node) in &self.nodes {
            let mut seen = BTreeSet::from([id]);
            let mut queue = vec![id];
            let mut downstream = vec![];
            while let Some(at) = queue.pop() {
                for &next in edges.get(&at).into_iter().flatten() {
                    if seen.insert(next) {
                        queue.push(next);
                        if self.nodes[&next].class == NodeClass::Output {
                            downstream.push(self.nodes[&next].target.live)
                        }
                    }
                }
            }
            let mut item = AudioNode {
                target: node.target.clone(),
                class: node.class,
                description: node.description.clone(),
                device: node
                    .device
                    .and_then(|d| self.devices.get(&d))
                    .map(|d| d.live),
                virtual_node: node.virtual_node,
                downstream,
                milli_percent: None,
                muted: None,
                capabilities: AudioCapabilities::default(),
            };
            if let Some(sink) = &node.sink {
                let controls = sink.controls.borrow();
                item.milli_percent = controls.level();
                item.muted = controls.mute;
                if counts.get(&node.target.key.0) == Some(&1) {
                    item.capabilities = AudioCapabilities {
                        write_level: sink.writable
                            && controls.writable
                            && controls.level_writable
                            && item.milli_percent.is_some(),
                        write_mute: sink.writable
                            && controls.writable
                            && controls.mute_writable
                            && controls.mute.is_some(),
                        make_default: self.metadata().is_some_and(|m| m.writable),
                    };
                }
            }
            graph.nodes.push(item);
        }
        graph
    }

    fn apply(&self, request: &AudioRequest) -> Result<(), Unavailable> {
        let mut found = self
            .nodes
            .values()
            .filter(|n| n.class == NodeClass::Output && n.target.key == request.target.key);
        let node = found.next().ok_or(Unavailable::NotApplicable)?;
        if found.next().is_some() || node.target != request.target {
            return Err(Unavailable::NotApplicable);
        }
        let sink = node.sink.as_ref().ok_or(Unavailable::NotApplicable)?;
        if request.command == AudioCommand::MakeDefault {
            let meta = self
                .metadata()
                .filter(|m| m.writable)
                .ok_or(Unavailable::NotApplicable)?;
            let json = serde_json::json!({"name":request.target.key.0}).to_string();
            meta.proxy.set_property(
                0,
                "default.configured.audio.sink",
                Some("Spa:String:JSON"),
                Some(&json),
            );
            return Ok(());
        }
        if !sink.writable {
            return Err(Unavailable::NotApplicable);
        }
        let change = sink
            .controls
            .borrow()
            .change(request.command)
            .ok_or(Unavailable::NotApplicable)?;
        let props = Value::Object(Object {
            type_: pw::spa::sys::SPA_TYPE_OBJECT_Props,
            id: ParamType::Props.as_raw(),
            properties: vec![change],
        });
        let (bytes, _) = PodSerializer::serialize(Cursor::new(Vec::new()), &props)
            .map_err(|_| Unavailable::Failed)?;
        let pod = Pod::from_bytes(bytes.get_ref()).ok_or(Unavailable::Failed)?;
        sink.proxy.set_param(ParamType::Props, 0, pod);
        Ok(())
    }
}

fn bind_sink(proxy: pw::node::Node, writable: bool) -> Sink {
    let controls = Rc::new(RefCell::new(Controls::default()));
    let info_controls = controls.clone();
    let params = controls.clone();
    let listener = proxy
        .add_listener_local()
        .info(move |info| {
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

pub fn observe(
    generation: u64,
    command: Option<&AudioRequest>,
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
            if global.type_ == ObjectType::Metadata
                && p.get("metadata.name") == Some("default")
                && let Ok(proxy) = registry.bind(global)
            {
                graph.metadata.insert(id, bind_defaults(proxy, writable));
            }
            if global.type_ == ObjectType::Link
                && let (Some(a), Some(b)) = (number("link.output.node"), number("link.input.node"))
            {
                graph.links.insert(id, (a, b));
            }
            let Some(serial) = p.get("object.serial").and_then(|v| v.parse().ok()) else {
                return;
            };
            let live = LiveObject { generation, serial };
            if global.type_ == ObjectType::Device {
                graph.devices.insert(
                    id,
                    AudioDevice {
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
            let class = match p.get("media.class") {
                Some("Audio/Sink" | "Audio/Sink/Virtual") => NodeClass::Output,
                Some("Audio/Source" | "Audio/Source/Virtual") => NodeClass::Input,
                Some("Stream/Output/Audio") => NodeClass::Playback,
                Some("Stream/Input/Audio") => NodeClass::Capture,
                Some(c) if c.starts_with("Video/") || c.contains("Midi") => return,
                _ => NodeClass::Processor,
            };
            let sink = if class == NodeClass::Output {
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
                        || p.get("media.class") == Some("Audio/Sink/Virtual"),
                    sink,
                },
            );
        })
        .global_remove(move |id| {
            let mut graph = remove.borrow_mut();
            graph.nodes.remove(&id);
            graph.devices.remove(&id);
            graph.links.remove(&id);
            graph.metadata.remove(&id);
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
        state.borrow().apply(request)?;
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
        assert_eq!(graph.nodes[0].downstream, [live(3)]);
        state.nodes.remove(&2);
        let graph = state.snapshot();
        assert!(graph.links.is_empty());
        assert!(graph.nodes[0].downstream.is_empty());
    }
}
