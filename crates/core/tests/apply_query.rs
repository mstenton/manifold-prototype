//! §12: an Item that carries query text can be applied to the Entry. The
//! Modifiers in it are committed as if typed and completed, and the rest is left
//! as text the user can edit. The Provider and the Adapter here are stand-ins:
//! Core knows neither, only the effect and the attribute it names.

use manifold_adapter::Adapter;
use manifold_core::{Core, Intent};
use manifold_provider::{Provider, SearchResult, SigilCandidate, SourceAccess};
use manifold_vocab::{
    Action, ActionId, Attribute, AttributeName, AttributeShape, CoreEffect, Disposition, Exposure,
    Facet, FacetContract, Item, ItemId, Meaning, Modifier, ModifierId, Performer,
    PresentationHints, QUERY_ATTRIBUTE, QUERY_FACET, Registrations, ScopeName,
};

/// Offers the Modifiers `#live` (declarative) and `#shuffle` (opaque), and one
/// saved search per query it was given.
struct Library(&'static [(&'static str, &'static str)]);

impl Provider for Library {
    fn completes(&self) -> Option<&dyn manifold_provider::Completes> {
        Some(self)
    }

    fn registrations(&self) -> Registrations {
        Registrations {
            facets: vec![
                (Facet("live".into()), FacetContract::None),
                (
                    Facet(QUERY_FACET.into()),
                    FacetContract::RequiresAttribute {
                        name: AttributeName::new(QUERY_ATTRIBUTE),
                        shape: AttributeShape::Text,
                    },
                ),
            ],
            attribute_names: vec![(AttributeName::new(QUERY_ATTRIBUTE), AttributeShape::Text)],
            scope: Some(ScopeName("library".into())),
            ..Registrations::default()
        }
    }

    fn search(&self, _: &str, _: &[ModifierId], _: &dyn SourceAccess) -> SearchResult {
        SearchResult {
            items: self
                .0
                .iter()
                .map(|(name, query)| Item {
                    identity: ItemId::from_str(name),
                    kind: "Search".into(),
                    facets: [Facet(QUERY_FACET.into()), Facet("live".into())].into(),
                    attributes: [(
                        AttributeName::new(QUERY_ATTRIBUTE),
                        Attribute::Text((*query).into()),
                    )]
                    .into(),
                    provenance: "library".into(),
                    presentation_hints: PresentationHints {
                        primary: (*name).into(),
                        ..Default::default()
                    },
                })
                .collect(),
            reason: None,
        }
    }
}

impl manifold_provider::Completes for Library {
    fn modifier_candidates(&self, partial: &str) -> Vec<SigilCandidate> {
        let named = |name: &str| {
            Modifier::new(
                ModifierId::from_str(&format!("library:{name}")),
                &format!("#{name}"),
                "#",
            )
        };
        [
            named("live").meaning(Meaning::Facet {
                facet: Facet("live".into()),
                present: true,
            }),
            named("shuffle"),
        ]
        .into_iter()
        .filter(|modifier| modifier.label[1..].starts_with(partial))
        .map(SigilCandidate::Modifier)
        .collect()
    }
}

/// What a `query` shape affords, and what it does by default.
struct Queries;

impl Adapter for Queries {
    fn actions(&self, subject: &[Item]) -> Vec<Action> {
        let facet = Facet(QUERY_FACET.into());
        if subject.is_empty() || !subject.iter().all(|item| item.facets.contains(&facet)) {
            return Vec::new();
        }
        vec![Action {
            id: ActionId::from_str("run"),
            label: "Run".into(),
            glyph: "#".into(),
            performer: Performer::Core(CoreEffect::ApplyQuery),
            disposition: Disposition::Stay,
            exposure: Exposure::ActionLayer,
            premises: Vec::new(),
            unavailable: None,
            argument: None,
        }]
    }

    fn default_for_kinds(&self) -> Vec<(String, ActionId)> {
        vec![("Search".into(), ActionId::from_str("run"))]
    }
}

fn core(searches: &'static [(&'static str, &'static str)]) -> Core {
    Core::new(
        vec![Box::new(Library(searches))],
        vec![Box::new(Queries)],
        Vec::new(),
    )
    .unwrap()
}

fn type_in(core: &mut Core, text: &str) {
    for character in text.chars() {
        core.handle_intent(Intent::Insert(character));
        core.render();
    }
}

fn entry(core: &mut Core) -> (Vec<String>, String) {
    let presentation = core.render();
    (
        presentation
            .entry
            .tokens
            .iter()
            .map(|token| token.label.clone())
            .collect(),
        presentation.entry.tail.to_string(),
    )
}

#[test]
fn applying_a_search_commits_its_modifiers_and_leaves_its_words_to_edit() {
    let mut core = core(&[("night mode", "night #live drive")]);
    core.render();
    core.handle_intent(Intent::Activate);
    let (tokens, tail) = entry(&mut core);
    assert_eq!(tokens, ["live"]);
    assert_eq!(tail, "night drive");
}

#[test]
fn what_was_typed_before_is_replaced_not_added_to() {
    let mut core = core(&[("night mode", "#live")]);
    type_in(&mut core, "#live leftover");
    core.render();
    // The saved search is the only card, so the Cursor is on it.
    core.handle_intent(Intent::Activate);
    let (tokens, tail) = entry(&mut core);
    assert_eq!(tokens, ["live"], "one chip, not two");
    assert_eq!(tail, "");
}

#[test]
fn a_search_that_does_not_resolve_changes_nothing_and_says_it_could_not() {
    let mut core = core(&[("shuffled", "#shuffle")]);
    type_in(&mut core, "keep");
    core.render();
    core.handle_intent(Intent::Activate);
    let (tokens, tail) = entry(&mut core);
    assert!(tokens.is_empty(), "nothing committed: {tokens:?}");
    assert_eq!(tail, "keep", "what was typed is still there");
    assert!(matches!(core.last_outcome(), Some(Err(_))));
}
