//! Choosing from piped lines end to end (§7.2, §17): Core joins the stdin
//! Provider, the choice Adapter and the stdout Integrator, none of which knows
//! another. The writer stands in for the descriptor a script reads.

use std::{
    io::{self, Write},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use manifold_adapter::Adapter;
use manifold_adapter_choice::ChoiceAdapter;
use manifold_core::{Core, Intent, IntentOutcome};
use manifold_integrator::Integrator;
use manifold_integrator_stdout::StdoutIntegrator;
use manifold_provider::Provider;
use manifold_provider_stdin::{Format, StdinProvider};

#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Vec<u8>>>);

impl Write for Shared {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn session(lines: &str) -> (Core, Shared, Arc<AtomicBool>) {
    session_with(StdinProvider::from_reader(lines.as_bytes()).unwrap())
}

fn session_with(lines: StdinProvider) -> (Core, Shared, Arc<AtomicBool>) {
    let written = Shared::default();
    let chosen = Arc::new(AtomicBool::new(false));
    let providers: Vec<Box<dyn Provider>> = vec![Box::new(lines)];
    let adapters: Vec<Box<dyn Adapter>> = vec![Box::new(ChoiceAdapter)];
    let integrators: Vec<Box<dyn Integrator>> = vec![Box::new(StdoutIntegrator::to_writer(
        written.clone(),
        chosen.clone(),
    ))];
    let mut core = Core::new(providers, adapters, integrators).unwrap();
    core.set_buffer("");
    (core, written, chosen)
}

#[test]
fn enter_answers_with_the_line_under_the_cursor_and_ends_the_session() {
    let (mut core, written, chosen) = session("alpha\nbeta\ngamma\n");
    core.handle_intent(Intent::CursorDown);
    assert_eq!(core.handle_intent(Intent::Activate), IntentOutcome::Exited);
    assert_eq!(*written.0.lock().unwrap(), b"beta\n");
    assert!(chosen.load(Ordering::SeqCst));
}

#[test]
fn a_selection_answers_with_every_member_in_listing_order() {
    let (mut core, written, _) = session("alpha\nbeta\ngamma\n");
    // Chosen last-first, to show that listing order wins over toggle order.
    core.handle_intent(Intent::CursorDown);
    core.handle_intent(Intent::CursorDown);
    core.handle_intent(Intent::ToggleSelection);
    core.handle_intent(Intent::CursorUp);
    core.handle_intent(Intent::CursorUp);
    core.handle_intent(Intent::ToggleSelection);
    assert_eq!(core.handle_intent(Intent::Activate), IntentOutcome::Exited);
    assert_eq!(*written.0.lock().unwrap(), b"alpha\ngamma\n");
}

#[test]
fn leaving_without_choosing_writes_nothing() {
    let (mut core, written, chosen) = session("alpha\nbeta\n");
    assert_eq!(core.handle_intent(Intent::Back), IntentOutcome::Exited);
    assert!(written.0.lock().unwrap().is_empty());
    assert!(!chosen.load(Ordering::SeqCst));
}

#[test]
fn repeated_lines_are_each_offered_and_each_selectable() {
    let (mut core, written, _) = session("x\nx\ny\n");
    let shown: Vec<String> = core
        .set_buffer("")
        .cards
        .iter()
        .map(|card| card.spec.primary.clone())
        .collect();
    assert_eq!(shown, ["x", "x", "y"]);
    // Selecting the second `x` must not select the first.
    core.handle_intent(Intent::CursorDown);
    core.handle_intent(Intent::ToggleSelection);
    core.handle_intent(Intent::CursorDown);
    core.handle_intent(Intent::ToggleSelection);
    assert_eq!(core.handle_intent(Intent::Activate), IntentOutcome::Exited);
    assert_eq!(*written.0.lock().unwrap(), b"x\ny\n");
}

fn type_text(core: &mut Core, text: &str) {
    for character in text.chars() {
        core.handle_intent(Intent::Insert(character));
    }
    // A Frontend renders after every intent; Activate acts on what was shown.
    let _ = core.render();
}

#[test]
fn enter_with_nothing_matching_answers_with_what_was_typed() {
    let (mut core, written, chosen) = session("alpha\nbeta\n");
    type_text(&mut core, "new thing");
    assert_eq!(core.handle_intent(Intent::Activate), IntentOutcome::Exited);
    assert_eq!(*written.0.lock().unwrap(), b"new thing\n");
    assert!(chosen.load(Ordering::SeqCst));
}

#[test]
fn enter_prefers_the_match_and_what_was_typed_is_one_step_further() {
    let (mut core, written, _) = session("alpha\nbeta\n");
    type_text(&mut core, "al");
    core.handle_intent(Intent::CursorDown);
    assert_eq!(core.handle_intent(Intent::Activate), IntentOutcome::Exited);
    assert_eq!(*written.0.lock().unwrap(), b"al\n");

    let (mut core, written, _) = session("alpha\nbeta\n");
    type_text(&mut core, "al");
    core.handle_intent(Intent::Activate);
    assert_eq!(*written.0.lock().unwrap(), b"alpha\n");
}

#[test]
fn a_strict_session_cannot_answer_with_what_was_typed() {
    let (mut core, written, chosen) = session_with(
        StdinProvider::from_reader(&b"alpha\n"[..])
            .unwrap()
            .without_free_text(),
    );
    type_text(&mut core, "zzz");
    core.handle_intent(Intent::Activate);
    assert!(written.0.lock().unwrap().is_empty());
    assert!(!chosen.load(Ordering::SeqCst));
}

#[test]
fn a_prompt_names_the_session_with_a_chip_that_stays() {
    let (mut core, written, _) = session_with(
        StdinProvider::from_reader(&b"alpha\n"[..])
            .unwrap()
            .with_prompt("Run:"),
    );
    core.begin("@stdin");
    let tokens = core.committed_tokens();
    assert_eq!(tokens.len(), 1);
    assert_eq!(tokens[0].label, "Run:");
    // Pinned: the prompt is the mode, so Backspace cannot take it off and
    // Escape leaves without an answer.
    core.handle_intent(Intent::DeleteBackward);
    assert_eq!(core.committed_tokens().len(), 1);
    assert_eq!(core.handle_intent(Intent::Back), IntentOutcome::Exited);
    assert!(written.0.lock().unwrap().is_empty());
}

#[test]
fn a_prompted_session_still_answers_with_the_line_alone() {
    let (mut core, written, _) = session_with(
        StdinProvider::from_reader(&b"alpha\nbeta\n"[..])
            .unwrap()
            .with_prompt("Run:"),
    );
    core.begin("@stdin");
    core.render();
    core.handle_intent(Intent::CursorDown);
    assert_eq!(core.handle_intent(Intent::Activate), IntentOutcome::Exited);
    assert_eq!(*written.0.lock().unwrap(), b"beta\n");
}

#[test]
fn index_format_answers_with_the_position_not_the_text() {
    let (mut core, written, _) = session_with(
        StdinProvider::from_reader(&b"alpha\nbeta\ngamma\n"[..])
            .unwrap()
            .with_format(Format::Index),
    );
    type_text(&mut core, "gam");
    assert_eq!(core.handle_intent(Intent::Activate), IntentOutcome::Exited);
    assert_eq!(*written.0.lock().unwrap(), b"2\n");
}

#[test]
fn index_format_answers_minus_one_for_what_was_typed() {
    let (mut core, written, _) = session_with(
        StdinProvider::from_reader(&b"alpha\n"[..])
            .unwrap()
            .with_format(Format::Index),
    );
    type_text(&mut core, "zzz");
    core.handle_intent(Intent::Activate);
    assert_eq!(*written.0.lock().unwrap(), b"-1\n");
}
