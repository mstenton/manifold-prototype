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

use std::{
    fs::{File, OpenOptions},
    io::{self, IsTerminal, Write},
    sync::mpsc,
    thread,
    time::Instant,
};

use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::style::{Attribute, SetAttribute};
use crossterm::{cursor, execute, terminal};

use manifold_core::{Core, IntentOutcome, VisibilityReport};
use manifold_frontend::{
    EntryView, Frontend, PresentedCard, PresentedHint, PresentedPanel, PresentedSection,
};
use manifold_vocab::IntegratorEvent;

/// Where the interface is drawn. Standard output is what a script reads, so
/// when it is a pipe (`choice=$(… | manifold-raw)`, §7.2) the interface goes to
/// the controlling terminal instead; drawing on the pipe would put escape
/// codes in the caller's variable. Keys already come from the terminal either
/// way, because crossterm reads `/dev/tty` when stdin is not one.
enum Screen {
    Stdout(io::Stdout),
    Tty(File),
}

impl Screen {
    fn open() -> Self {
        Self::choose(
            io::stdout().is_terminal(),
            OpenOptions::new().write(true).open("/dev/tty"),
        )
    }

    /// The terminal when stdout is not one and a terminal can be opened;
    /// otherwise stdout, since drawing somewhere beats not drawing.
    fn choose(stdout_is_terminal: bool, tty: io::Result<File>) -> Self {
        match tty {
            Ok(tty) if !stdout_is_terminal => Self::Tty(tty),
            _ => Self::Stdout(io::stdout()),
        }
    }
}

impl Write for Screen {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match self {
            Self::Stdout(out) => out.write(bytes),
            Self::Tty(tty) => tty.write(bytes),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Stdout(out) => out.flush(),
            Self::Tty(tty) => tty.flush(),
        }
    }
}

/// Realises `Frontend::present` by clearing the screen and reprinting
/// everything (task instructions: correct and sufficient at this size, no
/// partial redraw). Holds nothing of its own but where to draw — `entry` and
/// `cards` are Core's render, handed across whole on every call (§4), so there
/// is no state here for this Frontend to keep in step with Core's.
pub struct RawFrontend {
    screen: Screen,
}

impl RawFrontend {
    pub fn new() -> Self {
        Self {
            screen: Screen::open(),
        }
    }
}

impl Default for RawFrontend {
    fn default() -> Self {
        Self::new()
    }
}

/// The committed tokens as text, ahead of the tail. What the session began
/// with is the mode it is in, not something typed, so it is set apart in
/// round brackets: `(glyph label)` against `[glyph label]`.
/// How many characters of a chip's label the raw frontend shows.
const MAX_CHIP_LABEL: usize = 24;

fn token_prefix(tokens: &[manifold_vocab::CommittedToken], pinned: usize) -> String {
    let mut prefix = String::new();
    for (index, token) in tokens.iter().enumerate() {
        let (open, close) = if index < pinned {
            ('(', ')')
        } else {
            ('[', ']')
        };
        prefix.push(open);
        prefix.push_str(&token.glyph);
        prefix.push(' ');
        // A chip is a few words, not a title: cut a long label so it cannot
        // crowd out what is being typed.
        match token.label.char_indices().nth(MAX_CHIP_LABEL) {
            Some((cut, _)) => {
                prefix.push_str(token.label[..cut].trim_end());
                prefix.push('\u{2026}');
            }
            None => prefix.push_str(&token.label),
        }
        prefix.push(close);
        prefix.push(' ');
    }
    prefix
}

impl Frontend for RawFrontend {
    fn present(
        &mut self,
        entry: EntryView<'_>,
        panel: Option<&PresentedPanel>,
        cards: &[PresentedCard],
        sections: &[PresentedSection],
        hints: &[PresentedHint],
    ) {
        let stdout = &mut self.screen;
        // Redraw the whole view on every intent (task instructions) rather
        // than tracking a diff — correct and cheap at this size.
        let _ = execute!(
            stdout,
            terminal::Clear(terminal::ClearType::All),
            cursor::MoveTo(0, 0)
        );

        // Each committed token renders as a bracketed `[glyph label]`
        // segment, ahead of the editable tail (§12.3, §12.4) — plain
        // ASCII, no styling beyond the brackets themselves (task
        // instructions). The bracket is this Frontend's own choice of
        // separator; Core never constructs one (§10.3).
        let prefix = token_prefix(entry.tokens, entry.pinned);

        // The real terminal cursor tracks the text cursor (§1.1, §12.3):
        // its column is the token prefix's own width plus however far
        // into the tail the text cursor sits — both counted in
        // characters, not bytes, since `entry.text_cursor` is a byte
        // offset (`Entry::text_cursor`'s own doc comment) and a
        // multi-byte character ahead of it would otherwise overcount the
        // column this Frontend asks the terminal to move to.
        let cursor_column =
            prefix.chars().count() + entry.tail[..entry.text_cursor].chars().count();

        let _ = write!(stdout, "{prefix}{}", entry.tail);

        // Ghost text (§12.2): dim, immediately after the typed text with
        // no separating space — the zsh-autosuggestion convention (task
        // instructions). It is not something the user typed, so it must
        // never move where the real cursor ends up — `cursor_column`
        // above is computed from `entry.tail` alone, before this is
        // drawn, and the explicit `cursor::MoveTo` below puts the
        // terminal cursor back there regardless of how much ghost text
        // was just printed after it.
        if let Some(ghost) = entry.ghost {
            let _ = execute!(stdout, SetAttribute(Attribute::Dim));
            let _ = write!(stdout, "{ghost}");
            let _ = execute!(stdout, SetAttribute(Attribute::Reset));
        }

        // What the search is still waiting for, dim and after a gap, so it
        // reads as the terminal's own note and not as something typed (§7.1).
        // The cursor is put back to the text below, so this never moves it.
        if let Some(busy) = entry.busy {
            let _ = execute!(stdout, SetAttribute(Attribute::Dim));
            let _ = write!(stdout, "   {busy}");
            let _ = execute!(stdout, SetAttribute(Attribute::Reset));
        }

        // Raw mode turns off the terminal's own newline translation
        // (POSIX OPOST/ONLCR), so a bare "\n" would not return the
        // carriage — every line ends "\r\n" explicitly instead.
        let _ = write!(stdout, "\r\n");

        for row in panel_rows(panel) {
            let _ = write!(stdout, "{row}\r\n");
        }
        for row in section_rows(cards, sections) {
            let _ = write!(stdout, "{row}\r\n");
        }
        if !hints.is_empty() {
            let _ = write!(stdout, "{}\r\n", hint_row(hints));
        }

        // The card list left the hardware cursor several lines below the
        // Entry (a plain consequence of writing text to a terminal, raw
        // mode or not) — moved back to the Entry line, at the column
        // computed above, once everything else has been drawn.
        let _ = execute!(stdout, cursor::MoveTo(cursor_column as u16, 0));

        let _ = stdout.flush();
    }
}

/// The hint bar as one line of text (§9.5, §10.4).
fn hint_row(hints: &[PresentedHint]) -> String {
    hints
        .iter()
        .map(|hint| match &hint.unavailable {
            Some(reason) => format!("{} {} ({})", hint.key, hint.label, reason.text()),
            None => format!("{} {}", hint.key, hint.label),
        })
        .collect::<Vec<_>>()
        .join(" | ")
}

fn panel_rows(panel: Option<&PresentedPanel>) -> Vec<String> {
    let Some(panel) = panel else {
        return Vec::new();
    };
    std::iter::once(panel.spec.heading.value.clone())
        .chain(
            panel
                .spec
                .fields
                .iter()
                .map(|field| match field.label.is_empty() {
                    true => field.value.value.clone(),
                    false => format!("{}: {}", field.label, field.value.value),
                }),
        )
        .collect()
}

fn card_rows(cards: &[PresentedCard]) -> Vec<String> {
    let mut rows = Vec::new();
    for card in cards {
        // §10.2's floor, marked with a leading ASCII character per
        // card rather than colour (task instructions: no colour at
        // all here) — cursor and selection are Core-owned facts
        // handed across on `PresentedCard`, never derived by this
        // Frontend (§4).
        let cursor_mark = if card.cursor { '>' } else { ' ' };
        let selected_mark = if card.selected { '*' } else { ' ' };
        let markers = card.spec.markers.join("  ");
        let markers = if markers.is_empty() {
            String::new()
        } else {
            format!(" [{markers}]")
        };
        rows.push(format!(
            "{cursor_mark}{selected_mark} {} {}{}",
            card.spec.glyph, card.spec.primary, markers
        ));
        if let Some(reason) = &card.unavailable {
            rows.push(format!("   unavailable: {}", reason.text()));
        }
        // Indentation is this Frontend's provisional supporting-line style;
        // the Provider has already supplied the complete text (§10.2, §10.3).
        rows.extend(card.spec.supporting.iter().map(|line| format!("   {line}")));
    }
    rows
}

fn section_rows(cards: &[PresentedCard], sections: &[PresentedSection]) -> Vec<String> {
    if sections.is_empty() {
        return card_rows(cards);
    }
    sections
        .iter()
        .flat_map(|section| {
            section
                .heading
                .iter()
                .cloned()
                .chain(
                    section
                        .unavailable
                        .iter()
                        .map(|reason| format!("unavailable: {}", reason.text())),
                )
                .chain(card_rows(&section.cards))
        })
        .collect()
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
    let mut frontend = RawFrontend::new();
    let one_shot = std::env::var_os("MANIFOLD_RAW_ONESHOT").is_some();
    if !one_shot {
        terminal::enable_raw_mode()?;
    }

    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = terminal::disable_raw_mode();
        previous_hook(info);
    }));

    let result = event_loop(&mut core, &mut frontend);

    if !one_shot {
        let _ = terminal::disable_raw_mode();
    }
    result
}

fn event_loop(core: &mut Core, frontend: &mut RawFrontend) -> io::Result<()> {
    // The first frame: nothing has searched yet, so this is Core's own
    // query lifecycle (§7) run once for the empty buffer it starts with —
    // this loop never decides when a search happens, only when to ask for
    // the render that results from one.
    present_and_report(core, frontend);
    // The latency harness needs the same first-frame boundary as Wayland:
    // after raw rendering has flushed, not after process setup alone.
    if std::env::var_os("MANIFOLD_RAW_ONESHOT").is_some() {
        return Ok(());
    }

    enum LoopEvent {
        Key(crossterm::event::KeyEvent),
        IntegratorEvent(IntegratorEvent),
    }
    let (sender, receiver) = mpsc::channel();
    let input_sender = sender.clone();
    thread::spawn(move || {
        loop {
            if let Ok(Event::Key(key)) = event::read()
                && input_sender.send(LoopEvent::Key(key)).is_err()
            {
                break;
            }
        }
    });
    let bind_sender = sender.clone();
    let bind_receiver = core
        .take_event_receiver()
        .expect("Core installs exactly one IntegratorEvent receiver");
    thread::spawn(move || {
        for event in bind_receiver {
            if bind_sender.send(LoopEvent::IntegratorEvent(event)).is_err() {
                break;
            }
        }
    });

    loop {
        let event = match core.next_live_rerun() {
            Some(deadline) => {
                match receiver.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                    Ok(event) => event,
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        if core.run_due_live_reruns() {
                            present_and_report(core, frontend);
                        }
                        continue;
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
            None => match receiver.recv() {
                Ok(event) => event,
                Err(_) => break,
            },
        };
        let LoopEvent::Key(key) = event else {
            let LoopEvent::IntegratorEvent(event) = event else {
                unreachable!();
            };
            if core.handle_event(event) || core.run_due_live_reruns() {
                present_and_report(core, frontend);
            }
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
        if core.handle_intent(intent) == IntentOutcome::Exited {
            break;
        }
        present_and_report(core, frontend);
    }

    Ok(())
}

/// Raw has no viewport: every card it presents is visible, so its honest
/// report contains the entire frame (§9.1).
fn present_and_report(core: &mut Core, frontend: &mut RawFrontend) {
    let presentation = core.render();
    let cards = presentation
        .cards
        .iter()
        .map(|card| card.key.clone())
        .collect();
    frontend.present(
        presentation.entry,
        presentation.panel,
        presentation.cards,
        presentation.sections,
        presentation.hints,
    );
    core.report_visibility(VisibilityReport {
        cards,
        context_panel: false,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some_file() -> io::Result<File> {
        File::open("/dev/null")
    }

    #[test]
    fn a_piped_stdout_draws_on_the_terminal() {
        assert!(matches!(Screen::choose(false, some_file()), Screen::Tty(_)));
    }

    #[test]
    fn a_terminal_stdout_is_drawn_on_directly() {
        assert!(matches!(
            Screen::choose(true, some_file()),
            Screen::Stdout(_)
        ));
    }

    #[test]
    fn with_no_terminal_to_open_stdout_is_still_drawn_on() {
        let none = Err(io::ErrorKind::NotFound.into());
        assert!(matches!(Screen::choose(false, none), Screen::Stdout(_)));
    }
    use manifold_vocab::{CardSpec, PanelField, PanelSpec, PanelValue, PresentedPanel};

    #[test]
    fn heading_alone_is_a_complete_panel_floor() {
        let panel = PresentedPanel {
            spec: PanelSpec {
                heading: PanelValue {
                    value: "Actions for notes.txt".to_string(),
                    binding: None,
                },
                visual: None,
                fields: Vec::new(),
            },
            heading_pending: false,
            bound_unavailable: Default::default(),
        };
        assert_eq!(panel_rows(Some(&panel)), ["Actions for notes.txt"]);
    }

    #[test]
    fn panel_fields_follow_its_heading() {
        let panel = PresentedPanel {
            spec: PanelSpec {
                heading: PanelValue {
                    value: "Counter".to_string(),
                    binding: None,
                },
                visual: None,
                fields: vec![PanelField {
                    label: "Value".to_string(),
                    value: PanelValue {
                        value: "0".to_string(),
                        binding: None,
                    },
                    progress: None,
                }],
            },
            heading_pending: false,
            bound_unavailable: Default::default(),
        };
        assert_eq!(panel_rows(Some(&panel)), ["Counter", "Value: 0"]);
    }

    #[test]
    fn supporting_lines_follow_the_primary_row() {
        let cards = [PresentedCard {
            key: manifold_vocab::CardKey::Item(manifold_vocab::ItemId::from_str("image.png")),
            spec: CardSpec {
                gauges: Default::default(),
                primary_matches: Vec::new(),
                supporting_matches: Vec::new(),
                glyph: "f".to_string(),
                primary: "image.png".to_string(),
                markers: Vec::new(),
                supporting: vec![
                    "Size: 24 bytes".to_string(),
                    "Dimensions: 2 x 3 px".to_string(),
                ],
                bound_slots: Vec::new(),
                bound_unavailable: Default::default(),
                visual: None,
            },
            cursor: true,
            selected: false,
            unavailable: None,
        }];

        assert_eq!(
            card_rows(&cards),
            [
                ">  f image.png",
                "   Size: 24 bytes",
                "   Dimensions: 2 x 3 px"
            ]
        );
    }

    #[test]
    fn empty_supporting_lines_preserve_the_single_floor_row() {
        let cards = [PresentedCard {
            key: manifold_vocab::CardKey::Item(manifold_vocab::ItemId::from_str("notes.txt")),
            spec: CardSpec {
                gauges: Default::default(),
                primary_matches: Vec::new(),
                supporting_matches: Vec::new(),
                glyph: "f".to_string(),
                primary: "notes.txt".to_string(),
                markers: Vec::new(),
                supporting: Vec::new(),
                bound_slots: Vec::new(),
                bound_unavailable: Default::default(),
                visual: None,
            },
            cursor: false,
            selected: false,
            unavailable: None,
        }];

        assert_eq!(card_rows(&cards), ["   f notes.txt"]);
    }

    #[test]
    fn section_heading_precedes_its_cards() {
        let card = PresentedCard {
            key: manifold_vocab::CardKey::Item(manifold_vocab::ItemId::from_str("a")),
            spec: CardSpec {
                gauges: Default::default(),
                primary_matches: Vec::new(),
                supporting_matches: Vec::new(),
                glyph: ">".to_string(),
                primary: "a".to_string(),
                markers: Vec::new(),
                supporting: Vec::new(),
                bound_slots: Vec::new(),
                bound_unavailable: Default::default(),
                visual: None,
            },
            cursor: false,
            selected: false,
            unavailable: None,
        };
        assert_eq!(
            section_rows(
                &[],
                &[PresentedSection {
                    heading: Some("Files".to_string()),
                    cards: vec![card],
                    unavailable: None,
                }]
            ),
            ["Files", "   > a"]
        );
    }

    #[test]
    fn an_empty_section_list_preserves_the_existing_card_output() {
        let cards = [PresentedCard {
            key: manifold_vocab::CardKey::Item(manifold_vocab::ItemId::from_str("a")),
            spec: CardSpec {
                gauges: Default::default(),
                primary_matches: Vec::new(),
                supporting_matches: Vec::new(),
                glyph: ">".to_string(),
                primary: "a".to_string(),
                markers: Vec::new(),
                supporting: vec!["detail".to_string()],
                bound_slots: Vec::new(),
                bound_unavailable: Default::default(),
                visual: None,
            },
            cursor: true,
            selected: false,
            unavailable: None,
        }];

        assert_eq!(section_rows(&cards, &[]), card_rows(&cards));
    }

    #[test]
    fn a_pinned_token_is_in_round_brackets_and_a_typed_one_in_square() {
        use manifold_vocab::{CardKey, CommittedToken, CommittedTokenKind, ModifierId};
        let token = |label: &str| CommittedToken {
            key: CardKey::Modifier(ModifierId::from_str(label)),
            label: label.to_string(),
            glyph: "#".to_string(),
            kind: CommittedTokenKind::Modifier,
        };
        let tokens = [token("Music"), token("running"), token("lua")];
        assert_eq!(token_prefix(&tokens, 2), "(# Music) (# running) [# lua] ");
        assert_eq!(token_prefix(&tokens, 0), "[# Music] [# running] [# lua] ");
        assert_eq!(token_prefix(&[], 0), "");
    }

    #[test]
    fn a_long_chip_label_is_cut_with_an_ellipsis() {
        use manifold_vocab::{CardKey, CommittedToken, CommittedTokenKind, ItemId};
        let token = CommittedToken {
            key: CardKey::Item(ItemId::from_str("page")),
            label: "A very long page title that would crowd out the entry".to_string(),
            glyph: "g".to_string(),
            kind: CommittedTokenKind::Item,
        };
        let shown = token_prefix(&[token], 0);
        assert_eq!(shown, "[g A very long page title t\u{2026}] ");
    }
}
