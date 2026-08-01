//! The Frontend role (§4): measures, arranges, and paints. Trait only.

use manifold_vocab::CardSpec;

/// One card as Core hands it to a Frontend (§2, §4): the CardSpec itself,
/// plus whether Core's Cursor is on it and whether Core's Selection
/// contains it. Cursor and Selection are Core-owned state (§2) — a
/// Frontend that inferred them (by comparing identities itself, say)
/// would be reconstructing state it does not own, so Core computes both
/// flags and hands them across alongside the spec rather than requiring
/// the Frontend to derive them.
///
/// A flag per card, not a separate `cursor_index` and `selected: Vec<_>`
/// alongside the card list: this way each card is self-contained and a
/// Frontend cannot get a card and its flags out of sync by indexing two
/// slices differently. It also means nothing here needs `Identity` to
/// cross the trait boundary — Core has already resolved cursor/selection
/// membership into two bools before this type exists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresentedCard {
    pub spec: CardSpec,
    /// Core's Cursor is on this card (§2). Exactly one card in a
    /// non-empty presentation has this set, never more (§4.4: the Cursor
    /// is always exactly one card).
    pub cursor: bool,
    /// This card is a member of Core's Selection (§2). Independent of
    /// `cursor` — §4.4 is explicit that Cursor and Selection are
    /// different things, so a card may be both, either, or neither.
    pub selected: bool,
}

/// Realises presented cards in a medium (§4). What a glyph and a primary
/// look like is entirely this trait's business — nothing upstream of it
/// decides that. Cursor and selection are Core-owned facts the Frontend is
/// told, never derived; a Frontend that ignores them (§15: "Frontend
/// parity" is a non-goal) must still not fabricate them.
///
/// `entry` is the Entry buffer's current text (§2, §9.3) — Core owns it
/// and hands it across alongside the cards for the same reason it hands
/// across `cursor`/`selected` rather than making a Frontend reconstruct
/// them: the Entry is part of what Core renders, not a second channel a
/// Frontend has to poll for separately.
pub trait Frontend {
    fn present(&self, entry: &str, cards: &[PresentedCard]);
}
