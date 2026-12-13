//! Interaction state (§2, §4, §12.3): the Cursor, the Selection and the
//! Entry buffer, plus the `Intent` vocabulary a Frontend sends to name them.
//!
//! §4 gives the Frontend exactly one input job — converting input into
//! typed intent — and assigns everything downstream to Core. Nothing here
//! knows what an item means: Cursor and Selection operate on a key and
//! position only, never on kind, facets or attributes. Keyed on
//! `CardKey` (§2, §3.3) rather than `ItemId` alone, because a scope Layer
//! is not restricted to holding only items (§4.2 has Core authoring
//! Controls into the view and §9.1 has the Back control) — a Cursor over
//! `ItemId` could not point at any of those. Every `LayerKind` shares one
//! `Cursor`/`Selection` shape now (see `crate::layer`); what varies is
//! only which `CardKey` variant a given Layer's cards produce.

use std::collections::BTreeSet;

use manifold_vocab::CardKey;

/// What a Frontend may send (§4, §9.5). Phrased as meaning, never as keys
/// — §9.5 puts the binding table in Core and the suggesting role is never
/// told which key it received, so a Frontend that sent key names would
/// make bindings a Frontend concern and hints impossible to project.
///
/// Deliberately does not include scrolling: §1.1 makes scrolling a
/// gesture that changes what is visible, not what is selected. It is
/// Frontend-local and never reaches Core.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Intent {
    /// Puts the Cursor on a presented card, for a Frontend that can point at
    /// one (§4). What happens to it next is a separate Intent, so pointing
    /// and keys act through the same ones. A card no longer presented is
    /// ignored.
    PointAt(CardKey),
    /// `then`, applied to `card`, only if it is still presented: the two in one
    /// turn, so a card that has gone takes its Intent with it rather than
    /// leaving it to act on whatever the Cursor was on before.
    On {
        card: CardKey,
        then: Box<Intent>,
    },
    CursorDown,
    CursorUp,
    /// The next card, and from the last the first: a gesture made by holding a
    /// modifier and pressing a key again and again (a window switcher), where
    /// stopping at the end would make the user count presses. Plain
    /// `CursorDown` stops (§1.1); these are for a Frontend that cycles, and no
    /// key resolves to them.
    CursorNext,
    CursorPrevious,
    Activate,
    /// Shows the actions available on the current Subject (§4.4, §9.1,
    /// §11.2) — the same action Layer `Activate` falls back to when a
    /// Subject's kind supplies no default, reached directly rather than
    /// only as a consequence of that fallback. On a Subject whose kind
    /// *does* supply a default, this is the only way to reach its other
    /// actions at all: `Activate` runs the default instead (§4.3), which
    /// is unchanged.
    ShowActions,
    Back,
    ToggleSelection,
    /// Tab (§12): commits whatever the pending completion slot (§12.2)
    /// currently holds. Handled by `Core::handle_intent`, not here — see
    /// `Interaction::handle`'s doc comment, the same reason
    /// `TextCursorLeft`/`TextCursorRight` are handled one level up.
    Complete,
    Insert(char),
    DeleteBackward,
    /// Left (§1.1, amended): moves the text cursor left when there is text
    /// to its left. At the start of the tail it means something Core, not
    /// this type, decides — retreating through the Layer stack needs
    /// nothing this type holds, the same reason `Activate` is decided one
    /// level up (see `Interaction::handle`'s doc comment).
    TextCursorLeft,
    /// Right (§1.1, amended): moves the text cursor right when there is
    /// text to its right. At the end of the tail it means something Core
    /// decides, for the same reason `TextCursorLeft` does.
    TextCursorRight,
    /// A key Core assigned to a suggested binding (§9.5). Which action that is
    /// gets decided when it is handled, from what is offered then.
    Shortcut(manifold_vocab::Key),
}

/// Where the user is (§2): exactly one card, always. Anchored by a key,
/// never by index (§7.1) — a live result set may be replaced under the
/// cursor, and the cursor must follow the item, not the row.
///
/// Keyed on `CardKey`, not on `ItemId` alone: every `LayerKind` shares
/// this one type, and a scope Layer's cards are not only items (see the
/// module doc comment). `current` is still `Option<CardKey>` — a Cursor
/// can be on nothing before its Layer's first result set ever arrives —
/// but that is about the Layer having no cards yet, not about which
/// Layer kind it is; `Core::cursor` answers §2's "always exactly one
/// card" on every Layer kind precisely because this type no longer
/// varies by kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cursor {
    current: Option<CardKey>,
}

impl Cursor {
    pub fn new() -> Self {
        Self { current: None }
    }
}

impl Default for Cursor {
    fn default() -> Self {
        Self::new()
    }
}

impl Cursor {
    /// The item the cursor is on, if any result set has ever been
    /// non-empty.
    pub fn current(&self) -> Option<&CardKey> {
        self.current.as_ref()
    }

    /// Removes the prior query's position so the next render establishes
    /// the first eligible card for a newly specified query (§7.1).
    pub fn clear(&mut self) {
        self.current = None;
    }

    /// Puts the cursor on `key`; the caller has checked it is presented.
    pub fn place(&mut self, key: CardKey) {
        self.current = Some(key);
    }

    /// Moves one row down through `results` (in display order). Stops at
    /// the last row rather than wrapping: see the module-level rationale
    /// in the crate's explanation for why stopping was chosen over
    /// wrapping. A no-op on an empty set.
    pub fn move_down(&mut self, results: &[CardKey]) {
        self.move_by(results, 1, false);
    }

    /// Like `move_down`, and from the last row to the first.
    pub fn cycle_down(&mut self, results: &[CardKey]) {
        self.move_by(results, 1, true);
    }

    /// Like `move_up`, and from the first row to the last.
    pub fn cycle_up(&mut self, results: &[CardKey]) {
        self.move_by(results, -1, true);
    }

    /// Moves one row up through `results`. Stops at the first row.
    pub fn move_up(&mut self, results: &[CardKey]) {
        self.move_by(results, -1, false);
    }

    fn move_by(&mut self, results: &[CardKey], delta: isize, wrap: bool) {
        if results.is_empty() {
            self.current = None;
            return;
        }
        let found = self
            .current
            .as_ref()
            .and_then(|id| results.iter().position(|candidate| candidate == id));

        // No prior position to move from — land on the first row rather
        // than treating "nowhere" as row zero and then stepping past it.
        //
        // This does not need to know about default-cursor eligibility
        // (§7.1, §10.6, see `establish` below): `establish` runs on every
        // render, including the first one a caller ever takes before
        // sending any `Intent` (§2 — a populated Layer is never without a
        // Cursor), so by the time a movement `Intent` reaches here the
        // Cursor already has a position and `found` is `Some`. Plain
        // index 0 is a safe fallback for the case that invariant does not
        // hold, not a second place the default-cursor rule is decided.
        let last = results.len() as isize - 1;
        let clamped = match found {
            Some(index) if wrap => (index as isize + delta).rem_euclid(last + 1) as usize,
            Some(index) => (index as isize + delta).clamp(0, last) as usize,
            None => 0,
        };
        self.current = Some(results[clamped].clone());
    }

    /// Establishes a default position if this Cursor does not have one
    /// yet (§2, §7.1): "the Cursor is where the user is — exactly one
    /// card, always" is violated by a populated Layer with no Cursor, so
    /// this runs every time a Layer's cards are known — on every render,
    /// not only when the user moves. A no-op once a position exists: this
    /// never overrides an anchored Cursor, only fills the gap before
    /// anything has moved it, and a no-op on an empty `results` too —
    /// there is nothing to point at yet.
    ///
    /// Lands on the first card for which `ineligible` does not contain
    /// its key — §10.6's third card property, alongside placement and
    /// survival, declared by whoever authors the card rather than
    /// inferred from its role. Falls back to the first card of any kind
    /// when every card is ineligible: total, so there is no non-empty
    /// `results` this leaves without an answer. This replaces an earlier
    /// version that skipped every `CardKey::Control` by variant — wrong
    /// because it had no answer for a card list that was all Controls,
    /// and because it let a card's role decide something only its own
    /// declaration should.
    pub fn establish(&mut self, results: &[CardKey], ineligible: &[CardKey]) {
        if self.current.is_some() || results.is_empty() {
            return;
        }
        let index = results
            .iter()
            .position(|key| !ineligible.contains(key))
            .unwrap_or(0);
        self.current = Some(results[index].clone());
    }

    /// Re-anchors the cursor after a result set changes underneath it
    /// (§7.1). If the cursor's item is still present in `next` — at any
    /// position — the cursor stays on it: identity is the anchor, not the
    /// row. If it is gone, the cursor falls back to the nearest survivor
    /// by prior position, measured in `previous`.
    ///
    /// `previous` is the result set the cursor was last anchored against;
    /// `next` is the replacement. Both are needed — §7.1 is explicit that
    /// an index-only cursor is half of this, not a simpler version of it.
    #[allow(clippy::manual_contains)]
    pub fn reanchor(&mut self, previous: &[CardKey], next: &[CardKey]) {
        // Nothing was anchored, so there is nothing to reanchor — a
        // Cursor stays `None` until the user actually moves it (see
        // `move_by`'s own "no prior position" handling), even across a
        // set replacement it never had an opinion about.
        let Some(current) = self.current.clone() else {
            return;
        };

        if next.iter().any(|id| *id == current) {
            return;
        }

        if next.is_empty() {
            self.current = None;
            return;
        }

        let surviving: BTreeSet<&CardKey> = next.iter().collect();
        let prior_index = previous.iter().position(|id| *id == current);

        let Some(prior_index) = prior_index else {
            self.current = next.first().cloned();
            return;
        };

        let mut best: Option<(usize, &CardKey)> = None;
        for (index, id) in previous.iter().enumerate() {
            if *id == current || !surviving.contains(id) {
                continue;
            }
            let distance = index.abs_diff(prior_index);
            if best.is_none_or(|(best_distance, _)| distance < best_distance) {
                best = Some((distance, id));
            }
        }

        self.current = best
            .map(|(_, id)| id.clone())
            .or_else(|| next.first().cloned());
    }
}

/// What the user has marked (§2): zero or more cards, anchored by a key
/// for the same reason the Cursor is. Keyed on `CardKey` for the same
/// reason `Cursor` is (see its doc comment).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    members: BTreeSet<CardKey>,
}

impl Selection {
    pub fn new() -> Self {
        Self {
            members: BTreeSet::new(),
        }
    }
}

impl Default for Selection {
    fn default() -> Self {
        Self::new()
    }
}

impl Selection {
    pub fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    pub fn contains(&self, id: &CardKey) -> bool {
        self.members.contains(id)
    }

    /// Marks `id` if unmarked, unmarks it if marked (§4.4's toggle,
    /// bound to a key by Core per §9.5).
    pub fn toggle(&mut self, id: CardKey) {
        if !self.members.remove(&id) {
            self.members.insert(id);
        }
    }

    pub fn members(&self) -> impl Iterator<Item = &CardKey> {
        self.members.iter()
    }

    /// Drops members no longer present in `surviving` (§7.1: "a Selection
    /// shrinks silently as members disappear"). Silent means exactly
    /// that — no event, no report, just a smaller set on the next read.
    pub fn retain_survivors(&mut self, surviving: &[CardKey]) {
        let surviving: BTreeSet<&CardKey> = surviving.iter().collect();
        self.members.retain(|id| surviving.contains(id));
    }
}

/// The Subject (§2, §4.4): the Selection if non-empty, otherwise the
/// Cursor's card. Computed on every read rather than stored — storing it
/// would create a second source of truth that could disagree with the
/// Cursor or Selection it was derived from. Always "one or more" in the
/// sense §4.4 means (nothing branches on its size); it is empty only when
/// the result set itself is empty and the Cursor has nothing to be on.
///
/// Free rather than a method on `Interaction`: a Cursor and Selection now
/// live on each `Layer` (see `crate::layer`), not on `Interaction` itself,
/// and this is the one computation both a Layer and (in tests) a bare
/// Cursor/Selection pair need.
///
/// Returns `CardKey`s, not `ItemId`s: this function answers §2's Subject
/// definition (Selection-or-Cursor) for any Layer kind. §4.4's Subject —
/// what an action targets, which is always items — is a narrower thing
/// built on top of this in `Layer::item_subject`, not this function
/// itself.
pub fn subject<'a>(cursor: &'a Cursor, selection: &'a Selection) -> Vec<&'a CardKey> {
    if !selection.is_empty() {
        selection.members().collect()
    } else {
        cursor.current().into_iter().collect()
    }
}

/// Ghost text's own state (§12.2): the pending completion slot the Entry
/// gains here. **Not a selectable thing** — §3.3 names exactly three
/// selectable roles (Item, Action, Control) and this is none of them, so
/// it carries no `CardKey`, no cursor of its own, and cannot be
/// activated or added to a Selection. It is semantic, passive and
/// non-reflowing: its presence changes what is displayed after the text
/// cursor, and nothing else about the Entry's layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingCompletion {
    /// The full text that would replace `range` if Tab commits this
    /// candidate — not merely the unmatched remainder shown as ghost
    /// text, so committing never has to reconstruct the whole
    /// replacement from a fragment (§12: candidates "replace a known
    /// text range rather than appending").
    pub candidate: String,
    /// The byte range within the tail buffer this candidate replaces.
    pub range: std::ops::Range<usize>,
}

impl PendingCompletion {
    /// The part of `candidate` not already present in the buffer
    /// (§12.2's ghost text: only the unmatched remainder is drawn, since
    /// the rest is already what the user typed) — rendered after the
    /// cursor, dim, with no separating space (§12.2, and the raw
    /// frontend's own zsh-autosuggestion convention).
    pub fn remainder(&self) -> &str {
        &self.candidate[self.range.end - self.range.start..]
    }
}

/// The text input region (§2, §12.3). A string and a text-cursor byte
/// offset, and nothing else for now: §12.3's grammar — an optional scope,
/// subject, action, then argument text, each committed token corresponding
/// to one level of the Layer stack — is parse state layered on top of this
/// buffer, not implemented here. It belongs in Core (the grammar is
/// Core-owned and fixed per §12.3) as a later addition that reads this
/// buffer, not a replacement for it.
///
/// §12.2 adds one thing on top: the pending completion slot. It lives
/// here, not on `Layer`, because it is Entry-adjacent state on exactly
/// the same footing as the buffer and the text cursor — recomputed by
/// Core on every render, never carried across a buffer change by this
/// type, and cleared here whenever the buffer changes underneath it so a
/// stale range is never left referencing text that no longer exists.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Entry {
    buffer: String,
    text_cursor: usize,
    pending_completion: Option<PendingCompletion>,
}

impl Entry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn buffer(&self) -> &str {
        &self.buffer
    }

    /// A byte offset into `buffer`, always on a char boundary.
    pub fn text_cursor(&self) -> usize {
        self.text_cursor
    }

    /// Replaces the whole buffer at once (§7.2, the non-interactive
    /// path): a caller handing over a complete line, rather than one
    /// `Insert` per character. The text cursor moves to the end, the same
    /// place typing would have left it.
    pub fn set_buffer(&mut self, text: &str) {
        self.buffer = text.to_string();
        self.text_cursor = self.buffer.len();
        self.pending_completion = None;
    }

    /// Inserts one character at the text cursor and advances past it.
    /// The Frontend sends one `Insert(char)` per keystroke (see the
    /// module docs on `Intent`) — Core owns the buffer, so a finished
    /// string is never assembled outside it. Clears any pending
    /// completion (§12.2): its `range` was measured against the buffer
    /// before this edit, and Core recomputes a fresh candidate against
    /// the new buffer on the render that follows every `Intent` anyway,
    /// so nothing is lost — this only closes the gap where a stale range
    /// could otherwise be read.
    pub fn insert(&mut self, c: char) {
        self.buffer.insert(self.text_cursor, c);
        self.text_cursor += c.len_utf8();
        self.pending_completion = None;
    }

    /// Deletes the character immediately before the text cursor, if any.
    /// Clears any pending completion, for the same reason `insert` does.
    pub fn delete_backward(&mut self) {
        if self.text_cursor == 0 {
            return;
        }
        let mut start = self.text_cursor - 1;
        while !self.buffer.is_char_boundary(start) {
            start -= 1;
        }
        self.buffer.drain(start..self.text_cursor);
        self.text_cursor = start;
        self.pending_completion = None;
    }

    pub fn move_left(&mut self) {
        if self.text_cursor == 0 {
            return;
        }
        let mut target = self.text_cursor - 1;
        while !self.buffer.is_char_boundary(target) {
            target -= 1;
        }
        self.text_cursor = target;
    }

    pub fn move_right(&mut self) {
        if self.text_cursor >= self.buffer.len() {
            return;
        }
        let mut target = self.text_cursor + 1;
        while target < self.buffer.len() && !self.buffer.is_char_boundary(target) {
            target += 1;
        }
        self.text_cursor = target;
    }

    /// The pending completion slot (§12.2), if this tail has one right
    /// now. `None` far more often than not — only a Scope layer's tail
    /// ever has this set (`Core::render_scope`), and only when exactly
    /// one candidate was found.
    pub fn pending_completion(&self) -> Option<&PendingCompletion> {
        self.pending_completion.as_ref()
    }

    /// Sets or clears the pending completion slot (§12.2). Core's call
    /// alone (`Core::render_scope`), recomputed fresh from the current
    /// tail and result set on every render — never inferred here, and
    /// never something this type decides for itself, on the same
    /// footing §12.2 states for a Provider: "Core decides which, on
    /// candidate count and confidence."
    pub(crate) fn set_pending_completion(&mut self, pending: Option<PendingCompletion>) {
        self.pending_completion = pending;
    }

    /// Tab (§12): commits the pending candidate in one press, replacing
    /// exactly the range it declared — never the whole tail — and
    /// leaving the text cursor just past what was inserted. Returns
    /// whether anything was pending; a no-op that honestly reports
    /// `false` is what makes "Tab with no pending candidate does
    /// nothing" true without a caller having to check first, the same
    /// shape `delete_backward` already uses at an empty tail.
    pub fn commit_pending_completion(&mut self) -> bool {
        let Some(pending) = self.pending_completion.take() else {
            return false;
        };
        self.buffer
            .replace_range(pending.range.clone(), &pending.candidate);
        self.text_cursor = pending.range.start + pending.candidate.len();
        true
    }
}

/// The interaction state Core owns in full (§2, §4): the Layer stack,
/// plus the one place that turns an `Intent` into a mutation of it.
/// Cursor, Selection and the Entry's editable tail no longer live here
/// directly — §9.1 gives each Layer its own (§12.3 extends the same
/// reasoning to the tail: entering a Layer starts a fresh one, popping
/// restores the one beneath exactly), so all three live on
/// `crate::layer::Layer` now, reached through `self.layers.top()`.
#[derive(Debug, Clone)]
pub struct Interaction {
    pub layers: crate::layer::LayerStack,
}

impl Interaction {
    pub fn new() -> Self {
        Self {
            layers: crate::layer::LayerStack::new(),
        }
    }

    /// Dispatches one `Intent`. Movement reads the top Layer's own result
    /// set (see `Layer::move_down`/`Layer::move_up`) — a Scope layer moves
    /// over what it last searched for (as `ItemId`), an Action layer over
    /// its own bid cards (as `ActionId`) — rather than being handed a set
    /// by the caller. `Activate`, `Back`, `Complete`, `TextCursorLeft` and
    /// `TextCursorRight` are accepted and currently do nothing here:
    ///
    /// - `Activate`, `ShowActions` and `Back` are handled by
    ///   `Core::handle_intent` itself, one level up, because each needs
    ///   more than this type holds: `Activate` needs the Adapters to bid
    ///   actions, `ShowActions` needs the same, and `Back` needs to
    ///   report exit-at-root to its caller rather than return nothing.
    /// - `Complete` is handled by `Core::handle_intent` too: committing
    ///   reaches into the top Layer's own tail (`Entry::
    ///   commit_pending_completion`), which this type could reach, but
    ///   `handle_intent` is where every other boundary-crossing key is
    ///   decided (this list), so `Complete` joins them there rather than
    ///   being the one exception routed through this function instead.
    /// - `TextCursorLeft` and `TextCursorRight` are handled by
    ///   `Core::handle_intent` too (§1.1, amended): only moving the text
    ///   cursor within existing text is a plain `Entry` operation: at
    ///   the boundary, advancing needs the Adapters (to resolve whether
    ///   the card under the cursor is a container) and retreating needs
    ///   nothing this type holds either, so both are decided one level
    ///   up, the same reason `Activate` is.
    ///
    /// Typing (`Insert`, `DeleteBackward`) changes the top Layer's own
    /// tail only (§12.3) — never a token, and never the Layer stack; a
    /// Backspace against an empty tail is `Entry::delete_backward`'s own
    /// no-op at `text_cursor == 0`, which is what makes "backspace at the
    /// boundary does nothing" true here without a special case for it.
    /// Core re-runs the query lifecycle after every `Intent` (see
    /// `Core::handle_intent`), reading whatever this call left in the
    /// tail — this method itself never searches.
    pub fn handle(&mut self, intent: Intent) {
        match intent {
            Intent::CursorDown => self.layers.move_down(),
            Intent::CursorUp => self.layers.move_up(),
            Intent::CursorNext => self.layers.cycle(1),
            Intent::CursorPrevious => self.layers.cycle(-1),
            Intent::ToggleSelection => self.layers.toggle_selection(),
            Intent::Insert(c) => self.layers.top_mut().tail_mut().insert(c),
            Intent::DeleteBackward => self.layers.top_mut().tail_mut().delete_backward(),
            Intent::Activate
            | Intent::ShowActions
            | Intent::Back
            | Intent::Complete
            | Intent::TextCursorLeft
            | Intent::TextCursorRight
            | Intent::Shortcut(_)
            | Intent::PointAt(_)
            | Intent::On { .. } => {}
        }
    }
}

impl Default for Interaction {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use manifold_vocab::ItemId;

    fn ids(values: &[&str]) -> Vec<CardKey> {
        values
            .iter()
            .map(|v| CardKey::Item(ItemId::from_str(v)))
            .collect()
    }

    #[test]
    fn a_cycle_wraps_at_both_ends_and_a_plain_move_does_not() {
        let results = ids(&["a", "b", "c"]);
        let mut cursor = Cursor::new();
        cursor.move_down(&results);
        cursor.move_down(&results);
        cursor.move_down(&results);
        assert_eq!(cursor.current(), Some(&results[2]));
        // Plain movement stops at the last row.
        cursor.move_down(&results);
        assert_eq!(cursor.current(), Some(&results[2]));
        // A cycle goes on to the first, and back from it to the last.
        cursor.cycle_down(&results);
        assert_eq!(cursor.current(), Some(&results[0]));
        cursor.cycle_up(&results);
        assert_eq!(cursor.current(), Some(&results[2]));
        // And plain movement up from the first stops there.
        cursor.cycle_down(&results);
        cursor.move_up(&results);
        assert_eq!(cursor.current(), Some(&results[0]));
    }

    #[test]
    fn cursor_moves_down_and_up_and_stops_at_the_ends() {
        let results = ids(&["a", "b", "c"]);
        let mut cursor = Cursor::new();

        cursor.move_down(&results);
        assert_eq!(cursor.current(), Some(&results[0]));

        cursor.move_down(&results);
        assert_eq!(cursor.current(), Some(&results[1]));

        cursor.move_down(&results);
        assert_eq!(cursor.current(), Some(&results[2]));

        // Stops rather than wraps.
        cursor.move_down(&results);
        assert_eq!(cursor.current(), Some(&results[2]));

        cursor.move_up(&results);
        assert_eq!(cursor.current(), Some(&results[1]));

        cursor.move_up(&results);
        cursor.move_up(&results);
        // Stops at the first row.
        assert_eq!(cursor.current(), Some(&results[0]));
    }

    #[test]
    fn cursor_anchors_by_identity_across_a_reordering() {
        let previous = ids(&["a", "b", "c"]);
        let mut cursor = Cursor::new();
        cursor.move_down(&previous); // a
        cursor.move_down(&previous); // b
        assert_eq!(cursor.current(), Some(&previous[1]));

        // Same item, now first instead of second.
        let next = ids(&["b", "a", "c"]);
        cursor.reanchor(&previous, &next);

        assert_eq!(cursor.current(), Some(&next[0]));
    }

    #[test]
    fn cursor_falls_back_to_the_nearest_survivor_by_prior_position() {
        let previous = ids(&["a", "b", "c", "d", "e"]);
        let mut cursor = Cursor::new();
        for _ in 0..3 {
            cursor.move_down(&previous);
        }
        // Cursor is on "c", at index 2 in `previous`.
        assert_eq!(cursor.current(), Some(&previous[2]));

        // "c" is gone. "b" (index 1) and "d" (index 3) are equidistant;
        // "a" (index 0) is not a survivor at that distance. Both b and d
        // are distance 1, so either is a correct "nearest" answer — this
        // fixture picks one unambiguous nearest by removing d as well.
        let next = ids(&["a", "b", "e"]);
        cursor.reanchor(&previous, &next);

        assert_eq!(
            cursor.current(),
            Some(&CardKey::Item(ItemId::from_str("b")))
        );
    }

    #[test]
    fn cursor_is_cleared_when_no_survivor_remains() {
        let previous = ids(&["a", "b"]);
        let mut cursor = Cursor::new();
        cursor.move_down(&previous);

        let next: Vec<CardKey> = Vec::new();
        cursor.reanchor(&previous, &next);

        assert_eq!(cursor.current(), None);
    }

    #[test]
    fn selection_toggles_on_and_off_and_holds_more_than_one_member() {
        let a = CardKey::Item(ItemId::from_str("a"));
        let b = CardKey::Item(ItemId::from_str("b"));
        let mut selection = Selection::new();

        selection.toggle(a.clone());
        assert!(selection.contains(&a));

        selection.toggle(b.clone());
        assert!(selection.contains(&a));
        assert!(selection.contains(&b));
        assert_eq!(selection.members().count(), 2);

        selection.toggle(a.clone());
        assert!(!selection.contains(&a));
        assert!(selection.contains(&b));
    }

    #[test]
    fn subject_is_the_cursor_when_selection_is_empty_and_the_selection_otherwise() {
        let results = ids(&["a", "b", "c"]);
        let mut cursor = Cursor::new();
        cursor.move_down(&results); // a
        let selection = Selection::new();

        assert_eq!(subject(&cursor, &selection), vec![&results[0]]);

        let mut selection = Selection::new();
        selection.toggle(results[1].clone());
        selection.toggle(results[2].clone());

        let mut got = subject(&cursor, &selection);
        got.sort();
        let mut want = vec![&results[1], &results[2]];
        want.sort();
        assert_eq!(got, want);
    }

    #[test]
    fn a_disappearing_selected_item_shrinks_the_selection_silently() {
        let a = CardKey::Item(ItemId::from_str("a"));
        let b = CardKey::Item(ItemId::from_str("b"));
        let mut selection = Selection::new();
        selection.toggle(a.clone());
        selection.toggle(b.clone());

        selection.retain_survivors(std::slice::from_ref(&b));

        assert!(!selection.contains(&a));
        assert!(selection.contains(&b));
        assert_eq!(selection.members().count(), 1);
    }

    #[test]
    fn insert_and_delete_change_the_buffer_and_move_the_text_cursor() {
        let mut entry = Entry::new();

        entry.insert('h');
        entry.insert('i');
        assert_eq!(entry.buffer(), "hi");
        assert_eq!(entry.text_cursor(), 2);

        entry.move_left();
        assert_eq!(entry.text_cursor(), 1);

        entry.insert('!');
        assert_eq!(entry.buffer(), "h!i");
        assert_eq!(entry.text_cursor(), 2);

        entry.delete_backward();
        assert_eq!(entry.buffer(), "hi");
        assert_eq!(entry.text_cursor(), 1);

        entry.move_right();
        assert_eq!(entry.text_cursor(), 2);

        // No-ops past the ends.
        entry.move_right();
        assert_eq!(entry.text_cursor(), 2);
        entry.delete_backward();
        entry.delete_backward();
        entry.delete_backward();
        assert_eq!(entry.buffer(), "");
        assert_eq!(entry.text_cursor(), 0);
    }

    #[test]
    fn committing_a_pending_completion_replaces_exactly_the_declared_range() {
        let mut entry = Entry::new();
        entry.insert('a');
        entry.insert('p');
        entry.insert('p');
        entry.set_pending_completion(Some(PendingCompletion {
            candidate: "apple".to_string(),
            range: 0..3,
        }));

        let committed = entry.commit_pending_completion();

        assert!(committed);
        assert_eq!(entry.buffer(), "apple");
        assert_eq!(
            entry.text_cursor(),
            5,
            "cursor lands just past what was inserted"
        );
        assert!(
            entry.pending_completion().is_none(),
            "committing consumes the pending slot"
        );
    }

    #[test]
    fn committing_with_nothing_pending_does_nothing() {
        let mut entry = Entry::new();
        entry.insert('h');
        entry.insert('i');

        let committed = entry.commit_pending_completion();

        assert!(!committed);
        assert_eq!(
            entry.buffer(),
            "hi",
            "an honest no-op, the same as backspace on an empty tail"
        );
        assert_eq!(entry.text_cursor(), 2);
    }

    #[test]
    fn typing_clears_a_pending_completion_measured_against_the_old_buffer() {
        let mut entry = Entry::new();
        entry.insert('a');
        entry.set_pending_completion(Some(PendingCompletion {
            candidate: "apple".to_string(),
            range: 0..1,
        }));

        entry.insert('p');

        assert!(
            entry.pending_completion().is_none(),
            "a range measured against the pre-edit buffer must not survive the edit that invalidates it"
        );
    }

    #[test]
    fn intent_dispatch_routes_to_the_right_piece_of_state() {
        let ids: Vec<ItemId> = ["a", "b"].iter().map(|v| ItemId::from_str(v)).collect();
        let keys: Vec<CardKey> = ids.iter().cloned().map(CardKey::Item).collect();
        let items: Vec<manifold_vocab::Item> = ids
            .iter()
            .map(|id| manifold_vocab::Item {
                identity: id.clone(),
                kind: "Line".to_string(),
                facets: Default::default(),
                attributes: Default::default(),
                provenance: "test".to_string(),
                presentation_hints: manifold_vocab::PresentationHints::default(),
            })
            .collect();
        let mut interaction = Interaction::new();
        interaction.layers.top_mut().refresh_items("", items);

        interaction.handle(Intent::CursorDown);
        assert_eq!(interaction.layers.top().cursor().current(), Some(&keys[0]));

        interaction.handle(Intent::ToggleSelection);
        assert!(interaction.layers.top().selection().contains(&keys[0]));

        interaction.handle(Intent::Insert('x'));
        assert_eq!(interaction.layers.top().tail().buffer(), "x");

        // Accepted here, currently inert — all are handled one level up,
        // by `Core::handle_intent` (see `Interaction::handle`'s doc
        // comment).
        interaction.handle(Intent::Activate);
        interaction.handle(Intent::ShowActions);
        interaction.handle(Intent::Back);
        interaction.handle(Intent::Complete);
    }
}
