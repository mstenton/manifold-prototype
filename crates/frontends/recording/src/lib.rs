//! A Frontend whose medium is a transcript (§4), not a display: no
//! terminal, no rendering, no dependency beyond the trait it satisfies.
//!
//! It is a real Frontend, not a test double that fakes the trait — it
//! realises exactly what `Frontend::present` promises, and its realisation
//! happens to be "remember this call" rather than "draw this call". A
//! test can then read back every `present` call in order and assert on
//! the sequence a person would have seen, not just where things ended up.

use std::cell::RefCell;
use std::rc::Rc;

use manifold_frontend::{EntryView, Frontend, PresentedCard};

/// Records every call to `present`, in order, so a test can inspect the
/// whole sequence of what this Frontend was told to render — not only the
/// final one. `present` takes `&self` (§4's trait is written for a
/// Frontend that paints without needing to be `mut`), so recording needs
/// interior mutability rather than a plain field.
///
/// The transcript sits behind an `Rc`, not a bare `RefCell`, so that
/// `Clone` gives two handles onto the *same* recording rather than two
/// independent ones. Core takes ownership of the `Box<dyn Frontend>` it
/// is constructed with and never hands it back (§4 gives Core no reason
/// to), so a test that needs to read the transcript afterwards keeps a
/// clone before handing the other one to `Core::new`.
#[derive(Debug, Default, Clone)]
pub struct RecordingFrontend {
    transcript: Rc<RefCell<Vec<Vec<PresentedCard>>>>,
}

impl RecordingFrontend {
    pub fn new() -> Self {
        Self::default()
    }

    /// Every render since construction, oldest first: one entry per call
    /// to `present`, each holding the cards exactly as Core handed them
    /// over — including which was the Cursor and which were selected.
    pub fn transcript(&self) -> Vec<Vec<PresentedCard>> {
        self.transcript.borrow().clone()
    }
}

impl Frontend for RecordingFrontend {
    fn present(&self, _entry: EntryView<'_>, cards: &[PresentedCard]) {
        self.transcript.borrow_mut().push(cards.to_vec());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use manifold_vocab::CardSpec;

    #[test]
    fn present_appends_to_the_transcript_rather_than_overwriting_it() {
        let frontend = RecordingFrontend::new();
        let card = |primary: &str, cursor: bool| PresentedCard {
            spec: CardSpec {
                glyph: ">".to_string(),
                primary: primary.to_string(),
            },
            cursor,
            selected: false,
        };

        let entry = || EntryView { tokens: &[], tail: "", text_cursor: 0, ghost: None };
        frontend.present(entry(), &[card("a", true)]);
        frontend.present(entry(), &[card("a", false), card("b", true)]);

        let transcript = frontend.transcript();
        assert_eq!(transcript.len(), 2);
        assert_eq!(transcript[0], vec![card("a", true)]);
        assert_eq!(transcript[1], vec![card("a", false), card("b", true)]);
    }
}
