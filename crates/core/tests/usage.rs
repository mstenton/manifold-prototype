//! §10.6: Core records what was chosen, and the next session is ordered by it.

use std::path::{Path, PathBuf};

use manifold_adapter::Adapter;
use manifold_core::{Core, Intent};
use manifold_integrator::Integrator;
use manifold_provider::{
    Provider, SearchResult, SourceAccess,
    score::{Score, Used},
};
use manifold_vocab::{
    Action, ActionId, Argument, Disposition, Exposure, InvocationRequest, Item, ItemId, ModifierId,
    Outcome, Performer, PresentationHints, Registrations, RequestKind, ScopeName, Unavailable,
};

/// Two equally good matches, in a domain that is or is not recorded.
struct Pair {
    recorded: bool,
}

impl Provider for Pair {
    fn ranks(&self) -> Option<&dyn manifold_provider::Ranks> {
        Some(self)
    }

    fn registrations(&self) -> Registrations {
        Registrations {
            scope: Some(ScopeName("pair".to_string())),
            ..Registrations::default()
        }
    }

    fn search(&self, _: &str, _: &[ModifierId], _: &dyn SourceAccess) -> SearchResult {
        SearchResult {
            items: ["steady", "steam"]
                .map(|name| Item {
                    identity: ItemId::from_str(name),
                    kind: "Thing".to_string(),
                    facets: Default::default(),
                    attributes: Default::default(),
                    provenance: "pair".to_string(),
                    presentation_hints: PresentationHints {
                        glyph: "t".to_string(),
                        primary: name.to_string(),
                        ..PresentationHints::default()
                    },
                })
                .to_vec(),
            reason: None,
        }
    }
}

impl manifold_provider::Ranks for Pair {
    fn usage_key(&self, item: &Item) -> Option<Vec<u8>> {
        self.recorded.then(|| item.identity.recorded().to_vec())
    }
    fn weight(&self, item: &Item, query: &str, used: Used) -> i64 {
        Score::new(query)
            .name(&item.presentation_hints.primary)
            .used(used)
            .total()
    }
}

struct Launch;

impl Adapter for Launch {
    fn actions(&self, _: &[Item]) -> Vec<Action> {
        vec![Action {
            id: ActionId::from_str("launch"),
            label: "Launch".to_string(),
            glyph: "l".to_string(),
            performer: Performer::Integrator,
            disposition: Disposition::DismissOnSuccess,
            exposure: Exposure::ActionLayer,
            premises: Vec::new(),
            unavailable: None,
            argument: None,
        }]
    }

    fn invoke(&self, _: &ActionId, _: &[Item], _: Option<Argument<'_>>) -> Vec<InvocationRequest> {
        vec![InvocationRequest {
            kind: RequestKind("launch".into()),
            payload: Box::new(()),
        }]
    }

    fn default_for_kinds(&self) -> Vec<(String, ActionId)> {
        vec![("Thing".to_string(), ActionId::from_str("launch"))]
    }
}

struct Runs(bool);

impl Integrator for Runs {
    fn serves(&self) -> Vec<RequestKind> {
        vec![RequestKind("launch".into())]
    }

    fn invoke(&self, _: &InvocationRequest) -> Result<Outcome, Unavailable> {
        self.0
            .then_some(Outcome::Succeeded)
            .ok_or(Unavailable::Failed)
    }
}

fn session(record: &Path, recorded: bool, succeeds: bool, typed: &str) -> (Core, Vec<String>) {
    let mut core = Core::new(
        vec![Box::new(Pair { recorded })],
        vec![Box::new(Launch)],
        vec![Box::new(Runs(succeeds))],
    )
    .unwrap();
    core.record_usage_in(record.to_path_buf());
    let shown = core
        .set_buffer(typed)
        .cards
        .iter()
        .map(|card| card.spec.primary.clone())
        .collect();
    (core, shown)
}

/// Types `typed`, moves to the second card and runs it.
fn choose_second(record: &Path, recorded: bool, succeeds: bool, typed: &str) {
    let (mut core, _) = session(record, recorded, succeeds, typed);
    core.handle_intent(Intent::CursorDown);
    core.render();
    core.handle_intent(Intent::Activate);
}

fn record(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("manifold-use-{name}-{}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    path
}

#[test]
fn what_was_chosen_leads_next_time_including_on_the_way_to_typing_it() {
    let path = record("leads");
    assert_eq!(session(&path, true, true, "st").1, ["steady", "steam"]);

    choose_second(&path, true, true, "ste");

    assert_eq!(session(&path, true, true, "st").1, ["steam", "steady"]);
    let line = std::fs::read_to_string(&path).unwrap();
    assert!(line.ends_with("\tpair\tsteam\tste\n"), "{line:?}");
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_failure_is_not_a_choice() {
    let path = record("failed");
    choose_second(&path, true, false, "st");
    assert!(!path.exists());
}

#[test]
fn a_domain_that_opts_out_is_never_written() {
    let path = record("opted-out");
    choose_second(&path, false, true, "st");
    assert!(!path.exists());
}

#[test]
fn an_action_chosen_from_the_menu_counts_for_its_item() {
    let path = record("menu");
    let (mut core, _) = session(&path, true, true, "st");
    core.handle_intent(Intent::CursorDown);
    core.render();
    core.handle_intent(Intent::ShowActions);
    core.render();
    core.handle_intent(Intent::Activate);

    let line = std::fs::read_to_string(&path).unwrap();
    assert!(line.ends_with("\tpair\tsteam\tst\n"), "{line:?}");
    std::fs::remove_file(path).unwrap();
}

/// The daemon keeps a Core, and learns from the choices made since it was
/// built, its own or another's, when the next session begins.
#[test]
fn a_core_that_is_kept_sees_what_has_been_chosen_since() {
    let path = record("kept");
    let (mut kept, before) = session(&path, true, true, "st");
    assert_eq!(before, ["steady", "steam"]);

    choose_second(&path, true, true, "ste");
    kept.reset_session();
    for character in "st".chars() {
        kept.handle_intent(Intent::Insert(character));
    }

    let after: Vec<String> = kept
        .render()
        .cards
        .iter()
        .map(|card| card.spec.primary.clone())
        .collect();
    assert_eq!(after, ["steam", "steady"]);
    std::fs::remove_file(path).unwrap();
}
