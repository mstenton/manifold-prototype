//! Shared Linux file inventory. No live values or sampling here (§5.2, §6.2).
pub mod identity;
use manifold_vocab::SubscriptionName;
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug)]
pub enum Source {
    Ranking,
    Uptime,
    Core,
    Clock,
    Gtt,
    Disk(usize),
    Network(&'static str),
    Sensor(&'static str),
    Supply(&'static str),
    EnergyRate,
    Filesystem(&'static str),
}

pub struct Entry {
    pub name: SubscriptionName,
    pub source: Source,
    pub device: String,
    pub label: String,
    pub path: PathBuf,
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    names.sort();
    names
}

pub fn discover(root: &Path) -> Vec<Entry> {
    use Source::*;
    let sys = root.join("sys");
    let mut entries = Vec::new();
    let mut add =
        |family: &str, parts: &[&str], source, device: String, label: String, path: PathBuf| {
            if path.is_file()
                && let Some(name) = SubscriptionName::of(family, parts.iter().copied())
            {
                entries.push(Entry {
                    name,
                    source,
                    device,
                    label,
                    path,
                });
            }
        };
    add(
        "system.uptime",
        &[],
        Uptime,
        String::new(),
        "Uptime".into(),
        root.join("proc/uptime"),
    );
    let cpus = sys.join("devices/system/cpu");
    for cpu in names(&cpus) {
        let Some(n) = cpu.strip_prefix("cpu").and_then(|n| n.parse::<u32>().ok()) else {
            continue;
        };
        add(
            "system.core",
            &[&cpu],
            Core,
            "cpu".into(),
            format!("CPU {n} usage"),
            root.join("proc/stat"),
        );
        add(
            "system.clock",
            &[&cpu],
            Clock,
            "cpu".into(),
            format!("CPU {n} frequency"),
            cpus.join(&cpu).join("cpufreq/scaling_cur_freq"),
        );
    }
    for card in names(&sys.join("class/drm")) {
        if card
            .strip_prefix("card")
            .and_then(|n| n.parse::<u32>().ok())
            .is_none()
        {
            continue;
        }
        add(
            "system.gtt",
            &[&card],
            Gtt,
            format!("gpu/{card}"),
            format!("{card} GTT memory"),
            sys.join("class/drm")
                .join(&card)
                .join("device/mem_info_gtt_total"),
        );
    }
    for block in names(&sys.join("block")) {
        if ["ram", "loop", "zram", "fd", "sr", "dm-"]
            .iter()
            .any(|p| block.starts_with(p))
        {
            continue;
        }
        for (kind, label, index) in [
            ("reads", "read IOPS", 0),
            ("writes", "write IOPS", 4),
            ("busy", "busy", 9),
            ("read", "read rate", 2),
            ("write", "write rate", 6),
        ] {
            add(
                &format!("system.{kind}"),
                &[&block],
                Disk(index),
                format!("disk/{block}"),
                format!("{block} {label}"),
                sys.join("block").join(&block).join("stat"),
            );
        }
    }
    for interface in names(&sys.join("class/net")) {
        let dir = sys.join("class/net").join(&interface);
        if !dir.join("device").exists() {
            continue;
        }
        for key in [
            "rx_bytes",
            "tx_bytes",
            "rx_errors",
            "tx_errors",
            "rx_packets",
            "tx_packets",
            "rx_dropped",
            "tx_dropped",
            "carrier",
            "rx_rate",
            "tx_rate",
        ] {
            let path = match key {
                "carrier" => dir.join(key),
                "rx_rate" => dir.join("statistics/rx_bytes"),
                "tx_rate" => dir.join("statistics/tx_bytes"),
                _ => dir.join("statistics").join(key),
            };
            add(
                &format!("system.{key}"),
                &[&interface],
                Network(key),
                format!("net/{interface}"),
                format!("{interface} {}", key.replace('_', " ")),
                path,
            );
        }
    }
    for chip in names(&sys.join("class/hwmon")) {
        let dir = sys.join("class/hwmon").join(&chip);
        let driver = fs::read_to_string(dir.join("name")).unwrap_or_else(|_| chip.clone());
        for file in names(&dir) {
            for (kind, suffix, unit, label) in [
                ("in", "_input", "mV", "voltage"),
                ("curr", "_input", "mA", "current"),
                ("energy", "_input", "µJ", "energy"),
                ("power", "_average", "µW", "average power"),
                ("power", "_input", "µW", "instant power"),
            ] {
                let Some(channel) = file.strip_suffix(suffix) else {
                    continue;
                };
                if channel
                    .strip_prefix(kind)
                    .and_then(|n| n.parse::<u32>().ok())
                    .is_none()
                {
                    continue;
                }
                let name = fs::read_to_string(dir.join(format!("{channel}_label")))
                    .unwrap_or_else(|_| channel.into());
                let prefix = format!("{} {}", driver.trim(), name.trim());
                add(
                    &format!("system.{kind}{suffix}"),
                    &[&chip, channel],
                    Sensor(unit),
                    String::new(),
                    format!("{prefix} {label}"),
                    dir.join(&file),
                );
                if kind == "energy" {
                    add(
                        "system.energy_rate",
                        &[&chip, channel],
                        EnergyRate,
                        String::new(),
                        format!("{prefix} power"),
                        dir.join(&file),
                    );
                }
            }
        }
    }
    for supply in names(&sys.join("class/power_supply")) {
        for (key, unit) in [
            ("energy_now", "µWh"),
            ("energy_full", "µWh"),
            ("energy_full_design", "µWh"),
            ("power_now", "µW"),
            ("voltage_now", "µV"),
            ("current_now", "µA"),
            ("online", "bool"),
            ("charge_now", "µAh"),
            ("charge_full", "µAh"),
        ] {
            add(
                &format!("system.{key}"),
                &[&supply],
                Supply(unit),
                format!("battery/{supply}"),
                format!("{supply} {}", key.replace('_', " ")),
                sys.join("class/power_supply").join(&supply).join(key),
            );
        }
    }
    if root.join("proc").is_dir() {
        for (kind, label) in [
            ("cpu", "CPU"),
            ("rss", "resident memory"),
            ("read", "disk read"),
            ("write", "disk write"),
            ("gpu", "GPU engine"),
        ] {
            entries.push(Entry {
                name: SubscriptionName(format!("system.top_{kind}")),
                source: Ranking,
                device: String::new(),
                label: format!("Top process · {label}"),
                path: root.join("proc"),
            });
        }
    }
    for path in local_mounts(root) {
        let Some(mount) = path.strip_prefix(root).ok().and_then(Path::to_str) else {
            continue;
        };
        let token = format!("root{}", mount.replace('%', "%25").replace('/', "%2F"));
        for (kind, label) in [
            ("used", "used"),
            ("available", "available"),
            ("capacity", "capacity"),
            ("usage", "usage"),
        ] {
            let Some(name) = SubscriptionName::of(&format!("system.fs_{kind}"), [token.as_str()])
            else {
                continue;
            };
            entries.push(Entry {
                name,
                source: Filesystem(kind),
                device: String::new(),
                label: format!("/{mount} {label}"),
                path: path.clone(),
            });
        }
    }
    entries
}

/// Never stat a remote mount during discovery. Later mounts shadow earlier ones.
pub fn local_mounts(root: &Path) -> Vec<PathBuf> {
    let mut mounts = std::collections::BTreeMap::new();
    let info = fs::read_to_string(root.join("proc/self/mountinfo")).unwrap_or_default();
    for line in info.lines() {
        let Some((left, right)) = line.split_once(" - ") else {
            continue;
        };
        let Some(mount) = left.split_whitespace().nth(4) else {
            continue;
        };
        let Some(relative) = mount.strip_prefix('/') else {
            continue;
        };
        let relative = relative.replace(r"\040", " ").replace(r"\134", "\\");
        if relative.split('/').any(|p| matches!(p, "." | "..")) || relative.contains(['\n', '\t']) {
            continue;
        }
        let local = matches!(
            right.split_whitespace().next(),
            Some(
                "ext2"
                    | "ext3"
                    | "ext4"
                    | "btrfs"
                    | "xfs"
                    | "zfs"
                    | "vfat"
                    | "exfat"
                    | "ntfs3"
                    | "f2fs"
            )
        );
        mounts.insert(root.join(relative), local);
    }
    mounts
        .into_iter()
        .filter_map(|(path, local)| local.then_some(path))
        .collect()
}

#[test]
fn only_local_mounts_even_with_spaces_and_overmounts() {
    let root = std::env::temp_dir().join(format!("mf-mounts-{}", std::process::id()));
    fs::create_dir_all(root.join("proc/self")).unwrap();
    fs::write(root.join("proc/self/mountinfo"),"1 2 3 / /data\\040disk rw - ext4 a rw\n2 3 4 / /other rw - xfs b rw\n3 4 5 / /other rw - nfs c rw\n").unwrap();
    assert_eq!(local_mounts(&root), vec![root.join("data disk")]);
    fs::remove_dir_all(root).unwrap();
}
