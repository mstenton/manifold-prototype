//! §12: how typed text becomes committed Entry state.

use manifold_core::{Core, Intent, IntentOutcome};
use manifold_provider::{Provider, SearchResult, SigilCandidate, SourceAccess};
use manifold_vocab::{Modifier, ModifierId, Registrations, ScopeName};

/// A Provider with one scope and the Modifier names it is given.
struct Names(&'static str, &'static [&'static str]);

impl Provider for Names {
    fn registrations(&self) -> Registrations {
        Registrations {
            scope: Some(ScopeName(self.0.to_string())),
            ..Registrations::default()
        }
    }

    fn modifier_candidates(&self, partial: &str) -> Vec<SigilCandidate> {
        self.1
            .iter()
            .filter(|name| name.starts_with(partial))
            .map(|name| {
                SigilCandidate::Modifier(Modifier {
                    id: ModifierId::from_str(&format!("{}:{name}", self.0)),
                    label: format!("#{name}"),
                    glyph: "#".to_string(),
                })
            })
            .collect()
    }

    fn search(&self, _: &str, _: &[ModifierId], _: &dyn SourceAccess) -> SearchResult {
        SearchResult::default()
    }
}

fn core() -> Core {
    let mut core = Core::new(
        vec![
            Box::new(Names("files", &["lua", "luau", "both"])),
            Box::new(Names("music", &["both"])),
        ],
        Vec::new(),
        Vec::new(),
    )
    .unwrap();
    core.set_scope_shortcuts([('/', "files"), ('%', "absent"), ('#', "files")]);
    core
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
    assert_eq!(entry(&mut core), state(&["#lua"], ""));
}

#[test]
fn a_space_commits_a_fully_typed_scope() {
    let mut core = core();
    type_in(&mut core, "@music ");
    assert_eq!(entry(&mut core), state(&["@music"], ""));
}

#[test]
fn search_text_before_the_expression_is_kept() {
    let mut core = core();
    type_in(&mut core, "init #lua ");
    assert_eq!(entry(&mut core), state(&["#lua"], "init "));
}

#[test]
fn incomplete_ambiguous_and_literal_expressions_are_not_committed() {
    for typed in ["#lu ", "#both ", "# lua ", "lua "] {
        let mut core = core();
        type_in(&mut core, typed);
        assert_eq!(entry(&mut core), state(&[], typed), "typed {typed:?}");
    }
}

#[test]
fn backspace_reopens_the_expression_a_space_committed() {
    let mut core = core();
    type_in(&mut core, "#lua ");
    core.handle_intent(Intent::DeleteBackward);
    assert_eq!(entry(&mut core), state(&[], "#lua"));
}

#[test]
fn a_shortcut_enters_its_scope_and_backspace_leaves_it() {
    let mut core = core();
    type_in(&mut core, "/abc");
    assert_eq!(entry(&mut core), state(&["@files"], "abc"));
    for _ in 0..4 {
        core.handle_intent(Intent::DeleteBackward);
        core.render();
    }
    assert_eq!(entry(&mut core), state(&[], ""));
    assert_eq!(core.handle_intent(Intent::Back), IntentOutcome::Exited);
}

#[test]
fn a_shortcut_is_ordinary_text_except_at_the_start_of_the_global_entry() {
    let mut mid_query = core();
    type_in(&mut mid_query, "a/b");
    assert_eq!(entry(&mut mid_query), state(&[], "a/b"));

    let mut inside_scope = core();
    type_in(&mut inside_scope, "//etc");
    assert_eq!(entry(&mut inside_scope), state(&["@files"], "/etc"));
}

#[test]
fn unloaded_scopes_and_core_sigils_are_never_bound() {
    let mut unloaded = core();
    type_in(&mut unloaded, "%");
    assert_eq!(entry(&mut unloaded), state(&[], "%"));

    let mut sigil = core();
    type_in(&mut sigil, "#");
    assert_eq!(entry(&mut sigil), state(&[], "#"));
}
