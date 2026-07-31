//! A deliberately disposable Frontend (§4): raw terminal keys in, cards
//! out. No colour, no layout, no scrolling — a real ratatui Frontend is
//! planned separately and this is not it. Its only job is to prove the
//! interaction model in §2/§4 can be driven by a human hand, so it is
//! written to be deleted, not maintained.
//!
//! `crossterm` is the first external dependency in this repository and it
//! stays confined to this crate (`docs/notes/repository-layout.md`): a
//! Frontend implementation may reach for a terminal library, nothing
//! beneath it may.

use std::cell::RefCell;
use std::io::{self, Write};
use std::rc::Rc;

use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::{cursor, execute, terminal};

use manifold_core::Core;
use manifold_frontend::{Frontend, PresentedCard};
use manifold_vocab::Identity;

/// Realises `Frontend::present` by clearing the screen and reprinting
/// everything (task instructions: correct and sufficient at this size, no
/// partial redraw). Holds the Entry's current text behind an `Rc<RefCell<_>>`,
/// the same pattern `RecordingFrontend` uses, because `present` takes
/// `&self` — Core owns the `Box<dyn Frontend>` outright once constructed
/// (§4), so the only way to keep a handle able to feed it the live Entry
/// text is a shared, interior-mutable cell cloned before that hand-off.
#[derive(Debug, Default, Clone)]
pub struct RawFrontend {
    entry_line: Rc<RefCell<String>>,
}

impl RawFrontend {
    pub fn new() -> Self {
        Self::default()
    }

    fn set_entry_line(&self, text: String) {
        *self.entry_line.borrow_mut() = text;
    }
}

impl Frontend for RawFrontend {
    fn present(&self, cards: &[PresentedCard]) {
        let mut stdout = io::stdout();
        // Redraw the whole view on every intent (task instructions) rather
        // than tracking a diff — correct and cheap at this size.
        let _ = execute!(stdout, terminal::Clear(terminal::ClearType::All), cursor::MoveTo(0, 0));

        // Raw mode turns off the terminal's own newline translation
        // (POSIX OPOST/ONLCR), so a bare "\n" would not return the
        // carriage — every line ends "\r\n" explicitly instead.
        let _ = write!(stdout, "{}\r\n", self.entry_line.borrow());

        for card in cards {
            // §10.2's floor, marked with a leading ASCII character per
            // card rather than colour (task instructions: no colour at
            // all here) — cursor and selection are Core-owned facts
            // handed across on `PresentedCard`, never derived by this
            // Frontend (§4).
            let cursor_mark = if card.cursor { '>' } else { ' ' };
            let selected_mark = if card.selected { '*' } else { ' ' };
            let _ = write!(
                stdout,
                "{cursor_mark}{selected_mark} {} {}\r\n",
                card.spec.glyph, card.spec.primary
            );
        }

        let _ = stdout.flush();
    }
}

/// Translates one key event into an `Intent` (§4: the Frontend's one
/// input job), or `None` for a key §1.1 does not assign a meaning to.
/// Every mapping here is fixed by §1.1 except `ToggleSelection`, which
/// §4.4 leaves to "any sensible key" — Ctrl+Space, chosen because plain
/// Space is already spoken for (it inserts a space into the Entry) and
/// Ctrl+Space does not collide with any other binding below.
fn translate(code: KeyCode, modifiers: KeyModifiers) -> Option<manifold_core::Intent> {
    use manifold_core::Intent;

    if modifiers.contains(KeyModifiers::CONTROL) && code == KeyCode::Char(' ') {
        return Some(Intent::ToggleSelection);
    }

    match code {
        KeyCode::Down => Some(Intent::CursorDown),
        KeyCode::Up => Some(Intent::CursorUp),
        KeyCode::Left => Some(Intent::TextCursorLeft),
        KeyCode::Right => Some(Intent::TextCursorRight),
        KeyCode::Enter => Some(Intent::Activate),
        KeyCode::Esc => Some(Intent::Back),
        KeyCode::Tab => Some(Intent::Complete),
        KeyCode::Backspace => Some(Intent::DeleteBackward),
        KeyCode::Char(c) => Some(Intent::Insert(c)),
        _ => None,
    }
}

/// The current result set's identities, in display order, for whichever
/// text is presently in the Entry (§7). `Core::handle_intent` takes this
/// as a parameter rather than reading it from `Core` itself — `query`
/// does not yet retain its own output between calls (see its doc comment
/// in `manifold-core`) — so this loop is the thing keeping the two calls
/// in step, on Core's behalf, exactly as `manifold-cli` keeps its own
/// single call in step.
fn identities_for(core: &Core, query_text: &str) -> Vec<Identity> {
    core.find_items(query_text)
        .into_iter()
        .map(|item| item.identity)
        .collect()
}

/// Renders one frame: the live Entry buffer, then the cards `query`
/// produces for it. Setting the Entry line before calling `query` is what
/// makes the printed order "Entry, then cards" — `present` cannot ask
/// Core for the Entry itself (its signature is cards only, and the task
/// leaves it that way), so the frame's other half is threaded in from
/// here instead.
fn render(core: &Core, frontend: &RawFrontend, query_text: &str) {
    frontend.set_entry_line(core.entry().buffer().to_string());
    core.query(query_text);
}

/// Runs the interactive loop until Escape is pressed at the top level, or
/// an I/O error occurs reading events. Enables raw mode on entry and
/// disables it on every exit path — the ordinary return below, and a
/// panic, which is why a panic hook is installed for the duration: a
/// launcher that dies mid-keystroke and leaves the terminal in raw mode
/// (no echo, no line buffering) is unusable until the user knows to run
/// `reset` blind.
///
/// `frontend` must be the same `RawFrontend` boxed into the `Core` this
/// is called with (cloned first, per `RawFrontend`'s own doc comment) —
/// this function does not construct either, so that wiring is the
/// caller's, the same way `manifold-cli`'s `main` wires its own Core.
pub fn run(mut core: Core, frontend: RawFrontend) -> io::Result<()> {
    terminal::enable_raw_mode()?;

    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = terminal::disable_raw_mode();
        previous_hook(info);
    }));

    let result = event_loop(&mut core, &frontend);

    let _ = terminal::disable_raw_mode();
    result
}

fn event_loop(core: &mut Core, frontend: &RawFrontend) -> io::Result<()> {
    let mut query_text = String::new();
    let mut results = identities_for(core, &query_text);
    render(core, frontend, &query_text);

    loop {
        let Event::Key(key) = event::read()? else {
            continue;
        };
        // Terminals that report press/repeat/release (Kitty's protocol)
        // would otherwise send each keystroke through here two or three
        // times; most Linux terminals never emit anything but Press, so
        // this guard is a no-op there and a correctness fix everywhere
        // else.
        if key.kind != KeyEventKind::Press {
            continue;
        }

        let Some(intent) = translate(key.code, key.modifiers) else {
            continue;
        };

        // Sent even though `Activate`, `Back` and `Complete` are
        // currently inert in Core (task instructions) — a key that
        // visibly does nothing is honest; intercepting it here to make
        // it do something would be this Frontend deciding what an
        // intent means, which §4 assigns to Core alone.
        core.handle_intent(intent, &results);

        if key.code == KeyCode::Esc {
            break;
        }

        query_text = core.entry().buffer().to_string();
        results = identities_for(core, &query_text);
        render(core, frontend, &query_text);
    }

    Ok(())
}
