//! The machine itself (§4): what it has, and how each part of it is doing.
//!
//! **Devices** are listed by default: the processor, each GPU, memory, each
//! disk, each network interface, each battery. **Readings** are what can be
//! watched of them (a temperature, a fan, how busy, how full) and join the
//! list when something is typed or a Modifier asks for them: `temp` lists every
//! temperature the machine has, `#gpu` a GPU and everything about it. A device
//! offers its readings as related items (§13.3), and a reading offers its
//! device, so each is one selection from the other.
//!
//! Audio outputs are another part of System, listed when the scope is
//! addressed or `#audio` asks for them (§4.6, §8.1).
//!
//! Every reading is a live card (§10.5): a bar, a graph or a state over a
//! marker that says the same in words. None of it is read here. This Provider
//! declares what each card is and which subscription fills it; the Integrator
//! that serves those subscriptions owns the readings (§6.2). A card with a
//! bound value only holds its lease while it is on screen, so a search that
//! lists these cards starts nothing by itself.

mod audio;
mod inventory;
mod pci;

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use manifold_provider::{
    Presents, Provider, SearchResult, SigilCandidate, SourceAccess,
    score::{Score, Used},
};
use manifold_vocab::{
    Attribute, AttributeName, AttributeShape, BoundSlot, CardKey, CardSlot, CommittedToken,
    CommittedTokenKind, Conditions, Detail, Facet, FacetContract, Gauges, Item, ItemId,
    LiveOrdering, LiveResultSet, Meaning, Meter, Modifier, ModifierId, PresentationHints,
    Registrations, RelationName, RelationOffer, ScopeCard, ScopeName, Section, SectionId, Series,
    Status, StatusLevel, SubscriptionName, VisualProminence,
};

pub use inventory::{Class, Device, Inventory, Quantity, Reading, Shape};

const PROVENANCE: &str = "system";
const DEVICES: &str = "devices";
const READINGS: &str = "readings";
const KEY: &str = "system-key";
/// What part a thing is, or is of, and what a reading measures: the attributes
/// `#gpu` and `#temperature` are declared over (§10.1).
const CLASS_ATTRIBUTE: &str = "system-class";
const QUANTITY_ATTRIBUTE: &str = "system-quantity";
/// A reading, as opposed to the part it is a reading of.
const READING_FACET: &str = "system-reading";
const MONITORING: &str = "system-monitoring";
const DEVICE: &str = "system-device";

const CLASS_MODIFIER: &str = "system:class:";
const QUANTITY_MODIFIER: &str = "system:quantity:";
const KIND_MODIFIER: &str = "system:kind:";
/// `#device` and `#reading`, which say which of the two is wanted.
const KINDS: [(&str, &str); 2] = [
    (
        "device",
        "The parts: processor, graphics, memory, disks, networks",
    ),
    (
        "reading",
        "What can be watched of them: temperatures, fans, load",
    ),
];

/// What a card shows while nothing has been read: a dash, which says there is
/// no value, rather than a zero, which says there is (§10.5).
const NONE_YET: &str = "–";

/// How long what was found stays believed. Hardware appears and goes (a
/// battery, a dock's network card), but not often enough to look on every
/// keystroke.
const STALE_AFTER: Duration = Duration::from_secs(60);

/// The words a query is matched against: every word of a name, and the other
/// words people use for the same thing.
fn words(name: &str, subtitle: Option<&str>, others: &[&[&str]]) -> BTreeSet<String> {
    name.split(|c: char| !c.is_alphanumeric())
        .chain(
            subtitle
                .unwrap_or_default()
                .split(|c: char| !c.is_alphanumeric()),
        )
        .map(str::to_lowercase)
        .chain(
            others
                .iter()
                .flat_map(|words| words.iter().map(|w| w.to_string())),
        )
        .filter(|word| !word.is_empty())
        .collect()
}

/// Every word typed begins some word the thing is called.
fn answers(words: &BTreeSet<String>, query: &str) -> bool {
    query
        .split_whitespace()
        .all(|typed| words.iter().any(|word| word.starts_with(typed)))
}

fn bound(slot: CardSlot, subscription: &str, field: &str) -> BoundSlot {
    BoundSlot {
        slot,
        subscription: SubscriptionName(subscription.to_string()),
        field: field.to_string(),
    }
}

/// A reading's card: its name, a marker that says the value in words, and the
/// gauge its shape names, every slot declared up front so the card is the same
/// shape whatever it is showing (§10.5).
fn reading_hints(reading: &Reading) -> PresentationHints {
    let subscription = reading.subscription.as_str();
    let mut bound_slots = vec![
        bound(CardSlot::Marker(0), subscription, "text"),
        bound(CardSlot::Status, subscription, "level"),
    ];
    let mut gauges = Gauges {
        status: Some(Status {
            level: StatusLevel::Inactive,
            text: 0,
        }),
        ..Gauges::default()
    };
    let detail = match reading.shape {
        Shape::Graph { detail } => {
            gauges.series = Some(Series {
                samples: Vec::new(),
                prominence: VisualProminence::Prominent,
                text: 0,
            });
            bound_slots.push(bound(CardSlot::Series, subscription, "history"));
            detail
        }
        Shape::Bar { detail } => {
            gauges.meter = Some(Meter {
                permille: 0,
                text: 0,
            });
            bound_slots.push(bound(CardSlot::Meter, subscription, "meter"));
            detail
        }
    };
    // What the reading is of comes first and does not change; what it says
    // beneath that is live.
    let mut supporting: Vec<String> = reading.subtitle.clone().into_iter().collect();
    if detail {
        bound_slots.push(bound(
            CardSlot::Supporting(supporting.len()),
            subscription,
            "detail",
        ));
        supporting.push(NONE_YET.to_string());
    }
    PresentationHints {
        found_in: None,
        glyph: reading.quantity.glyph().to_string(),
        primary: reading.name.clone(),
        trailing: vec![NONE_YET.to_string()],
        supporting,
        visual: None,
        gauges,
        bound_slots,
    }
}

fn key_attributes(key: String) -> std::collections::BTreeMap<AttributeName, Attribute> {
    [(AttributeName::new(KEY), Attribute::Text(key))].into()
}

fn device_item(device: &Device) -> Item {
    let mut attributes = key_attributes(format!("device:{}", device.key));
    attributes.insert(
        AttributeName::new(CLASS_ATTRIBUTE),
        Attribute::Text(device.class.name().to_string()),
    );
    Item {
        identity: ItemId::from_str(&format!("system:{}", device.key)),
        kind: "Device".to_string(),
        facets: Default::default(),
        attributes,
        provenance: PROVENANCE.to_string(),
        presentation_hints: PresentationHints {
            found_in: None,
            glyph: device.class.glyph().to_string(),
            primary: device.name.clone(),
            trailing: Vec::new(),
            supporting: (!device.line.is_empty())
                .then(|| device.line.clone())
                .into_iter()
                .collect(),
            visual: None,
            gauges: Default::default(),
            bound_slots: Vec::new(),
        },
    }
}

fn reading_item(reading: &Reading) -> Item {
    // A reading says which part it is of and what it measures, so that a
    // request for either is a test on the item and not this Provider's logic.
    let mut attributes = key_attributes(format!("reading:{}", reading.subscription));
    attributes.insert(
        AttributeName::new(CLASS_ATTRIBUTE),
        Attribute::Text(reading.class.name().to_string()),
    );
    attributes.insert(
        AttributeName::new(QUANTITY_ATTRIBUTE),
        Attribute::Text(reading.quantity.name().to_string()),
    );
    Item {
        identity: ItemId::from_str(&format!("system:{}", reading.subscription)),
        kind: "Reading".to_string(),
        // A reading's numbers keep changing, so it can be kept in view.
        facets: [
            Facet(READING_FACET.to_string()),
            Facet(manifold_vocab::LIVE_FACET.to_string()),
        ]
        .into(),
        attributes,
        provenance: PROVENANCE.to_string(),
        presentation_hints: reading_hints(reading),
    }
}

/// What a card of this Provider's is, found again in what was discovered.
enum Subject<'a> {
    Device(&'a Device),
    Reading(&'a Reading),
}

pub struct SystemProvider {
    root: PathBuf,
    found: Mutex<Option<(Instant, Arc<Inventory>)>>,
}

impl Default for SystemProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl SystemProvider {
    pub fn new() -> Self {
        Self::at(&inventory::real_root())
    }

    /// A Provider for the machine whose `proc/` and `sys/` are under `root`:
    /// `/`, except under test.
    pub fn at(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            found: Mutex::new(None),
        }
    }

    /// What the machine has, looked at again if it was last looked at a
    /// while ago. Looking costs some reads, so it is not done per keystroke.
    pub fn inventory(&self) -> Arc<Inventory> {
        let mut found = self.found.lock().unwrap();
        match &*found {
            Some((when, inventory)) if when.elapsed() < STALE_AFTER => Arc::clone(inventory),
            _ => {
                let inventory = Arc::new(Inventory::discover(&self.root));
                *found = Some((Instant::now(), Arc::clone(&inventory)));
                inventory
            }
        }
    }

    fn subject<'a>(&self, inventory: &'a Inventory, item: &Item) -> Option<Subject<'a>> {
        if item.provenance != PROVENANCE {
            return None;
        }
        let Some(Attribute::Text(key)) = item.attributes.get(&AttributeName::new(KEY)) else {
            return None;
        };
        match key.split_once(':')? {
            ("device", key) => inventory.device(key).map(Subject::Device),
            ("reading", subscription) => inventory.reading(subscription).map(Subject::Reading),
            _ => None,
        }
    }
}

impl Provider for SystemProvider {
    fn ranks(&self) -> Option<&dyn manifold_provider::Ranks> {
        Some(self)
    }

    fn completes(&self) -> Option<&dyn manifold_provider::Completes> {
        Some(self)
    }

    fn relates(&self) -> Option<&dyn manifold_provider::Relates> {
        Some(self)
    }

    fn arranges(&self) -> Option<&dyn manifold_provider::Arranges> {
        Some(self)
    }

    fn presents(&self) -> Option<&dyn manifold_provider::Presents> {
        Some(self)
    }

    fn browses(&self) -> Option<&dyn manifold_provider::Browses> {
        Some(self)
    }

    fn registrations(&self) -> Registrations {
        Registrations {
            facets: vec![
                (Facet(READING_FACET.to_string()), FacetContract::None),
                (Facet(audio::FACET.to_string()), FacetContract::None),
                (Facet("container".into()), FacetContract::None),
                (
                    Facet(manifold_vocab::LIVE_FACET.to_string()),
                    FacetContract::None,
                ),
            ],
            attribute_names: vec![
                (AttributeName::new(KEY), AttributeShape::Text),
                (AttributeName::new(CLASS_ATTRIBUTE), AttributeShape::Text),
                (AttributeName::new(QUANTITY_ATTRIBUTE), AttributeShape::Text),
                (
                    AttributeName::new(audio::ID_ATTRIBUTE),
                    AttributeShape::Text,
                ),
                (
                    AttributeName::new(audio::STATE_ATTRIBUTE),
                    AttributeShape::Text,
                ),
            ],
            relation_names: vec![RelationName::new(MONITORING), RelationName::new(DEVICE)],
            scope: Some(ScopeName("system".to_string())),
            scope_card: Some(ScopeCard::new("\u{f2db}", "System")),
            ..Default::default()
        }
    }

    fn search(
        &self,
        query: &str,
        modifiers: &[ModifierId],
        source: &dyn SourceAccess,
    ) -> SearchResult {
        self.search_under(query, modifiers, &Conditions::default(), source, usize::MAX)
    }

    /// A class, a quantity and a kind are declared over what each item says it
    /// is, so Core composes them and this applies the result. What is asked is
    /// never this Provider's to parse: `#temperature` leaves the devices out
    /// because a device has no quantity, not because this knows it should.
    fn search_under(
        &self,
        query: &str,
        modifiers: &[ModifierId],
        conditions: &Conditions,
        source: &dyn SourceAccess,
        limit: usize,
    ) -> SearchResult {
        self.search_scoped(query, modifiers, conditions, source, limit, false)
    }

    fn search_scoped(
        &self,
        query: &str,
        modifiers: &[ModifierId],
        conditions: &Conditions,
        source: &dyn SourceAccess,
        _limit: usize,
        addressed: bool,
    ) -> SearchResult {
        // Anything still forwarded is another Provider's, and cannot be honoured
        // (§10.1).
        if !modifiers.is_empty() {
            return SearchResult::default();
        }
        let query = query.to_lowercase();
        let mut result = if audio::requested(conditions, addressed) {
            if !audio::explicitly_requested(conditions) && audio::describes_group(&query) {
                SearchResult {
                    items: vec![audio::group(source)],
                    reason: None,
                }
            } else {
                audio::search(&query, source)
            }
        } else {
            SearchResult::default()
        };
        if !conditions
            .either(&AttributeName::new(CLASS_ATTRIBUTE))
            .is_some_and(|classes| classes.len() == 1 && classes.contains(audio::CLASS))
        {
            result
                .items
                .extend(self.search_hardware(&query, conditions));
        }
        result
            .items
            .retain(|item| !conditions.refutes(item, |_| false));
        result
    }
}

impl SystemProvider {
    fn search_hardware(&self, query: &str, conditions: &Conditions) -> Vec<Item> {
        let inventory = self.inventory();
        // With nothing typed and nothing asked, the devices alone: a list of
        // fifty readings is not where anyone starts. Any request shows what it
        // names, readings included.
        let readings_wanted = !(query.is_empty() && conditions.is_empty());

        let devices = inventory
            .devices
            .iter()
            .filter(|device| {
                query.is_empty()
                    || answers(
                        &words(&device.name, Some(&device.short), &[device.class.words()]),
                        query,
                    )
            })
            .map(device_item);
        let readings = inventory
            .readings
            .iter()
            .filter(|_| readings_wanted)
            .filter(|reading| {
                query.is_empty()
                    || answers(
                        &words(
                            &reading.name,
                            reading.subtitle.as_deref(),
                            &[reading.class.words(), reading.quantity.words()],
                        ),
                        query,
                    )
            })
            .map(reading_item);
        devices.chain(readings).collect()
    }
}

impl manifold_provider::Ranks for SystemProvider {
    fn usage_key(&self, item: &Item) -> Option<Vec<u8>> {
        // Choosing an output says nothing about which is wanted next.
        (item.kind != "AudioOutput").then(|| item.identity.recorded().to_vec())
    }

    fn weight(&self, item: &Item, query: &str, used: Used) -> i64 {
        let mut score = Score::new(query)
            .used(used)
            .name(&item.presentation_hints.primary);
        if item.kind == "AudioOutput" {
            return score.kind(10).total();
        }
        if item.kind == audio::CONTAINER_KIND {
            return score.kind(11).also("sound").also("outputs").total();
        }
        match self.subject(&self.inventory(), item) {
            Some(Subject::Device(device)) => {
                score = score.kind(12);
                for word in device.class.words() {
                    score = score.also(word);
                }
            }
            Some(Subject::Reading(reading)) => {
                score = score.kind(10);
                for word in reading.class.words().iter().chain(reading.quantity.words()) {
                    score = score.also(word);
                }
            }
            None => {}
        }
        score.total()
    }
}

impl manifold_provider::Browses for SystemProvider {
    fn search_within(
        &self,
        container: &Item,
        query: &str,
        modifiers: &[ModifierId],
        source: &dyn SourceAccess,
        _limit: usize,
    ) -> Option<SearchResult> {
        audio::is_container(container).then(|| {
            if modifiers.is_empty() {
                audio::search(&query.to_lowercase(), source)
            } else {
                SearchResult::default()
            }
        })
    }

    fn commit(&self, item: &Item) -> Option<CommittedToken> {
        audio::is_container(item).then(|| CommittedToken {
            key: CardKey::Item(item.identity.clone()),
            label: item.presentation_hints.primary.clone(),
            glyph: item.presentation_hints.glyph.clone(),
            kind: CommittedTokenKind::Container,
        })
    }
}

impl manifold_provider::Completes for SystemProvider {
    fn modifier_candidates(&self, partial: &str) -> Vec<SigilCandidate> {
        let kinds = KINDS
            .iter()
            .map(|(name, detail)| (KIND_MODIFIER, "\u{f0c9}", *name, detail.to_string()));
        let classes = Class::ALL.into_iter().map(|class| {
            (
                CLASS_MODIFIER,
                class.glyph(),
                class.name(),
                format!("The {} and what can be watched of it", class.name()),
            )
        });
        let quantities = Quantity::ALL.into_iter().map(|quantity| {
            (
                QUANTITY_MODIFIER,
                quantity.glyph(),
                quantity.name(),
                format!("Every {} reading on the machine", quantity.name()),
            )
        });
        kinds
            .chain(classes)
            .chain(std::iter::once((
                CLASS_MODIFIER,
                "\u{f028}",
                audio::CLASS,
                "Where sound goes".to_string(),
            )))
            .chain(quantities)
            .filter(|(_, _, name, _)| name.starts_with(partial))
            .map(|(prefix, glyph, name, detail)| {
                let kind = match prefix {
                    KIND_MODIFIER => "show",
                    CLASS_MODIFIER => "part",
                    _ => "measures",
                };
                SigilCandidate::Modifier(
                    Modifier::new(
                        ModifierId::from_str(&format!("{prefix}{name}")),
                        &format!("#{name}"),
                        glyph,
                    )
                    .titled(&format!("{kind}:{name}"))
                    .about(&detail)
                    .meaning(match prefix {
                        // Stacked names over one attribute are either: a thing
                        // has one class, so `#gpu #memory` can only mean both
                        // parts.
                        CLASS_MODIFIER => Meaning::Is {
                            attribute: AttributeName::new(CLASS_ATTRIBUTE),
                            word: name.to_string(),
                        },
                        QUANTITY_MODIFIER => Meaning::Is {
                            attribute: AttributeName::new(QUANTITY_ATTRIBUTE),
                            word: name.to_string(),
                        },
                        // `#device` and `#reading` are each other's opposite.
                        _ => Meaning::Facet {
                            facet: Facet(READING_FACET.to_string()),
                            present: name == "reading",
                        },
                    }),
                )
            })
            .collect()
    }
}

impl manifold_provider::Relates for SystemProvider {
    fn relations(&self, item: &Item) -> Vec<RelationOffer> {
        let inventory = self.inventory();
        match self.subject(&inventory, item) {
            Some(Subject::Device(device)) if inventory.monitoring(&device.key).next().is_some() => {
                vec![RelationOffer {
                    volatile: false,
                    name: RelationName::new(MONITORING),
                    label: "Monitoring".to_string(),
                }]
            }
            Some(Subject::Reading(reading)) if reading.device.is_some() => vec![RelationOffer {
                volatile: false,
                name: RelationName::new(DEVICE),
                label: "Device".to_string(),
            }],
            _ => Vec::new(),
        }
    }
    fn resolve_relation(
        &self,
        item: &Item,
        relation: &RelationName,
        _: &dyn SourceAccess,
    ) -> Option<Vec<Item>> {
        let inventory = self.inventory();
        match self.subject(&inventory, item)? {
            Subject::Device(device) if *relation == RelationName::new(MONITORING) => Some(
                inventory
                    .monitoring(&device.key)
                    .map(reading_item)
                    .collect(),
            ),
            Subject::Reading(reading) if *relation == RelationName::new(DEVICE) => Some(
                reading
                    .device
                    .as_deref()
                    .and_then(|key| inventory.device(key))
                    .map(device_item)
                    .into_iter()
                    .collect(),
            ),
            _ => None,
        }
    }
}

impl manifold_provider::Arranges for SystemProvider {
    fn sections(&self) -> Vec<Section> {
        vec![
            Section {
                id: SectionId(DEVICES.to_string()),
                heading: "Devices".to_string(),
                holds_in_search: false,
            },
            Section {
                id: SectionId(READINGS.to_string()),
                heading: "Readings".to_string(),
                holds_in_search: false,
            },
            Section {
                id: SectionId(audio::SECTION.to_string()),
                heading: "Audio outputs".to_string(),
                holds_in_search: false,
            },
        ]
    }
    fn section_for(&self, item: &Item) -> Option<SectionId> {
        let section = match item.kind.as_str() {
            "Device" | audio::CONTAINER_KIND => DEVICES,
            "AudioOutput" => audio::SECTION,
            _ => READINGS,
        };
        Some(SectionId(section.to_string()))
    }

    fn search_failure_section(&self) -> Option<SectionId> {
        Some(SectionId(audio::SECTION.to_string()))
    }

    fn live_result_sets(&self) -> Vec<LiveResultSet> {
        vec![LiveResultSet {
            // Keep listening when there are no outputs yet (§7.1).
            section: None,
            subscription: SubscriptionName(audio::CHANGED.into()),
            ordering: LiveOrdering::Stable,
        }]
    }

    fn watches_listing(
        &self,
        _: &SubscriptionName,
        conditions: &Conditions,
        addressed: bool,
        container: Option<&Item>,
    ) -> bool {
        match container {
            Some(container) => audio::is_container(container),
            None => audio::requested(conditions, addressed),
        }
    }
}

impl Presents for SystemProvider {
    fn details(&self, item: &Item, _: &dyn SourceAccess) -> Vec<Detail> {
        let inventory = self.inventory();
        let said = |label: &str, value: &str| Detail {
            label: label.to_string(),
            value: value.to_string(),
        };
        match self.subject(&inventory, item) {
            Some(Subject::Device(device)) => device
                .facts
                .iter()
                .map(|(label, value)| said(label, value))
                .chain(std::iter::once(said(
                    "Monitored",
                    &format!("{} readings", inventory.monitoring(&device.key).count()),
                )))
                .collect(),
            Some(Subject::Reading(reading)) => {
                let mut details = Vec::new();
                if let Some(device) = reading
                    .device
                    .as_deref()
                    .and_then(|key| inventory.device(key))
                {
                    details.push(said("Of", &device.name));
                }
                if let Some(subtitle) = &reading.subtitle {
                    details.push(said("Sensor", subtitle));
                }
                details.push(said("Measures", reading.quantity.name()));
                details.push(said("Read from", &reading.source));
                details
            }
            None => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests;
