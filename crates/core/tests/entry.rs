//! §12: how typed text becomes committed Entry state.

use manifold_core::{Core, Intent};
use manifold_provider::{Provider, SearchResult, SigilCandidate, SourceAccess};
use manifold_vocab::{
    Item, ItemId, Modifier, ModifierId, PresentationHints, Registrations, ScopeName,
};

/// A Provider with one scope and the Modifier names it is given.
struct Names(&'static str, &'static [&'static str]);

impl Provider for Names {
    fn completes(&self) -> Option<&dyn manifold_provider::Completes> {
        Some(self)
    }

    fn registrations(&self) -> Registrations {
        Registrations {
            scope: Some(ScopeName(self.0.to_string())),
            ..Registrations::default()
        }
    }

    fn search(&self, _: &str, _: &[ModifierId], _: &dyn SourceAccess) -> SearchResult {
        SearchResult::default()
    }
}

impl manifold_provider::Completes for Names {
    fn modifier_candidates(&self, partial: &str) -> Vec<SigilCandidate> {
        self.1
            .iter()
            .filter(|name| name.starts_with(partial))
            .map(|name| {
                SigilCandidate::Modifier(Modifier::new(
                    ModifierId::from_str(&format!("{}:{name}", self.0)),
                    &format!("#{name}"),
                    "#",
                ))
            })
            .collect()
    }
}

fn core() -> Core {
    Core::new(
        vec![
            Box::new(Names("files", &["lua", "luau", "both"])),
            Box::new(Names("music", &["both"])),
        ],
        Vec::new(),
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

/// Committed token labels and the editable tail.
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

fn state(tokens: &[&str], tail: &str) -> (Vec<String>, String) {
    (
        tokens.iter().map(|token| token.to_string()).collect(),
        tail.to_string(),
    )
}

#[test]
fn a_space_commits_a_fully_typed_modifier() {
    let mut core = core();
    type_in(&mut core, "#lua ");
    assert_eq!(entry(&mut core), state(&["lua"], ""));
}

#[test]
fn a_space_commits_a_fully_typed_scope() {
    let mut core = core();
    type_in(&mut core, "@music ");
    assert_eq!(entry(&mut core), state(&["music"], ""));
}

#[test]
fn search_text_before_the_expression_is_kept() {
    let mut core = core();
    type_in(&mut core, "init #lua ");
    assert_eq!(entry(&mut core), state(&["lua"], "init "));
}

#[test]
fn incomplete_ambiguous_and_literal_expressions_are_not_committed() {
    for typed in ["#lu ", "# lua ", "lua "] {
        let mut core = core();
        type_in(&mut core, typed);
        assert_eq!(entry(&mut core), state(&[], typed), "typed {typed:?}");
    }
}

/// §10.1: a name two Providers both offer is one request, so it commits, once.
/// This replaced a rule that left it a candidate for ever, which made
/// `#running` impossible to type out when apps and games both offer it.
#[test]
fn a_name_two_providers_offer_commits_as_one_request() {
    let mut core = core();
    type_in(&mut core, "#both ");
    assert_eq!(entry(&mut core), state(&["both"], ""));
}

#[test]
fn backspace_reopens_the_expression_a_space_committed() {
    let mut core = core();
    type_in(&mut core, "#lua ");
    core.handle_intent(Intent::DeleteBackward);
    assert_eq!(entry(&mut core), state(&[], "#lua"));
}

/// A Provider that must be addressed, holding one item.
struct Private;

impl Provider for Private {
    fn registrations(&self) -> Registrations {
        Registrations {
            scope: Some(ScopeName("private".to_string())),
            addressed_only: true,
            ..Registrations::default()
        }
    }

    fn search(&self, _: &str, _: &[ModifierId], _: &dyn SourceAccess) -> SearchResult {
        SearchResult {
            items: vec![Item {
                identity: ItemId::from_str("secret"),
                kind: "Secret".to_string(),
                facets: Default::default(),
                attributes: Default::default(),
                provenance: "private".to_string(),
                presentation_hints: PresentationHints {
                    primary: "secret".to_string(),
                    ..Default::default()
                },
            }],
            reason: None,
        }
    }
}

fn shown(core: &mut Core) -> usize {
    core.render()
        .cards
        .iter()
        .filter(|card| card.spec.primary == "secret")
        .count()
}

#[test]
fn a_domain_that_must_be_addressed_stays_out_of_the_global_scope() {
    let mut core = Core::new(
        vec![Box::new(Private), Box::new(Names("files", &[]))],
        Vec::new(),
        Vec::new(),
    )
    .unwrap();

    type_in(&mut core, "secret");
    assert_eq!(shown(&mut core), 0);

    for _ in 0.."secret".len() {
        core.handle_intent(Intent::DeleteBackward);
    }
    type_in(&mut core, "@private ");
    assert_eq!(shown(&mut core), 1);
}

#[test]
fn alone_in_a_session_it_is_already_addressed() {
    let mut core = Core::new(vec![Box::new(Private)], Vec::new(), Vec::new()).unwrap();
    assert_eq!(shown(&mut core), 1);
}

fn highlighted(core: &mut Core) -> String {
    core.render()
        .cards
        .iter()
        .find(|card| card.cursor)
        .map(|card| card.spec.primary.clone())
        .unwrap_or_default()
}

#[test]
fn arrows_move_through_suggested_modifiers_and_tab_takes_the_highlighted_one() {
    let mut core = core();
    type_in(&mut core, "#lu");
    assert_eq!(highlighted(&mut core), "#lua");

    core.handle_intent(Intent::CursorDown);
    assert_eq!(highlighted(&mut core), "#luau");
    core.handle_intent(Intent::CursorUp);
    assert_eq!(highlighted(&mut core), "#lua");

    core.handle_intent(Intent::CursorDown);
    core.render();
    core.handle_intent(Intent::Complete);
    assert_eq!(entry(&mut core), state(&["luau"], ""));
}

#[test]
fn arrows_move_through_suggested_scopes_and_enter_takes_the_highlighted_one() {
    let mut core = core();
    type_in(&mut core, "@");
    assert_eq!(highlighted(&mut core), "@files");

    core.handle_intent(Intent::CursorDown);
    assert_eq!(highlighted(&mut core), "@music");
    core.handle_intent(Intent::Activate);
    assert_eq!(entry(&mut core), state(&["music"], ""));
}

#[test]
fn a_bang_expands_to_its_scope_when_a_space_closes_it() {
    let mut core = core();
    core.add_bang("m", "music");
    type_in(&mut core, "!m ");
    assert_eq!(entry(&mut core), state(&["music"], ""));
}

#[test]
fn a_name_the_user_did_not_define_stays_text() {
    for typed in ["!w ", "!mus ", "! m "] {
        let mut core = core();
        core.add_bang("music", "music");
        type_in(&mut core, typed);
        assert_eq!(entry(&mut core), state(&[], typed), "typed {typed:?}");
    }
}

/// What is shown, and which card the Cursor is on.
fn cards(core: &mut Core) -> Vec<(String, bool)> {
    core.render()
        .cards
        .iter()
        .map(|card| (card.spec.primary.clone(), card.cursor))
        .collect()
}

#[test]
fn a_global_search_ends_with_an_offer_that_carries_the_text_into_a_scope() {
    let mut core = core();
    core.add_fallback("music", "Search music", "?");
    type_in(&mut core, "abc");
    assert_eq!(
        cards(&mut core),
        [("Search music for abc".to_string(), true)]
    );

    core.handle_intent(Intent::Activate);
    assert_eq!(entry(&mut core), state(&["music"], "abc"));
    assert!(cards(&mut core).is_empty(), "no offer inside a scope");
}

#[test]
fn there_is_no_offer_without_text() {
    let mut core = core();
    core.add_fallback("music", "Search music", "?");
    assert!(cards(&mut core).is_empty());
}
