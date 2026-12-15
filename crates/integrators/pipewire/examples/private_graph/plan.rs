//! Immutable templates. No service reads or replays a template at startup.
use super::*;
use serde::Deserialize;

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
enum Layout {
    Mono,
    Stereo,
}
impl Layout {
    fn position(self) -> &'static str {
        match self {
            Self::Mono => "[ MONO ]",
            Self::Stereo => "[ FL FR ]",
        }
    }
    fn channels(self) -> usize {
        match self {
            Self::Mono => 1,
            Self::Stereo => 2,
        }
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Bus {
    name: String,
    layout: Layout,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Playback {
    application: String,
    role: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Plan {
    buses: Vec<Bus>,
    #[serde(default)]
    links: Vec<[String; 2]>,
    #[serde(default)]
    swap_inputs: BTreeSet<String>,
    #[serde(default)]
    applications: BTreeMap<String, String>,
    #[serde(default)]
    roles: BTreeMap<String, String>,
    #[serde(default)]
    playback: Vec<Playback>,
}
fn name(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}
impl Plan {
    fn destination(&self, p: &Playback) -> Result<&str> {
        if !name(&p.application) || !name(&p.role) {
            return Err("invalid fixture subject");
        }
        match (
            self.applications.get(&p.application),
            self.roles.get(&p.role),
        ) {
            (Some(a), Some(b)) if a != b => Err("conflicting application and role"),
            (Some(s), _) | (_, Some(s)) => Ok(s),
            _ => Err("missing explicit destination"),
        }
    }
    pub(super) fn preview(&self) -> Result<()> {
        if !(1..=8).contains(&self.buses.len()) || self.links.len() > 16 || self.playback.len() > 8
        {
            return Err("template limit");
        }
        let mut layouts = BTreeMap::new();
        for b in &self.buses {
            if !name(&b.name) || layouts.insert(&b.name, b.layout).is_some() {
                return Err("invalid or duplicate bus");
            }
        }
        let mut parent = BTreeMap::new();
        for [from, to] in &self.links {
            if !layouts.contains_key(from) || layouts.get(from) != layouts.get(to) {
                return Err("missing bus or incompatible layout");
            }
            if parent.insert(to, from).is_some() {
                return Err("shared destination");
            }
            let mut node = from;
            while let Some(next) = parent.get(node) {
                if *next == from {
                    return Err("feedback");
                }
                node = next;
            }
        }
        for dest in &self.swap_inputs {
            if !parent.contains_key(dest) || layouts.get(dest) != Some(&Layout::Stereo) {
                return Err("swap needs an explicit stereo link");
            }
        }
        for (selector, dest) in self.applications.iter().chain(&self.roles) {
            if !name(selector) || !layouts.contains_key(dest) {
                return Err("invalid rule or missing destination");
            }
        }
        let mut occupied = BTreeSet::new();
        for p in &self.playback {
            let dest = self.destination(p)?;
            if parent.keys().any(|key| key.as_str() == dest) || !occupied.insert(dest) {
                return Err("shared destination");
            }
        }
        for b in &self.buses {
            println!("Create temporary {:?} bus mf-private-{}", b.layout, b.name)
        }
        for [from, to] in &self.links {
            if self.swap_inputs.contains(to) {
                println!("Connect {from} → {to} with left and right swapped")
            } else {
                println!("Connect {from} → {to} by matching channel positions")
            }
        }
        for p in &self.playback {
            println!(
                "Route synthetic {} ({}) → {}",
                p.application,
                p.role,
                self.destination(p)?
            )
        }
        println!("Removal disconnects only these temporary clients, links and buses.");
        Ok(())
    }

    pub(super) fn run(&self, trial: &mut Trial) -> Result<()> {
        use std::process::{Command, Stdio};
        for b in &self.buses {
            trial
                .inventory
                .borrow()
                .free(&format!("mf-private-{}", b.name))?
        }
        let mut nodes = BTreeMap::new();
        for b in &self.buses {
            let object = trial.create(&format!("mf-private-{}", b.name), b.layout.position())?;
            trial.until(|g| {
                ["in", "out"].iter().all(|direction| {
                    g.ports(object, direction)
                        .is_ok_and(|p| p.len() == b.layout.channels())
                })
            });
            nodes.insert(b.name.as_str(), object);
        }
        for [from, to] in &self.links {
            let route = trial.inventory.borrow().preview(
                nodes[from.as_str()],
                nodes[to.as_str()],
                self.swap_inputs.contains(to),
            )?;
            trial.apply(&route)?;
        }
        // Source processes are disposable zero generators. Never enumerate,
        // move or modify the streams of another client.
        let mut clients = vec![];
        for (i, p) in self.playback.iter().enumerate() {
            let dest = nodes[self.destination(p)?];
            let source = format!("mf-private-playback-{i}");
            trial.inventory.borrow().free(&source)?;
            let props = format!(
                "{{ node.name={source} application.id={} media.role={} node.dont-fallback=true node.dont-move=true node.dont-reconnect=true }}",
                p.application, p.role
            );
            let child = Command::new("/usr/bin/pw-cat")
                .args([
                    "-p",
                    "--raw",
                    "--target",
                    &dest.serial.to_string(),
                    "--properties",
                    &props,
                    "-",
                ])
                .stdin(Stdio::from(
                    std::fs::File::open("/dev/zero").map_err(|_| "zero source")?,
                ))
                .spawn()
                .map_err(|_| "fixture player")?;
            clients.push(Player(child));
            trial.until(|g| {
                g.links.values().any(|(id, to)| {
                    *to == dest.id && g.nodes.get(id).is_some_and(|(_, n)| n == &source)
                })
            });
        }
        let start = Instant::now();
        trial.until(|_| start.elapsed() >= Duration::from_millis(300));
        for (i, (p, client)) in self.playback.iter().zip(clients.iter_mut()).enumerate() {
            let dest = nodes[self.destination(p)?];
            let current = trial.inventory.borrow();
            let source = format!("mf-private-playback-{i}");
            let links = current
                .links
                .values()
                .filter(|(from, _)| {
                    current
                        .nodes
                        .get(from)
                        .is_some_and(|(_, name)| name == &source)
                })
                .collect::<Vec<_>>();
            if client.0.try_wait().map_err(|_| "client status")?.is_some()
                || links.is_empty()
                || links.iter().any(|(_, to)| *to != dest.id)
            {
                return Err("client route did not hold");
            }
        }
        drop(clients);
        println!("Verified private graph. Releasing owned objects.");
        Ok(())
    }
}
struct Player(std::process::Child);
impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
#[test]
fn plans_fail_closed() {
    let buses = r#"[{"name":"a","layout":"stereo"},{"name":"b","layout":"stereo"}]"#;
    for options in [
        r#""links":[["a","b"],["b","a"]]"#,
        r#""links":[["a","a"]]"#,
        r#""links":[["a","b"],["a","b"]]"#,
        r#""roles":{"Music":"a"},"applications":{"test":"b"},"playback":[{"application":"test","role":"Music"}]"#,
    ] {
        let plan: Plan =
            serde_json::from_str(&format!(r#"{{"buses":{buses},{options}}}"#)).unwrap();
        assert!(plan.preview().is_err());
    }
}
