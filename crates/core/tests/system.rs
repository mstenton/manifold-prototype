//! The machine's own cards, end to end (§10.5): the Provider lists devices and
//! the readings of them, a card on screen holds a lease, the Integrator reads
//! the machine, and the values arrive in the card's slots in the forms a
//! Frontend can draw.

use std::{
    collections::BTreeSet,
    fs,
    os::unix::fs::symlink,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use manifold_adapter_container::ContainerAdapter;
use manifold_core::{Core, Intent, VisibilityReport};
use manifold_integrator::Integrator;
use manifold_integrator_system::SystemIntegrator;
use manifold_protocols::{AudioOutput, AudioOutputListRequest};
use manifold_provider::{Provider, SearchResult, SourceAccess};
use manifold_provider_system::SystemProvider;
use manifold_vocab::{
    CardKey, CardSpec, IntegratorEvent, InvocationRequest, Lease, LeaseElement, ModifierId,
    Outcome, RequestKind, SourceRequest, SourceResponse, StatusLevel, SubscriptionName,
    Unavailable,
};

#[derive(Clone, Default)]
struct AudioFixture {
    outputs: Arc<Mutex<Option<Vec<AudioOutput>>>>,
    searches: Arc<AtomicUsize>,
}

impl Integrator for AudioFixture {
    fn serves(&self) -> Vec<RequestKind> {
        vec![RequestKind("audio-output-list".into())]
    }

    fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        assert!(request.payload.is::<AudioOutputListRequest>());
        self.searches.fetch_add(1, Ordering::Relaxed);
        let outputs = self
            .outputs
            .lock()
            .unwrap()
            .clone()
            .ok_or(Unavailable::NotRunning)?;
        Ok(SourceResponse {
            payload: Box::new(outputs),
        })
    }

    fn subscriptions(&self) -> Vec<SubscriptionName> {
        vec![SubscriptionName("audio.outputs.changed".into())]
    }

    fn invoke(&self, _: &InvocationRequest) -> Result<Outcome, Unavailable> {
        Err(Unavailable::NotApplicable)
    }
}

fn core() -> Core {
    system_core(
        AudioFixture {
            outputs: Arc::new(Mutex::new(Some(Vec::new()))),
            ..AudioFixture::default()
        },
        false,
    )
}

struct AnotherDomain;

impl Provider for AnotherDomain {
    fn search(&self, _: &str, _: &[ModifierId], _: &dyn SourceAccess) -> SearchResult {
        SearchResult::default()
    }
}

fn system_core(audio: AudioFixture, global: bool) -> Core {
    let mut providers: Vec<Box<dyn Provider>> = vec![Box::new(SystemProvider::new())];
    if global {
        providers.push(Box::new(AnotherDomain));
    }
    Core::new(
        providers,
        vec![Box::new(ContainerAdapter)],
        vec![Box::new(SystemIntegrator::new()), Box::new(audio)],
    )
    .unwrap()
}

#[test]
fn audio_is_one_row_in_system_and_its_children_stay_live() {
    let audio = AudioFixture::default();
    let mut core = system_core(audio.clone(), true);
    let lease = Lease {
        element: LeaseElement::SelectionView,
        subscription: audio.subscriptions().pop().unwrap(),
    };
    core.set_buffer("sound");
    core.report_visibility(VisibilityReport::default());
    assert_eq!(audio.searches.load(Ordering::Relaxed), 0);
    assert!(!core.handle_event(IntegratorEvent::Invalidate(lease.clone())));

    core.set_buffer("@outputs");
    core.handle_intent(Intent::Complete);
    assert!(core.committed_tokens().is_empty());
    core.set_buffer("@system");
    core.handle_intent(Intent::Complete);
    let frame = core.render();
    assert!(frame.cards.iter().any(|card| card.spec.primary == "Memory"));
    let group = frame
        .cards
        .iter()
        .find(|card| card.spec.primary == "Audio")
        .unwrap();
    assert_eq!(group.spec.markers, ["Unavailable: not running"]);
    let group_key = group.key.clone();
    core.handle_intent(Intent::PointAt(group_key.clone()));
    core.handle_intent(Intent::Activate);
    let frame = core.render();
    assert_eq!(frame.entry.tokens.last().unwrap().label, "Audio");
    assert!(frame.sections.iter().any(|section| {
        section.heading.as_deref() == Some("Audio outputs")
            && section.unavailable == Some(Unavailable::NotRunning)
    }));
    core.report_visibility(VisibilityReport::default());

    let desk = AudioOutput {
        id: "sink".into(),
        description: "Desk speakers".into(),
        default: true,
        muted: false,
        volume: 40,
    };
    let mut headphones = desk.clone();
    headphones.id = "headphones".into();
    headphones.description = "Headphones".into();
    headphones.default = false;
    *audio.outputs.lock().unwrap() = Some(vec![headphones.clone(), desk.clone()]);
    deliver_audio_update(&mut core, &lease);
    let frame = core.render();
    let section = frame
        .sections
        .iter()
        .find(|s| s.heading.as_deref() == Some("Audio outputs"))
        .unwrap();
    assert_eq!(section.unavailable, None);
    assert_eq!(section.cards[0].spec.primary, "Desk speakers");
    assert_eq!(section.cards[1].spec.primary, "Headphones");
    let headphones_key = section.cards[1].key.clone();
    core.handle_intent(Intent::PointAt(headphones_key.clone()));

    headphones.default = true;
    headphones.muted = true;
    *audio.outputs.lock().unwrap() = Some(vec![
        headphones,
        AudioOutput {
            default: false,
            ..desk
        },
    ]);
    deliver_audio_update(&mut core, &lease);
    let frame = core.render();
    let outputs: Vec<_> = frame
        .cards
        .iter()
        .filter(|card| matches!(card.key, CardKey::Item(_)))
        .collect();
    assert_eq!(
        outputs[0].spec.primary, "Desk speakers",
        "live refresh does not reorder"
    );
    assert_eq!(outputs[1].key, headphones_key);
    assert!(outputs[1].cursor);
    assert_eq!(outputs[1].spec.supporting, ["In use · muted"]);

    core.handle_intent(Intent::Back);
    let collapsed = cards(&mut core);
    assert!(collapsed.iter().any(|(_, spec)| spec.primary == "Memory"));
    assert!(!collapsed.iter().any(|(key, _)| *key == headphones_key));
    assert_eq!(spec(&collapsed, "Audio").markers, ["2 outputs"]);
    assert_eq!(
        spec(&collapsed, "Audio").supporting,
        ["Default: Headphones"]
    );
    assert!(collapsed.iter().any(|(key, _)| *key == group_key));

    let frame = core.set_buffer("desk");
    assert!(
        frame
            .cards
            .iter()
            .any(|card| card.spec.primary == "Desk speakers")
    );
    assert!(!frame.cards.iter().any(|card| card.spec.primary == "Audio"));
    core.set_buffer("#audio");
    core.handle_intent(Intent::Complete);
    let frame = core.render();
    let items: Vec<_> = frame
        .cards
        .iter()
        .filter(|card| matches!(card.key, CardKey::Item(_)))
        .map(|card| card.spec.primary.as_str())
        .collect();
    assert_eq!(items, ["Headphones", "Desk speakers"]);

    core.handle_intent(Intent::Back);
    core.handle_intent(Intent::Back);
    core.set_buffer("");
    core.report_visibility(VisibilityReport::default());
    assert!(!core.handle_event(IntegratorEvent::Invalidate(lease)));
}

fn deliver_audio_update(core: &mut Core, lease: &Lease) {
    assert!(core.handle_event(IntegratorEvent::Invalidate(lease.clone())));
    if let Some(left) = core
        .next_live_rerun()
        .unwrap()
        .checked_duration_since(Instant::now())
    {
        std::thread::sleep(left);
    }
    assert!(core.run_due_live_reruns());
}

fn cards(core: &mut Core) -> Vec<(CardKey, CardSpec)> {
    core.render()
        .cards
        .iter()
        .map(|card| (card.key.clone(), card.spec.clone()))
        .collect()
}

fn spec<'a>(cards: &'a [(CardKey, CardSpec)], name: &str) -> &'a CardSpec {
    &cards
        .iter()
        .find(|(_, spec)| spec.primary == name)
        .unwrap_or_else(|| {
            panic!(
                "no {name} card in {:?}",
                cards.iter().map(|c| &c.1.primary).collect::<Vec<_>>()
            )
        })
        .1
}

/// Shows every card there is, then lets the Integrator talk for `window`: a
/// rate needs two readings, so this is a few seconds.
fn watch(core: &mut Core, window: Duration) {
    let events = core.take_event_receiver().expect("one receiver");
    let shown: BTreeSet<CardKey> = cards(core).into_iter().map(|(key, _)| key).collect();
    core.report_visibility(VisibilityReport {
        cards: shown,
        context_panel: false,
    });
    let until = Instant::now() + window;
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        if let Ok(event) = events.recv_timeout(left) {
            core.handle_event(event);
        }
    }
}

#[test]
fn nothing_typed_lists_the_machines_parts_and_none_of_its_readings() {
    let mut core = core();
    let cards = cards(&mut core);
    assert!(cards.len() >= 3, "a processor, memory and more");
    assert!(cards.iter().any(|(_, spec)| spec.primary == "Memory"));
    // A device is a name and a line, with nothing live on it.
    for (_, spec) in &cards {
        assert!(spec.gauges.series.is_none() && spec.gauges.meter.is_none());
    }
}

#[test]
fn a_reading_with_nothing_read_shows_its_fallback_in_every_slot() {
    let mut core = core();
    core.set_buffer("cpu usage");
    let cards = cards(&mut core);
    let cpu = spec(&cards, "CPU usage");
    assert_eq!(cpu.markers, ["–"]);
    assert!(cpu.gauges.series.as_ref().unwrap().samples.is_empty());
    assert_eq!(
        cpu.gauges.status.as_ref().unwrap().level,
        StatusLevel::Inactive
    );
    // The bar's card has a bar at nothing, not a graph.
    core.set_buffer("memory usage");
    let cards = self::cards(&mut core);
    let memory = spec(&cards, "Memory usage");
    assert_eq!(memory.gauges.meter.as_ref().unwrap().permille, 0);
    assert!(memory.gauges.series.is_none());
}

#[test]
fn what_the_machine_reports_reaches_the_readings_on_screen() {
    let mut core = core();
    core.set_buffer("usage");
    watch(&mut core, Duration::from_millis(2500));
    let cards = cards(&mut core);

    let cpu = spec(&cards, "CPU usage");
    assert!(cpu.markers[0].ends_with('%'), "{:?}", cpu.markers);
    assert!(cpu.gauges.series.as_ref().unwrap().samples.len() >= 2);
    assert_ne!(
        cpu.gauges.status.as_ref().unwrap().level,
        StatusLevel::Inactive
    );

    let memory = spec(&cards, "Memory usage");
    assert!(memory.markers[0].ends_with('%'));
    assert!(memory.gauges.meter.as_ref().unwrap().permille > 0);
    assert!(
        memory.supporting[0].contains(" of "),
        "{:?}",
        memory.supporting
    );
}

#[test]
fn every_temperature_the_machine_has_is_a_reading_that_says_something_true() {
    let mut core = core();
    core.set_buffer("temperature");
    watch(&mut core, Duration::from_millis(1500));
    for (_, spec) in cards(&mut core) {
        let read = spec.markers[0].ends_with("°C");
        let absent = !spec.bound_unavailable.is_empty();
        assert!(read || absent, "{spec:?}");
    }
}

#[test]
fn a_device_layer_shows_its_readings_live() {
    let mut core = core();
    let listed = cards(&mut core);
    // The processor leads the list.
    assert_eq!(listed[0].1.glyph, "\u{f2db}");
    core.handle_intent(Intent::Complete);
    let frame = core.render();
    let related: Vec<_> = frame
        .sections
        .iter()
        .find(|section| section.heading.as_deref() == Some("Monitoring"))
        .expect("a Monitoring section")
        .cards
        .iter()
        .map(|card| card.spec.primary.clone())
        .collect();
    assert!(related.contains(&"CPU usage".to_string()), "{related:?}");
    assert!(related.contains(&"CPU load".to_string()), "{related:?}");

    watch(&mut core, Duration::from_millis(2500));
    let cards = cards(&mut core);
    assert!(spec(&cards, "CPU usage").markers[0].ends_with('%'));
}

#[test]
fn nothing_is_read_for_cards_that_are_not_on_screen() {
    let mut core = core();
    let events = core.take_event_receiver().expect("one receiver");
    core.set_buffer("usage");
    let _ = cards(&mut core);
    // No visibility was reported, so no lease was granted.
    assert!(events.recv_timeout(Duration::from_millis(1200)).is_err());
}

/// Every reading the Provider puts on a card is one the Integrator serves, and
/// everything the Integrator serves per thing has a card. The two roles agree
/// on the names and on nothing else (§5.2, §6.2), so this is where a drift in
/// either shows.
fn agree(root: &Path) {
    let provider = SystemProvider::at(root);
    let integrator = SystemIntegrator::at(root);
    let served: BTreeSet<String> = integrator
        .subscriptions()
        .into_iter()
        .map(|name| name.0)
        .collect();
    let carded: BTreeSet<String> = provider
        .inventory()
        .readings
        .iter()
        .map(|reading| reading.subscription.clone())
        .collect();
    assert_eq!(
        carded.difference(&served).collect::<Vec<_>>(),
        Vec::<&String>::new(),
        "cards bound to what nothing serves"
    );
    // Swap is the one thing served that a machine without any does not card.
    let uncarded: Vec<_> = served.difference(&carded).collect();
    assert!(
        uncarded.iter().all(|name| **name == "system.swap"),
        "served but never shown: {uncarded:?}"
    );
}

#[test]
fn the_roles_agree_on_every_name_on_this_machine() {
    agree(Path::new("/"));
}

#[test]
fn the_roles_agree_on_every_name_on_a_machine_with_one_of_everything() {
    let root = std::env::temp_dir().join(format!("manifold-agree-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let file = |path: &str, text: &str| {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    file("proc/cpuinfo", "processor : 0\nmodel name : X\n");
    file(
        "proc/meminfo",
        "MemTotal: 1000 kB\nSwapTotal: 10 kB\nSwapFree: 10 kB\n",
    );
    file(
        "sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq",
        "1000000",
    );
    file(
        "sys/devices/system/cpu/cpu0/cpufreq/cpuinfo_max_freq",
        "2000000",
    );
    file("sys/devices/pci/gpu/vendor", "0x1002");
    file("sys/devices/pci/gpu/device", "0x1");
    file("sys/devices/pci/gpu/gpu_busy_percent", "1");
    file("sys/devices/pci/gpu/mem_info_vram_total", "1024");
    fs::create_dir_all(root.join("sys/class/drm/card0")).unwrap();
    symlink(
        root.join("sys/devices/pci/gpu"),
        root.join("sys/class/drm/card0/device"),
    )
    .unwrap();
    file("sys/class/hwmon/hwmon0/name", "amdgpu");
    file("sys/class/hwmon/hwmon0/temp1_input", "1000");
    file("sys/class/hwmon/hwmon0/fan1_input", "1000");
    file("sys/class/hwmon/hwmon0/power1_average", "1000000");
    file("sys/class/hwmon/hwmon0/power1_cap", "2000000");
    file("sys/block/sda/stat", "0 0 0 0 0 0 0");
    file("sys/block/sda/size", "1000");
    file("sys/class/net/eth0/device/vendor", "x");
    file("sys/class/power_supply/BAT0/type", "Battery");
    file("sys/class/power_supply/BAT0/capacity", "50");
    agree(&root);
    let _ = fs::remove_dir_all(&root);
}

/// A device plugged in after the program started. The Provider looks at the
/// machine again after a while and lists a card for it; the Integrator listed
/// its names once, at the start, and so has never heard of it. It must still be
/// served, because Core asks the Integrator as the lease is granted and not
/// what it listed at load (§6.2).
#[test]
fn a_device_plugged_in_while_running_is_served_though_it_was_never_listed() {
    let root = std::env::temp_dir().join(format!("manifold-hotplug-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let file = |path: &str, text: &str| {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    file("sys/class/hwmon/hwmon0/temp1_input", "40000");
    let integrator = SystemIntegrator::at(&root);
    let hotplugged = manifold_vocab::SubscriptionName("system.temp/hwmon9/temp1".into());
    assert!(
        !integrator.serves_subscription(&hotplugged),
        "not there yet"
    );

    file("sys/class/hwmon/hwmon9/temp1_input", "55000");

    assert!(
        !integrator.subscriptions().contains(&hotplugged),
        "listed at the start, which is the thing that cannot be relied on"
    );
    assert!(integrator.serves_subscription(&hotplugged));
    // What was there from the start is unchanged, and a name that walks out of
    // the machine's tree is not served however it is spelt.
    assert!(
        integrator.serves_subscription(&manifold_vocab::SubscriptionName(
            "system.temp/hwmon0/temp1".into()
        ))
    );
    assert!(
        !integrator.serves_subscription(&manifold_vocab::SubscriptionName(
            "system.temp/../hwmon9/temp1".into()
        ))
    );
    let _ = fs::remove_dir_all(&root);
}
