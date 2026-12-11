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

/// A reader the test feeds from outside, as a slow producer would.
struct Producer(std::sync::mpsc::Receiver<Vec<u8>>, Vec<u8>);

impl io::Read for Producer {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.1.is_empty() {
            match self.0.recv() {
                Ok(more) => self.1 = more,
                Err(_) => return Ok(0),
            }
        }
        let n = out.len().min(self.1.len());
        out[..n].copy_from_slice(&self.1[..n]);
        self.1.drain(..n);
        Ok(n)
    }
}

#[test]
fn a_session_that_starts_empty_shows_lines_as_the_producer_writes_them() {
    use manifold_core::VisibilityReport;
    use manifold_integrator_stdin::StdinIntegrator;

    let (feed, pipe) = std::sync::mpsc::channel();
    let written = Shared::default();
    let chosen = Arc::new(AtomicBool::new(false));
    let providers: Vec<Box<dyn Provider>> = vec![Box::new(StdinProvider::streaming())];
    let adapters: Vec<Box<dyn Adapter>> = vec![Box::new(ChoiceAdapter)];
    let integrators: Vec<Box<dyn Integrator>> = vec![
        Box::new(StdinIntegrator::from_reader(Producer(pipe, Vec::new()))),
        Box::new(StdoutIntegrator::to_writer(written.clone(), chosen)),
    ];
    let mut core = Core::new(providers, adapters, integrators).unwrap();
    let events = core.take_event_receiver().unwrap();

    // The first frame: the producer has written nothing, and the listing is
    // empty, yet it holds the lease that will wake it (§7.1).
    assert!(core.set_buffer("").cards.is_empty());
    core.report_visibility(VisibilityReport::default());

    feed.send(b"first\nsecond\n".to_vec()).unwrap();
    let woken = events
        .recv_timeout(std::time::Duration::from_secs(2))
        .expect("the listing is told that lines arrived");
    assert!(core.handle_event(woken));
    std::thread::sleep(std::time::Duration::from_millis(110));
    let shown: Vec<String> = core
        .render()
        .cards
        .iter()
        .map(|card| card.spec.primary.clone())
        .collect();
    assert_eq!(shown, ["first", "second"]);

    // A line that arrives later joins the end; the Cursor stays where it was.
    core.handle_intent(Intent::CursorDown);
    feed.send(b"third\n".to_vec()).unwrap();
    let woken = events
        .recv_timeout(std::time::Duration::from_secs(2))
        .expect("a later line wakes it again");
    assert!(core.handle_event(woken));
    std::thread::sleep(std::time::Duration::from_millis(110));
    let _ = core.render();
    assert_eq!(core.handle_intent(Intent::Activate), IntentOutcome::Exited);
    assert_eq!(*written.0.lock().unwrap(), b"second\n");
}

#[test]
fn columns_choose_by_what_is_shown_and_answer_the_whole_line() {
    let (mut core, written, _) = session_with(
        StdinProvider::from_reader(&b"101\talpha\tfirst\n102\tbeta\tsecond\n"[..])
            .unwrap()
            .with_columns(vec![2, 3]),
    );
    // Typed against what is shown: the hidden id matches nothing.
    type_text(&mut core, "beta");
    assert_eq!(core.handle_intent(Intent::Activate), IntentOutcome::Exited);
    assert_eq!(*written.0.lock().unwrap(), b"102\tbeta\tsecond\n");
}
