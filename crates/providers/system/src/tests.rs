use manifold_provider::{Ranks, Relates};
use std::{fs, os::unix::fs::symlink};

use manifold_vocab::{CardSlot, Predicate, Unavailable};

use super::*;

struct NoSource;
impl SourceAccess for NoSource {
    fn source(
        &self,
        _: &manifold_vocab::SourceRequest,
    ) -> Result<manifold_vocab::SourceResponse, Unavailable> {
        Err(Unavailable::NotApplicable)
    }
}

/// A small machine: a two-core processor, one GPU with a fan, an NVMe disk,
/// one network interface and a motherboard sensor nothing owns.
struct Machine(PathBuf);

impl Machine {
    fn new(test: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("manifold-system-{}-{test}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let machine = Self(root);
        machine
            .file(
                "proc/cpuinfo",
                "processor\t: 0\nvendor_id\t: AuthenticAMD\nmodel name\t: Test CPU 9000\ncpu cores\t: 2\n\nprocessor\t: 1\nmodel name\t: Test CPU 9000\n",
            )
            .file("proc/meminfo", "MemTotal: 16000000 kB\nSwapTotal: 0 kB\nSwapFree: 0 kB\n")
            .file("sys/devices/system/cpu/cpu0/cpufreq/cpuinfo_max_freq", "5000000")
            .file("sys/devices/system/cpu/cpu0/cpufreq/cpuinfo_min_freq", "400000")
            .file("sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq", "3000000")
            // The GPU, and its names.
            .file("sys/devices/pci0/0000:01:00.0/vendor", "0x1002\n")
            .file("sys/devices/pci0/0000:01:00.0/device", "0x744c\n")
            .file("sys/devices/pci0/0000:01:00.0/gpu_busy_percent", "3\n")
            .file("sys/devices/pci0/0000:01:00.0/mem_info_vram_total", "17179869184")
            .file("sys/devices/pci0/0000:01:00.0/mem_info_vram_used", "1")
            .file(
                "usr/share/hwdata/pci.ids",
                "1002  Advanced Micro Devices, Inc.\n\t744c  Navi 31 [Radeon RX 7900 XTX]\n",
            )
            .link("sys/class/drm/card0/device", "sys/devices/pci0/0000:01:00.0")
            .file("sys/class/drm/card0-DP-1/status", "connected")
            // The chips: the GPU's, the processor's, the disk's, and a stray.
            .file("sys/class/hwmon/hwmon0/name", "amdgpu\n")
            .link("sys/class/hwmon/hwmon0/device", "sys/devices/pci0/0000:01:00.0")
            .file("sys/class/hwmon/hwmon0/temp1_input", "45000")
            .file("sys/class/hwmon/hwmon0/temp1_label", "edge\n")
            .file("sys/class/hwmon/hwmon0/temp2_input", "60000")
            .file("sys/class/hwmon/hwmon0/temp2_label", "junction\n")
            .file("sys/class/hwmon/hwmon0/fan1_input", "900")
            .file("sys/class/hwmon/hwmon1/name", "k10temp\n")
            .file("sys/class/hwmon/hwmon1/temp1_input", "55000")
            .file("sys/class/hwmon/hwmon1/temp1_label", "Tctl\n")
            .file("sys/class/hwmon/hwmon2/name", "nvme\n")
            .link("sys/class/hwmon/hwmon2/device", "sys/devices/pci0/nvme/nvme0")
            .file("sys/class/hwmon/hwmon2/temp1_input", "38000")
            .file("sys/class/hwmon/hwmon2/temp1_label", "Composite\n")
            .file("sys/class/hwmon/hwmon3/name", "acpitz\n")
            .file("sys/class/hwmon/hwmon3/temp1_input", "27800")
            // The disk.
            .file("sys/devices/pci0/nvme/nvme0/model", "x")
            .file("sys/block/nvme0n1/stat", "1 0 2 0 1 0 2 0 0 0 0")
            .file("sys/block/nvme0n1/size", "3907029168")
            .file("sys/block/nvme0n1/device/model", "Test Disk 2000   \n")
            .file("sys/block/loop0/stat", "0")
            .file("sys/block/loop0/size", "100")
            // The network, and a bridge that is not hardware.
            .file("sys/class/net/enp8s0/device/vendor", "x")
            .file("sys/class/net/enp8s0/operstate", "up\n")
            .file("sys/class/net/enp8s0/speed", "2500\n")
            .file("sys/class/net/br0/operstate", "up\n");
        machine
    }

    fn file(&self, path: &str, text: &str) -> &Self {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
        self
    }

    fn link(&self, from: &str, to: &str) -> &Self {
        let from = self.0.join(from);
        fs::create_dir_all(from.parent().unwrap()).unwrap();
        symlink(self.0.join(to), from).unwrap();
        self
    }

    fn provider(&self) -> SystemProvider {
        SystemProvider::at(&self.0)
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Searched as Core searches: what the Modifiers declare is composed once and
/// handed over as conditions, and only what is not declared stays an identity.
fn search(provider: &SystemProvider, query: &str, modifiers: &[&str]) -> Vec<Item> {
    let is = |attribute: &str, word: &str| Predicate::Is {
        attribute: AttributeName::new(attribute),
        word: word.to_string(),
    };
    let reading = |present| Predicate::Facet {
        facet: Facet(READING_FACET.to_string()),
        present,
    };
    let mut declared = Vec::new();
    let mut opaque = Vec::new();
    for id in modifiers {
        if let Some(class) = id.strip_prefix(CLASS_MODIFIER) {
            declared.push(is(CLASS_ATTRIBUTE, class));
        } else if let Some(quantity) = id.strip_prefix(QUANTITY_MODIFIER) {
            declared.push(is(QUANTITY_ATTRIBUTE, quantity));
        } else if *id == "system:kind:device" {
            declared.push(reading(false));
        } else if *id == "system:kind:reading" {
            declared.push(reading(true));
        } else {
            opaque.push(ModifierId::from_str(id));
        }
    }
    let (conditions, _) = Conditions::compose(declared, None);
    provider
        .search_under(query, &opaque, &conditions, &NoSource, usize::MAX)
        .items
}

fn names(items: &[Item]) -> Vec<&str> {
    items
        .iter()
        .map(|item| item.presentation_hints.primary.as_str())
        .collect()
}

#[test]
fn nothing_typed_lists_the_devices_and_not_the_readings() {
    let machine = Machine::new("default");
    let items = search(&machine.provider(), "", &[]);
    assert_eq!(
        names(&items),
        [
            "Test CPU 9000",
            "AMD Radeon RX 7900 XTX",
            "Memory",
            "Test Disk 2000",
            "enp8s0"
        ]
    );
    assert!(items.iter().all(|item| item.kind == "Device"));
}

#[test]
fn a_device_says_what_it_is_in_one_line() {
    let machine = Machine::new("lines");
    let items = search(&machine.provider(), "", &[]);
    let line = |name: &str| {
        items
            .iter()
            .find(|item| item.presentation_hints.primary == name)
            .unwrap()
            .presentation_hints
            .supporting
            .clone()
    };
    assert_eq!(
        line("Test CPU 9000"),
        ["2 cores · 2 threads · up to 5.00 GHz"]
    );
    assert_eq!(line("Test Disk 2000"), ["1.82 TiB · NVMe SSD · nvme0n1"]);
    assert_eq!(line("enp8s0"), ["Ethernet · up"]);
    // A bridge is not hardware, and a loop device is not storage.
    assert!(!names(&items).contains(&"br0"));
    assert!(!names(&items).iter().any(|name| name.contains("loop")));
}

#[test]
fn a_word_for_a_quantity_lists_every_reading_of_it_across_devices() {
    let machine = Machine::new("temp");
    let provider = machine.provider();
    for query in ["temp", "heat", "thermal"] {
        let items = search(&provider, query, &[]);
        assert_eq!(
            names(&items),
            [
                "CPU temperature",
                "GPU temperature",
                "GPU temperature",
                "nvme0n1 temperature",
                "acpitz temp1"
            ],
            "{query}"
        );
        assert!(items.iter().all(|item| item.kind == "Reading"));
    }
}

#[test]
fn every_word_typed_has_to_name_the_thing() {
    let machine = Machine::new("words");
    let provider = machine.provider();
    assert_eq!(
        names(&search(&provider, "gpu temp", &[])),
        ["GPU temperature", "GPU temperature"]
    );
    assert_eq!(names(&search(&provider, "gpu fan", &[])), ["GPU fan"]);
    assert!(search(&provider, "gpu zzz", &[]).is_empty());
    // The model's own words find the card as well as the class's.
    assert!(!search(&provider, "radeon", &[]).is_empty());
}

#[test]
fn a_sensor_belongs_to_the_device_it_measures() {
    let machine = Machine::new("owner");
    let inventory = machine.provider().inventory();
    let of = |key: &str| -> Vec<String> {
        inventory
            .monitoring(key)
            .filter(|reading| reading.quantity == Quantity::Temperature)
            .map(|reading| reading.subtitle.clone().unwrap_or_default())
            .collect()
    };
    assert_eq!(of("cpu"), ["Tctl"]);
    assert_eq!(of("gpu/card0"), ["edge", "junction"]);
    assert_eq!(of("disk/nvme0n1"), ["Composite"]);
    // Nothing owns the board's sensor, so it stands alone.
    let stray = inventory.reading("system.temp/hwmon3/temp1").unwrap();
    assert_eq!((stray.device.as_deref(), stray.class), (None, Class::Other));
}

#[test]
fn a_device_relates_to_what_monitors_it_and_a_reading_to_its_device() {
    let machine = Machine::new("relations");
    let provider = machine.provider();
    let gpu = search(&provider, "", &[])
        .into_iter()
        .find(|item| item.presentation_hints.primary.starts_with("AMD"))
        .unwrap();
    let offered = provider.relations(&gpu);
    assert_eq!(offered.len(), 1);
    let monitoring = provider
        .resolve_relation(&gpu, &offered[0].name, &NoSource)
        .unwrap();
    // Ordered by what they measure, how busy first.
    assert_eq!(
        names(&monitoring),
        [
            "GPU usage",
            "GPU memory",
            "GPU temperature",
            "GPU temperature",
            "GPU fan"
        ]
    );
    let back = provider.relations(&monitoring[0]);
    let device = provider
        .resolve_relation(&monitoring[0], &back[0].name, &NoSource)
        .unwrap();
    assert_eq!(device[0].identity, gpu.identity);
    // A reading no device owns has nowhere to go back to.
    let stray = search(&provider, "acpitz", &[]);
    assert!(provider.relations(&stray[0]).is_empty());
}

#[test]
fn a_class_names_the_part_and_everything_watched_of_it() {
    let machine = Machine::new("class");
    let provider = machine.provider();
    let gpu = search(&provider, "", &["system:class:gpu"]);
    assert_eq!(gpu[0].kind, "Device");
    assert!(gpu.len() > 1 && gpu.iter().skip(1).all(|item| item.kind == "Reading"));
    assert!(
        names(&gpu)
            .iter()
            .skip(1)
            .all(|name| name.starts_with("GPU"))
    );
    // Two classes are either.
    let both = search(&provider, "", &["system:class:gpu", "system:class:memory"]);
    assert!(names(&both).contains(&"Memory") && names(&both).contains(&"GPU fan"));
}

#[test]
fn a_quantity_leaves_the_devices_out_and_kinds_pick_a_side() {
    let machine = Machine::new("quantity");
    let provider = machine.provider();
    let temperatures = search(&provider, "", &["system:quantity:temperature"]);
    assert_eq!(temperatures.len(), 5);
    assert!(temperatures.iter().all(|item| item.kind == "Reading"));
    let devices = search(&provider, "", &["system:kind:device"]);
    assert_eq!(devices.len(), 5);
    assert!(devices.iter().all(|item| item.kind == "Device"));
    let readings = search(&provider, "", &["system:kind:reading"]);
    assert!(readings.iter().all(|item| item.kind == "Reading") && readings.len() > 10);
    // Class and quantity together: the GPU's temperatures and no others.
    let narrowed = search(
        &provider,
        "",
        &["system:class:gpu", "system:quantity:temperature"],
    );
    assert_eq!(names(&narrowed), ["GPU temperature", "GPU temperature"]);
}

#[test]
fn a_modifier_that_is_not_this_providers_empties_the_listing() {
    let machine = Machine::new("foreign");
    let provider = machine.provider();
    assert!(search(&provider, "", &["files:content"]).is_empty());
    assert!(!search(&provider, "", &[]).is_empty());
}

#[test]
fn a_device_states_its_facts_and_a_reading_says_where_it_comes_from() {
    let machine = Machine::new("details");
    let provider = machine.provider();
    let gpu = search(&provider, "", &[])
        .into_iter()
        .find(|item| item.presentation_hints.primary.starts_with("AMD"))
        .unwrap();
    let facts = provider.details(&gpu, &NoSource);
    let fact = |label: &str| {
        facts
            .iter()
            .find(|detail| detail.label == label)
            .map(|detail| detail.value.as_str())
    };
    assert_eq!(fact("PCI id"), Some("1002:744c"));
    assert_eq!(fact("Video memory"), Some("16.0 GiB"));
    assert_eq!(fact("Monitored"), Some("5 readings"));

    let temperature = search(&provider, "junction", &[]);
    let details = provider.details(&temperature[0], &NoSource);
    assert!(
        details
            .iter()
            .any(|d| d.label == "Read from" && d.value == "/sys/class/hwmon/hwmon0/temp2")
    );
    assert!(
        details
            .iter()
            .any(|d| d.label == "Of" && d.value.starts_with("AMD"))
    );
}

#[test]
fn a_better_name_weighs_more_than_a_word_for_it() {
    let machine = Machine::new("weight");
    let provider = machine.provider();
    let items = search(&provider, "", &[]);
    let cpu = items
        .iter()
        .find(|item| item.presentation_hints.primary == "Test CPU 9000")
        .unwrap();
    assert!(
        provider.weight(cpu, "test cpu 9000", Used::default())
            > provider.weight(cpu, "processor", Used::default())
    );
    assert!(provider.weight(cpu, "processor", Used::default()) > 0);
}

#[test]
fn every_gauge_names_a_marker_the_card_has_and_every_binding_a_slot_it_has() {
    let machine = Machine::new("slots");
    for reading in &machine.provider().inventory().readings {
        let hints = reading_hints(reading);
        let kept = hints.gauges.clone().within(hints.trailing.len());
        assert_eq!(kept, hints.gauges, "{} loses a gauge", reading.name);
        for binding in &hints.bound_slots {
            let present = match binding.slot {
                CardSlot::Marker(index) => index < hints.trailing.len(),
                CardSlot::Supporting(index) => index < hints.supporting.len(),
                CardSlot::Meter => hints.gauges.meter.is_some(),
                CardSlot::Series => hints.gauges.series.is_some(),
                CardSlot::Status => hints.gauges.status.is_some(),
                CardSlot::Glyph | CardSlot::Primary => true,
            };
            assert!(present, "{} binds {:?}", reading.name, binding.slot);
            assert_eq!(binding.subscription.0, reading.subscription);
        }
        // A graph or a bar, and not both.
        assert!(hints.gauges.series.is_some() != hints.gauges.meter.is_some());
        // A card is the same shape before and after it is read (§10.5).
        assert_eq!(hints.trailing, [NONE_YET]);
        assert!(
            hints.supporting.len() <= 2,
            "{} has too many lines",
            reading.name
        );
    }
}

#[test]
fn what_was_found_is_kept_and_looked_for_again_only_when_stale() {
    let machine = Machine::new("stale");
    let provider = machine.provider();
    let first = provider.inventory();
    assert!(Arc::ptr_eq(&first, &provider.inventory()));
    // A battery appearing is not noticed before the next look, which is the
    // price of not looking on every keystroke.
    machine
        .file("sys/class/power_supply/BAT0/type", "Battery\n")
        .file("sys/class/power_supply/BAT0/capacity", "80\n");
    assert!(provider.inventory().device("battery/BAT0").is_none());
    *provider.found.lock().unwrap() = None;
    assert!(provider.inventory().device("battery/BAT0").is_some());
}

/// What looking at the real machine finds and costs (§1.2). A measurement, not
/// a check: `cargo test --release -p manifold-provider-system -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement, not a check"]
fn what_discovering_this_machine_finds_and_costs() {
    let mut times: Vec<u128> = (0..50)
        .map(|_| {
            let started = Instant::now();
            let found = Inventory::discover(Path::new("/"));
            std::hint::black_box(&found);
            started.elapsed().as_micros()
        })
        .collect();
    times.sort_unstable();
    let found = Inventory::discover(Path::new("/"));
    for device in &found.devices {
        println!(
            "{:<8} {:<40} {}",
            device.class.name(),
            device.name,
            device.line
        );
    }
    for reading in &found.readings {
        println!(
            "  {:<8} {:<10} {:<34} {}",
            reading.class.name(),
            reading.quantity.name(),
            reading.name,
            reading.subtitle.as_deref().unwrap_or("")
        );
    }
    println!(
        "{} devices, {} readings; discovery median {} us, worst {} us",
        found.devices.len(),
        found.readings.len(),
        times[25],
        times[49]
    );
    // A search against the warm inventory is what each keystroke costs.
    let provider = SystemProvider::new();
    let _ = provider.inventory();
    let started = Instant::now();
    let hits = (0..1000)
        .map(|_| search(&provider, "temp", &[]).len())
        .sum::<usize>();
    println!(
        "search 'temp': {} us each ({} hits)",
        started.elapsed().as_micros() / 1000,
        hits / 1000
    );
}
