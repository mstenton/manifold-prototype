//! Isolated topology trial. The daemon never links this example.
use pipewire as pw;
use pw::{properties::properties, proxy::ProxyT, types::ObjectType};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};

type Id = u32;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Object {
    id: Id,
    serial: u64,
}
#[derive(Default)]
struct Inventory {
    nodes: BTreeMap<Id, (Object, String)>,
    ports: BTreeMap<Id, (Object, Id, String, String)>,
    links: BTreeMap<Id, (Id, Id)>,
}
#[derive(Debug, PartialEq, Eq)]
struct Route {
    source: Object,
    sink: Object,
    channels: Vec<(Object, Object)>,
    swap: bool,
}
type Result<T> = std::result::Result<T, &'static str>;

impl Inventory {
    fn free(&self, name: &str) -> Result<()> {
        if self.nodes.values().any(|(_, n)| n == name) {
            Err("name occupied")
        } else {
            Ok(())
        }
    }
    fn ports(&self, node: Object, direction: &str) -> Result<BTreeMap<String, Object>> {
        if !self.nodes.get(&node.id).is_some_and(|(o, _)| *o == node) {
            return Err("retired object");
        }
        let mut map = BTreeMap::new();
        for (port, id, dir, ch) in self.ports.values() {
            if *id == node.id && dir == direction && map.insert(ch.clone(), *port).is_some() {
                return Err("ambiguous channel");
            }
        }
        if map.is_empty() {
            return Err("missing ports");
        }
        Ok(map)
    }
    fn preview(&self, source: Object, sink: Object, swap: bool) -> Result<Route> {
        let outputs = self.ports(source, "out")?;
        let inputs = self.ports(sink, "in")?;
        if outputs.keys().ne(inputs.keys()) {
            return Err("channel mismatch");
        }
        if self.links.values().any(|(_, to)| *to == sink.id) {
            return Err("shared destination");
        }
        let mut todo = vec![sink.id];
        let mut visited = BTreeSet::new();
        while let Some(at) = todo.pop() {
            if at == source.id {
                return Err("feedback");
            }
            if visited.insert(at) {
                todo.extend(
                    self.links
                        .values()
                        .filter(|(from, _)| *from == at)
                        .map(|(_, to)| *to),
                );
            }
        }
        if swap && (inputs.len() != 2 || !inputs.contains_key("FL") || !inputs.contains_key("FR")) {
            return Err("stereo required");
        }
        let channels = outputs
            .into_iter()
            .map(|(ch, output)| {
                let dest = match (ch.as_str(), swap) {
                    ("FL", true) => "FR",
                    ("FR", true) => "FL",
                    (name, _) => name,
                };
                (output, inputs[dest])
            })
            .collect();
        Ok(Route {
            source,
            sink,
            channels,
            swap,
        })
    }
}

struct Trial {
    main: pw::main_loop::MainLoopRc,
    core: pw::core::CoreRc,
    inventory: Rc<RefCell<Inventory>>,
    owned: BTreeMap<Id, (Object, pw::node::Node)>,
    links: Vec<pw::link::Link>,
}
impl Trial {
    fn until(&self, check: impl Fn(&Inventory) -> bool) {
        let start = Instant::now();
        while !check(&self.inventory.borrow()) {
            assert!(
                start.elapsed() < Duration::from_secs(3),
                "private graph did not settle"
            );
            self.main
                .loop_()
                .iterate(pw::loop_::Timeout::Finite(Duration::from_millis(10)));
        }
    }
    fn create(&mut self, name: &str, layout: &str) -> Result<Object> {
        if !name.starts_with("mf-private-") {
            return Err("outside trial");
        }
        self.inventory.borrow().free(name)?;
        let node = self
            .core
            .create_object::<pw::node::Node>(
                "adapter",
                &properties! {
                    "factory.name"=>"support.null-audio-sink","media.class"=>"Audio/Sink",
                    "node.name"=>name,"node.virtual"=>"true","object.linger"=>"false",
                    "priority.session"=>"1","node.autoconnect"=>"false","audio.position"=>layout,
                },
            )
            .map_err(|_| "creation failed")?;
        let bound = Rc::new(Cell::new(None));
        let id = bound.clone();
        let _listener = node
            .upcast_ref()
            .add_listener_local()
            .bound(move |n| id.set(Some(n)))
            .register();
        self.until(|g| {
            bound.get().is_some_and(|i| {
                g.nodes.contains_key(&i) && g.ports.values().any(|(_, n, _, _)| *n == i)
            })
        });
        let object = self.inventory.borrow().nodes[&bound.get().unwrap()].0;
        if self
            .inventory
            .borrow()
            .nodes
            .values()
            .filter(|(_, n)| n == name)
            .count()
            != 1
        {
            return Err("name occupied");
        }
        self.owned.insert(object.id, (object, node));
        Ok(object)
    }
    fn apply(&mut self, preview: &Route) -> Result<()> {
        // Drain queued removals before comparing the frozen port identities.
        self.main
            .loop_()
            .iterate(pw::loop_::Timeout::Finite(Duration::ZERO));
        for end in [preview.source, preview.sink] {
            if self.owned.get(&end.id).is_none_or(|(o, _)| *o != end) {
                return Err("outside trial");
            }
        }
        if self
            .inventory
            .borrow()
            .preview(preview.source, preview.sink, preview.swap)?
            != *preview
        {
            return Err("stale ports");
        }
        let mut links = vec![];
        for &(from, to) in &preview.channels {
            let link = self
                .core
                .create_object::<pw::link::Link>(
                    "link-factory",
                    &properties! {
                        "link.output.node"=>preview.source.id.to_string(),
                        "link.output.port"=>from.id.to_string(),
                        "link.input.node"=>preview.sink.id.to_string(),
                        "link.input.port"=>to.id.to_string(),
                        "link.passive"=>"true","object.linger"=>"false",
                    },
                )
                .map_err(|_| "link failed")?;
            links.push(link);
        }
        self.until(|g| {
            g.links
                .values()
                .filter(|(a, b)| *a == preview.source.id && *b == preview.sink.id)
                .count()
                == links.len()
        });
        self.links.extend(links);
        Ok(())
    }
    fn rollback(&mut self) {
        let ids = self.owned.values().map(|(o, _)| *o).collect::<Vec<_>>();
        self.links.clear();
        self.owned.clear();
        self.until(|g| {
            ids.iter()
                .all(|o| g.nodes.get(&o.id).is_none_or(|(n, _)| n != o))
        });
    }
}

fn in_fixture(run: impl FnOnce(&mut Trial) -> Result<()>) -> Result<()> {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    assert_eq!(home.parent(), Some(std::path::Path::new("/tmp")));
    assert!(
        home.file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("mf-audio-")
    );
    for key in ["PIPEWIRE_RUNTIME_DIR", "XDG_RUNTIME_DIR"] {
        assert_eq!(
            PathBuf::from(std::env::var_os(key).unwrap())
                .canonicalize()
                .unwrap(),
            home.join("run")
        );
    }
    assert_eq!(std::env::var("PIPEWIRE_REMOTE").unwrap(), "pipewire-0");
    pw::init();
    let main = pw::main_loop::MainLoopRc::new(None).unwrap();
    let context = pw::context::ContextRc::new(&main, None).unwrap();
    let core = context.connect_rc(None).unwrap();
    let registry = core.get_registry_rc().unwrap();
    let inventory = Rc::new(RefCell::new(Inventory::default()));
    let (add, remove) = (inventory.clone(), inventory.clone());
    let _listener = registry
        .add_listener_local()
        .global(move |global| {
            let Some(props) = global.props.as_ref() else {
                return;
            };
            let Some(serial) = props.get("object.serial").and_then(|v| v.parse().ok()) else {
                return;
            };
            let id = global.id;
            let object = Object { id, serial };
            let number = |key| props.get(key).and_then(|v| v.parse::<u32>().ok());
            let mut g = add.borrow_mut();
            if global.type_ == ObjectType::Node {
                g.nodes.insert(
                    id,
                    (object, props.get("node.name").unwrap_or_default().into()),
                );
            } else if global.type_ == ObjectType::Port {
                if let (Some(node), Some(dir), Some(ch)) = (
                    number("node.id"),
                    props.get("port.direction"),
                    props.get("audio.channel"),
                ) {
                    g.ports.insert(id, (object, node, dir.into(), ch.into()));
                }
            } else if global.type_ == ObjectType::Link
                && let (Some(a), Some(b)) = (number("link.output.node"), number("link.input.node"))
            {
                g.links.insert(id, (a, b));
            }
        })
        .global_remove(move |id| {
            let mut g = remove.borrow_mut();
            g.nodes.remove(&id);
            g.ports.remove(&id);
            g.links.remove(&id);
        })
        .register();
    let mut trial = Trial {
        main,
        core,
        inventory,
        owned: BTreeMap::new(),
        links: vec![],
    };
    trial.until(|g| g.free("manifold_fixture").is_err());
    let external = trial
        .inventory
        .borrow()
        .nodes
        .values()
        .find(|(_, n)| n == "manifold_fixture")
        .unwrap()
        .0;
    let result = run(&mut trial);
    trial.rollback();
    assert_eq!(trial.inventory.borrow().nodes[&external.id].0, external);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires the disposable server from scripts/audio-private"]
    fn explicit_stereo_route_rolls_back_without_touching_external_nodes() {
        in_fixture(|trial| {
            let left = trial.create("mf-private-music", "[ FL FR ]").unwrap();
            assert_eq!(
                trial.create("mf-private-music", "[ FL FR ]"),
                Err("name occupied")
            );
            let right = trial.create("mf-private-mix", "[ FL FR ]").unwrap();
            trial.until(|g| {
                g.ports(left, "out").is_ok_and(|p| p.len() == 2)
                    && g.ports(right, "in").is_ok_and(|p| p.len() == 2)
            });
            let route = trial
                .inventory
                .borrow()
                .preview(left, right, false)
                .unwrap();
            assert_eq!(route.channels.len(), 2);
            let swapped = trial.inventory.borrow().preview(left, right, true).unwrap();
            assert_eq!(route.channels[0].1, swapped.channels[1].1);
            eprintln!("Preview: stereo music → mix, passive, no existing inputs");
            trial.apply(&route).unwrap();
            assert_eq!(
                trial.inventory.borrow().preview(right, left, false),
                Err("feedback")
            );
            assert_eq!(trial.apply(&route), Err("shared destination"));
            trial.rollback();
            let replacement = trial.create("mf-private-music", "[ FL FR ]").unwrap();
            assert_ne!(replacement, left);
            assert!(trial.apply(&route).is_err());
            trial.rollback();
            Ok(())
        })
        .unwrap();
    }
}

mod plan;
fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
    use std::io::Read;
    let mut args = std::env::args().skip(1);
    let file = args.next().ok_or("provide a JSON template")?;
    let mode = args.next();
    if !matches!(mode.as_deref(), None | Some("--apply")) || args.next().is_some() {
        return Err("expected FILE [--apply]".into());
    }
    let mut data = vec![];
    std::fs::File::open(file)?
        .take(65537)
        .read_to_end(&mut data)?;
    if data.len() > 65536 {
        return Err("template too large".into());
    }
    let plan: plan::Plan = serde_json::from_slice(&data)?;
    plan.preview()?;
    if mode.is_some() {
        in_fixture(|trial| plan.run(trial))?;
    }
    Ok(())
}
