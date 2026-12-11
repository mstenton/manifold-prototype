//! A Frontend whose medium is a transcript (§4), not a display: no
//! terminal, no rendering, no dependency beyond the trait it satisfies.
//!
//! It is a real Frontend, not a test double that fakes the trait — it
//! realises exactly what `Frontend::present` promises, and its realisation
//! happens to be "remember this call" rather than "draw this call". A
//! test can then read back every `present` call in order and assert on
//! the sequence a person would have seen, not just where things ended up.

use manifold_frontend::{EntryView, Frontend, PresentedCard, PresentedPanel, PresentedSection};

/// Records every call to `present`, in order, so a test can inspect the
/// whole sequence of what this Frontend was told to render — not only the
/// final one. The loop owner retains this Frontend and passes it to
/// `present` after each Core render, so the transcript is ordinary mutable
/// state rather than interior-mutability shared with Core.
#[derive(Debug, Default)]
pub struct RecordingFrontend {
    transcript: Vec<Vec<PresentedCard>>,
    panels: Vec<Option<PresentedPanel>>,
    sections: Vec<Vec<PresentedSection>>,
}

impl RecordingFrontend {
    pub fn new() -> Self {
        Self::default()
    }

    /// Every render since construction, oldest first: one entry per call
    /// to `present`, each holding the cards exactly as Core handed them
    /// over — including which was the Cursor and which were selected.
    pub fn transcript(&self) -> &[Vec<PresentedCard>] {
        &self.transcript
    }

    pub fn panels(&self) -> &[Option<PresentedPanel>] {
        &self.panels
    }

    pub fn sections(&self) -> &[Vec<PresentedSection>] {
        &self.sections
    }

    /// Compatibility shorthand for transcript tests that do not exercise a
    /// panel. The Frontend trait remains the complete frame boundary.
    pub fn present(&mut self, entry: EntryView<'_>, cards: &[PresentedCard]) {
        <Self as Frontend>::present(self, entry, None, cards, &[], &[]);
    }
}

impl Frontend for RecordingFrontend {
    fn present(
        &mut self,
        _entry: EntryView<'_>,
        panel: Option<&PresentedPanel>,
        cards: &[PresentedCard],
        sections: &[PresentedSection],
        _hints: &[manifold_frontend::PresentedHint],
    ) {
        self.transcript.push(cards.to_vec());
        self.panels.push(panel.cloned());
        self.sections.push(sections.to_vec());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use manifold_vocab::CardSpec;

    #[test]
    fn present_appends_to_the_transcript_rather_than_overwriting_it() {
        let mut frontend = RecordingFrontend::new();
        let card = |primary: &str, cursor: bool| PresentedCard {
            key: manifold_vocab::CardKey::Item(manifold_vocab::ItemId::from_str(primary)),
            spec: CardSpec {
                gauges: Default::default(),
                primary_matches: Vec::new(),
                supporting_matches: Vec::new(),
                glyph: ">".to_string(),
                primary: primary.to_string(),
                markers: Vec::new(),
                supporting: Vec::new(),
                bound_slots: Vec::new(),
                bound_unavailable: Default::default(),
                visual: None,
            },
            cursor,
            selected: false,
            unavailable: None,
        };

        let entry = || EntryView {
            tokens: &[],
            pinned: 0,
            tail: "",
            text_cursor: 0,
            ghost: None,
            placeholder: None,
            busy: None,
        };
        Frontend::present(&mut frontend, entry(), None, &[card("a", true)], &[], &[]);
        Frontend::present(
            &mut frontend,
            entry(),
            None,
            &[card("a", false), card("b", true)],
            &[],
            &[],
        );

        let transcript = frontend.transcript();
        assert_eq!(transcript.len(), 2);
        assert_eq!(transcript[0], vec![card("a", true)]);
        assert_eq!(transcript[1], vec![card("a", false), card("b", true)]);
    }
}
