//! A rank is a reading, never an addressable process (§6.2).
use crate::{
    format,
    sample::{Field, level, measure_at, timestamp},
};
use manifold_vocab::{StatusLevel, Unavailable};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    time::{Duration, Instant},
};

const KEYS: [&str; 5] = [
    "system.top_cpu",
    "system.top_rss",
    "system.top_read",
    "system.top_write",
    "system.top_gpu",
];
type Identity = (u32, u64);
#[derive(Default)]
struct Rank {
    before: BTreeMap<Identity, u64>,
    winner: Option<(u64, String)>,
    sampled: Option<Instant>,
    stamp: u64,
    history: std::collections::VecDeque<u64>,
    warming: bool,
}

#[derive(Default)]
pub struct Rankings {
    ranks: [Rank; 5],
}

fn stat(text: &str) -> Option<(String, u64, u64, u64)> {
    let (_, tail) = text.split_once('(')?;
    let (name, fields) = tail.rsplit_once(')')?;
    let fields: Vec<_> = fields.split_whitespace().collect();
    let n = |i: usize| fields.get(i)?.parse::<u64>().ok();
    let label = name.chars().filter(|c| !c.is_control()).take(48).collect();
    Some((
        label,
        n(19)?,
        n(11)?.checked_add(n(12)?)?,
        n(21)?.checked_mul(rustix::param::page_size() as u64)?,
    ))
}

fn gpu(dir: &Path) -> Option<u64> {
    let mut seen = BTreeSet::new();
    let mut total = None;
    for file in fs::read_dir(dir.join("fdinfo")).ok()?.flatten() {
        let Ok(text) = fs::read_to_string(file.path()) else {
            continue;
        };
        let field = |key: &str| {
            text.lines()
                .find_map(|l| l.strip_prefix(key).map(str::trim))
        };
        let Some(client) = field("drm-client-id:") else {
            continue;
        };
        if !seen.insert((
            field("drm-pdev:").unwrap_or("").to_string(),
            client.to_string(),
        )) {
            continue;
        }
        for line in text.lines().filter(|l| l.starts_with("drm-engine-")) {
            let Some((_, value)) = line.split_once(':') else {
                continue;
            };
            if let Some(n) = value
                .trim()
                .strip_suffix(" ns")
                .and_then(|s| s.parse::<u64>().ok())
            {
                total = Some(total.unwrap_or(0u64).saturating_add(n));
            }
        }
    }
    total
}

impl Rankings {
    pub fn scan(&mut self, root: &Path, active: &impl Fn(&str) -> bool, now: Instant) {
        let mut due = [false; 5];
        for (i, rank) in self.ranks.iter_mut().enumerate() {
            if !active(KEYS[i]) {
                *rank = Rank::default();
                continue;
            }
            due[i] = rank.sampled.is_none_or(|t| {
                now.duration_since(t) >= Duration::from_secs(if i == 4 { 5 } else { 2 })
            });
            if due[i] {
                rank.winner = None;
            }
        }
        if !due.iter().any(|d| *d) {
            return;
        }
        let mut next: [BTreeMap<Identity, u64>; 5] = Default::default();
        for entry in fs::read_dir(root.join("proc"))
            .into_iter()
            .flatten()
            .flatten()
        {
            let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
                continue;
            };
            let dir = entry.path();
            let Some((name, start, cpu, rss)) = fs::read_to_string(dir.join("stat"))
                .ok()
                .and_then(|s| stat(&s))
            else {
                continue;
            };
            let io = if due[2] || due[3] {
                fs::read_to_string(dir.join("io")).unwrap_or_default()
            } else {
                String::new()
            };
            let bytes = |key: &str| {
                io.lines()
                    .find_map(|l| l.strip_prefix(key)?.trim().parse().ok())
            };
            let values = [
                Some(cpu),
                Some(rss),
                bytes("read_bytes:"),
                bytes("write_bytes:"),
                if due[4] { gpu(&dir) } else { None },
            ];
            for (i, rank) in self.ranks.iter_mut().enumerate() {
                if !due[i] {
                    continue;
                }
                let Some(count) = values[i] else { continue };
                let id = (pid, start);
                let value = if i == 1 {
                    count
                } else {
                    next[i].insert(id, count);
                    let Some(diff) = rank.before.get(&id).and_then(|n| count.checked_sub(*n))
                    else {
                        continue;
                    };
                    let seconds = now.duration_since(rank.sampled.unwrap()).as_secs_f64();
                    let factor = match i {
                        0 => 1000. / rustix::param::clock_ticks_per_second() as f64,
                        4 => 1e-6,
                        _ => 1.,
                    };
                    (diff as f64 * factor / seconds).round() as u64
                };
                if rank.winner.as_ref().is_none_or(|(best, _)| value > *best) {
                    rank.winner = Some((value, name.clone()));
                }
            }
        }
        for (i, rank) in self.ranks.iter_mut().enumerate() {
            if due[i] {
                rank.before = std::mem::take(&mut next[i]);
                rank.sampled = Some(now);
                rank.stamp = timestamp();
                if let Some((value, _)) = rank.winner {
                    if rank.history.len() == 60 {
                        rank.history.pop_front();
                    }
                    rank.history.push_back(value);
                } else {
                    rank.history.clear();
                }
                rank.warming = rank.winner.is_none() && !rank.before.is_empty();
            }
        }
    }
    pub fn fields(&self, key: &str) -> Vec<Field> {
        let Some(i) = KEYS.iter().position(|k| *k == key) else {
            return vec![];
        };
        let rank = &self.ranks[i];
        let Some((value, name)) = &rank.winner else {
            let status = if rank.warming {
                "warming"
            } else {
                "unavailable"
            };
            return vec![
                (
                    "measure",
                    Ok(serde_json::json!({"status":status}).to_string()),
                ),
                ("text", Err(Unavailable::NotApplicable)),
                ("history", Err(Unavailable::NotApplicable)),
                ("level", Err(Unavailable::NotApplicable)),
            ];
        };
        let (unit, display) = match i {
            1 => ("B", format::bytes(*value)),
            2 | 3 => ("B/s", format::rate(*value as f64)),
            _ => ("permille", format!("{:.1}%", *value as f64 / 10.)),
        };
        let mut sample = measure_at(*value, unit, None, rank.stamp);
        let high = rank.history.iter().copied().max().unwrap_or(1).max(1);
        let series = rank
            .history
            .iter()
            .map(|v| (u128::from(*v) * 1000 / u128::from(high)).to_string())
            .collect::<Vec<_>>()
            .join(",");
        if let Ok(raw) = &mut sample.1
            && let Ok(mut row) = serde_json::from_str::<serde_json::Value>(raw)
        {
            row["process"] = serde_json::json!(name);
            *raw = row.to_string();
        }
        vec![
            sample,
            ("history", Ok(series)),
            ("text", Ok(format!("{name} · {display}"))),
            level(StatusLevel::Active),
        ]
    }
}

#[test]
fn reused_pid_does_not_inherit_io() {
    let root = std::env::temp_dir().join(format!("mf-rank-{}", std::process::id()));
    let dir = root.join("proc/123");
    fs::create_dir_all(&dir).unwrap();
    let mut ranks = Rankings::default();
    let now = Instant::now();
    let mut scan = |start, n, t| {
        let mut fields = ["0"; 22];
        fields[19] = start;
        fs::write(dir.join("stat"), format!("123 (a)b) {}", fields.join(" "))).unwrap();
        fs::write(dir.join("io"), format!("read_bytes: {n}")).unwrap();
        ranks.scan(&root, &|key| key == KEYS[2], now + Duration::from_secs(t));
        ranks.ranks[2].winner.clone()
    };
    assert_eq!(scan("11", 100, 0), None);
    assert_eq!(scan("11", 300, 2), Some((100, "a)b".into())));
    assert_eq!(scan("12", 900, 4), None);
    fs::remove_dir_all(root).unwrap();
}
