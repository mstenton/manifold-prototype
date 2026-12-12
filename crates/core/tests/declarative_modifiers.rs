//! §4.2, §10.1: a Modifier that says what it *means* as data is composed and
//! evaluated by Core, for any Provider.
//!
//! The Provider here is a stand-in that Core has never heard of: its own
//! attribute (`tempo`, in `bpm`), its own facet (`live`), its own Modifiers.
//! It does not read a Modifier, does not override the search that is told the
//! conditions, and *asserts it is never handed a declarative identity*. If
//! these pass, a new Provider's `#tempo` needed no change to Core.

use manifold_core::{Core, Intent};
use manifold_provider::{Provider, SearchResult, SigilCandidate, SourceAccess};
use manifold_provider_values::ValuesProvider;
use manifold_vocab::{
    Attribute, AttributeName, AttributeShape, Facet, FacetContract, Item, ItemId, Meaning,
    Modifier, ModifierId, PresentationHints, Registrations, ScopeName, Unit, ValueKind,
};

/// Name, tempo, and whether it was played live.
const TRACKS: &[(&str, i64, bool)] = &[
    ("adagio", 60, false),
    ("andante", 80, true),
    ("moderato", 100, false),
    ("allegro", 120, true),
    ("presto", 180, false),
];

struct Tracks;

fn tempo() -> AttributeName {
    AttributeName::new("tempo")
}

fn live() -> Facet {
    Facet("live".to_string())
}

impl Provider for Tracks {
    fn completes(&self) -> Option<&dyn manifold_provider::Completes> {
        Some(self)
    }

    fn registrations(&self) -> Registrations {
        Registrations {
            facets: vec![(live(), FacetContract::None)],
            attribute_names: vec![(tempo(), AttributeShape::Integer)],
            scope: Some(ScopeName("tracks".to_string())),
            ..Registrations::default()
        }
    }

    fn search(&self, _: &str, modifiers: &[ModifierId], _: &dyn SourceAccess) -> SearchResult {
        assert!(
            modifiers.is_empty(),
            "a declarative Modifier is Core's to evaluate, but this Provider was handed {modifiers:?}"
        );
        SearchResult {
            items: TRACKS
                .iter()
                .map(|(name, bpm, played_live)| Item {
                    identity: ItemId::from_str(name),
                    kind: "Track".to_string(),
                    facets: played_live.then(live).into_iter().collect(),
                    attributes: [(
                        tempo(),
                        Attribute::Integer {
                            value: *bpm,
                            unit: Unit::new("bpm"),
                        },
                    )]
                    .into(),
                    provenance: "test".to_string(),
                    presentation_hints: PresentationHints {
                        primary: (*name).to_string(),
                        ..Default::default()
                    },
                })
                .collect(),
            reason: None,
        }
    }
}

impl manifold_provider::Completes for Tracks {
    fn modifier_candidates(&self, partial: &str) -> Vec<SigilCandidate> {
        let declared = |name: &str, meaning: Meaning| {
            Modifier::new(
                ModifierId::from_str(&format!("tracks:{name}")),
                &format!("#{name}"),
                "#",
            )
            .meaning(meaning)
        };
        [
            declared(
                "tempo",
                Meaning::Within {
                    attribute: tempo(),
                    unit: Unit::new("bpm"),
                },
            )
            .taking(ValueKind::Number),
            declared(
                "live",
                Meaning::Facet {
                    facet: live(),
                    present: true,
                },
            ),
            declared(
                "studio",
                Meaning::Facet {
                    facet: live(),
                    present: false,
                },
            ),
            declared(
                "fastest",
                Meaning::Order {
                    by: tempo(),
                    descending: true,
                },
            ),
            declared(
                "slowest",
                Meaning::Order {
                    by: tempo(),
                    descending: false,
                },
            ),
        ]
        .into_iter()
        .filter(|modifier| modifier.label[1..].starts_with(partial))
        .map(SigilCandidate::Modifier)
        .collect()
    }
}

fn core() -> Core {
    let mut core = Core::new(vec![Box::new(Tracks)], Vec::new(), Vec::new()).unwrap();
    core.add_value_provider(Box::new(ValuesProvider));
    core
}

fn type_in(core: &mut Core, text: &str) {
    for character in text.chars() {
        core.handle_intent(Intent::Insert(character));
        core.render();
    }
}

/// What the request shows, in the order shown.
fn asked(request: &str) -> Vec<String> {
    let mut core = core();
    type_in(&mut core, request);
    core.render()
        .cards
        .iter()
        .map(|card| card.spec.primary.clone())
        .collect()
}

fn sorted(mut names: Vec<String>) -> Vec<String> {
    names.sort();
    names
}

#[test]
fn nothing_asked_shows_everything() {
    assert_eq!(sorted(asked("")).len(), TRACKS.len());
}

#[test]
fn a_bound_filters_a_provider_that_never_read_it() {
    assert_eq!(sorted(asked("#tempo(>100) ")), ["allegro", "presto"]);
    assert_eq!(sorted(asked("#tempo(<100) ")), ["adagio", "andante"]);
}

#[test]
fn a_range_includes_both_ends() {
    assert_eq!(
        sorted(asked("#tempo(80..120) ")),
        ["allegro", "andante", "moderato"]
    );
}

#[test]
fn a_set_is_any_of_its_members() {
    assert_eq!(
        sorted(asked("#tempo(60,120,180) ")),
        ["adagio", "allegro", "presto"]
    );
}

#[test]
fn a_bang_is_everything_but() {
    assert_eq!(sorted(asked("#tempo(!80..120) ")), ["adagio", "presto"]);
    assert_eq!(
        sorted(asked("#tempo(!>100) ")),
        ["adagio", "andante", "moderato"]
    );
}

#[test]
fn two_of_one_name_compose_into_the_range_between_them() {
    assert_eq!(
        sorted(asked("#tempo(>60) #tempo(<180) ")),
        ["allegro", "andante", "moderato"]
    );
}

#[test]
fn two_that_cannot_both_hold_resolve_to_the_later_one() {
    // `>150` then `<70`: nothing is both. The one asked last stands, and the
    // screen is not left empty without saying why.
    assert_eq!(asked("#tempo(>150) #tempo(<70) "), ["adagio"]);
    assert_eq!(asked("#tempo(<70) #tempo(>150) "), ["presto"]);
}

#[test]
fn a_facet_modifier_and_its_opposite_resolve_the_same_way() {
    assert_eq!(sorted(asked("#live ")), ["allegro", "andante"]);
    assert_eq!(sorted(asked("#studio ")), ["adagio", "moderato", "presto"]);
    assert_eq!(
        sorted(asked("#live #studio ")),
        ["adagio", "moderato", "presto"]
    );
    assert_eq!(sorted(asked("#studio #live ")), ["allegro", "andante"]);
}

#[test]
fn different_subjects_compose_and_do_not_contradict() {
    assert_eq!(asked("#live #tempo(>100) "), ["allegro"]);
}

#[test]
fn an_order_ranks_what_it_can() {
    assert_eq!(
        asked("#fastest "),
        ["presto", "allegro", "moderato", "andante", "adagio"]
    );
    assert_eq!(
        asked("#slowest "),
        ["adagio", "andante", "moderato", "allegro", "presto"]
    );
    // The later order stands, as the later of any two that disagree.
    assert_eq!(asked("#fastest #slowest ")[0], "adagio");
    assert_eq!(
        asked("#tempo(<120) #fastest "),
        ["moderato", "andante", "adagio"]
    );
}

#[test]
fn a_half_typed_value_offers_completions_and_commits_nothing() {
    let mut core = core();
    type_in(&mut core, "#tempo(>");
    let cards: Vec<_> = core
        .render()
        .cards
        .iter()
        .map(|card| card.spec.primary.clone())
        .collect();
    assert!(cards.contains(&"#tempo(>100)".to_string()), "{cards:?}");
}

#[test]
fn a_value_set_in_one_go_means_the_same_as_one_typed_out() {
    // Pasting, or a frontend that sets the whole buffer, never offers the bare
    // `#tempo` on the way: the valued form alone has to carry its meaning.
    let mut core = core();
    let presentation = core.set_buffer("#tempo(>100) ");
    let mut shown: Vec<_> = presentation
        .cards
        .iter()
        .map(|card| card.spec.primary.clone())
        .collect();
    shown.sort();
    assert_eq!(shown, ["allegro", "presto"]);
}
