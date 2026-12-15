//! Reading the machine, and saying what was read. Parsing and wording are
//! pure functions of the text read, so they are tested without a machine.

use std::{collections::VecDeque, fs, path::PathBuf, time::Instant};

use manifold_vocab::{StatusLevel, Unavailable};

use crate::{CPU, LOAD, MEMORY, NETWORK, SWAP, dynamic::Dynamic, format};

/// How many samples of history a graph is given.
const HISTORY: usize = 120;
/// The smallest scale a network graph is drawn against, so a trickle does
/// not fill it.
const NETWORK_FLOOR: f64 = 100.0 * 1024.0;

/// Aggregate processor time: all of it, and the part not idle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CpuTimes {
    pub total: u64,
    pub busy: u64,
}

/// The `cpu` line of `/proc/stat`, whose fields are user, nice, system, idle,
/// iowait, irq, softirq, steal. Idle and iowait are not busy.
pub fn parse_stat(text: &str) -> Option<CpuTimes> {
    let line = text.lines().find(|line| line.starts_with("cpu "))?;
    let fields: Vec<u64> = line
        .split_whitespace()
        .skip(1)
        .take(8)
        .map(|field| field.parse().ok())
        .collect::<Option<_>>()?;
    if fields.len() < 4 {
        return None;
    }
    let total: u64 = fields.iter().sum();
    let idle = fields[3] + fields.get(4).copied().unwrap_or(0);
    Some(CpuTimes {
        total,
        busy: total - idle,
    })
}

/// How busy the processor was between two readings, in thousandths.
pub fn busy_permille(before: CpuTimes, now: CpuTimes) -> Option<u16> {
    let total = now.total.checked_sub(before.total).filter(|t| *t > 0)?;
    let busy = now.busy.checked_sub(before.busy)?;
    Some((busy * 1000 / total).min(1000) as u16)
}

/// Total and available memory, in KiB, from `/proc/meminfo`.
pub fn parse_meminfo(text: &str) -> Option<(u64, u64)> {
    let find = |name: &str| -> Option<u64> {
        text.lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))?
            .split_whitespace()
            .next()?
            .parse()
            .ok()
    };
    Some((find("MemTotal")?, find("MemAvailable")?))
}

/// Total and free swap, in KiB. A machine with none has a total of zero.
pub fn parse_swap(text: &str) -> Option<(u64, u64)> {
    let find = |name: &str| -> Option<u64> {
        text.lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))?
            .split_whitespace()
            .next()?
            .parse()
            .ok()
    };
    Some((find("SwapTotal")?, find("SwapFree")?))
}

/// The one, five and fifteen minute load averages.
pub fn parse_loadavg(text: &str) -> Option<[f32; 3]> {
    let mut parts = text.split_whitespace();
    Some([
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    ])
}

/// Bytes received and sent over every interface but loopback.
pub fn parse_net_dev(text: &str) -> Option<(u64, u64)> {
    let mut found = false;
    let (mut received, mut sent) = (0_u64, 0_u64);
    for line in text.lines().skip(2) {
        let (name, counters) = line.split_once(':')?;
        if name.trim() == "lo" {
            continue;
        }
        let counters: Vec<&str> = counters.split_whitespace().collect();
        received += counters.first()?.parse::<u64>().ok()?;
        sent += counters.get(8)?.parse::<u64>().ok()?;
        found = true;
    }
    found.then_some((received, sent))
}

/// Everything the sampler has, as of its last reading.
pub struct Sampler {
    cpu_before: Option<CpuTimes>,
    net_before: Option<(u64, u64, Instant)>,
    cpu: Option<u16>,
    cpu_history: VecDeque<u16>,
    memory: Option<(u64, u64)>,
    load: Option<[f32; 3]>,
    load_history: VecDeque<u16>,
    threads: usize,
    /// Bytes a second, received and sent.
    network: Option<(f64, f64)>,
    network_history: VecDeque<f64>,
    swap: Option<(u64, u64)>,
    /// What there is one of per thing the machine has.
    rankings: crate::ranking::Rankings,
    extra: crate::extra::Extra,
    dynamic: Dynamic,
    /// Where `proc/` and `sys/` are: `/`, except under test.
    root: PathBuf,
}

/// Text read from the machine, so a reading can be made from anything.
pub struct Inputs<'a> {
    pub stat: &'a str,
    pub meminfo: &'a str,
    pub loadavg: &'a str,
    pub net_dev: &'a str,
    pub now: Instant,
}

impl Sampler {
    pub fn new() -> Self {
        Self::at(PathBuf::from("/"))
    }

    /// A sampler reading `root/proc` and `root/sys`.
    pub fn at(root: PathBuf) -> Self {
        Self {
            cpu_before: None,
            net_before: None,
            cpu: None,
            cpu_history: VecDeque::new(),
            memory: None,
            load: None,
            load_history: VecDeque::new(),
            threads: std::thread::available_parallelism().map_or(1, usize::from),
            network: None,
            network_history: VecDeque::new(),
            swap: None,
            rankings: Default::default(),
            extra: crate::extra::Extra::new(&root),
            dynamic: Dynamic::new(root.join("sys")),
            root,
        }
    }

    /// One reading of the real machine.
    pub fn read(&mut self, active: impl Fn(&str) -> bool) {
        self.rankings.scan(&self.root, &active, Instant::now());
        self.extra.begin(&active);
        self.dynamic.retain(&active);
        let read = |path: &str| fs::read_to_string(self.root.join(path)).unwrap_or_default();
        let (stat, meminfo, loadavg, net_dev) = (
            if active(CPU) {
                read("proc/stat")
            } else {
                String::new()
            },
            if active(MEMORY) || active(SWAP) {
                read("proc/meminfo")
            } else {
                String::new()
            },
            if active(LOAD) {
                read("proc/loadavg")
            } else {
                String::new()
            },
            if active(NETWORK) {
                read("proc/net/dev")
            } else {
                String::new()
            },
        );
        self.feed(&Inputs {
            stat: &stat,
            meminfo: &meminfo,
            loadavg: &loadavg,
            net_dev: &net_dev,
            now: Instant::now(),
        });
    }

    pub fn warming(&self, key: &str) -> bool {
        match key {
            CPU => self.cpu_before.is_some(),
            NETWORK => self.net_before.is_some(),
            _ => self.dynamic.warming(key) || self.extra.warming(key),
        }
    }

    pub fn feed(&mut self, inputs: &Inputs<'_>) {
        self.cpu = None;
        self.network = None;
        let current = parse_stat(inputs.stat);
        if let Some(now) = current {
            self.cpu = self
                .cpu_before
                .and_then(|before| busy_permille(before, now));
            self.cpu_before = Some(now);
            if let Some(cpu) = self.cpu {
                push(&mut self.cpu_history, cpu);
            }
        }
        if self.cpu.is_none() {
            self.cpu_history.clear();
            self.cpu_before = current;
        }
        self.memory = parse_meminfo(inputs.meminfo);
        self.swap = parse_swap(inputs.meminfo);
        self.load = parse_loadavg(inputs.loadavg);
        if let Some(load) = self.load {
            let per_thread = load[0] / self.threads as f32;
            push(
                &mut self.load_history,
                (per_thread * 1000.0).clamp(0.0, 1000.0) as u16,
            );
        } else {
            self.load_history.clear();
        }
        if let Some((received, sent)) = parse_net_dev(inputs.net_dev) {
            if let Some((was_received, was_sent, then)) = self.net_before {
                let seconds = inputs.now.duration_since(then).as_secs_f64();
                if seconds > 0.0 && received >= was_received && sent >= was_sent {
                    let rates = (
                        received.saturating_sub(was_received) as f64 / seconds,
                        sent.saturating_sub(was_sent) as f64 / seconds,
                    );
                    self.network = Some(rates);
                    push(&mut self.network_history, rates.0 + rates.1);
                }
            }
            self.net_before = Some((received, sent, inputs.now));
        } else {
            self.net_before = None;
        }
        if self.network.is_none() {
            self.network_history.clear();
        }
    }
}

impl Default for Sampler {
    fn default() -> Self {
        Self::new()
    }
}

fn push<T>(history: &mut VecDeque<T>, value: T) {
    if history.len() == HISTORY {
        history.pop_front();
    }
    history.push_back(value);
}

pub(crate) type Field = (&'static str, Result<String, Unavailable>);

fn join(samples: &VecDeque<u16>) -> String {
    samples
        .iter()
        .map(u16::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

/// Native values, independent of launcher formatting (§10.5).
pub(crate) fn timestamp() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub(crate) fn measure(value: impl Into<i128>, unit: &str, maximum: Option<u64>) -> Field {
    measure_at(value, unit, maximum, timestamp())
}

pub(crate) fn measure_at(
    value: impl Into<i128>,
    unit: &str,
    maximum: Option<u64>,
    stamp: u64,
) -> Field {
    (
        "measure",
        Ok(serde_json::json!({
            "status":"ok", "value":value.into(), "unit":unit, "maximum":maximum,
            "timestamp":stamp
        })
        .to_string()),
    )
}

pub(crate) fn level(level: StatusLevel) -> Field {
    ("level", Ok(level.name().to_string()))
}

/// Good below `warn`, warning below `critical`, critical from there.
pub(crate) fn graded(value: f64, warn: f64, critical: f64) -> StatusLevel {
    if value < warn {
        StatusLevel::Good
    } else if value < critical {
        StatusLevel::Warning
    } else {
        StatusLevel::Critical
    }
}

/// What to say for `subscription` now. A field is left out until there is a
/// reading for it, so the card keeps its fallback rather than show a guess.
/// Readings of a particular sensor, disk or interface read their file here, as
/// the one thing not already read.
pub fn fields(subscription: &str, sampler: &mut Sampler) -> Vec<Field> {
    match subscription {
        CPU => {
            let Some(cpu) = sampler.cpu else {
                return Vec::new();
            };
            vec![
                measure(cpu, "permille", Some(1000)),
                ("text", Ok(format::percent(cpu))),
                ("history", Ok(join(&sampler.cpu_history))),
                level(graded(f64::from(cpu), 600.0, 850.0)),
            ]
        }
        MEMORY => {
            let Some((total, available)) = sampler.memory.filter(|(total, _)| *total > 0) else {
                return Vec::new();
            };
            let used = total.saturating_sub(available);
            let permille = (used * 1000 / total).min(1000) as u16;
            vec![
                measure(used * 1024, "B", Some(total * 1024)),
                ("text", Ok(format::percent(permille))),
                ("meter", Ok(permille.to_string())),
                (
                    "detail",
                    Ok(format!(
                        "{} of {}",
                        format::bytes(used * 1024),
                        format::bytes(total * 1024)
                    )),
                ),
                level(graded(f64::from(permille), 700.0, 900.0)),
            ]
        }
        LOAD => {
            let Some(load) = sampler.load else {
                return Vec::new();
            };
            let per_thread = f64::from(load[0]) / sampler.threads as f64;
            vec![
                measure((load[0] * 1000.).round() as i64, "milliload", None),
                ("text", Ok(format!("{:.2}", load[0]))),
                ("history", Ok(join(&sampler.load_history))),
                (
                    "detail",
                    Ok(format!(
                        "{:.2}  {:.2}  {:.2}  ·  {} threads",
                        load[0], load[1], load[2], sampler.threads
                    )),
                ),
                level(graded(per_thread, 0.7, 1.0)),
            ]
        }
        NETWORK => {
            let Some((received, sent)) = sampler.network else {
                return Vec::new();
            };
            let scale = sampler
                .network_history
                .iter()
                .copied()
                .fold(NETWORK_FLOOR, f64::max);
            let history = sampler
                .network_history
                .iter()
                .map(|rate| ((rate / scale * 1000.0) as u16).min(1000).to_string())
                .collect::<Vec<_>>()
                .join(",");
            let busy = received + sent > 10.0 * 1024.0;
            vec![
                measure((received + sent) as u64, "B/s", None),
                ("text", Ok(format!("↓ {}", format::rate(received)))),
                ("detail", Ok(format!("↑ {}", format::rate(sent)))),
                ("history", Ok(history)),
                level(if busy {
                    StatusLevel::Active
                } else {
                    StatusLevel::Inactive
                }),
            ]
        }
        SWAP => {
            let Some((total, free)) = sampler.swap.filter(|(total, _)| *total > 0) else {
                return Vec::new();
            };
            let used = total.saturating_sub(free);
            let permille = (used * 1000 / total).min(1000) as u16;
            vec![
                measure(used * 1024, "B", Some(total * 1024)),
                ("text", Ok(format::percent(permille))),
                ("meter", Ok(permille.to_string())),
                (
                    "detail",
                    Ok(format!(
                        "{} of {}",
                        format::bytes(used * 1024),
                        format::bytes(total * 1024)
                    )),
                ),
                level(graded(f64::from(permille), 250.0, 600.0)),
            ]
        }
        // Everything else is one of something the machine has.
        key if key.starts_with("system.top_") => sampler.rankings.fields(key),
        other => {
            let now = Instant::now();
            let values = sampler.dynamic.fields(other, now);
            if values.is_empty() {
                sampler.extra.fields(other, now)
            } else {
                values
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    const STAT: &str = "cpu  100 0 50 800 50 0 0 0 0 0\ncpu0 1 1 1 1 1 1 1 1 1 1\n";
    const STAT_LATER: &str = "cpu  200 0 100 850 50 0 0 0 0 0\ncpu0 1 1 1 1 1 1 1 1 1 1\n";
    const MEMINFO: &str =
        "MemTotal:       16000000 kB\nMemFree: 1 kB\nMemAvailable:    4000000 kB\n";
    const NET: &str = "Inter-|   Receive    |  Transmit\n face |bytes packets errs drop fifo frame compressed multicast|bytes packets errs drop fifo colls carrier compressed\n    lo: 500 5 0 0 0 0 0 0 500 5 0 0 0 0 0 0\n  eth0: 1000 10 0 0 0 0 0 0 2000 10 0 0 0 0 0 0\n";
    const NET_LATER: &str = "Inter-|   Receive    |  Transmit\n face |bytes packets errs drop fifo frame compressed multicast|bytes packets errs drop fifo colls carrier compressed\n    lo: 900 9 0 0 0 0 0 0 900 9 0 0 0 0 0 0\n  eth0: 3048 20 0 0 0 0 0 0 2512 20 0 0 0 0 0 0\n";

    #[test]
    fn processor_time_counts_idle_and_iowait_as_not_busy() {
        let times = parse_stat(STAT).unwrap();
        assert_eq!(
            times,
            CpuTimes {
                total: 1000,
                busy: 150
            }
        );
        let later = parse_stat(STAT_LATER).unwrap();
        // 150 more busy of 200 more in all.
        assert_eq!(busy_permille(times, later), Some(750));
        // No time passed: no answer rather than a division by zero.
        assert_eq!(busy_permille(times, times), None);
        assert_eq!(parse_stat("nothing"), None);
    }

    #[test]
    fn memory_load_and_network_are_read_from_their_files() {
        assert_eq!(parse_meminfo(MEMINFO), Some((16_000_000, 4_000_000)));
        assert_eq!(parse_meminfo("MemTotal: 1 kB"), None);
        assert_eq!(
            parse_loadavg("0.50 1.25 2.00 1/200 999"),
            Some([0.5, 1.25, 2.0])
        );
        // Loopback is not the network.
        assert_eq!(parse_net_dev(NET), Some((1000, 2000)));
        assert_eq!(parse_net_dev("garbage"), None);
    }

    fn fed() -> Sampler {
        let mut sampler = Sampler::new();
        sampler.threads = 4;
        let start = Instant::now();
        sampler.feed(&Inputs {
            stat: STAT,
            meminfo: MEMINFO,
            loadavg: "2.00 1.00 0.50 1/1 1",
            net_dev: NET,
            now: start,
        });
        sampler.feed(&Inputs {
            stat: STAT_LATER,
            meminfo: MEMINFO,
            loadavg: "2.00 1.00 0.50 1/1 1",
            net_dev: NET_LATER,
            now: start + Duration::from_secs(1),
        });
        sampler
    }

    fn value(fields: &[Field], name: &str) -> String {
        fields
            .iter()
            .find(|(field, _)| *field == name)
            .and_then(|(_, value)| value.clone().ok())
            .unwrap_or_else(|| panic!("no {name} in {fields:?}"))
    }

    #[test]
    fn nothing_is_said_until_there_is_a_reading_to_say_it_about() {
        let mut sampler = Sampler::new();
        sampler.feed(&Inputs {
            stat: STAT,
            meminfo: MEMINFO,
            loadavg: "1 1 1 1/1 1",
            net_dev: NET,
            now: Instant::now(),
        });
        // The first reading of a rate has nothing to compare with.
        assert!(fields(CPU, &mut sampler).is_empty());
        assert!(fields(NETWORK, &mut sampler).is_empty());
        // A level reading needs only the one.
        assert!(!fields(MEMORY, &mut sampler).is_empty());
    }

    #[test]
    fn the_processor_card_says_how_busy_in_words_a_graph_and_a_level() {
        let mut sampler = fed();
        let fields = fields(CPU, &mut sampler);
        assert_eq!(value(&fields, "text"), "75%");
        assert_eq!(value(&fields, "history"), "750");
        assert_eq!(value(&fields, "level"), "warning");
    }

    #[test]
    fn the_memory_card_says_used_over_total() {
        let mut sampler = fed();
        let fields = fields(MEMORY, &mut sampler);
        // 12,000,000 of 16,000,000 KiB.
        assert_eq!(value(&fields, "text"), "75%");
        assert_eq!(value(&fields, "meter"), "750");
        assert_eq!(value(&fields, "detail"), "11.4 GiB of 15.3 GiB");
        assert_eq!(value(&fields, "level"), "warning");
    }

    #[test]
    fn the_load_card_is_judged_per_thread() {
        let mut sampler = fed();
        let fields = fields(LOAD, &mut sampler);
        assert_eq!(value(&fields, "text"), "2.00");
        // 2.0 over four threads is half.
        assert_eq!(value(&fields, "history"), "500,500");
        assert_eq!(value(&fields, "level"), "good");
        assert!(value(&fields, "detail").ends_with("4 threads"));
    }

    #[test]
    fn the_network_card_reports_rates_and_scales_its_graph_to_the_window() {
        let mut sampler = fed();
        let fields = fields(NETWORK, &mut sampler);
        // 2048 bytes in, 512 out over one second.
        assert_eq!(value(&fields, "text"), "↓ 2.00 KiB/s");
        assert_eq!(value(&fields, "detail"), "↑ 512 B/s");
        // Against the floor of 100 KiB/s, not against itself.
        let history: u16 = value(&fields, "history").parse().unwrap();
        assert!(history < 50, "{history}");
        assert_eq!(value(&fields, "level"), "inactive");
    }

    #[test]
    fn a_gap_invalidates_rate_baselines_and_history() {
        let mut sampler = fed();
        sampler.read(|_| false);
        assert!(sampler.cpu_before.is_none() && sampler.net_before.is_none());
        assert!(sampler.cpu_history.is_empty() && sampler.network_history.is_empty());
        assert!(sampler.memory.is_none() && sampler.load.is_none());
        sampler.read(|key| key == MEMORY);
        assert!(sampler.memory.is_some());
        assert!(sampler.cpu_before.is_none() && sampler.net_before.is_none());
    }

    #[test]
    fn history_keeps_only_the_newest_samples() {
        let mut history = VecDeque::new();
        for sample in 0..(HISTORY as u16 + 10) {
            push(&mut history, sample);
        }
        assert_eq!(history.len(), HISTORY);
        assert_eq!(history.front(), Some(&10));
    }

    #[test]
    fn swap_is_used_over_total_and_a_machine_without_any_says_nothing() {
        assert_eq!(
            parse_swap("SwapTotal: 8000 kB\nSwapFree: 2000 kB\n"),
            Some((8000, 2000))
        );
        let mut sampler = fed();
        // `fed` has no swap lines: nothing to show, so the card keeps its dash.
        assert!(fields(SWAP, &mut sampler).is_empty());
        sampler.swap = Some((8_000_000, 2_000_000));
        let fields = fields(SWAP, &mut sampler);
        assert_eq!(value(&fields, "text"), "75%");
        assert_eq!(value(&fields, "level"), "critical");
    }

    #[test]
    fn an_unknown_subscription_has_nothing_to_say() {
        assert!(fields("system.nothing", &mut Sampler::new()).is_empty());
    }
}
