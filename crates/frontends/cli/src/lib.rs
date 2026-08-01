//! The CLI Frontend (§7.2, §10.2): the simplest possible Frontend. Prints
//! and exits — no selection view, no key handling, no alternate screen.

use manifold_frontend::{Frontend, PresentedCard};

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
pub struct CliFrontend;

impl Frontend for CliFrontend {
    fn present(&self, _entry: &str, cards: &[PresentedCard]) {
        for card in cards {
            println!("{} {}", card.spec.glyph, card.spec.primary);
        }
    }
}
