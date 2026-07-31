//! The CLI Frontend (§7.2, §10.2): the simplest possible Frontend. Prints
//! and exits — no selection view, no key handling, no alternate screen.

use manifold_frontend::Frontend;
use manifold_vocab::CardSpec;

/// Renders §10.2's required floor — glyph and primary on one line — as
/// exactly that: one printed line per card. No Card type is built; the
/// printed line is the only thing this Frontend ever produces, so a
/// formatted string stood in for it directly rather than a type invented
/// to match the name.
pub struct CliFrontend;

impl Frontend for CliFrontend {
    fn present(&self, cards: &[CardSpec]) {
        for card in cards {
            println!("{} {}", card.glyph, card.primary);
        }
    }
}
