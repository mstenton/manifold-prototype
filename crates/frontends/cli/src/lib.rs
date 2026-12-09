//! The CLI Frontend (§7.2, §10.2): the simplest possible Frontend. Prints
//! and exits — no selection view, no key handling, no alternate screen.

use manifold_frontend::{EntryView, Frontend, PresentedCard, PresentedPanel, PresentedSection};

/// Renders §10.2's required floor — glyph and primary on one line — as
/// exactly that: one printed line per card. No Card type is built; the
/// printed line is the only thing this Frontend ever produces, so a
/// formatted string stood in for it directly rather than a type invented
/// to match the name.
///
/// This Frontend has no interaction — it prints and exits, so it never
/// produces an `Intent` and there is no cursor or selection view for a
/// person to see. It therefore ignores `PresentedCard::cursor` and
/// `PresentedCard::selected` rather than inventing a rendering for them:
/// §15 makes "Frontend parity" a non-goal, and degrading honestly here
/// means printing exactly what §10.2's floor requires and nothing it
/// cannot back up, not drawing a cursor marker nobody moved.
///
/// The same reasoning covers `EntryView`: this Frontend never drills into
/// a container (it has no `Activate`), so `tokens` is always empty, and
/// printing the tail alone is the whole of what §12.3's parse state means
/// for a Frontend that only ever sees one Layer. Its output must stay
/// byte-identical to what it printed before committed tokens existed.
pub struct CliFrontend;

impl Frontend for CliFrontend {
    fn present(
        &mut self,
        _entry: EntryView<'_>,
        panel: Option<&PresentedPanel>,
        cards: &[PresentedCard],
        sections: &[PresentedSection],
        // Keys mean nothing to a one-shot listing.
        _hints: &[manifold_frontend::PresentedHint],
    ) {
        if let Some(panel) = panel {
            println!("{}", panel.spec.heading.value);
        }
        if sections.is_empty() {
            for card in cards {
                println!("{} {}", card.spec.glyph, card.spec.primary);
                if let Some(reason) = &card.unavailable {
                    println!("unavailable: {}", reason.text());
                }
            }
        } else {
            for section in sections {
                if let Some(heading) = &section.heading {
                    println!("{heading}");
                }
                if let Some(reason) = &section.unavailable {
                    println!("unavailable: {}", reason.text());
                }
                for card in &section.cards {
                    println!("{} {}", card.spec.glyph, card.spec.primary);
                    if let Some(reason) = &card.unavailable {
                        println!("unavailable: {}", reason.text());
                    }
                }
            }
        }
    }
}
