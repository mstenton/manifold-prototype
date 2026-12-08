//! §11.3's typed-text row: the entry becomes the argument.

use std::sync::{Arc, Mutex};

use manifold_adapter::Adapter;
use manifold_core::{Core, Intent, IntentOutcome};
use manifold_integrator::Integrator;
use manifold_provider::{Provider, SearchResult, SourceAccess};
use manifold_vocab::{
    Action, ActionId, Argument, ArgumentRequirement, Disposition, Exposure, InvocationRequest,
    Item, ItemId, ModifierId, Outcome, Performer, PresentationHints, RequestKind, SecretPrompt,
    Unavailable,
};

struct Notes;

impl Provider for Notes {
    fn search(&self, _: &str, _: &[ModifierId], _: &dyn SourceAccess) -> SearchResult {
        SearchResult {
            items: vec![Item {
                identity: ItemId::from_str("note"),
                kind: "Note".to_string(),
                facets: Default::default(),
                attributes: Default::default(),
                provenance: "test".to_string(),
                presentation_hints: PresentationHints {
                    primary: "old".to_string(),
                    ..Default::default()
                },
            }],
            reason: None,
        }
    }
}

struct Rename;

impl Adapter for Rename {
    fn actions(&self, _: &[Item]) -> Vec<Action> {
        vec![Action {
            id: ActionId::from_str("rename"),
            label: "Rename".to_string(),
            glyph: "r".to_string(),
            performer: Performer::Integrator,
            disposition: Disposition::DismissOnSuccess,
            exposure: Exposure::ActionLayer,
            premises: Vec::new(),
            unavailable: None,
            argument: Some(ArgumentRequirement::Text {
                initial: "old".to_string(),
            }),
        }]
    }

    fn invoke(
        &self,
        _: &ActionId,
        _: &[Item],
        argument: Option<Argument<'_>>,
    ) -> Vec<InvocationRequest> {
        let Some(Argument::Text(text)) = argument else {
            return Vec::new();
        };
        vec![InvocationRequest {
            kind: RequestKind("rename".to_string()),
            payload: Box::new(text.to_string()),
        }]
    }

    fn default_for_kinds(&self) -> Vec<(String, ActionId)> {
        vec![("Note".to_string(), ActionId::from_str("rename"))]
    }
}

/// Refuses the name `taken`.
struct Renamer(Arc<Mutex<Vec<String>>>);

impl Integrator for Renamer {
    fn serves(&self) -> Vec<RequestKind> {
        vec![RequestKind("rename".to_string())]
    }

    fn invoke(&self, request: &InvocationRequest) -> Result<Outcome, Unavailable> {
        let name = request.payload.downcast_ref::<String>().unwrap();
        if name == "taken" {
            return Err(Unavailable::Failed);
        }
        self.0.lock().unwrap().push(name.clone());
        Ok(Outcome::Succeeded)
    }
}

fn send(core: &mut Core, intent: Intent) -> IntentOutcome {
    let outcome = core.handle_intent(intent);
    core.render();
    outcome
}

fn retype(core: &mut Core, text: &str) {
    while !core.render().entry.tail.is_empty() {
        send(core, Intent::DeleteBackward);
    }
    for character in text.chars() {
        send(core, Intent::Insert(character));
    }
}

#[test]
fn the_entry_starts_with_the_declared_text_and_is_submitted_as_typed() {
    let renamed = Arc::new(Mutex::new(Vec::new()));
    let mut core = Core::new(
        vec![Box::new(Notes)],
        vec![Box::new(Rename)],
        vec![Box::new(Renamer(Arc::clone(&renamed)))],
    )
    .unwrap();
    core.render();
    send(&mut core, Intent::Activate);
    let shown = core.render();
    assert_eq!(shown.entry.tail, "old");
    assert_eq!(shown.entry.ghost, None);

    // Blank fills nothing.
    retype(&mut core, "");
    assert_eq!(send(&mut core, Intent::Activate), IntentOutcome::Continue);

    // A refusal is shown and keeps the Layer, until the text changes.
    retype(&mut core, "taken");
    send(&mut core, Intent::Activate);
    assert_eq!(
        core.render().cards[0].unavailable,
        Some(Unavailable::Failed)
    );

    // Sigils and spaces are part of the value.
    retype(&mut core, "@a #b :c d");
    let shown = core.render();
    assert_eq!(shown.entry.tail, "@a #b :c d");
    assert_eq!(shown.cards[0].unavailable, None);
    assert!(shown.entry.tokens.is_empty());
    send(&mut core, Intent::Complete);
    assert_eq!(send(&mut core, Intent::Activate), IntentOutcome::Exited);
    assert_eq!(*renamed.lock().unwrap(), ["@a #b :c d"]);
}

struct Open;

impl Adapter for Open {
    fn actions(&self, _: &[Item]) -> Vec<Action> {
        vec![Action {
            argument: None,
            ..Rename.actions(&[]).remove(0)
        }]
    }

    fn invoke(
        &self,
        _: &ActionId,
        _: &[Item],
        argument: Option<Argument<'_>>,
    ) -> Vec<InvocationRequest> {
        let secret = match argument {
            Some(Argument::Secret(secret)) => Some(secret.to_string()),
            _ => None,
        };
        vec![InvocationRequest {
            kind: RequestKind("rename".to_string()),
            payload: Box::new(secret),
        }]
    }

    fn default_for_kinds(&self) -> Vec<(String, ActionId)> {
        Rename.default_for_kinds()
    }
}

struct Lock;

impl Integrator for Lock {
    fn serves(&self) -> Vec<RequestKind> {
        vec![RequestKind("rename".to_string())]
    }

    fn invoke(&self, request: &InvocationRequest) -> Result<Outcome, Unavailable> {
        match request.payload.downcast_ref::<Option<String>>().unwrap() {
            None => Ok(Outcome::NeedsSecret(SecretPrompt {
                purpose: "Unlock the notes",
                secret: "Notes passphrase",
            })),
            Some(secret) if secret == "key é" => Ok(Outcome::Succeeded),
            Some(_) => Err(Unavailable::Failed),
        }
    }
}

#[test]
fn a_locked_action_asks_for_a_secret_that_is_never_shown() {
    let mut core = Core::new(
        vec![Box::new(Notes)],
        vec![Box::new(Open)],
        vec![Box::new(Lock)],
    )
    .unwrap();
    core.render();
    assert_eq!(send(&mut core, Intent::Activate), IntentOutcome::Continue);
    let shown = core.render();
    assert!(shown.entry.tail.is_empty());
    assert_eq!(shown.entry.placeholder, Some("Notes passphrase"));
    assert_eq!(shown.panel.unwrap().spec.heading.value, "Unlock the notes");
    assert_eq!(shown.cards[0].spec.primary, "Unlock");

    for character in "nope".chars() {
        send(&mut core, Intent::Insert(character));
    }
    assert_eq!(send(&mut core, Intent::Activate), IntentOutcome::Continue);
    let said = &core.render().panel.unwrap().spec.fields;
    assert_eq!(said.last().unwrap().value.value, "That did not unlock it");

    retype(&mut core, "key é");
    let shown = core.render();
    assert_eq!(shown.entry.tail, "\u{2022}".repeat(5));
    assert_eq!(shown.entry.text_cursor, shown.entry.tail.len());
    assert_eq!(shown.entry.ghost, None);
    assert_eq!(send(&mut core, Intent::Activate), IntentOutcome::Exited);
}
