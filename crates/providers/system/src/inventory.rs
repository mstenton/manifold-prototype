//! What this machine has, and what can be read of each part of it.
//!
//! Devices are the parts (the processor, each GPU, memory, each disk, each
//! network interface, each battery) and readings are what can be watched of
//! them. Both are found by looking at `proc/` and `sys/`, which the
//! operating system provides and are not an external program (§5.1). Nothing
//! here is a live value: a reading names the subscription an Integrator
//! serves it on (§6.2), and that name is the only thing the two roles agree
//! on.

use std::{
    fs,
    path::{Path, PathBuf},
};

use manifold_protocols::SystemFamily;
use manifold_vocab::SubscriptionName;

use crate::pci;

/// The live value of one thing, named as the Integrator that serves it names it:
/// from the same families (`SystemFamily`) and the same form of name
/// (`SubscriptionName`). `None` for a member that cannot be named, which is left
/// out and not shown bound to nothing.
fn live(family: SystemFamily, members: &[&str]) -> Option<SubscriptionName> {
    if !family.fits(members) {
        return None;
    }
    SubscriptionName::of(family.family(), members.iter().copied())
}

/// What kind of part a device is, which is also what a reading is *of*.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Class {
    Cpu,
    Gpu,
    Memory,
    Storage,
    Network,
    Battery,
    /// A sensor no device above could be found for.
    Other,
}

impl Class {
    pub const ALL: [Class; 6] = [
        Class::Cpu,
        Class::Gpu,
        Class::Memory,
        Class::Storage,
        Class::Network,
        Class::Battery,
    ];

    /// The word that names it in a Modifier.
    pub fn name(self) -> &'static str {
        match self {
            Class::Cpu => "cpu",
            Class::Gpu => "gpu",
            Class::Memory => "memory",
            Class::Storage => "storage",
            Class::Network => "network",
            Class::Battery => "battery",
            Class::Other => "other",
        }
    }

    pub fn glyph(self) -> &'static str {
        match self {
            Class::Cpu | Class::Other => "\u{f2db}",
            Class::Gpu => "\u{f108}",
            Class::Memory => "\u{f1c0}",
            Class::Storage => "\u{f0a0}",
            Class::Network => "\u{f1eb}",
            Class::Battery => "\u{f240}",
        }
    }

    /// Other words a person might say for it.
    pub fn words(self) -> &'static [&'static str] {
        match self {
            Class::Cpu => &["cpu", "processor", "cores", "threads"],
            Class::Gpu => &["gpu", "graphics", "video", "card", "vram"],
            Class::Memory => &["memory", "ram"],
            Class::Storage => &["storage", "disk", "drive", "ssd", "nvme", "hdd"],
            Class::Network => &[
                "network",
                "internet",
                "wifi",
                "ethernet",
                "lan",
                "interface",
            ],
            Class::Battery => &["battery", "power"],
            Class::Other => &["sensor"],
        }
    }
}

/// What a reading measures.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Quantity {
    /// How busy or how full: processor time, memory, a GPU's memory, a charge.
    /// First, because it is what is asked of a thing first; the order here is
    /// the order a device's readings are listed in.
    Usage,
    Temperature,
    Frequency,
    Power,
    Fan,
    /// Data moving: a network interface or a disk.
    Traffic,
}

impl Quantity {
    pub const ALL: [Quantity; 6] = [
        Quantity::Usage,
        Quantity::Temperature,
        Quantity::Frequency,
        Quantity::Power,
        Quantity::Fan,
        Quantity::Traffic,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Quantity::Temperature => "temperature",
            Quantity::Usage => "usage",
            Quantity::Fan => "fan",
            Quantity::Traffic => "traffic",
            Quantity::Frequency => "frequency",
            Quantity::Power => "power",
        }
    }

    pub fn glyph(self) -> &'static str {
        match self {
            Quantity::Temperature => "\u{f2c9}",
            Quantity::Usage => "\u{f0e4}",
            Quantity::Fan => "\u{f021}",
            Quantity::Traffic => "\u{f0ec}",
            Quantity::Frequency => "\u{f017}",
            Quantity::Power => "\u{f0e7}",
        }
    }

    pub fn words(self) -> &'static [&'static str] {
        match self {
            Quantity::Temperature => &["temperature", "temp", "thermal", "heat", "degrees"],
            Quantity::Usage => &["usage", "load", "busy", "utilization", "used", "full"],
            Quantity::Fan => &["fan", "rpm", "cooling", "pump"],
            Quantity::Traffic => &[
                "traffic",
                "bandwidth",
                "throughput",
                "download",
                "upload",
                "read",
                "write",
                "activity",
            ],
            Quantity::Frequency => &["frequency", "clock", "ghz", "mhz", "speed"],
            Quantity::Power => &["power", "watts", "draw"],
        }
    }
}

/// How a reading is drawn: a graph of its history or a bar of how full it is,
/// and whether it has a second line of its own to say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Graph { detail: bool },
    Bar { detail: bool },
}

#[derive(Clone, Debug)]
pub struct Device {
    /// Unique among devices: `cpu`, `gpu/card1`, `disk/nvme0n1`.
    pub key: String,
    pub class: Class,
    /// What its readings call it: `CPU`, `GPU 2`, `nvme0n1`.
    pub short: String,
    pub name: String,
    /// The one line a card says beneath its name.
    pub line: String,
    /// Labelled facts, stated when its Layer opens (§13.1).
    pub facts: Vec<(String, String)>,
}

#[derive(Clone, Debug)]
pub struct Reading {
    /// The subscription it is served on, which is also what makes it unique.
    pub subscription: String,
    /// The `key` of the device it monitors, if it has one.
    pub device: Option<String>,
    pub class: Class,
    pub quantity: Quantity,
    pub name: String,
    pub subtitle: Option<String>,
    pub shape: Shape,
    /// Where the value comes from, said plainly.
    pub source: String,
}

#[derive(Clone, Debug, Default)]
pub struct Inventory {
    pub(crate) selectors: std::collections::BTreeMap<String, String>,
    pub devices: Vec<Device>,
    pub readings: Vec<Reading>,
}

impl Inventory {
    pub fn device(&self, key: &str) -> Option<&Device> {
        self.devices.iter().find(|device| device.key == key)
    }

    pub fn reading(&self, subscription: &str) -> Option<&Reading> {
        self.readings
            .iter()
            .find(|reading| reading.subscription == subscription)
    }

    pub fn monitoring<'a>(&'a self, device: &'a str) -> impl Iterator<Item = &'a Reading> {
        self.readings
            .iter()
            .filter(move |reading| reading.device.as_deref() == Some(device))
    }

    /// Looks at the machine whose `proc/` and `sys/` are under `root`.
    pub fn discover(root: &Path) -> Self {
        let sys = root.join("sys");
        let mut found = Inventory::default();
        found.processor(root, &sys);
        found.graphics(root, &sys);
        found.memory(root);
        found.storage(&sys);
        found.interfaces(&sys);
        found.batteries(&sys);
        found.sensors(&sys);
        for entry in manifold_system_catalogue::discover(root) {
            use manifold_system_catalogue::Source::*;
            let (class, quantity) = match entry.source {
                Ranking | Uptime => (Class::Other, Quantity::Usage),
                Core => (Class::Cpu, Quantity::Usage),
                Clock => (Class::Cpu, Quantity::Frequency),
                Gtt => (Class::Gpu, Quantity::Usage),
                Network(_) => (Class::Network, Quantity::Traffic),
                Disk(_) | Filesystem(_) => (Class::Storage, Quantity::Traffic),
                Sensor(_) | EnergyRate => (Class::Other, Quantity::Power),
                Supply(_) => (Class::Battery, Quantity::Power),
            };
            found.readings.push(Reading {
                subscription: entry.name.0,
                device: found.device(&entry.device).map(|d| d.key.clone()),
                class,
                quantity,
                name: entry.label,
                subtitle: None,
                shape: Shape::Graph { detail: false },
                source: format!(
                    "/{}",
                    entry
                        .path
                        .strip_prefix(root)
                        .unwrap_or(&entry.path)
                        .display()
                ),
            });
        }
        for reading in &found.readings {
            if let Some(id) =
                manifold_system_catalogue::identity::stable(&sys, &reading.subscription)
            {
                found.selectors.insert(reading.subscription.clone(), id);
            }
        }
        found.devices.sort_by_key(|device| device.class);
        // By part, then by what is measured of it. Stable, so sensors keep
        // the order the chip lists them in.
        found.readings.sort_by(|a, b| {
            (a.class, &a.device, a.quantity).cmp(&(b.class, &b.device, b.quantity))
        });
        found
    }

    fn processor(&mut self, root: &Path, sys: &Path) {
        let cpuinfo = read(&root.join("proc/cpuinfo"));
        let first = |key: &str| {
            cpuinfo
                .lines()
                .find(|line| line.starts_with(key))
                .and_then(|line| line.split_once(':'))
                .map(|(_, value)| value.trim().to_string())
        };
        let threads = cpuinfo
            .lines()
            .filter(|line| line.starts_with("processor"))
            .count();
        let model = first("model name").unwrap_or_else(|| "Processor".to_string());
        let cores = first("cpu cores").and_then(|cores| cores.parse::<usize>().ok());
        let cpu = sys.join("devices/system/cpu/cpu0/cpufreq");
        let highest = number(&cpu.join("cpuinfo_max_freq"));
        let lowest = number(&cpu.join("cpuinfo_min_freq"));

        let mut facts = vec![("Model".to_string(), model.clone())];
        if let Some(vendor) = first("vendor_id") {
            facts.push(("Vendor".to_string(), vendor));
        }
        if let Some(cores) = cores {
            facts.push(("Cores".to_string(), cores.to_string()));
        }
        if threads > 0 {
            facts.push(("Threads".to_string(), threads.to_string()));
        }
        if let (Some(low), Some(high)) = (lowest, highest) {
            facts.push((
                "Frequency".to_string(),
                format!("{} to {}", ghz(low), ghz(high)),
            ));
        }
        for (label, file) in [
            ("Governor", "scaling_governor"),
            ("Driver", "scaling_driver"),
        ] {
            if let Some(value) = text(&cpu.join(file)) {
                facts.push((label.to_string(), value));
            }
        }
        let mut line = Vec::new();
        if let Some(cores) = cores {
            line.push(format!("{cores} cores"));
        }
        if threads > 0 {
            line.push(format!("{threads} threads"));
        }
        if let Some(high) = highest {
            line.push(format!("up to {}", ghz(high)));
        }
        self.devices.push(Device {
            key: "cpu".to_string(),
            class: Class::Cpu,
            short: "CPU".to_string(),
            name: model,
            line: line.join(" · "),
            facts,
        });
        let cpu_reading = |subscription: &str, quantity, name: &str, shape, source: &str| Reading {
            subscription: subscription.to_string(),
            device: Some("cpu".to_string()),
            class: Class::Cpu,
            quantity,
            name: name.to_string(),
            subtitle: None,
            shape,
            source: source.to_string(),
        };
        self.readings.push(cpu_reading(
            "system.cpu",
            Quantity::Usage,
            "CPU usage",
            Shape::Graph { detail: false },
            "/proc/stat",
        ));
        self.readings.push(cpu_reading(
            "system.load",
            Quantity::Usage,
            "CPU load",
            Shape::Graph { detail: true },
            "/proc/loadavg",
        ));
        if highest.is_some() {
            self.readings.push(cpu_reading(
                "system.frequency",
                Quantity::Frequency,
                "CPU frequency",
                Shape::Bar { detail: true },
                "/sys/devices/system/cpu/cpu*/cpufreq",
            ));
        }
    }

    fn graphics(&mut self, root: &Path, sys: &Path) {
        let cards: Vec<String> = names(&sys.join("class/drm"))
            .into_iter()
            .filter(|card| card.starts_with("card") && !card.contains('-'))
            .filter(|card| {
                sys.join("class/drm")
                    .join(card)
                    .join("device/vendor")
                    .is_file()
            })
            .collect();
        let ids = pci::Names::load(root);
        for (index, card) in cards.iter().enumerate() {
            let device = sys.join("class/drm").join(card).join("device");
            let (vendor, product) = (hex(&device.join("vendor")), hex(&device.join("device")));
            let name = ids.gpu(vendor.as_deref(), product.as_deref());
            let short = if cards.len() > 1 {
                format!("GPU {}", index + 1)
            } else {
                "GPU".to_string()
            };
            let driver = fs::read_link(device.join("driver"))
                .ok()
                .and_then(|path| path.file_name().map(|n| n.to_string_lossy().into_owned()));
            let vram = number(&device.join("mem_info_vram_total"));

            let mut facts = vec![("Model".to_string(), name.clone())];
            if let Some(driver) = &driver {
                facts.push(("Driver".to_string(), driver.clone()));
            }
            if let (Some(vendor), Some(product)) = (&vendor, &product) {
                facts.push(("PCI id".to_string(), format!("{vendor}:{product}")));
            }
            if let Some(slot) = fs::canonicalize(&device)
                .ok()
                .and_then(|path| path.file_name().map(|n| n.to_string_lossy().into_owned()))
            {
                facts.push(("PCI slot".to_string(), slot));
            }
            if let Some(vram) = vram {
                facts.push(("Video memory".to_string(), size(vram)));
            }
            if let (Some(speed), Some(width)) = (
                text(&device.join("current_link_speed")),
                text(&device.join("current_link_width")),
            ) {
                facts.push(("Link".to_string(), format!("{speed} x{width}")));
            }
            if text(&device.join("boot_vga")).as_deref() == Some("1") {
                facts.push(("Role".to_string(), "Primary display adapter".to_string()));
            }
            let mut line = Vec::new();
            if let Some(vram) = vram {
                line.push(size(vram));
            }
            if let Some(driver) = &driver {
                line.push(driver.clone());
            }
            let key = format!("gpu/{card}");
            self.devices.push(Device {
                key: key.clone(),
                class: Class::Gpu,
                short: short.clone(),
                name: name.clone(),
                line: line.join(" · "),
                facts,
            });
            let gpu_reading =
                |subscription: String, quantity, label: &str, shape, file: &str| Reading {
                    subscription,
                    device: Some(key.clone()),
                    class: Class::Gpu,
                    quantity,
                    name: format!("{short} {label}"),
                    subtitle: Some(name.clone()),
                    shape,
                    source: format!("/sys/class/drm/{card}/device/{file}"),
                };
            let busy = live(SystemFamily::Gpu, &[card.as_str()]);
            let memory = live(SystemFamily::Vram, &[card.as_str()]);
            if let Some(subscription) = busy.filter(|_| device.join("gpu_busy_percent").is_file()) {
                self.readings.push(gpu_reading(
                    subscription.0,
                    Quantity::Usage,
                    "usage",
                    Shape::Graph { detail: false },
                    "gpu_busy_percent",
                ));
            }
            if let Some(subscription) =
                memory.filter(|_| device.join("mem_info_vram_total").is_file())
            {
                self.readings.push(gpu_reading(
                    subscription.0,
                    Quantity::Usage,
                    "memory",
                    Shape::Bar { detail: true },
                    "mem_info_vram_used",
                ));
            }
        }
    }

    fn memory(&mut self, root: &Path) {
        let meminfo = read(&root.join("proc/meminfo"));
        let kib = |name: &str| -> Option<u64> {
            meminfo
                .lines()
                .find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))?
                .split_whitespace()
                .next()?
                .parse()
                .ok()
        };
        let Some(total) = kib("MemTotal") else {
            return;
        };
        let swap = kib("SwapTotal").filter(|swap| *swap > 0);
        let mut facts = vec![("Total".to_string(), size(total * 1024))];
        if let Some(swap) = swap {
            facts.push(("Swap".to_string(), size(swap * 1024)));
        }
        self.devices.push(Device {
            key: "memory".to_string(),
            class: Class::Memory,
            short: "Memory".to_string(),
            name: "Memory".to_string(),
            line: size(total * 1024),
            facts,
        });
        let memory = |subscription: &str, name: &str| Reading {
            subscription: subscription.to_string(),
            device: Some("memory".to_string()),
            class: Class::Memory,
            quantity: Quantity::Usage,
            name: name.to_string(),
            subtitle: None,
            shape: Shape::Bar { detail: true },
            source: "/proc/meminfo".to_string(),
        };
        self.readings.push(memory("system.memory", "Memory usage"));
        if swap.is_some() {
            self.readings.push(memory("system.swap", "Swap usage"));
        }
    }

    fn storage(&mut self, sys: &Path) {
        for block in names(&sys.join("block")) {
            let dir = sys.join("block").join(&block);
            let not_storage = ["loop", "ram", "zram", "sr", "fd"];
            if not_storage.iter().any(|prefix| block.starts_with(prefix))
                || !dir.join("stat").is_file()
            {
                continue;
            }
            let Some(bytes) = number(&dir.join("size")).map(|sectors| sectors * 512) else {
                continue;
            };
            if bytes == 0 {
                continue;
            }
            let model = text(&dir.join("device/model")).unwrap_or_else(|| block.clone());
            let kind = if block.starts_with("nvme") {
                "NVMe SSD"
            } else if number(&dir.join("queue/rotational")) == Some(0) {
                "SSD"
            } else {
                "Hard disk"
            };
            let key = format!("disk/{block}");
            self.devices.push(Device {
                key: key.clone(),
                class: Class::Storage,
                short: block.clone(),
                name: model.clone(),
                line: format!("{} · {kind} · {block}", size(bytes)),
                facts: vec![
                    ("Model".to_string(), model.clone()),
                    ("Device".to_string(), format!("/dev/{block}")),
                    ("Size".to_string(), size(bytes)),
                    ("Type".to_string(), kind.to_string()),
                ],
            });
            let Some(subscription) = live(SystemFamily::Io, &[block.as_str()]) else {
                continue;
            };
            self.readings.push(Reading {
                subscription: subscription.0,
                device: Some(key),
                class: Class::Storage,
                quantity: Quantity::Traffic,
                name: format!("{block} activity"),
                subtitle: Some(model),
                shape: Shape::Graph { detail: true },
                source: format!("/sys/block/{block}/stat"),
            });
        }
    }

    fn interfaces(&mut self, sys: &Path) {
        self.readings.push(Reading {
            subscription: "system.network".to_string(),
            device: None,
            class: Class::Network,
            quantity: Quantity::Traffic,
            name: "Network traffic".to_string(),
            subtitle: Some("every interface but loopback".to_string()),
            shape: Shape::Graph { detail: true },
            source: "/proc/net/dev".to_string(),
        });
        for interface in names(&sys.join("class/net")) {
            let dir = sys.join("class/net").join(&interface);
            // Hardware only: a bridge or a tunnel has no `device` behind it.
            if !dir.join("device").exists() {
                continue;
            }
            let kind = if dir.join("wireless").exists() || dir.join("phy80211").exists() {
                "Wi-Fi"
            } else {
                "Ethernet"
            };
            let state = text(&dir.join("operstate")).unwrap_or_else(|| "unknown".to_string());
            let mut facts = vec![
                ("Type".to_string(), kind.to_string()),
                ("State".to_string(), state.clone()),
            ];
            // A link that is down reports a speed of -1, or an error.
            if let Some(speed) =
                number(&dir.join("speed")).filter(|speed| *speed > 0 && *speed < 1_000_000)
            {
                facts.push(("Speed".to_string(), format!("{speed} Mb/s")));
            }
            if let Some(driver) = fs::read_link(dir.join("device/driver"))
                .ok()
                .and_then(|path| path.file_name().map(|n| n.to_string_lossy().into_owned()))
            {
                facts.push(("Driver".to_string(), driver));
            }
            if let Some(mtu) = text(&dir.join("mtu")) {
                facts.push(("MTU".to_string(), mtu));
            }
            let key = format!("net/{interface}");
            self.devices.push(Device {
                key: key.clone(),
                class: Class::Network,
                short: interface.clone(),
                name: interface.clone(),
                line: format!("{kind} · {state}"),
                facts,
            });
            let Some(subscription) = live(SystemFamily::Net, &[interface.as_str()]) else {
                continue;
            };
            self.readings.push(Reading {
                subscription: subscription.0,
                device: Some(key),
                class: Class::Network,
                quantity: Quantity::Traffic,
                name: format!("{interface} traffic"),
                subtitle: Some(kind.to_string()),
                shape: Shape::Graph { detail: true },
                source: format!("/sys/class/net/{interface}/statistics"),
            });
        }
    }

    fn batteries(&mut self, sys: &Path) {
        let supplies: Vec<String> = names(&sys.join("class/power_supply"))
            .into_iter()
            .filter(|supply| {
                let dir = sys.join("class/power_supply").join(supply);
                text(&dir.join("type")).as_deref() == Some("Battery")
                    && dir.join("capacity").is_file()
            })
            .collect();
        for supply in &supplies {
            let dir = sys.join("class/power_supply").join(supply);
            let mut facts = Vec::new();
            for (label, file) in [
                ("Model", "model_name"),
                ("Technology", "technology"),
                ("Status", "status"),
                ("Cycles", "cycle_count"),
            ] {
                if let Some(value) = text(&dir.join(file)) {
                    facts.push((label.to_string(), value));
                }
            }
            let name = if supplies.len() > 1 {
                format!("Battery {supply}")
            } else {
                "Battery".to_string()
            };
            let key = format!("battery/{supply}");
            self.devices.push(Device {
                key: key.clone(),
                class: Class::Battery,
                short: name.clone(),
                name: name.clone(),
                line: text(&dir.join("status")).unwrap_or_default(),
                facts,
            });
            let Some(subscription) = live(SystemFamily::Battery, &[supply.as_str()]) else {
                continue;
            };
            self.readings.push(Reading {
                subscription: subscription.0,
                device: Some(key),
                class: Class::Battery,
                quantity: Quantity::Usage,
                name: format!("{name} charge"),
                subtitle: None,
                shape: Shape::Bar { detail: true },
                source: format!("/sys/class/power_supply/{supply}/capacity"),
            });
        }
    }

    /// Every temperature, fan and power sensor on the machine, each given to
    /// the device it measures where that can be told, and standing alone where
    /// it cannot.
    fn sensors(&mut self, sys: &Path) {
        for chip in names(&sys.join("class/hwmon")) {
            let dir = sys.join("class/hwmon").join(&chip);
            let chip_name = text(&dir.join("name")).unwrap_or_else(|| chip.clone());
            let owner = self.owner(&dir, &chip_name, sys);
            let files = names(&dir);
            let sensors = |prefix: &str| -> Vec<String> {
                let mut found: Vec<String> = files
                    .iter()
                    .filter_map(|file| file.strip_suffix("_input"))
                    .filter(|sensor| {
                        sensor
                            .strip_prefix(prefix)
                            .is_some_and(|n| n.parse::<u32>().is_ok())
                    })
                    .map(String::from)
                    .collect();
                found.sort_by_key(|sensor| sensor[prefix.len()..].parse::<u32>().unwrap_or(0));
                found
            };
            let mut found: Vec<(Quantity, String, Shape, &str)> = Vec::new();
            for sensor in sensors("temp") {
                found.push((
                    Quantity::Temperature,
                    sensor,
                    Shape::Bar { detail: false },
                    "temp",
                ));
            }
            for sensor in sensors("fan") {
                found.push((Quantity::Fan, sensor, Shape::Graph { detail: false }, "fan"));
            }
            for n in 1..=8 {
                let sensor = format!("power{n}");
                let limited = ["cap", "cap_max", "max"]
                    .iter()
                    .any(|suffix| dir.join(format!("{sensor}_{suffix}")).is_file());
                let measured = ["average", "input"]
                    .iter()
                    .any(|suffix| dir.join(format!("{sensor}_{suffix}")).is_file());
                if limited && measured {
                    found.push((
                        Quantity::Power,
                        sensor,
                        Shape::Bar { detail: true },
                        "power",
                    ));
                }
            }
            for (quantity, sensor, shape, kind) in found {
                let label = text(&dir.join(format!("{sensor}_label")));
                let said = label.clone().unwrap_or_else(|| sensor.clone());
                let (name, subtitle, device, class) = match &owner {
                    Some((key, short, class)) => (
                        format!("{short} {}", quantity.name()),
                        Some(said),
                        Some(key.clone()),
                        *class,
                    ),
                    None => (
                        format!("{} {said}", chip_name.replace('_', " ")),
                        None,
                        None,
                        Class::Other,
                    ),
                };
                let family = match kind {
                    "temp" => SystemFamily::Temp,
                    "fan" => SystemFamily::Fan,
                    _ => SystemFamily::Power,
                };
                let Some(subscription) = live(family, &[chip.as_str(), sensor.as_str()]) else {
                    continue;
                };
                self.readings.push(Reading {
                    subscription: subscription.0,
                    device,
                    class,
                    quantity,
                    name,
                    subtitle,
                    shape,
                    source: format!("/sys/class/hwmon/{chip}/{sensor}"),
                });
            }
        }
    }

    /// The device a hardware monitoring chip belongs to: its key, what its
    /// readings call it, and its class.
    fn owner(&self, chip: &Path, name: &str, sys: &Path) -> Option<(String, String, Class)> {
        let by_key = |key: &str| {
            self.device(key)
                .map(|device| (device.key.clone(), device.short.clone(), device.class))
        };
        if ["k10temp", "coretemp", "zenpower", "cpu_thermal"].contains(&name) {
            return by_key("cpu");
        }
        let device = fs::canonicalize(chip.join("device")).ok()?;
        // A GPU's monitoring chip hangs off the same PCI device as the card.
        for gpu in self
            .devices
            .iter()
            .filter(|device| device.class == Class::Gpu)
        {
            let card = gpu.key.strip_prefix("gpu/").unwrap_or_default();
            let card_device = fs::canonicalize(sys.join("class/drm").join(card).join("device"));
            if card_device.is_ok_and(|card_device| card_device == device) {
                return by_key(&gpu.key);
            }
        }
        // A disk's: an NVMe controller is `nvme0`, and its namespace `nvme0n1`;
        // a SATA disk's holds its block device inside.
        let controller = device.file_name()?.to_string_lossy().into_owned();
        let inside = names(&device.join("block"));
        self.devices
            .iter()
            .filter(|device| device.class == Class::Storage)
            .find(|disk| {
                let block = disk.short.as_str();
                inside.iter().any(|name| name == block)
                    || (name == "nvme"
                        && block
                            .strip_prefix(&controller)
                            .is_some_and(|rest| rest.starts_with('n')))
            })
            .and_then(|disk| by_key(&disk.key))
    }
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_default()
}

fn text(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

fn number(path: &Path) -> Option<u64> {
    text(path)?.parse().ok()
}

/// `0x1002` as `1002`.
fn hex(path: &Path) -> Option<String> {
    Some(text(path)?.trim_start_matches("0x").to_lowercase())
}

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

/// `1536` bytes as `1.50 KiB`.
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    match unit {
        0 => format!("{bytes} B"),
        _ if value >= 100.0 => format!("{value:.0} {}", UNITS[unit]),
        _ if value >= 10.0 => format!("{value:.1} {}", UNITS[unit]),
        _ => format!("{value:.2} {}", UNITS[unit]),
    }
}

fn ghz(khz: u64) -> String {
    format!("{:.2} GHz", khz as f64 / 1e6)
}

/// Where the root of a real machine is.
pub fn real_root() -> PathBuf {
    PathBuf::from("/")
}
