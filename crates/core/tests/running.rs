//! `#running` (§10.1): a session that begins on it lists what is open, most
//! recent first, and nothing that would open another.

use std::fs;

use manifold_adapter_window::WindowAdapter;
use manifold_core::{Core, Intent, IntentOutcome};
use manifold_desktop_entry::Icons;
use manifold_integrator::Integrator;
use manifold_protocols::Window;
use manifold_provider_applications::ApplicationsProvider;
use manifold_vocab::{
    CardKey, InvocationRequest, ItemId, Outcome, RequestKind, SourceRequest, SourceResponse,
    Unavailable,
};

/// A window system with three windows open, newest first.
struct Windows;

impl Integrator for Windows {
    fn serves(&self) -> Vec<RequestKind> {
        vec![RequestKind("window-list".to_string())]
    }

    fn invoke(&self, _: &InvocationRequest) -> Result<Outcome, Unavailable> {
        Err(Unavailable::NotApplicable)
    }

    fn source(&self, _: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        let window = |id: &str, title: &str| Window {
            id: id.to_string(),
            title: title.to_string(),
            application: "firefox".to_string(),
            workspace: "1".to_string(),
        };
        Ok(SourceResponse {
            payload: Box::new(vec![
                window("0x3", "Third"),
                window("0x2", "Second"),
                window("0x1", "First"),
            ]),
        })
    }
}

fn core(name: &str) -> Core {
    let dir = std::env::temp_dir().join(format!("manifold-running-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("Firefox.desktop"),
        "[Desktop Entry]\nType=Application\nName=Firefox\nExec=firefox\n",
    )
    .unwrap();
    let provider = ApplicationsProvider::new(vec![dir], Icons::new(Vec::new(), None, Vec::new()));
    Core::new(
        vec![Box::new(provider)],
        vec![Box::new(WindowAdapter)],
        vec![Box::new(Windows)],
    )
    .unwrap()
}

fn primaries(core: &mut Core) -> Vec<String> {
    core.render()
        .cards
        .iter()
        .map(|card| card.spec.primary.clone())
        .collect()
}

#[test]
fn beginning_on_running_commits_it_and_lists_only_the_open_windows_in_order() {
    let mut core = core("begin");
    core.begin("@apps #running");

    let tokens = core.committed_tokens();
    assert_eq!(tokens.len(), 2);
    // The domain, as its card names it, and then the filter.
    assert_eq!(tokens[0].label, "Applications");
    // `@` says where to look and `#` how to narrow it, and a Frontend can
    // tell them apart, so they need not share a colour.
    assert_eq!(tokens[0].kind, manifold_vocab::CommittedTokenKind::Scope);
    assert_eq!(tokens[1].kind, manifold_vocab::CommittedTokenKind::Modifier);
    let token = &tokens[1];
    // A chip reads as its short name, not the typed form.
    assert_eq!(token.label, "running");
    assert_eq!(
        primaries(&mut core),
        ["Third · firefox", "Second · firefox", "First · firefox"]
    );
}

#[test]
fn without_it_the_applications_are_listed_too() {
    let mut core = core("without");
    assert!(
        core.set_buffer("fire")
            .cards
            .iter()
            .any(|card| card.spec.primary == "Firefox")
    );
}

#[test]
fn a_start_expression_nothing_offers_opens_plainly_and_activates_nothing() {
    let mut core = core("stale");
    core.begin("@apps #nonsense");
    // The scope took; the token nothing offers did not.
    assert_eq!(core.committed_tokens().len(), 1);
    assert_eq!(core.entry().buffer(), "");
    // The Cursor can still move; nothing was launched or entered.
    core.handle_intent(Intent::CursorDown);
}

#[test]
fn what_a_session_began_with_is_pinned_so_escape_leaves_and_backspace_keeps_it() {
    let mut core = core("pinned");
    core.begin("@apps #running");
    assert_eq!(core.render().entry.pinned, 2);

    // Backspace with nothing typed would take a typed chip off; not these.
    core.handle_intent(Intent::DeleteBackward);
    assert_eq!(core.committed_tokens().len(), 2);
    assert_eq!(primaries(&mut core).len(), 3);

    // Escape is the way out, in one press.
    assert_eq!(core.handle_intent(Intent::Back), IntentOutcome::Exited);
}

#[test]
fn a_plain_session_has_nothing_pinned_and_escape_still_leaves_at_its_root() {
    let mut core = core("plain");
    assert_eq!(core.render().entry.pinned, 0);
    assert_eq!(core.handle_intent(Intent::Back), IntentOutcome::Exited);
}

#[test]
fn a_typed_modifier_is_not_pinned() {
    let mut core = core("typed");
    let _ = core.set_buffer("#running");
    core.handle_intent(Intent::Complete);
    assert_eq!(core.committed_tokens().len(), 1);
    assert_eq!(core.render().entry.pinned, 0);
    // Typed, so Backspace takes it off and Escape steps back before leaving.
    core.handle_intent(Intent::DeleteBackward);
    assert!(core.committed_tokens().is_empty());
}

#[test]
fn a_session_on_one_provider_says_so_and_a_session_on_many_does_not() {
    let mut one = core("one");
    assert_eq!(one.sole_scope().as_deref(), Some("@apps"));
    one.begin("@apps");
    assert_eq!(one.render().entry.pinned, 1);
    assert_eq!(one.handle_intent(Intent::Back), IntentOutcome::Exited);

    // Two Providers address by `@`; neither is the mode.
    let dir = std::env::temp_dir().join(format!("manifold-running-many-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let apps =
        ApplicationsProvider::new(vec![dir.clone()], Icons::new(Vec::new(), None, Vec::new()));
    let files = manifold_provider_files::FilesProvider::from_dir(&dir).unwrap();
    let many = Core::new(
        vec![Box::new(apps), Box::new(files)],
        Vec::new(),
        vec![Box::new(Windows)],
    )
    .unwrap();
    assert_eq!(many.sole_scope(), None);
}

/// What a session was opened as is its floor on every way back, Left included.
#[test]
fn left_does_not_take_off_what_the_session_was_opened_as() {
    let mut core = core("floor");
    core.begin("@apps #running");

    core.handle_intent(Intent::TextCursorLeft);
    core.handle_intent(Intent::DeleteBackward);

    assert_eq!(core.committed_tokens().len(), 2);
    assert_eq!(primaries(&mut core).len(), 3);
}

/// A Frontend that points and acts says both at once, so a row that went while
/// it was being tapped cannot pass its Intent to the row under the Cursor.
#[test]
fn an_intent_for_a_card_that_has_gone_does_nothing() {
    let mut core = core("on");
    core.begin("@apps #running");
    core.render();
    let gone = CardKey::Item(ItemId::from_str("window:0x9"));
    let outcome = core.handle_intent(Intent::On {
        card: gone,
        then: Box::new(Intent::Activate),
    });
    assert_eq!(outcome, IntentOutcome::Continue);
    assert_eq!(core.last_outcome(), None);

    let shown = core.render().cards[2].key.clone();
    core.handle_intent(Intent::On {
        card: shown.clone(),
        then: Box::new(Intent::ShowActions),
    });
    assert!(primaries(&mut core).contains(&"Focus".to_string()));
}
