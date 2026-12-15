//! Readings that exist once per thing the machine has: each temperature
//! sensor, each fan, each GPU, disk, network interface and battery. The fixed
//! readings in `sample.rs` are the same everywhere; these are found by looking
//! at what is there, so their names are too.
//!
//! A subscription is `system.<kind>/<what>`, where `<what>` is the path below
//! `/sys` that says which one (`system.temp/hwmon3/temp1`, `system.net/wlp9s0`).
//! The Provider that lists these cards writes the same names (§6.2); neither
//! crate knows the other, and both take the families from `SystemFamily`. A test
//! that sees both still checks they list the same things.

use std::{
    collections::{BTreeMap, VecDeque},
    fs,
    path::{Path, PathBuf},
    time::Instant,
};

use manifold_protocols::SystemFamily;
use manifold_vocab::{StatusLevel, SubscriptionName, Unavailable};

use crate::{
    format,
    sample::{Field, graded, level},
};

/// How many samples of history a graph is given.
const HISTORY: usize = 120;
/// The smallest scales graphs are drawn against, so a trickle does not fill
/// them: bytes a second for a disk, revolutions a minute for a fan.
const IO_FLOOR: f64 = 20.0 * 1024.0 * 1024.0;
const NETWORK_FLOOR: f64 = 100.0 * 1024.0;
const FAN_FLOOR: f64 = 2500.0;

/// Block devices that are not storage a person would look for.
const NOT_STORAGE: [&str; 3] = ["loop", "ram", "zram"];

pub const FREQUENCY: &str = "system.frequency";

fn names(dir: &Path) -> Vec<String> {
    let mut found: Vec<String> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    found.sort();
    found
}

/// The block devices that are storage (§5.1: the filesystem is not an
/// external program).
pub fn is_storage(name: &str) -> bool {
    !NOT_STORAGE.iter().any(|prefix| name.starts_with(prefix))
}

/// An interface that is hardware, not a bridge, a tunnel or a container's end
/// of a cable: its `device` link is what says so.
pub fn is_physical(interface: &Path) -> bool {
    interface.join("device").exists()
}

/// The name of one thing the machine has, as the Provider that lists it writes
/// it: both take the families and their member counts from `SystemFamily`, and
/// the form of a name from `SubscriptionName`, so the two cannot drift. A
/// directory entry that cannot be a member is not served.
fn member(family: SystemFamily, members: &[&str]) -> Option<String> {
    if !family.fits(members) {
        return None;
    }
    SubscriptionName::of(family.family(), members.iter().copied()).map(|name| name.0)
}

/// A name read as one of this domain's: its family and the members that say
/// which. `None` for one that is not well formed, is not of a family here, or
/// has the wrong number of members.
fn parse(name: &SubscriptionName) -> Option<(SystemFamily, Vec<&str>)> {
    if !name.is_well_formed() {
        return None;
    }
    let family = SystemFamily::of(name.family())?;
    let members: Vec<&str> = name.members().collect();
    family.fits(&members).then_some((family, members))
}

/// Every per-thing subscription this machine can serve, from `sys` (`/sys`).
pub fn discover(sys: &Path) -> Vec<String> {
    let mut found = Vec::new();
    for chip in names(&sys.join("class/hwmon")) {
        let dir = sys.join("class/hwmon").join(&chip);
        for file in names(&dir) {
            let Some(sensor) = file.strip_suffix("_input") else {
                continue;
            };
            let kind = ["temp", "fan"].into_iter().find(|kind| {
                sensor.starts_with(kind) && sensor[kind.len()..].parse::<u32>().is_ok()
            });
            let family = match kind {
                Some("temp") => Some(SystemFamily::Temp),
                Some("fan") => Some(SystemFamily::Fan),
                _ => None,
            };
            found.extend(family.and_then(|family| member(family, &[&chip, sensor])));
        }
        for sensor in (1..=8).map(|n| format!("power{n}")) {
            if power_files(&dir, &sensor).is_some() {
                found.extend(member(SystemFamily::Power, &[&chip, &sensor]));
            }
        }
    }
    for card in names(&sys.join("class/drm")) {
        // `card0` and not `card0-DP-1`, which is a connector.
        if !card.starts_with("card") || card.contains('-') {
            continue;
        }
        let device = sys.join("class/drm").join(&card).join("device");
        if device.join("gpu_busy_percent").is_file() {
            found.extend(member(SystemFamily::Gpu, &[&card]));
        }
        if device.join("mem_info_vram_total").is_file() {
            found.extend(member(SystemFamily::Vram, &[&card]));
        }
    }
    for block in names(&sys.join("block")) {
        if is_storage(&block) && sys.join("block").join(&block).join("stat").is_file() {
            found.extend(member(SystemFamily::Io, &[&block]));
        }
    }
    for interface in names(&sys.join("class/net")) {
        if is_physical(&sys.join("class/net").join(&interface)) {
            found.extend(member(SystemFamily::Net, &[&interface]));
        }
    }
    for supply in names(&sys.join("class/power_supply")) {
        let dir = sys.join("class/power_supply").join(&supply);
        let battery =
            fs::read_to_string(dir.join("type")).is_ok_and(|kind| kind.trim() == "Battery");
        if battery && dir.join("capacity").is_file() {
            found.extend(member(SystemFamily::Battery, &[&supply]));
        }
    }
    if cpu_frequencies(sys).is_some() {
        found.push(FREQUENCY.to_string());
    }
    found
}

/// Whether `name` is something this machine has *now*, asked of the one name
/// and not by walking everything: Core asks as a lease is granted, and a device
/// that appeared since the program started is exactly what it is asking about.
/// It agrees with `discover` on what a thing is, and a test holds them to it.
pub fn serves(sys: &Path, name: &SubscriptionName) -> bool {
    if name.0 == FREQUENCY {
        return cpu_frequencies(sys).is_some();
    }
    let Some((family, members)) = parse(name) else {
        return false;
    };
    let hwmon = |chip: &str| sys.join("class/hwmon").join(chip);
    let card = |card: &str| {
        // `card0` and not `card0-DP-1`, which is a connector.
        (card.starts_with("card") && !card.contains('-'))
            .then(|| sys.join("class/drm").join(card).join("device"))
    };
    match (family, members.as_slice()) {
        (SystemFamily::Temp | SystemFamily::Fan, [chip, sensor]) => {
            let kind = if family == SystemFamily::Temp {
                "temp"
            } else {
                "fan"
            };
            sensor.starts_with(kind)
                && sensor[kind.len()..].parse::<u32>().is_ok()
                && hwmon(chip).join(format!("{sensor}_input")).is_file()
        }
        (SystemFamily::Power, [chip, sensor]) => power_files(&hwmon(chip), sensor).is_some(),
        (SystemFamily::Gpu, [name]) => {
            card(name).is_some_and(|device| device.join("gpu_busy_percent").is_file())
        }
        (SystemFamily::Vram, [name]) => {
            card(name).is_some_and(|device| device.join("mem_info_vram_total").is_file())
        }
        (SystemFamily::Io, [block]) => {
            is_storage(block) && sys.join("block").join(block).join("stat").is_file()
        }
        (SystemFamily::Net, [interface]) => is_physical(&sys.join("class/net").join(interface)),
        (SystemFamily::Battery, [supply]) => {
            let dir = sys.join("class/power_supply").join(supply);
            fs::read_to_string(dir.join("type")).is_ok_and(|kind| kind.trim() == "Battery")
                && dir.join("capacity").is_file()
        }
        _ => false,
    }
}

/// A power reading is only worth a bar where there is a limit to be a
/// fraction of: the file it is read from, and the file that limit is in.
fn power_files(chip: &Path, sensor: &str) -> Option<(PathBuf, PathBuf)> {
    let first = |suffixes: &[&str]| {
        suffixes
            .iter()
            .map(|suffix| chip.join(format!("{sensor}_{suffix}")))
            .find(|path| path.is_file())
    };
    Some((
        first(&["average", "input"])?,
        first(&["cap", "cap_max", "max"])?,
    ))
}

fn number(path: &Path) -> Option<u64> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// Each logical processor's current frequency, and the highest any can reach,
/// in kHz.
fn cpu_frequencies(sys: &Path) -> Option<(Vec<u64>, u64)> {
    let mut now = Vec::new();
    let mut highest = 0;
    for cpu in names(&sys.join("devices/system/cpu")) {
        let is_cpu = cpu
            .strip_prefix("cpu")
            .is_some_and(|rest| rest.parse::<u32>().is_ok());
        if !is_cpu {
            continue;
        }
        let dir = sys.join("devices/system/cpu").join(&cpu).join("cpufreq");
        if let Some(current) = number(&dir.join("scaling_cur_freq")) {
            now.push(current);
            highest = highest.max(number(&dir.join("cpuinfo_max_freq")).unwrap_or(current));
        }
    }
    (!now.is_empty() && highest > 0).then_some((now, highest))
}

fn absent(fields: &[&'static str]) -> Vec<Field> {
    fields
        .iter()
        .map(|field| (*field, Err(Unavailable::NotApplicable)))
        .collect()
}

/// Kept between readings: the samples a graph is drawn from, and the counters
/// a rate is the difference of.
pub struct Dynamic {
    sys: PathBuf,
    history: BTreeMap<String, VecDeque<f64>>,
    counters: BTreeMap<String, (u64, u64, Instant)>,
}

impl Dynamic {
    pub fn new(sys: PathBuf) -> Self {
        Self {
            sys,
            history: BTreeMap::new(),
            counters: BTreeMap::new(),
        }
    }

    pub fn warming(&self, key: &str) -> bool {
        self.counters.contains_key(key)
    }

    pub fn retain(&mut self, active: &impl Fn(&str) -> bool) {
        self.history.retain(|key, _| active(key));
        self.counters.retain(|key, _| active(key));
    }

    /// `value` pushed on `key`'s history, which is then written as thousandths
    /// of the larger of `floor` and the largest sample in the window.
    fn graph(&mut self, key: &str, value: f64, floor: f64) -> String {
        let history = self.history.entry(key.to_string()).or_default();
        if history.len() == HISTORY {
            history.pop_front();
        }
        history.push_back(value);
        let scale = history.iter().copied().fold(floor, f64::max);
        history
            .iter()
            .map(|sample| ((sample / scale * 1000.0) as u16).min(1000).to_string())
            .collect::<Vec<_>>()
            .join(",")
    }

    /// Bytes a second in and out since this key's last counters, or `None`
    /// the first time, when there is nothing to compare with.
    fn rates(&mut self, key: &str, counters: (u64, u64), now: Instant) -> Option<(f64, f64)> {
        let before = self
            .counters
            .insert(key.to_string(), (counters.0, counters.1, now));
        let (was_in, was_out, then) = before?;
        let seconds = now.duration_since(then).as_secs_f64();
        (seconds > 0.0 && counters.0 >= was_in && counters.1 >= was_out).then(|| {
            (
                counters.0.saturating_sub(was_in) as f64 / seconds,
                counters.1.saturating_sub(was_out) as f64 / seconds,
            )
        })
    }

    /// What to say for `subscription` now; nothing for a name this does not
    /// serve, and nothing yet for a rate that has had only one reading.
    pub fn fields(&mut self, subscription: &str, now: Instant) -> Vec<Field> {
        if subscription == FREQUENCY {
            return self.frequency();
        }
        // The same type the Provider names these with, so a name it wrote is
        // one this reads, and one that is not well formed is not read at all.
        let name = SubscriptionName(subscription.to_string());
        let Some((family, parts)) = parse(&name) else {
            return Vec::new();
        };
        match (family, parts.as_slice()) {
            (SystemFamily::Temp, [chip, sensor]) => self.temperature(chip, sensor),
            (SystemFamily::Fan, [chip, sensor]) => self.fan(subscription, chip, sensor),
            (SystemFamily::Power, [chip, sensor]) => self.power(chip, sensor),
            (SystemFamily::Gpu, [card]) => self.gpu(subscription, card),
            (SystemFamily::Vram, [card]) => self.vram(card),
            (SystemFamily::Io, [block]) => self.io(subscription, block, now),
            (SystemFamily::Net, [interface]) => self.net(subscription, interface, now),
            (SystemFamily::Battery, [supply]) => self.battery(supply),
            _ => Vec::new(),
        }
    }

    fn temperature(&self, chip: &str, sensor: &str) -> Vec<Field> {
        let path = self
            .sys
            .join("class/hwmon")
            .join(chip)
            .join(format!("{sensor}_input"));
        let Some(milli) = fs::read_to_string(path)
            .ok()
            .and_then(|text| text.trim().parse::<i64>().ok())
        else {
            return absent(&["text", "meter", "level"]);
        };
        let degrees = milli as f64 / 1000.0;
        vec![
            crate::sample::measure(milli, "m°C", None),
            ("text", Ok(format!("{degrees:.0}°C"))),
            (
                "meter",
                Ok(((degrees * 10.0).clamp(0.0, 1000.0) as u16).to_string()),
            ),
            level(graded(degrees, 70.0, 85.0)),
        ]
    }

    fn fan(&mut self, key: &str, chip: &str, sensor: &str) -> Vec<Field> {
        let dir = self.sys.join("class/hwmon").join(chip);
        let Some(rpm) = number(&dir.join(format!("{sensor}_input"))) else {
            return absent(&["text", "history", "level"]);
        };
        let floor = number(&dir.join(format!("{sensor}_max"))).map_or(FAN_FLOOR, |max| max as f64);
        vec![
            crate::sample::measure(rpm, "rpm", None),
            ("text", Ok(format!("{rpm} RPM"))),
            ("history", Ok(self.graph(key, rpm as f64, floor))),
            level(if rpm > 0 {
                StatusLevel::Active
            } else {
                StatusLevel::Inactive
            }),
        ]
    }

    fn power(&self, chip: &str, sensor: &str) -> Vec<Field> {
        let dir = self.sys.join("class/hwmon").join(chip);
        let Some((value, limit)) = power_files(&dir, sensor)
            .and_then(|(value, limit)| Some((number(&value)?, number(&limit)?)))
            .filter(|(_, limit)| *limit > 0)
        else {
            return absent(&["text", "meter", "detail", "level"]);
        };
        // Microwatts.
        let (watts, limit_watts) = (value as f64 / 1e6, limit as f64 / 1e6);
        let permille = ((value * 1000 / limit).min(1000)) as u16;
        let say = |watts: f64| {
            if watts < 10.0 {
                format!("{watts:.1} W")
            } else {
                format!("{watts:.0} W")
            }
        };
        vec![
            crate::sample::measure(value, "µW", Some(limit)),
            ("text", Ok(say(watts))),
            ("meter", Ok(permille.to_string())),
            ("detail", Ok(format!("of {} limit", say(limit_watts)))),
            level(graded(f64::from(permille), 800.0, 950.0)),
        ]
    }

    fn gpu(&mut self, key: &str, card: &str) -> Vec<Field> {
        let path = self
            .sys
            .join("class/drm")
            .join(card)
            .join("device/gpu_busy_percent");
        let Some(percent) = number(&path) else {
            return absent(&["text", "history", "level"]);
        };
        let permille = (percent * 10).min(1000) as u16;
        vec![
            crate::sample::measure(permille, "permille", Some(1000)),
            ("text", Ok(format::percent(permille))),
            ("history", Ok(self.graph(key, f64::from(permille), 1000.0))),
            level(graded(f64::from(permille), 600.0, 850.0)),
        ]
    }

    fn vram(&self, card: &str) -> Vec<Field> {
        let dir = self.sys.join("class/drm").join(card).join("device");
        let (Some(used), Some(total)) = (
            number(&dir.join("mem_info_vram_used")),
            number(&dir.join("mem_info_vram_total")).filter(|total| *total > 0),
        ) else {
            return absent(&["text", "meter", "detail", "level"]);
        };
        let permille = (used * 1000 / total).min(1000) as u16;
        vec![
            crate::sample::measure(used, "B", Some(total)),
            ("text", Ok(format::percent(permille))),
            ("meter", Ok(permille.to_string())),
            (
                "detail",
                Ok(format!(
                    "{} of {}",
                    format::bytes(used),
                    format::bytes(total)
                )),
            ),
            level(graded(f64::from(permille), 700.0, 900.0)),
        ]
    }

    fn io(&mut self, key: &str, block: &str, now: Instant) -> Vec<Field> {
        let path = self.sys.join("block").join(block).join("stat");
        // Fields 2 and 6 are sectors read and written, in units of 512 bytes.
        let counters = fs::read_to_string(path).ok().and_then(|text| {
            let fields: Vec<u64> = text
                .split_whitespace()
                .map(|field| field.parse().ok())
                .collect::<Option<_>>()?;
            Some((fields.get(2)? * 512, fields.get(6)? * 512))
        });
        let Some(counters) = counters else {
            return absent(&["text", "detail", "history", "level"]);
        };
        let Some((read, written)) = self.rates(key, counters, now) else {
            return Vec::new();
        };
        vec![
            crate::sample::measure((read + written) as u64, "B/s", None),
            ("text", Ok(format!("read {}", format::rate(read)))),
            ("detail", Ok(format!("write {}", format::rate(written)))),
            ("history", Ok(self.graph(key, read + written, IO_FLOOR))),
            level(busy(read + written)),
        ]
    }

    fn net(&mut self, key: &str, interface: &str, now: Instant) -> Vec<Field> {
        let dir = self
            .sys
            .join("class/net")
            .join(interface)
            .join("statistics");
        let (Some(received), Some(sent)) =
            (number(&dir.join("rx_bytes")), number(&dir.join("tx_bytes")))
        else {
            return absent(&["text", "detail", "history", "level"]);
        };
        let Some((down, up)) = self.rates(key, (received, sent), now) else {
            return Vec::new();
        };
        vec![
            crate::sample::measure((down + up) as u64, "B/s", None),
            ("text", Ok(format!("↓ {}", format::rate(down)))),
            ("detail", Ok(format!("↑ {}", format::rate(up)))),
            ("history", Ok(self.graph(key, down + up, NETWORK_FLOOR))),
            level(busy(down + up)),
        ]
    }

    fn battery(&self, supply: &str) -> Vec<Field> {
        let dir = self.sys.join("class/power_supply").join(supply);
        let Some(percent) = number(&dir.join("capacity")) else {
            return absent(&["text", "meter", "detail", "level"]);
        };
        let status = fs::read_to_string(dir.join("status")).unwrap_or_default();
        let status = status.trim();
        let permille = (percent * 10).min(1000) as u16;
        vec![
            crate::sample::measure(permille, "permille", Some(1000)),
            ("text", Ok(format::percent(permille))),
            ("meter", Ok(permille.to_string())),
            ("detail", Ok(status.to_string())),
            level(match status {
                "Charging" => StatusLevel::Active,
                _ if percent <= 15 => StatusLevel::Critical,
                _ if percent <= 30 => StatusLevel::Warning,
                _ => StatusLevel::Good,
            }),
        ]
    }

    fn frequency(&self) -> Vec<Field> {
        let Some((now, highest)) = cpu_frequencies(&self.sys) else {
            return absent(&["text", "meter", "detail", "level"]);
        };
        let average = now.iter().sum::<u64>() / now.len() as u64;
        let ghz = |khz: u64| format!("{:.2} GHz", khz as f64 / 1e6);
        vec![
            crate::sample::measure(average, "kHz", Some(highest)),
            ("text", Ok(ghz(average))),
            (
                "meter",
                Ok((average * 1000 / highest).min(1000).to_string()),
            ),
            ("detail", Ok(format!("of {} highest", ghz(highest)))),
            level(StatusLevel::Good),
        ]
    }
}

/// Moving data at a rate worth noticing is active, and otherwise idle.
fn busy(bytes_per_second: f64) -> StatusLevel {
    if bytes_per_second > 10.0 * 1024.0 {
        StatusLevel::Active
    } else {
        StatusLevel::Inactive
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    struct Tree(PathBuf);

    impl Tree {
        fn new(test: &str) -> Self {
            let root =
                std::env::temp_dir().join(format!("manifold-sys-{}-{test}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).unwrap();
            Self(root)
        }

        fn file(&self, path: &str, text: &str) -> &Self {
            let path = self.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
            self
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn value(fields: &[Field], name: &str) -> String {
        fields
            .iter()
            .find(|(field, _)| *field == name)
            .and_then(|(_, value)| value.clone().ok())
            .unwrap_or_else(|| panic!("no {name} in {fields:?}"))
    }

    #[test]
    fn what_the_machine_has_is_what_is_served() {
        let tree = Tree::new("discover");
        tree.file("class/hwmon/hwmon2/temp1_input", "50000")
            .file("class/hwmon/hwmon2/temp1_label", "edge")
            .file("class/hwmon/hwmon2/fan1_input", "900")
            .file("class/hwmon/hwmon2/power1_average", "40000000")
            .file("class/hwmon/hwmon2/power1_cap", "100000000")
            // No limit, so no bar to draw.
            .file("class/hwmon/hwmon3/power1_input", "5000000")
            .file("class/drm/card1/device/gpu_busy_percent", "3")
            .file("class/drm/card1/device/mem_info_vram_total", "1024")
            // A connector is not a card.
            .file("class/drm/card1-DP-1/device/gpu_busy_percent", "3")
            .file("block/nvme0n1/stat", "1 2 3")
            .file("block/loop0/stat", "1 2 3")
            .file("class/net/enp8s0/device/vendor", "x")
            // A bridge has no device behind it.
            .file("class/net/br0/address", "x")
            .file("class/power_supply/BAT0/type", "Battery\n")
            .file("class/power_supply/BAT0/capacity", "80")
            .file("class/power_supply/AC/type", "Mains\n")
            .file(
                "devices/system/cpu/cpu0/cpufreq/scaling_cur_freq",
                "3000000",
            )
            .file(
                "devices/system/cpu/cpu0/cpufreq/cpuinfo_max_freq",
                "5000000",
            );
        let found = discover(&tree.0);
        let expected = [
            "system.temp/hwmon2/temp1",
            "system.fan/hwmon2/fan1",
            "system.power/hwmon2/power1",
            "system.gpu/card1",
            "system.vram/card1",
            "system.io/nvme0n1",
            "system.net/enp8s0",
            "system.battery/BAT0",
            FREQUENCY,
        ];
        let mut found_sorted = found.clone();
        found_sorted.sort();
        let mut expected: Vec<String> = expected.map(String::from).into();
        expected.sort();
        assert_eq!(found_sorted, expected);

        // Asking after one name agrees with having walked everything: each
        // thing found is served, and what was left out is not.
        for name in &found {
            assert!(serves(&tree.0, &SubscriptionName(name.clone())), "{name}");
        }
        for name in [
            "system.gpu/card1-DP-1",
            "system.io/loop0",
            "system.net/br0",
            "system.battery/AC",
            "system.power/hwmon3/power1",
            // Not there at all, and not a thing of this domain.
            "system.temp/hwmon2/temp9",
            "system.net/nothing",
            "music.player",
            "system.temp/../hwmon2/temp1",
        ] {
            assert!(!serves(&tree.0, &SubscriptionName(name.into())), "{name}");
        }
    }

    #[test]
    fn a_temperature_is_words_a_bar_and_a_level() {
        let tree = Tree::new("temperature");
        tree.file("class/hwmon/hwmon1/temp1_input", "72500");
        let fields =
            Dynamic::new(tree.0.clone()).fields("system.temp/hwmon1/temp1", Instant::now());
        assert_eq!(value(&fields, "text"), "72°C");
        assert_eq!(value(&fields, "meter"), "725");
        assert_eq!(value(&fields, "level"), "warning");
    }

    #[test]
    fn a_sensor_that_has_gone_says_so_for_every_field() {
        let tree = Tree::new("gone");
        let fields =
            Dynamic::new(tree.0.clone()).fields("system.temp/hwmon1/temp1", Instant::now());
        assert_eq!(fields.len(), 3);
        assert!(
            fields
                .iter()
                .all(|(_, value)| *value == Err(Unavailable::NotApplicable))
        );
    }

    #[test]
    fn a_name_cannot_walk_out_of_the_directory_it_is_joined_to() {
        let tree = Tree::new("walk");
        tree.file("class/hwmon/hwmon1/temp1_input", "50000");
        let mut dynamic = Dynamic::new(tree.0.clone());
        assert!(
            dynamic
                .fields("system.temp/../hwmon1/temp1", Instant::now())
                .is_empty()
        );
        assert!(
            dynamic
                .fields("system.temp//temp1", Instant::now())
                .is_empty()
        );
        assert!(
            dynamic
                .fields("system.nothing/x", Instant::now())
                .is_empty()
        );
    }

    #[test]
    fn a_fan_is_drawn_against_its_own_limit_and_a_stopped_one_is_inactive() {
        let tree = Tree::new("fan");
        tree.file("class/hwmon/hwmon1/fan1_input", "1500")
            .file("class/hwmon/hwmon1/fan1_max", "3000");
        let mut dynamic = Dynamic::new(tree.0.clone());
        let fields = dynamic.fields("system.fan/hwmon1/fan1", Instant::now());
        assert_eq!(value(&fields, "text"), "1500 RPM");
        assert_eq!(value(&fields, "history"), "500");
        assert_eq!(value(&fields, "level"), "active");
        tree.file("class/hwmon/hwmon1/fan1_input", "0");
        let fields = dynamic.fields("system.fan/hwmon1/fan1", Instant::now());
        assert_eq!(value(&fields, "level"), "inactive");
    }

    #[test]
    fn power_is_a_fraction_of_its_limit() {
        let tree = Tree::new("power");
        tree.file("class/hwmon/hwmon1/power1_average", "45000000")
            .file("class/hwmon/hwmon1/power1_cap", "100000000");
        let fields =
            Dynamic::new(tree.0.clone()).fields("system.power/hwmon1/power1", Instant::now());
        assert_eq!(value(&fields, "text"), "45 W");
        assert_eq!(value(&fields, "meter"), "450");
        assert_eq!(value(&fields, "detail"), "of 100 W limit");
    }

    #[test]
    fn a_rate_needs_two_readings_and_is_the_difference_over_the_time() {
        let tree = Tree::new("net");
        tree.file("class/net/eth0/statistics/rx_bytes", "1000")
            .file("class/net/eth0/statistics/tx_bytes", "0");
        let mut dynamic = Dynamic::new(tree.0.clone());
        let start = Instant::now();
        assert!(dynamic.fields("system.net/eth0", start).is_empty());
        tree.file("class/net/eth0/statistics/rx_bytes", "3048")
            .file("class/net/eth0/statistics/tx_bytes", "512");
        let fields = dynamic.fields("system.net/eth0", start + Duration::from_secs(1));
        assert_eq!(value(&fields, "text"), "↓ 2.00 KiB/s");
        assert_eq!(value(&fields, "detail"), "↑ 512 B/s");
        assert_eq!(value(&fields, "level"), "inactive");
    }

    #[test]
    fn a_disk_reads_in_sectors_and_says_bytes() {
        let tree = Tree::new("io");
        let stat = |read: u64, written: u64| format!("1 0 {read} 0 1 0 {written} 0 0 0 0");
        tree.file("block/sda/stat", &stat(0, 0));
        let mut dynamic = Dynamic::new(tree.0.clone());
        let start = Instant::now();
        dynamic.fields("system.io/sda", start);
        // 2048 sectors is a MiB read, 1024 half of one written.
        tree.file("block/sda/stat", &stat(2048, 1024));
        let fields = dynamic.fields("system.io/sda", start + Duration::from_secs(1));
        assert_eq!(value(&fields, "text"), "read 1.00 MiB/s");
        assert_eq!(value(&fields, "detail"), "write 512 KiB/s");
        assert_eq!(value(&fields, "level"), "active");
    }

    #[test]
    fn a_gpu_says_how_busy_and_how_full() {
        let tree = Tree::new("gpu");
        tree.file("class/drm/card1/device/gpu_busy_percent", "37")
            .file("class/drm/card1/device/mem_info_vram_used", "1073741824")
            .file("class/drm/card1/device/mem_info_vram_total", "4294967296");
        let mut dynamic = Dynamic::new(tree.0.clone());
        let busy = dynamic.fields("system.gpu/card1", Instant::now());
        assert_eq!(value(&busy, "text"), "37%");
        assert_eq!(value(&busy, "history"), "370");
        let vram = dynamic.fields("system.vram/card1", Instant::now());
        assert_eq!(value(&vram, "text"), "25%");
        assert_eq!(value(&vram, "detail"), "1.00 GiB of 4.00 GiB");
    }

    #[test]
    fn a_battery_that_is_charging_is_active_and_one_that_is_nearly_flat_is_critical() {
        let tree = Tree::new("battery");
        tree.file("class/power_supply/BAT0/capacity", "10")
            .file("class/power_supply/BAT0/status", "Discharging\n");
        let dynamic = Dynamic::new(tree.0.clone());
        let fields = dynamic.battery("BAT0");
        assert_eq!(value(&fields, "detail"), "Discharging");
        assert_eq!(value(&fields, "level"), "critical");
        tree.file("class/power_supply/BAT0/status", "Charging\n");
        assert_eq!(value(&dynamic.battery("BAT0"), "level"), "active");
    }

    #[test]
    fn frequency_is_the_average_against_the_highest_any_core_can_reach() {
        let tree = Tree::new("frequency");
        tree.file(
            "devices/system/cpu/cpu0/cpufreq/scaling_cur_freq",
            "2000000",
        )
        .file(
            "devices/system/cpu/cpu0/cpufreq/cpuinfo_max_freq",
            "5000000",
        )
        .file(
            "devices/system/cpu/cpu1/cpufreq/scaling_cur_freq",
            "4000000",
        )
        .file(
            "devices/system/cpu/cpu1/cpufreq/cpuinfo_max_freq",
            "5000000",
        )
        .file("devices/system/cpu/cpufreq/boost", "1");
        let fields = Dynamic::new(tree.0.clone()).fields(FREQUENCY, Instant::now());
        assert_eq!(value(&fields, "text"), "3.00 GHz");
        assert_eq!(value(&fields, "meter"), "600");
        assert_eq!(value(&fields, "detail"), "of 5.00 GHz highest");
    }
}
