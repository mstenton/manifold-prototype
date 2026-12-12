//! §12: a query kept as text and read back. The grammar is the one typed live;
//! what differs is that every complete token is committed (there is no cursor),
//! and that nothing is forgiven: a token that does not resolve, or that only its
//! Provider can interpret, is reported and the search is not made.

use manifold_core::{Core, SavedReason};
use manifold_provider::{Provider, SearchResult, SigilCandidate, SourceAccess};
use manifold_provider_values::ValuesProvider;
use manifold_vocab::{
    AttributeName, AttributeShape, Facet, FacetContract, Meaning, Modifier, ModifierId,
    Registrations, ScopeName, Unit, ValueKind,
};

struct Tracks;

impl Provider for Tracks {
    fn completes(&self) -> Option<&dyn manifold_provider::Completes> {
        Some(self)
    }

    fn registrations(&self) -> Registrations {
        Registrations {
            facets: vec![(Facet("live".to_string()), FacetContract::None)],
            attribute_names: vec![(AttributeName::new("tempo"), AttributeShape::Integer)],
            scope: Some(ScopeName("tracks".to_string())),
            ..Registrations::default()
        }
    }

    fn search(&self, _: &str, _: &[ModifierId], _: &dyn SourceAccess) -> SearchResult {
        SearchResult {
            items: Vec::new(),
            reason: None,
        }
    }
}

impl manifold_provider::Completes for Tracks {
    fn modifier_candidates(&self, partial: &str) -> Vec<SigilCandidate> {
        let named = |name: &str| {
            Modifier::new(
                ModifierId::from_str(&format!("tracks:{name}")),
                &format!("#{name}"),
                "#",
            )
        };
        [
            // Declarative, bare.
            named("live").meaning(Meaning::Facet {
                facet: Facet("live".to_string()),
                present: true,
            }),
            // Declarative, and takes a value.
            named("tempo")
                .meaning(Meaning::Within {
                    attribute: AttributeName::new("tempo"),
                    unit: Unit::new("bpm"),
                })
                .taking(ValueKind::Number),
            // Opaque: only this Provider knows what it asks.
            named("shuffle"),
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

fn problems(text: &str) -> Vec<(String, SavedReason)> {
    core()
        .saved_search(text)
        .expect_err("expected the saved search to be refused")
        .into_iter()
        .map(|problem| (problem.token, problem.reason))
        .collect()
}

#[test]
fn text_with_no_modifier_is_just_the_text() {
    let saved = core().saved_search("quarterly report").unwrap();
    assert_eq!(saved.text, "quarterly report");
    assert!(saved.modifiers.is_empty());
}

#[test]
fn every_complete_modifier_is_committed_with_no_cursor_to_move() {
    // Typed live, the last token is not a Modifier until the cursor leaves it.
    let saved = core().saved_search("night #live drive").unwrap();
    assert_eq!(saved.text, "night drive");
    assert_eq!(saved.modifiers, [ModifierId::from_str("tracks:live")]);

    let ends_on_one = core().saved_search("night #live").unwrap();
    assert_eq!(
        ends_on_one.modifiers.len(),
        1,
        "the last token is committed too"
    );
}

#[test]
fn a_modifier_with_a_value_keeps_the_value() {
    let saved = core().saved_search("#tempo(>100)").unwrap();
    assert_eq!(saved.text, "");
    assert_eq!(saved.modifiers.len(), 1);
    assert_eq!(
        saved.modifiers[0].split_value().unwrap().0,
        ModifierId::from_str("tracks:tempo")
    );
}

#[test]
fn a_modifier_nothing_offers_is_a_problem_not_text() {
    assert_eq!(
        problems("night #nothing"),
        [("#nothing".to_string(), SavedReason::Unknown)]
    );
}

#[test]
fn a_modifier_still_waiting_for_its_value_says_so() {
    assert_eq!(
        problems("#tempo"),
        [("#tempo".to_string(), SavedReason::NeedsValue)]
    );
}

#[test]
fn an_opaque_modifier_cannot_be_saved() {
    assert_eq!(
        problems("#live #shuffle"),
        [("#shuffle".to_string(), SavedReason::Opaque)]
    );
}

#[test]
fn scopes_and_controls_are_not_queries() {
    assert_eq!(
        problems("@tracks :quit"),
        [
            ("@tracks".to_string(), SavedReason::Scope),
            (":quit".to_string(), SavedReason::Control)
        ]
    );
}

#[test]
fn every_problem_is_reported_not_only_the_first() {
    assert_eq!(problems("#nothing #shuffle #live").len(), 2);
}

#[test]
fn a_bare_sigil_is_text_as_it_is_when_typed() {
    let saved = core().saved_search("# 1").unwrap();
    assert_eq!(saved.text, "# 1");
}

#[test]
fn a_problem_says_why_in_words() {
    let said = core().saved_search("#shuffle").unwrap_err()[0].say();
    assert!(
        said.starts_with("#shuffle:") && said.contains("Provider"),
        "{said}"
    );
}
