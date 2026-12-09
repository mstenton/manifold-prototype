//! The Frontend role (§4): measures, arranges, and paints. Trait only.

pub use manifold_vocab::{
    EntryView, PresentedCard, PresentedHint, PresentedPanel, PresentedSection,
};

/// Realises presented cards in a medium (§4). What a glyph and a primary
/// look like is entirely this trait's business — nothing upstream of it
/// decides that. Cursor and selection are Core-owned facts the Frontend is
/// told, never derived; a Frontend that ignores them (§15: "Frontend
/// parity" is a non-goal) must still not fabricate them.
///
/// `entry` is the Entry's current parse state (§2, §9.3, §12.3) — Core
/// owns it and hands it across alongside the cards for the same reason it
/// hands across `cursor`/`selected` rather than making a Frontend
/// reconstruct them: the Entry is part of what Core renders, not a second
/// channel a Frontend has to poll for separately. Rendering the
/// distinction between a committed token and the editable tail — and any
/// separator between them — is entirely this trait's business (§10.3);
/// Core never constructs one.
pub trait Frontend {
    fn present(
        &mut self,
        entry: EntryView<'_>,
        panel: Option<&PresentedPanel>,
        cards: &[PresentedCard],
        sections: &[PresentedSection],
        hints: &[PresentedHint],
    );
}
