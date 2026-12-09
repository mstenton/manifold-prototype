//! §8.3: an attached session is rooted in the scope that claims the window.

use manifold_core::{Core, Intent, IntentOutcome};
use manifold_integrator::Integrator;
use manifold_provider::{Provider, SearchResult, SourceAccess};
use manifold_vocab::{
    Area, Attachment, InvocationRequest, Item, ItemId, ModifierId, Outcome, PresentationHints,
    Registrations, RequestKind, ScopeName, SourceRequest, SourceResponse, Unavailable,
};

/// A domain with one item, claiming windows of the application it is named for.
struct Domain(&'static str);

impl Provider for Domain {
    fn registrations(&self) -> Registrations {
        Registrations {
            scope: Some(ScopeName(self.0.to_string())),
            ..Registrations::default()
        }
    }

    fn attach(&self, attachment: &Attachment, _: &dyn SourceAccess) -> bool {
        attachment.application == self.0
    }

    fn search(&self, _: &str, _: &[ModifierId], _: &dyn SourceAccess) -> SearchResult {
        SearchResult {
            items: vec![Item {
                identity: ItemId::from_str(self.0),
                kind: "Thing".to_string(),
                facets: Default::default(),
                attributes: Default::default(),
                provenance: self.0.to_string(),
                presentation_hints: PresentationHints {
                    glyph: "t".to_string(),
                    primary: self.0.to_string(),
                    ..PresentationHints::default()
                },
            }],
            reason: None,
        }
    }
}

/// A window manager focused on a window of this application.
struct Focused(&'static str);

impl Integrator for Focused {
    fn serves(&self) -> Vec<RequestKind> {
        vec![RequestKind("attachment".into())]
    }

    fn source(&self, _: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        let window = Attachment {
            window: "1".to_string(),
            application: self.0.to_string(),
            area: Area {
                x: 0,
                y: 0,
                width: 800,
                height: 600,
            },
            output: (800, 600),
        };
        Ok(SourceResponse {
            payload: Box::new(Some(window)),
        })
    }

    fn invoke(&self, _: &InvocationRequest) -> Result<Outcome, Unavailable> {
        Err(Unavailable::NotApplicable)
    }
}

fn attached(application: &'static str) -> Core {
    let mut core = Core::new(
        vec![Box::new(Domain("web")), Box::new(Domain("files"))],
        Vec::new(),
        vec![Box::new(Focused(application))],
    )
    .unwrap();
    core.attach();
    core
}

fn shown(core: &mut Core) -> Vec<String> {
    core.render()
        .cards
        .iter()
        .map(|card| card.spec.primary.clone())
        .collect()
}

#[test]
fn a_claimed_window_roots_the_session_in_that_scope() {
    let mut core = attached("web");
    assert_eq!(shown(&mut core), ["web"]);
    assert_eq!(core.handle_intent(Intent::Back), IntentOutcome::Exited);
}

#[test]
fn an_address_reaches_past_the_attached_scope() {
    let mut core = attached("web");
    for character in "@files ".chars() {
        core.handle_intent(Intent::Insert(character));
        core.render();
    }
    assert_eq!(shown(&mut core), ["files"]);
}

#[test]
fn an_unclaimed_window_leaves_the_session_global() {
    let mut core = attached("terminal");
    assert!(core.attachment().is_some());
    assert!(shown(&mut core).is_empty());
}
