//! A Core that outlives one session (the daemon's) must start the next one as
//! a new Core would: nothing the last user typed, chose or pinned may show.

use manifold_core::{Core, Intent};
use manifold_provider::{Provider, SearchResult, SigilCandidate, SourceAccess};
use manifold_vocab::{
    Facet, FacetContract, Item, ItemId, Meaning, Modifier, ModifierId, PresentationHints,
    Registrations, ScopeName,
};

struct Letters;

impl Provider for Letters {
    fn completes(&self) -> Option<&dyn manifold_provider::Completes> {
        Some(self)
    }

    fn registrations(&self) -> Registrations {
        Registrations {
            facets: vec![(Facet("vowel".into()), FacetContract::None)],
            scope: Some(ScopeName("letters".into())),
            ..Registrations::default()
        }
    }

    fn search(&self, query: &str, _: &[ModifierId], _: &dyn SourceAccess) -> SearchResult {
        SearchResult {
            items: ["alpha", "beta", "epsilon", "gamma"]
                .into_iter()
                .filter(|name| name.contains(query))
                .map(|name| Item {
                    identity: ItemId::from_str(name),
                    kind: "Letter".into(),
                    facets: name
                        .starts_with(['a', 'e'])
                        .then(|| Facet("vowel".into()))
                        .into_iter()
                        .collect(),
                    attributes: Default::default(),
                    provenance: "letters".into(),
                    presentation_hints: PresentationHints {
                        primary: name.into(),
                        ..Default::default()
                    },
                })
                .collect(),
            reason: None,
        }
    }
}

impl manifold_provider::Completes for Letters {
    fn modifier_candidates(&self, partial: &str) -> Vec<SigilCandidate> {
        let vowel = Modifier::new(ModifierId::from_str("letters:vowel"), "#vowel", "#").meaning(
            Meaning::Facet {
                facet: Facet("vowel".into()),
                present: true,
            },
        );
        "vowel"
            .starts_with(partial)
            .then_some(SigilCandidate::Modifier(vowel))
            .into_iter()
            .collect()
    }
}

fn core() -> Core {
    Core::new(vec![Box::new(Letters)], Vec::new(), Vec::new()).unwrap()
}

/// What a person would see: the chips, the text, the cards and where the Cursor is.
fn seen(core: &mut Core) -> (Vec<String>, usize, String, Vec<String>, Option<String>) {
    let presentation = core.render();
    let entry = presentation.entry;
    let tokens = entry
        .tokens
        .iter()
        .map(|token| token.label.clone())
        .collect();
    let (pinned, tail) = (entry.pinned, entry.tail.to_string());
    let cards = presentation
        .cards
        .iter()
        .map(|card| card.spec.primary.clone())
        .collect();
    let cursor = core.cursor().current().map(|key| format!("{key:?}"));
    (tokens, pinned, tail, cards, cursor)
}

fn type_in(core: &mut Core, text: &str) {
    for character in text.chars() {
        core.handle_intent(Intent::Insert(character));
        core.render();
    }
}

#[test]
fn a_used_core_resets_to_what_a_new_one_shows() {
    let mut used = core();
    type_in(&mut used, "#vowel ");
    type_in(&mut used, "ph");
    used.handle_intent(Intent::CursorDown);
    used.render();
    assert_ne!(
        seen(&mut used),
        seen(&mut core()),
        "the session changed something"
    );

    used.reset_session();
    assert_eq!(seen(&mut used), seen(&mut core()));
}

#[test]
fn a_pinned_mode_does_not_outlive_its_session() {
    let mut used = core();
    used.begin("@letters");
    assert_eq!(seen(&mut used).1, 1, "pinned while it lasted");

    used.reset_session();
    let (tokens, pinned, ..) = seen(&mut used);
    assert!(tokens.is_empty(), "{tokens:?}");
    assert_eq!(pinned, 0);
}

#[test]
fn a_reset_core_can_begin_again() {
    let mut used = core();
    used.begin("@letters");
    used.reset_session();
    used.begin("#vowel");
    let (tokens, pinned, _, cards, _) = seen(&mut used);
    assert_eq!((tokens.len(), pinned), (1, 1));
    assert_eq!(cards, ["alpha", "epsilon"]);
}

#[test]
fn resetting_a_new_core_changes_nothing() {
    let mut fresh = core();
    let before = seen(&mut fresh);
    fresh.reset_session();
    assert_eq!(seen(&mut fresh), before);
}
