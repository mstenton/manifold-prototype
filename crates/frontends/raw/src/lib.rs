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

use std::io::{self, Write};

use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::{cursor, execute, terminal};

use manifold_core::{Core, IntentOutcome};
use manifold_frontend::{EntryView, Frontend, PresentedCard};

/// Realises `Frontend::present` by clearing the screen and reprinting
/// everything (task instructions: correct and sufficient at this size, no
/// partial redraw). Holds nothing of its own — `entry` and `cards` are
/// Core's render, handed across whole on every call (§4), so there is no
/// state here for this Frontend to keep in step with Core's.
#[derive(Debug, Default, Clone, Copy)]
pub struct RawFrontend;

impl RawFrontend {
    pub fn new() -> Self {
        Self
    }
}

impl Frontend for RawFrontend {
    fn present(&self, entry: EntryView<'_>, cards: &[PresentedCard]) {
        let mut stdout = io::stdout();
        // Redraw the whole view on every intent (task instructions) rather
        // than tracking a diff — correct and cheap at this size.
        let _ = execute!(stdout, terminal::Clear(terminal::ClearType::All), cursor::MoveTo(0, 0));

        // Each committed token renders as a bracketed `[glyph label]`
        // segment, ahead of the editable tail (§12.3, §12.4) — plain
        // ASCII, no styling beyond the brackets themselves (task
        // instructions). The bracket is this Frontend's own choice of
        // separator; Core never constructs one (§10.3).
        let mut line = String::new();
        for token in entry.tokens {
            line.push('[');
            line.push_str(&token.glyph);
            line.push(' ');
            line.push_str(&token.label);
            line.push_str("] ");
        }
        line.push_str(entry.tail);

        // Raw mode turns off the terminal's own newline translation
        // (POSIX OPOST/ONLCR), so a bare "\n" would not return the
        // carriage — every line ends "\r\n" explicitly instead.
        let _ = write!(stdout, "{line}\r\n");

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

/// Runs the interactive loop until Escape is pressed at the top level, or
/// an I/O error occurs reading events. Enables raw mode on entry and
/// disables it on every exit path — the ordinary return below, and a
/// panic, which is why a panic hook is installed for the duration: a
/// launcher that dies mid-keystroke and leaves the terminal in raw mode
/// (no echo, no line buffering) is unusable until the user knows to run
/// `reset` blind.
///
/// Reserves nothing with Core (§9.5): this Frontend has no chord of its
/// own to protect — even Ctrl+Space, the one binding §1.1 leaves to Core
/// to choose (§4.4), is a Core-owned fixed binding now, not something
/// this Frontend decides or defends. `Core::reserve_key` exists for a
/// Frontend that needs an escape hatch of its own; this one does not.
pub fn run(mut core: Core) -> io::Result<()> {
    terminal::enable_raw_mode()?;

    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = terminal::disable_raw_mode();
        previous_hook(info);
    }));

    let result = event_loop(&mut core);

    let _ = terminal::disable_raw_mode();
    result
}

fn event_loop(core: &mut Core) -> io::Result<()> {
    // The first frame: nothing has searched yet, so this is Core's own
    // query lifecycle (§7) run once for the empty buffer it starts with —
    // this loop never decides when a search happens, only when to ask for
    // the render that results from one.
    core.render();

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
        // is Core's to decide, not a Frontend's). Either way Core has
        // already rendered by the time this returns (§9.1: "send intents,
        // receive renders") — this loop has nothing left to trigger.
        if core.handle_intent(intent) == IntentOutcome::Exited {
            break;
        }
    }

    Ok(())
}
