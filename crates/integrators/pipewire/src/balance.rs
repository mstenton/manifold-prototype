//! The daemon owns durable pairs. No startup, subscription or observation
//! writes gain. Only a user action may commit a record and dispatch a pair.
use super::*;
use manifold_protocols::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak},
};

type Records = BTreeMap<String, BalanceRecord>;
pub type Pairs = BTreeMap<String, [String; 2]>;
type Result<T> = std::result::Result<T, Unavailable>;

#[derive(Default)]
pub struct Holder(Mutex<Option<(Lease, Sender<IntegratorEvent>)>>);
static HOLDERS: Mutex<Vec<Weak<Holder>>> = Mutex::new(Vec::new());
impl Holder {
    pub fn grant(self: &Arc<Self>, lease: &Lease, events: &Sender<IntegratorEvent>) {
        let mut all = HOLDERS.lock().unwrap();
        all.retain(|v| v.strong_count() > 0);
        let weak = Arc::downgrade(self);
        if !all.iter().any(|v| v.ptr_eq(&weak)) {
            all.push(weak)
        }
        *self.0.lock().unwrap() = Some((lease.clone(), events.clone()));
    }
    pub fn release(&self) {
        self.0.lock().unwrap().take();
    }
}
fn notify() {
    for h in HOLDERS.lock().unwrap().iter().filter_map(Weak::upgrade) {
        if let Some((lease, tx)) = h.0.lock().unwrap().as_ref() {
            let _ = tx.send(IntegratorEvent::Invalidate(lease.clone()));
        }
    }
}
fn directory() -> Result<PathBuf> {
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .map(|p| p.join(".local/state"))
        })
        .map(|p| p.join("manifold/balance"))
        .ok_or(Unavailable::Disabled)
}
// Explicit declarations live in three places, never inferred from a record:
// the user's configuration, a migration's imported file, and pairs the user
// created from a Frontend (`declared-pairs-v1.json`, written only here).
fn declared(file: &str) -> Result<Pairs> {
    let path = directory()?.join(file);
    let pairs: Pairs = match path.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Pairs::new()),
        Ok(m) if m.is_file() && m.len() <= 65536 => {
            serde_json::from_slice(&fs::read(path).map_err(|_| Unavailable::Failed)?)
                .map_err(|_| Unavailable::Failed)?
        }
        _ => return Err(Unavailable::Failed),
    };
    if pairs.len() > 64
        || pairs
            .keys()
            .any(|k| k.is_empty() || k.len() > 96 || k.chars().any(char::is_control))
    {
        return Err(Unavailable::Failed);
    }
    Ok(pairs)
}
fn declarations(outputs: &Outputs) -> Result<Pairs> {
    let mut pairs = declared("imported-pairs-v1.json")?;
    pairs.extend(declared("declared-pairs-v1.json")?);
    pairs.extend(outputs.pairs.clone());
    Ok(pairs)
}
fn save_declared(dir: &Path, pairs: &Pairs) -> std::io::Result<()> {
    let data = serde_json::to_vec(pairs)?;
    let temp = dir.join(format!(
        ".declared-{}-{}",
        std::process::id(),
        getrandom::u64().map_err(|_| std::io::Error::other("randomness"))?
    ));
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temp)?;
    let result = (|| {
        f.write_all(&data)?;
        f.sync_all()?;
        fs::rename(&temp, dir.join("declared-pairs-v1.json"))
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}
fn read(dir: &Path) -> Result<Records> {
    let path = dir.join("pairs-v1.json");
    match path.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Records::new()),
        Ok(m) if m.is_file() && m.len() <= 4 * 1024 * 1024 => (),
        _ => return Err(Unavailable::Failed),
    }
    let records: Records =
        serde_json::from_slice(&fs::read(path).map_err(|_| Unavailable::Failed)?)
            .map_err(|_| Unavailable::Failed)?;
    if records
        .values()
        .any(|r| r.revision == 0 || r.desired().is_none())
    {
        return Err(Unavailable::Failed);
    }
    Ok(records)
}
fn save(dir: &Path, lock: &File, records: &Records) -> std::io::Result<()> {
    let data = serde_json::to_vec(records)?;
    if data.len() > 4 * 1024 * 1024 {
        return Err(std::io::Error::other("balance record limit"));
    }
    let temp = dir.join(format!(
        ".pairs-{}-{}",
        std::process::id(),
        getrandom::u64().map_err(|_| std::io::Error::other("randomness"))?
    ));
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temp)?;
    let result = (|| {
        f.write_all(&data)?;
        f.sync_all()?;
        fs::rename(&temp, dir.join("pairs-v1.json"))?;
        lock.sync_all()
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}
fn graph(outputs: &Outputs) -> Result<Box<AudioGraph>> {
    outputs
        .worker()
        .source(&SourceRequest {
            kind: RequestKind(AUDIO_GRAPH.into()),
            payload: Box::new(AudioInventory),
        })?
        .payload
        .downcast()
        .map_err(|_| Unavailable::Failed)
}
fn check<'a>(
    name: &str,
    keys: &[String; 2],
    pairs: &Pairs,
    records: &Records,
    g: &'a AudioGraph,
) -> std::result::Result<[&'a AudioNode; 2], &'static str> {
    let nodes = g.balance_pair(keys)?;
    if records.get(name).is_some_and(|r| r.keys != *keys) {
        return Err("Saved selectors differ");
    }
    for (other, other_keys) in pairs
        .iter()
        .chain(records.iter().map(|(n, r)| (n, &r.keys)))
    {
        if other == name {
            continue;
        }
        if keys.iter().any(|k| other_keys.contains(k))
            || g.balance_pair(other_keys).is_ok_and(|p| {
                p.iter()
                    .any(|a| nodes.iter().any(|b| a.target.live == b.target.live))
            })
        {
            return Err("Pair overlap");
        }
    }
    if let Some(r) = records.get(name) {
        BalanceWrite {
            record: r.clone(),
            live: nodes.map(|n| n.target.live),
        }
        .validate(g)?;
    } else if nodes.iter().any(|n| n.gain.is_none_or(|g| g > UNITY)) {
        return Err("Boosted base unavailable");
    }
    Ok(nodes)
}
fn views(pairs: &Pairs, records: &Records, g: &AudioGraph) -> Vec<BalanceView> {
    let names = pairs.keys().chain(records.keys()).collect::<BTreeSet<_>>();
    names
        .into_iter()
        .map(|name| {
            let saved = records.get(name).cloned();
            let mut result = BalanceView {
                name: name.clone(),
                saved,
                target: None,
                status: String::new(),
                levels: None,
                names: None,
            };
            let Some(keys) = pairs.get(name) else {
                result.status = "Saved · configuration missing".into();
                return result;
            };
            match check(name, keys, pairs, records, g) {
                Err(why) => result.status = why.into(),
                Ok(nodes) => {
                    let live = nodes.map(|n| n.target.live);
                    result.levels = Some(nodes.map(|n| n.gain.unwrap()));
                    result.names = Some(nodes.map(|n| n.description.clone()));
                    result.target = Some(BalanceTarget {
                        name: name.clone(),
                        keys: keys.clone(),
                        live: Some(live),
                        revision: result.saved.as_ref().map_or(0, |r| r.revision),
                    });
                    result.status = match &result.saved {
                        None => "Capture current bases",
                        Some(r)
                            if (BalanceWrite {
                                live,
                                record: r.clone(),
                            })
                            .matches(g) =>
                        {
                            "In sync"
                        }
                        Some(_) => "Observed levels differ · restore explicitly",
                    }
                    .into();
                }
            }
            result
        })
        .collect()
}
pub fn list(outputs: &Outputs) -> Result<SourceResponse> {
    let records = read(&directory()?)?;
    Ok(SourceResponse {
        payload: Box::new(views(
            &declarations(outputs)?,
            &records,
            graph(outputs)?.as_ref(),
        )),
    })
}
/// Declare a pair the user chose in a Frontend and capture both bases, as
/// creation does (decision 2026-12-15). Nothing is written to the devices.
fn declare(
    outputs: &Outputs,
    dir: &Path,
    lock: &File,
    t: &BalanceTarget,
    mut records: Records,
) -> Result<Outcome> {
    let pairs = declarations(outputs)?;
    if t.name.is_empty()
        || t.name.len() > 96
        || t.name.chars().any(char::is_control)
        || t.keys[0] == t.keys[1]
        || pairs.contains_key(&t.name)
        || records.contains_key(&t.name)
        || pairs.len() >= 64
    {
        return Err(Unavailable::NotApplicable);
    }
    let g = graph(outputs)?;
    let mut with = pairs.clone();
    with.insert(t.name.clone(), t.keys.clone());
    let nodes =
        check(&t.name, &t.keys, &with, &records, &g).map_err(|_| Unavailable::NotApplicable)?;
    let record = BalanceRecord {
        keys: t.keys.clone(),
        position: 0,
        revision: getrandom::u64().map_err(|_| Unavailable::Failed)?.max(1),
        bases: nodes.map(|n| BalanceBase {
            gain: n.gain.unwrap(),
            channels: n.channels.clone(),
        }),
    };
    BalanceWrite {
        live: nodes.map(|n| n.target.live),
        record: record.clone(),
    }
    .validate(&g)
    .map_err(|_| Unavailable::NotApplicable)?;
    let mut created = declared("declared-pairs-v1.json")?;
    created.insert(t.name.clone(), t.keys.clone());
    // Declaration first: a record without one is never used, a declaration
    // without a record only offers "capture".
    save_declared(dir, &created).map_err(|_| Unavailable::Failed)?;
    records.insert(t.name.clone(), record);
    save(dir, lock, &records).map_err(|_| Unavailable::Failed)?;
    notify();
    Ok(Outcome::Succeeded)
}
pub fn invoke(outputs: &Outputs, request: &BalanceRequest) -> Result<Outcome> {
    let dir = directory()?;
    fs::create_dir_all(&dir).map_err(|_| Unavailable::Failed)?;
    let lock = File::open(&dir).map_err(|_| Unavailable::Failed)?;
    lock.try_lock().map_err(|_| Unavailable::Failed)?;
    let mut records = read(&dir)?;
    let t = &request.target;
    if request.command == BalanceCommand::Declare {
        return declare(outputs, &dir, &lock, t, records);
    }
    if records.get(&t.name).map_or(0, |r| r.revision) != t.revision {
        return Err(Unavailable::NotApplicable);
    }
    if request.command == BalanceCommand::Forget {
        let removed = records.remove(&t.name).ok_or(Unavailable::NotApplicable)?;
        if removed.keys != t.keys {
            return Err(Unavailable::NotApplicable);
        }
        save(&dir, &lock, &records).map_err(|_| Unavailable::Failed)?;
        // A pair the user created goes with its record. One from configuration
        // or a migration stays declared, as it was.
        let mut created = declared("declared-pairs-v1.json")?;
        if created.remove(&t.name).is_some() {
            save_declared(&dir, &created).map_err(|_| Unavailable::Failed)?;
        }
        notify();
        return Ok(Outcome::Succeeded);
    }
    let g = graph(outputs)?;
    let pairs = declarations(outputs)?;
    if pairs.get(&t.name) != Some(&t.keys) {
        return Err(Unavailable::NotApplicable);
    }
    let nodes =
        check(&t.name, &t.keys, &pairs, &records, &g).map_err(|_| Unavailable::NotApplicable)?;
    let live = t.live.ok_or(Unavailable::NotApplicable)?;
    if nodes.map(|n| n.target.live) != live {
        return Err(Unavailable::NotApplicable);
    }
    let capture = request.command == BalanceCommand::Capture;
    let mut record = if capture {
        if t.revision != 0 {
            return Err(Unavailable::NotApplicable);
        }
        BalanceRecord {
            keys: t.keys.clone(),
            position: 0,
            revision: 0,
            bases: nodes.map(|n| BalanceBase {
                gain: n.gain.unwrap(),
                channels: n.channels.clone(),
            }),
        }
    } else {
        records
            .get(&t.name)
            .cloned()
            .ok_or(Unavailable::NotApplicable)?
    };
    match request.command {
        BalanceCommand::Position(v) => record.position = v,
        BalanceCommand::Adjust(d) if d.unsigned_abs() <= FULL_LEVEL => {
            record.position = (record.position + d).clamp(-(FULL_LEVEL as i32), FULL_LEVEL as i32)
        }
        BalanceCommand::Base(i, v) if i < 2 && v <= FULL_LEVEL => {
            record.bases[i].gain =
                ((v as f64 / FULL_LEVEL as f64).powi(3) * UNITY as f64).round() as u32
        }
        BalanceCommand::Capture | BalanceCommand::Restore => (),
        _ => return Err(Unavailable::NotApplicable),
    }
    record.revision = getrandom::u64().map_err(|_| Unavailable::Failed)?.max(1);
    let write = BalanceWrite {
        live,
        record: record.clone(),
    };
    write.validate(&g).map_err(|_| Unavailable::NotApplicable)?;
    records.insert(t.name.clone(), record);
    save(&dir, &lock, &records).map_err(|_| Unavailable::Failed)?;
    notify();
    if capture {
        return Ok(Outcome::Succeeded);
    }
    outputs.worker().invoke(&InvocationRequest {
        kind: RequestKind(BALANCE_WRITE.into()),
        payload: Box::new(write),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(key: &str, serial: u64) -> AudioNode {
        AudioNode {
            binding_digest: None,
            target: AudioTarget {
                key: NodeKey(key.into()),
                live: LiveObject {
                    generation: 4,
                    serial,
                },
            },
            channels: vec![
                AudioChannel {
                    position: 3,
                    ratio: UNITY,
                },
                AudioChannel {
                    position: 4,
                    ratio: 250000,
                },
            ],
            capabilities: AudioCapabilities {
                write_level: true,
                ..Default::default()
            },
            gain: Some(UNITY),
            milli_percent: Some(FULL_LEVEL),
            cyclic: false,
            class: NodeClass::Output,
            description: String::new(),
            device: None,
            virtual_node: true,
            running: false,
            monitor: false,
            application: None,
            application_id: None,
            sources: vec![],
            muted: Some(true),
            downstream: vec![],
        }
    }

    #[test]
    fn captured_ratios_survive_zero_and_external_changes() {
        let keys = ["output:a".into(), "output:b".into()];
        let base = BalanceBase {
            channels: node("a", 1).channels,
            gain: UNITY,
        };
        let mut record = BalanceRecord {
            keys,
            bases: [
                base.clone(),
                BalanceBase {
                    gain: 250000,
                    ..base
                },
            ],
            position: 100000,
            revision: 1,
        };
        assert_eq!(record.desired(), Some([0, 250000]));
        record.position = -50000;
        assert_eq!(record.desired(), Some([UNITY, 125000]));
        record.position = 0;
        assert_eq!(record.desired(), Some([UNITY, 250000]));
        let mut graph = AudioGraph {
            nodes: vec![node("a", 1), node("b", 2)],
            ..Default::default()
        };
        let write = BalanceWrite {
            live: [graph.nodes[0].target.live, graph.nodes[1].target.live],
            record,
        };
        assert!(!write.matches(&graph));
        graph.nodes[1].gain = Some(250000);
        assert!(write.matches(&graph));
        graph.nodes[0].channels.reverse();
        assert_eq!(write.validate(&graph), Err("Channel map changed"));
        graph.nodes.pop();
        assert_eq!(write.validate(&graph), Err("Missing target"));
    }

    #[test]
    fn reject_shared_selectors_even_if_the_other_pair_is_missing() {
        let keys = ["output:a".into(), "output:b".into()];
        let mut g = AudioGraph {
            nodes: vec![node("a", 1), node("b", 2)],
            ..Default::default()
        };
        let pairs = Pairs::from([("other".into(), ["output:b".into(), "output:c".into()])]);
        assert_eq!(
            check("desk", &keys, &pairs, &Records::new(), &g),
            Err("Pair overlap")
        );
        g.nodes[1].gain = Some(UNITY + 1);
        assert_eq!(
            check("desk", &keys, &Pairs::new(), &Records::new(), &g),
            Err("Boosted base unavailable")
        );
        g.nodes.push(node("b", 3));
        assert_eq!(g.balance_pair(&keys), Err("Ambiguous target"));
    }
}
