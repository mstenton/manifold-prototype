//! Extra machine readings. Files shared by several readings are opened once per tick.
use crate::{
    format,
    sample::{Field, level, measure_at, timestamp},
};
use manifold_system_catalogue::{Entry, Source, discover};
use manifold_vocab::{StatusLevel, Unavailable};
use std::{
    collections::{BTreeMap, VecDeque},
    fs,
    path::{Path, PathBuf},
    time::Instant,
};

#[derive(Default)]
pub struct Extra {
    entries: BTreeMap<String, Entry>,
    root: PathBuf,
    mounts: BTreeMap<PathBuf, (Instant, u64, Option<Space>)>,
    stamps: BTreeMap<String, u64>,
    inputs: BTreeMap<PathBuf, String>,
    before: BTreeMap<String, (u64, u64, Instant)>,
    history: BTreeMap<String, VecDeque<i64>>,
    warming: std::collections::BTreeSet<String>,
}

impl Extra {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.into(),
            entries: discover(root)
                .into_iter()
                .map(|e| (e.name.0.clone(), e))
                .collect(),
            ..Self::default()
        }
    }
    pub fn begin(&mut self, active: &impl Fn(&str) -> bool) {
        self.inputs.clear();
        self.stamps.retain(|key, _| active(key));
        self.before.retain(|key, _| active(key));
        self.history.retain(|key, _| active(key));
        self.warming.clear();
    }
    pub fn warming(&self, key: &str) -> bool {
        self.warming.contains(key)
    }
    pub fn fields(&mut self, key: &str, now: Instant) -> Vec<Field> {
        if !self.entries.contains_key(key)
            && key.contains('/')
            && manifold_protocols::SystemFamily::of(key.split('/').next().unwrap_or_default())
                .is_none()
        {
            self.entries = discover(&self.root)
                .into_iter()
                .map(|e| (e.name.0.clone(), e))
                .collect();
        }
        let Some(entry) = self.entries.get(key) else {
            return Vec::new();
        };
        let mut warming = false;
        let mut stamp = timestamp();
        let value = if let Source::Filesystem(kind) = entry.source {
            let row = self
                .mounts
                .entry(entry.path.clone())
                .or_insert_with(|| (now, stamp, space(&self.root, &entry.path)));
            if now.duration_since(row.0).as_secs() >= 10 {
                *row = (now, stamp, space(&self.root, &entry.path));
            }
            stamp = row.1;
            row.2.and_then(|s| s.read(kind))
        } else {
            let text = self
                .inputs
                .entry(entry.path.clone())
                .or_insert_with(|| fs::read_to_string(&entry.path).unwrap_or_default());
            sample(entry, text, now, &mut self.before, &mut warming)
        };
        let Some((value, unit, max)) = value else {
            self.history.remove(key);
            if warming {
                self.warming.insert(key.to_string());
                return vec![];
            }
            self.before.remove(key);
            return ["text", "history", "level"]
                .map(|k| (k, Err(Unavailable::NotApplicable)))
                .into();
        };
        let history = self.history.entry(key.to_string()).or_default();
        if self.stamps.insert(key.to_string(), stamp) != Some(stamp) {
            if history.len() == 120 {
                history.pop_front();
            }
            history.push_back(value);
        }
        let high = max.unwrap_or_else(|| history.iter().copied().max().unwrap_or(1).max(1) as u64);
        let series = history
            .iter()
            .map(|n| ((i128::from(*n) * 1000 / i128::from(high.max(1))).clamp(0, 1000)).to_string())
            .collect::<Vec<_>>()
            .join(",");
        let label = match unit {
            "permille" => format::percent(value as u16),
            "kHz" => format!("{:.2} GHz", value as f64 / 1e6),
            "B" => format::bytes(value as u64),
            "B/s" => format::rate(value as f64),
            "µW" => format!("{:.2} W", value as f64 / 1e6),
            "µJ" => format!("{:.2} J", value as f64 / 1e6),
            "µWh" => format!("{:.2} Wh", value as f64 / 1e6),
            "µV" => format!("{:.2} V", value as f64 / 1e6),
            "µA" => format!("{:.2} A", value as f64 / 1e6),
            "bool" => if value == 1 { "Online" } else { "Offline" }.into(),
            "s" => format!(
                "{}d {:02}h {:02}m",
                value / 86400,
                value / 3600 % 24,
                value / 60 % 60
            ),
            _ => format!("{value} {unit}").trim().into(),
        };
        vec![
            measure_at(value, unit, max, stamp),
            ("text", Ok(label)),
            ("history", Ok(series)),
            level(StatusLevel::Active),
        ]
    }
}

fn sample(
    entry: &Entry,
    text: &str,
    now: Instant,
    before: &mut BTreeMap<String, (u64, u64, Instant)>,
    warming: &mut bool,
) -> Option<(i64, &'static str, Option<u64>)> {
    use Source::*;
    let number = || text.trim().parse::<i64>().ok();
    let mut delta = |count: u64, total: u64| {
        *warming = true;
        let (last, base, time) = before.insert(entry.name.0.clone(), (count, total, now))?;
        let elapsed = now.checked_duration_since(time)?.as_secs_f64();
        if elapsed <= 0.0 {
            return None;
        }
        Some((count.checked_sub(last)?, total.checked_sub(base)?, elapsed))
    };
    Some(match entry.source {
        Ranking | Filesystem(_) => return None,
        Uptime => (
            text.split_whitespace()
                .next()?
                .split('.')
                .next()?
                .parse()
                .ok()?,
            "s",
            None,
        ),
        Clock => (number()?, "kHz", None),
        Core => {
            let cpu = entry.name.members().next()?;
            let line = text
                .lines()
                .find(|l| l.split_whitespace().next() == Some(cpu))?;
            let times =
                crate::sample::parse_stat(&format!("cpu {}", line.strip_prefix(cpu)?.trim()))?;
            let (busy, total, _) = delta(times.busy, times.total)?;
            if total == 0 {
                return None;
            }
            (
                ((busy as f64 / total as f64 * 1000.).min(1000.)) as i64,
                "permille",
                Some(1000),
            )
        }
        Gtt => {
            let total = text.trim().parse::<u64>().ok().filter(|n| *n > 0)?;
            let used = fs::read_to_string(entry.path.with_file_name("mem_info_gtt_used"))
                .ok()?
                .trim()
                .parse()
                .ok()?;
            (used, "B", Some(total))
        }
        Disk(i) => {
            let (diff, _, secs) = delta(text.split_whitespace().nth(i)?.parse().ok()?, 0)?;
            let rate = diff as f64 / secs;
            match i {
                9 => (rate.min(1000.) as i64, "permille", Some(1000)),
                2 | 6 => ((rate * 512.).round() as i64, "B/s", None),
                _ => (rate.round() as i64, "IOPS", None),
            }
        }
        Network("carrier") | Supply("bool") => (number()?, "bool", Some(1)),
        Network("rx_rate" | "tx_rate") | EnergyRate => {
            let (diff, _, secs) = delta(text.trim().parse().ok()?, 0)?;
            (
                (diff as f64 / secs).round() as i64,
                if matches!(entry.source, EnergyRate) {
                    "µW"
                } else {
                    "B/s"
                },
                None,
            )
        }
        Network(key) => (
            number()?,
            if key.ends_with("_bytes") { "B" } else { "" },
            None,
        ),
        Supply(unit) | Sensor(unit) => (number()?, unit, None),
    })
}

#[derive(Clone, Copy)]
struct Space {
    used: u64,
    available: u64,
    total: u64,
}

fn space(root: &Path, path: &Path) -> Option<Space> {
    if !manifold_system_catalogue::local_mounts(root)
        .iter()
        .any(|p| p == path)
    {
        return None;
    }
    let stat = rustix::fs::statvfs(path).ok()?;
    Some(Space {
        used: stat
            .f_blocks
            .checked_sub(stat.f_bfree)?
            .checked_mul(stat.f_frsize)?,
        available: stat.f_bavail.checked_mul(stat.f_frsize)?,
        total: stat.f_blocks.checked_mul(stat.f_frsize)?,
    })
}
impl Space {
    fn read(self, kind: &str) -> Option<(i64, &'static str, Option<u64>)> {
        match kind {
            "used" => Some((self.used.try_into().ok()?, "B", None)),
            "available" => Some((self.available.try_into().ok()?, "B", None)),
            "capacity" => Some((self.total.try_into().ok()?, "B", None)),
            "usage" => {
                let span = self.used.checked_add(self.available)?;
                (span > 0).then(|| {
                    (
                        (u128::from(self.used) * 1000 / u128::from(span)) as i64,
                        "permille",
                        Some(1000),
                    )
                })
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reserved_blocks_do_not_count_as_available() {
        let s = Space {
            used: 60,
            available: 20,
            total: 100,
        };
        assert_eq!(s.read("usage"), Some((750, "permille", Some(1000))));
    }
    #[test]
    fn disk_busy_and_reset() {
        let entry = Entry {
            name: manifold_vocab::SubscriptionName("system.busy/disk".into()),
            source: Source::Disk(9),
            device: String::new(),
            label: String::new(),
            path: PathBuf::new(),
        };
        let mut before = BTreeMap::new();
        let now = Instant::now();
        let mut read = |s, n| {
            sample(
                &entry,
                &format!("0 0 0 0 0 0 0 0 0 {n}"),
                now + std::time::Duration::from_secs(s),
                &mut before,
                &mut false,
            )
        };
        assert_eq!(read(0, 50), None);
        assert_eq!(read(1, 550), Some((500, "permille", Some(1000))));
        assert_eq!(read(2, 1), None);
    }
}
