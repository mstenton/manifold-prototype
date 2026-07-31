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

use manifold_core::{Core, IntentOutcome};
use manifold_frontend::{Frontend, PresentedCard};
use manifold_vocab::Item;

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

/// Translates one `crossterm` key event into Core's neutral `Key` (§4:
/// the Frontend's one input job), or `None` for a key this Frontend has
/// no representation for at all — a function key, a media key, anything
/// `manifold_core::Key` was deliberately kept minimal enough not to
/// cover. This function decides nothing about what a key *means*; it
/// only names what was pressed, in Core's vocabulary instead of
/// `crossterm`'s, so that `crossterm` itself goes no further than this
/// crate.
fn to_key(code: KeyCode, modifiers: KeyModifiers) -> Option<manifold_core::Key> {
    use manifold_core::{Key, NamedKey};

    let key = match code {
        KeyCode::Down => Key::named(NamedKey::Down),
        KeyCode::Up => Key::named(NamedKey::Up),
        KeyCode::Left => Key::named(NamedKey::Left),
        KeyCode::Right => Key::named(NamedKey::Right),
        KeyCode::Enter => Key::named(NamedKey::Enter),
        KeyCode::Esc => Key::named(NamedKey::Escape),
        KeyCode::Tab => Key::named(NamedKey::Tab),
        KeyCode::Backspace => Key::named(NamedKey::Backspace),
        KeyCode::Char(c) => Key::char(c),
        _ => return None,
    };

    if modifiers.contains(KeyModifiers::CONTROL) {
        Some(key.with_control())
    } else {
        Some(key)
    }
}

/// The current Scope layer's result set, in display order, for whichever
/// text is presently in the Entry (§7). `Core::handle_intent` takes this
/// as a parameter rather than reading it from `Core` itself — `query`
/// does not yet retain its own output between calls (see its doc comment
/// in `manifold-core`) — so this loop is the thing keeping the two calls
/// in step, on Core's behalf, exactly as `manifold-cli` keeps its own
/// single call in step. Full `Item`s, not just identities: `Activate`
/// needs the Subject's actual `Item`s to resolve which Adapters bid
/// (§4.3), not only their names.
fn items_for(core: &Core, query_text: &str) -> Vec<Item> {
    core.find_items(query_text)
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
///
/// Reserves nothing with Core (§9.5): this Frontend has no chord of its
/// own to protect — even Ctrl+Space, the one binding §1.1 leaves to Core
/// to choose (§4.4), is a Core-owned fixed binding now, not something
/// this Frontend decides or defends. `Core::reserve_key` exists for a
/// Frontend that needs an escape hatch of its own; this one does not.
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
    let mut results = items_for(core, &query_text);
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

        let Some(neutral_key) = to_key(key.code, key.modifiers) else {
            continue;
        };

        // This Frontend reserves nothing (see `run`'s doc comment), so
        // `resolve_key` never comes back reserved here — every key
        // either means what Core's table says or means nothing, and an
        // unbound key is silently ignored rather than treated as an
        // error (§9.5).
        let Some(intent) = core.resolve_key(neutral_key) else {
            continue;
        };

        // `Complete` is still inert in Core (task instructions) — a key
        // that visibly does nothing is honest. `Activate` and `Back` are
        // no longer inert: `Activate` may push an action Layer, and
        // `Back` pops — or, at the root, tells this loop to exit, via
        // the returned `IntentOutcome` below, instead of this Frontend
        // deciding for itself that Escape always means "quit" (§9.1
        // is Core's to decide, not a Frontend's).
        if core.handle_intent(intent, &results) == IntentOutcome::Exited {
            break;
        }

        query_text = core.entry().buffer().to_string();
        results = items_for(core, &query_text);
        render(core, frontend, &query_text);
    }

    Ok(())
}
