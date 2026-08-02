//! The Frontend role (§4): measures, arranges, and paints. Trait only.

use manifold_vocab::{CardSpec, CommittedToken};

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
/// slices differently. It also means nothing here needs `ItemId` to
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

/// The Entry as Core hands it to a Frontend (§12.3): the parse state, not
/// a bare string. `tokens` is every committed token in stack order, root
/// to top — one per Layer entered by drilling into a container (§12.4) —
/// and `tail` is the current Layer's own editable text, the thing the
/// active Layer filters on.
///
/// A borrowed view, not an owned type: Core already holds both pieces
/// (the Layer stack, the top Layer's own buffer) for the duration of one
/// `present` call, and handing across references costs nothing beyond
/// what `cards` already costs by being a slice.
pub struct EntryView<'a> {
    pub tokens: &'a [CommittedToken],
    pub tail: &'a str,
    /// The text cursor's byte offset within `tail` (§1.1, §12.3) — Core
    /// owns this position (`Entry::text_cursor`) the same way it owns
    /// `cursor`/`selected` on `PresentedCard`, so a Frontend positioning
    /// a real cursor reads it here rather than assuming it always sits
    /// at the end of `tail`. Where a Frontend renders `tokens` ahead of
    /// `tail`, accounting for their width before placing the cursor is
    /// this trait's business (§10.3), not something Core can do without
    /// knowing how wide a token renders in this Frontend's medium.
    pub text_cursor: usize,
    /// The pending completion slot's ghost text (§12.2): the unmatched
    /// remainder of a candidate, already reduced to just that (never the
    /// whole candidate, never the range it would replace — a Frontend
    /// has no business reconstructing text it only needs to draw).
    /// `None` when nothing is pending. Rendered immediately after `tail`
    /// with no separating space, dim — the zsh-autosuggestion
    /// convention (§12.2) — which is this trait's business to realise,
    /// not Core's to dictate.
    pub ghost: Option<&'a str>,
}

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
    fn present(&self, entry: EntryView<'_>, cards: &[PresentedCard]);
}
