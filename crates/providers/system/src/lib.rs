//! The machine itself (§4): how busy it is, how full, how warm. Every card
//! is live (§10.5) — a bar, a graph or a state over a marker that says the
//! same in words — and none of it is read here. This Provider declares what
//! each card is and which subscription fills it; the Integrator that serves
//! those subscriptions owns the readings (§6.2).
//!
//! A card with a bound value only holds its lease while it is on screen, so a
//! search that lists these cards starts nothing by itself.

use manifold_provider::{
    Provider, SearchResult, SourceAccess,
    score::{Score, Used, matched},
};
use manifold_vocab::{
    BoundSlot, CardSlot, Gauges, Item, ItemId, LiveResultSet, Meter, ModifierId, PresentationHints,
    Registrations, ScopeCard, ScopeName, Section, SectionId, Series, Status, StatusLevel,
    SubscriptionName, VisualProminence,
};

const PROVENANCE: &str = "system";
const SECTION: &str = "system";

/// What a card shows while nothing has been read: a dash, which says there is
/// no value, rather than a zero, which says there is (§10.5).
const NONE_YET: &str = "–";

/// One card: a name, other names it answers to, and how it is built.
struct Metric {
    id: &'static str,
    glyph: &'static str,
    name: &'static str,
    aliases: &'static [&'static str],
    subscription: &'static str,
    shape: Shape,
}

/// What a card shows besides its name and its one marker, which always says
/// the value in words.
enum Shape {
    /// A graph and a state; the second line says more.
    Graph { detail: Option<&'static str> },
    /// A bar and a state; the second line says more.
    Bar { detail: Option<&'static str> },
}

const METRICS: [Metric; 5] = [
    Metric {
        id: "cpu",
        glyph: "\u{f2db}",
        name: "CPU",
        aliases: &["processor", "cores", "usage"],
        subscription: "system.cpu",
        shape: Shape::Graph { detail: None },
    },
    Metric {
        id: "memory",
        glyph: "\u{f1c0}",
        name: "Memory",
        aliases: &["ram"],
        subscription: "system.memory",
        shape: Shape::Bar {
            detail: Some("detail"),
        },
    },
    Metric {
        id: "load",
        glyph: "\u{f0e4}",
        name: "Load",
        aliases: &["load average", "pressure"],
        subscription: "system.load",
        shape: Shape::Graph {
            detail: Some("detail"),
        },
    },
    Metric {
        id: "network",
        glyph: "\u{f0ec}",
        name: "Network",
        aliases: &["bandwidth", "internet", "traffic", "download", "upload"],
        subscription: "system.network",
        shape: Shape::Graph {
            detail: Some("detail"),
        },
    },
    Metric {
        id: "temperature",
        glyph: "\u{f2c9}",
        name: "Temperature",
        aliases: &["temp", "thermal", "heat"],
        subscription: "system.temperature",
        shape: Shape::Bar { detail: None },
    },
];

fn bound(slot: CardSlot, subscription: &str, field: &str) -> BoundSlot {
    BoundSlot {
        slot,
        subscription: SubscriptionName(subscription.to_string()),
        field: field.to_string(),
    }
}

fn hints(metric: &Metric, subtitle: Option<String>) -> PresentationHints {
    let mut bound_slots = vec![bound(CardSlot::Marker(0), metric.subscription, "text")];
    let mut supporting = Vec::new();
    let mut gauges = Gauges {
        status: Some(Status {
            level: StatusLevel::Inactive,
            text: 0,
        }),
        ..Gauges::default()
    };
    bound_slots.push(bound(CardSlot::Status, metric.subscription, "level"));
    let detail = match metric.shape {
        Shape::Graph { detail } => {
            gauges.series = Some(Series {
                samples: Vec::new(),
                prominence: VisualProminence::Prominent,
                text: 0,
            });
            bound_slots.push(bound(CardSlot::Series, metric.subscription, "history"));
            detail
        }
        Shape::Bar { detail } => {
            gauges.meter = Some(Meter {
                permille: 0,
                text: 0,
            });
            bound_slots.push(bound(CardSlot::Meter, metric.subscription, "meter"));
            detail
        }
    };
    // The second line is declared up front, so the card's shape never
    // depends on a value (§10.5).
    if let Some(field) = detail {
        supporting.push(NONE_YET.to_string());
        bound_slots.push(bound(CardSlot::Supporting(0), metric.subscription, field));
    } else if let Some(subtitle) = subtitle {
        supporting.push(subtitle);
    }
    PresentationHints {
        found_in: None,
        glyph: metric.glyph.to_string(),
        primary: metric.name.to_string(),
        trailing: vec![NONE_YET.to_string()],
        supporting,
        visual: None,
        gauges,
        bound_slots,
    }
}

fn item(metric: &Metric, subtitle: Option<String>) -> Item {
    Item {
        identity: ItemId::from_str(&format!("system:{}", metric.id)),
        kind: "Metric".to_string(),
        facets: Default::default(),
        attributes: Default::default(),
        provenance: PROVENANCE.to_string(),
        presentation_hints: hints(metric, subtitle),
    }
}

/// The processor's model, from the kernel's own description of it. A fact
/// about the machine, read once, so it belongs here and not to a subscription.
fn processor_model() -> Option<String> {
    let cpuinfo = std::fs::read_to_string("/proc/cpuinfo").ok()?;
    let line = cpuinfo
        .lines()
        .find(|line| line.starts_with("model name"))?;
    let (_, model) = line.split_once(':')?;
    Some(model.trim().to_string())
}

#[derive(Default)]
pub struct SystemProvider;

impl Provider for SystemProvider {
    fn registrations(&self) -> Registrations {
        Registrations {
            scope: Some(ScopeName("system".to_string())),
            scope_card: Some(ScopeCard::new("\u{f2db}", "System")),
            ..Default::default()
        }
    }

    fn sections(&self) -> Vec<Section> {
        vec![Section {
            id: SectionId(SECTION.to_string()),
            heading: "System".to_string(),
            holds_in_search: false,
        }]
    }

    // Cards update themselves through their own bound values; the set of
    // cards never changes, so nothing invalidates a search.
    fn live_result_sets(&self) -> Vec<LiveResultSet> {
        Vec::new()
    }

    fn section_for(&self, _: &Item) -> Option<SectionId> {
        Some(SectionId(SECTION.to_string()))
    }

    /// Declares no Modifiers, so under one it contributes nothing (§10.1):
    /// `#content` is about files, and these cards are not.
    fn search(&self, query: &str, modifiers: &[ModifierId], _: &dyn SourceAccess) -> SearchResult {
        if !modifiers.is_empty() {
            return SearchResult::default();
        }
        let query = query.to_lowercase();
        let model = processor_model();
        let items = METRICS
            .iter()
            .filter(|metric| {
                query.is_empty()
                    || matched(metric.name, &query) > 0
                    || metric
                        .aliases
                        .iter()
                        .any(|alias| matched(alias, &query) > 0)
            })
            .map(|metric| {
                item(
                    metric,
                    (metric.id == "cpu").then(|| model.clone()).flatten(),
                )
            })
            .collect();
        SearchResult {
            items,
            reason: None,
        }
    }

    fn weight(&self, item: &Item, query: &str, used: Used) -> i64 {
        let name = &item.presentation_hints.primary;
        let mut score = Score::new(query).used(used).name(name).kind(10);
        if let Some(metric) = METRICS.iter().find(|metric| metric.name == name) {
            for alias in metric.aliases {
                score = score.also(alias);
            }
        }
        score.total()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoSource;
    impl SourceAccess for NoSource {
        fn source(
            &self,
            _: &manifold_vocab::SourceRequest,
        ) -> Result<manifold_vocab::SourceResponse, manifold_vocab::Unavailable> {
            Err(manifold_vocab::Unavailable::NotApplicable)
        }
    }

    fn names(query: &str) -> Vec<String> {
        SystemProvider
            .search(query, &[], &NoSource)
            .items
            .into_iter()
            .map(|item| item.presentation_hints.primary)
            .collect()
    }

    #[test]
    fn everything_is_listed_for_nothing_typed_and_narrowed_by_name_or_alias() {
        assert_eq!(names("").len(), METRICS.len());
        assert_eq!(names("mem"), ["Memory"]);
        assert_eq!(names("ram"), ["Memory"]);
        assert_eq!(names("temp"), ["Temperature"]);
        assert_eq!(names("bandwidth"), ["Network"]);
        assert!(names("nothing like it").is_empty());
    }

    #[test]
    fn under_a_modifier_it_contributes_nothing() {
        let modifiers = [ModifierId::from_str("files:content")];
        let result = SystemProvider.search("", &modifiers, &NoSource);
        assert!(result.items.is_empty());
        assert!(!SystemProvider.search("", &[], &NoSource).items.is_empty());
    }

    #[test]
    fn every_gauge_names_a_marker_the_card_has_and_every_binding_a_slot_it_has() {
        for metric in &METRICS {
            let hints = hints(metric, None);
            let kept = hints.gauges.clone().within(hints.trailing.len());
            assert_eq!(kept, hints.gauges, "{} loses a gauge", metric.name);
            for binding in &hints.bound_slots {
                let present = match binding.slot {
                    CardSlot::Marker(index) => index < hints.trailing.len(),
                    CardSlot::Supporting(index) => index < hints.supporting.len(),
                    CardSlot::Meter => hints.gauges.meter.is_some(),
                    CardSlot::Series => hints.gauges.series.is_some(),
                    CardSlot::Status => hints.gauges.status.is_some(),
                    CardSlot::Glyph | CardSlot::Primary => true,
                };
                assert!(present, "{} binds {:?}", metric.name, binding.slot);
                assert_eq!(binding.subscription.0, metric.subscription);
            }
        }
    }

    #[test]
    fn a_card_is_the_same_shape_whatever_it_is_showing() {
        // Lines and gauges are declared, not found: the fallback and a live
        // value occupy the same slots (§10.5).
        for metric in &METRICS {
            let hints = hints(metric, None);
            assert_eq!(hints.trailing, [NONE_YET]);
            let lines = hints
                .bound_slots
                .iter()
                .filter(|binding| matches!(binding.slot, CardSlot::Supporting(_)))
                .count();
            assert_eq!(lines, hints.supporting.len());
        }
    }

    #[test]
    fn each_card_has_a_graph_or_a_bar_and_not_both() {
        for metric in &METRICS {
            let gauges = hints(metric, None).gauges;
            assert!(
                gauges.series.is_some() != gauges.meter.is_some(),
                "{}",
                metric.name
            );
        }
    }

    #[test]
    fn a_better_name_weighs_more_than_an_alias() {
        let items = SystemProvider.search("", &[], &NoSource).items;
        let weight = |name: &str, query: &str| {
            let item = items
                .iter()
                .find(|item| item.presentation_hints.primary == name)
                .unwrap();
            SystemProvider.weight(item, query, Used::default())
        };
        assert!(weight("CPU", "cpu") > weight("CPU", "processor"));
        assert!(weight("CPU", "processor") > 0);
    }
}
