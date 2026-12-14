//! The Layer stack (§9.1): the navigation stack Core owns. A Layer has a
//! source, a Selection View, a surface, and escape semantics — this slice
//! builds the source (as `LayerKind`) and the Selection View (as a
//! per-Layer `Cursor` and `Selection`); the surface and full escape
//! semantics belong to §9.3/§9.4 and are not built here.
//!
//! **Layer is a closed set.** Four kinds, matched rather than driven by a
//! trait (§9.1's decision: Layer kinds cannot arrive from outside the
//! binary). Only Scope and Action carry behaviour in this slice —
//! Confirmation needs §11.3's argument resolution and Inspection needs
//! §13.1, and neither exists yet.
//!
//! **Cursor and Selection are keyed on `CardKey` (§3.3), not on one
//! Layer kind's content type.** A previous version made them generic and
//! instantiated a `Cursor<ItemId>` on a Scope layer and a `Cursor<ActionId>`
//! on an Action layer, on the theory that a Scope layer only ever holds
//! Items. That was wrong on its own terms: §2 says the Cursor is always
//! exactly one card, and §4.2 (Core-authored Controls), §9.1 (the Back
//! control) put non-Item cards in a
//! scope Layer's Selection View. A Cursor typed to `ItemId` cannot point
//! at any of those, so the mismatch was already present, not merely
//! future. Every `LayerKind` variant now shares one `Cursor`/`Selection`
//! shape; what still varies by kind, per §9.1, is only the *source* —
//! a Scope layer queries Providers, an Action layer holds bids.

use std::collections::{BTreeMap, BTreeSet};

use manifold_vocab::{
    Action, ActionId, ArgumentRequirement, CardKey, CommittedToken, Item, ItemId, LiveOrdering,
    PanelSpec, SectionId,
};

use crate::interaction::{Cursor, Entry, Selection, subject};

/// An incomplete invocation (§11.3): the action, fixed subject, and one
/// requirement Core still has to fill. A selection Layer and a confirmation
/// Layer carry the same value; neither has started the action yet.
///
/// `subject` is the full `Item`s, not `ItemId`s the way `LayerKind::Item`
/// stores its own fixed subject: an action Layer's items are always one
/// level beneath it, so `Core::activate_bid_action` can re-resolve them
/// from that fixed neighbour; a pending resolution may end up arbitrarily
/// many Layers deep once the user has drilled into several directories
/// looking for the right one, with nothing at a fixed relative depth to
/// re-resolve against. Storing the `Item`s directly is what makes "the
/// subject stays fixed" (§5.13) true regardless of how far this browses.
#[derive(Debug, Clone)]
pub struct PendingArgument {
    pub action: Action,
    /// The Adapter that authored this offer. This is Core routing metadata,
    /// retained across argument resolution so invocation never guesses (§4.3).
    pub adapter: usize,
    pub subject: Vec<Item>,
    pub requirement: ArgumentRequirement,
}

/// A Core-assembled promoted action (§11.2). The Item subject is retained so
/// cursor movement cannot change what direct activation acts on.
#[derive(Debug, Clone)]
pub struct PromotedAction {
    pub action: Action,
    pub adapter: usize,
    pub subject: Item,
    pub section: SectionId,
}

/// The relations an item Layer's related Items were reached through (§13.3),
/// in the order they were offered. Core keeps each relation's label so that
/// each is a section, and does not flatten what a Provider grouped.
#[derive(Debug, Clone, Default)]
pub struct Relations {
    labels: Vec<String>,
    under: BTreeMap<ItemId, usize>,
}

impl Relations {
    /// Splits `(relation label, Item)` pairs, which arrive grouped, into the
    /// Items in their order and the relations they are under.
    fn of(related: Vec<(String, Item)>) -> (Vec<Item>, Self) {
        let mut relations = Self::default();
        let mut items = Vec::new();
        for (label, item) in related {
            let index = match relations.labels.iter().position(|held| *held == label) {
                Some(index) => index,
                None => {
                    relations.labels.push(label);
                    relations.labels.len() - 1
                }
            };
            // An Item reached by two relations is listed once, under the first.
            if relations.under.contains_key(&item.identity) {
                continue;
            }
            relations.under.insert(item.identity.clone(), index);
            items.push(item);
        }
        (items, relations)
    }

    /// Which relation an Item is under, in offer order.
    pub(crate) fn of_item(&self, item: &ItemId) -> usize {
        self.under.get(item).copied().unwrap_or(usize::MAX)
    }

    pub(crate) fn label(&self, index: usize) -> Option<&str> {
        self.labels.get(index).map(String::as_str)
    }
}

/// What a Layer is showing (§9.1), and what its own Cursor and Selection
/// move over. An Action layer also carries the subject it was pushed for,
/// and a confirmation Layer carries its pending invocation and prompt;
/// both are fixed at push time (§4.4, §5.13) rather than recomputed later.
///
/// Every variant also carries its own `tail` (§12.3, §12.4): the Entry's
/// editable text belongs to whichever Layer is current, the same way its
/// Cursor and Selection do, so pushing a Layer starts a fresh one and
/// popping restores the one beneath exactly, never re-deriving it. A
/// Scope layer additionally carries `committed_token`, set once at push
/// time (see `Layer::scope_bound_to`) — the token that appears in the
/// Entry for having entered *this* Layer, `None` for the root and for a
/// Layer that is not container-bound.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone)]
pub enum LayerKind {
    Scope {
        items: Vec<Item>,
        promoted_actions: Vec<PromotedAction>,
        /// The rendered order of this Scope layer's non-Control cards. Core
        /// derives it from section assembly, then Cursor movement reuses it.
        display_order: Vec<CardKey>,
        /// Core-owned author indices, parallel to `items`. Item stays a shared
        /// vocabulary shape; its author is routing metadata, not provenance.
        authors: Vec<usize>,
        /// The Entry buffer text `items` was last searched for, if any.
        /// `None` until the first search. Re-query is warranted exactly
        /// when the current buffer differs from this (§7's "the query
        /// changed" row).
        searched_for: Option<String>,
        cursor: Cursor,
        selection: Selection,
        /// A container binding (§8.2): the item this Layer is drilled
        /// into, if any. `None` for the root and for a Layer pushed by
        /// typing a prefix — this is a narrowing *within* a Provider's
        /// scope, not the scope itself (§8, §8.2 keeps the two separate).
        /// Held as the whole `Item`, not just its `ItemId`: querying a
        /// container means handing it back to whichever Provider emitted
        /// it (§4.2), and that Provider reads the container's own
        /// attributes to know what to list — Core is not in a position
        /// to keep only the id and expect a Provider to look the rest
        /// back up.
        container: Option<Item>,
        /// The token committed by entering this Layer (§12.3, §12.4),
        /// asked of `container`'s own Provider once at push time — `None`
        /// alongside `container: None`, and also `None` if the Provider
        /// declined (no commit support). Lives beside `container` rather
        /// than being re-derived from it on every render, because asking
        /// again on every keystroke is exactly the precomputation §1.2
        /// and the Provider trait's own doc comment rule out.
        committed_token: Option<CommittedToken>,
        /// An argument resolution in progress on this Layer (§11.3),
        /// pushed in place of invoking an action directly because it
        /// declared a requirement Core could not yet fill in. `None` for
        /// every ordinary Scope layer — most never resolve anything.
        /// Carried forward unchanged onto a Layer pushed by drilling in
        /// from this one (`LayerStack::push_scope`'s own doc comment),
        /// so browsing several directories deep before picking a
        /// destination keeps filtering and keeps the same fixed subject
        /// throughout.
        pending: Option<PendingArgument>,
        tail: Entry,
    },
    /// `subject` is fixed at push time from the Layer beneath (§4.4: "An
    /// action Layer's subject is fixed at the moment it is pushed") —
    /// never recomputed from this Layer's own cursor, which points at an
    /// action card, not at the subject.
    Item {
        subject: Vec<ItemId>,
        actions: Vec<Action>,
        action_authors: BTreeMap<ActionId, usize>,
        related: Vec<Item>,
        /// The relations `related` came through, in the order they were
        /// offered, and which of them each Item is under (§13.3). A relation
        /// is a section of its own; an Item reached by two is under the first.
        relations: Relations,
        panel: PanelSpec,
        /// The subject as a chip (§12.4): committing an Item is the same
        /// kind of act as committing a Modifier or entering a container, so
        /// it is stored the same way and popped by the same means. `None`
        /// where the subject is several Items, which no one identity names.
        committed_token: Option<CommittedToken>,
        cursor: Cursor,
        selection: Selection,
        tail: Entry,
    },
    /// §11.4's confirmation Layer. The prompt belongs to this Layer until
    /// §9.4's context panel exists, when it moves there without changing
    /// the pending invocation or either Control.
    Confirmation {
        pending: PendingArgument,
        prompt: String,
        cursor: Cursor,
        selection: Selection,
        tail: Entry,
    },
    /// Not constructed in this slice: §13.1's inspection does not exist
    /// yet.
    Inspection {
        cursor: Cursor,
        selection: Selection,
        tail: Entry,
    },
}

/// One entry in the stack (§9.1, §2): a source, plus its own Cursor,
/// Selection and (for a Scope layer) result set — all folded into
/// `LayerKind` now, so that pushing a Layer cannot disturb the Layer
/// beneath it, and popping restores it exactly by never having touched
/// it (§7.1, §9.1's "no cache, no invalidation").
#[derive(Debug, Clone)]
pub struct Layer {
    kind: LayerKind,
    /// Providers still answering this listing (§7.1); stays with it on Back.
    pub(crate) awaiting: BTreeMap<usize, String>,
}

impl Layer {
    fn scope() -> Self {
        Self {
            awaiting: BTreeMap::new(),
            kind: LayerKind::Scope {
                items: Vec::new(),
                promoted_actions: Vec::new(),
                display_order: Vec::new(),
                authors: Vec::new(),
                searched_for: None,
                cursor: Cursor::new(),
                selection: Selection::new(),
                container: None,
                committed_token: None,
                pending: None,
                tail: Entry::new(),
            },
        }
    }

    /// A scope Layer bound to `container` (§8.2) — pushed when Core
    /// carries out a container-open action itself (§4, §11.1), never
    /// constructed by a Provider (§8.2: "Providers do not supply
    /// callbacks"). `committed_token` is whatever `container`'s own
    /// Provider answered when Core asked, at the moment of this push
    /// (§12.3, §12.4) — already resolved by the caller, not asked again
    /// here, since asking is a question this type has no way to route.
    /// `pending` carries forward an argument resolution in progress
    /// (§11.3) — `Some` when this push is itself a drill-in that happened
    /// while browsing for a destination, `None` for ordinary navigation
    /// (`LayerStack::push_scope`'s own doc comment).
    fn scope_bound_to(
        container: Item,
        committed_token: Option<CommittedToken>,
        pending: Option<PendingArgument>,
    ) -> Self {
        Self {
            awaiting: BTreeMap::new(),
            kind: LayerKind::Scope {
                items: Vec::new(),
                promoted_actions: Vec::new(),
                display_order: Vec::new(),
                authors: Vec::new(),
                searched_for: None,
                cursor: Cursor::new(),
                selection: Selection::new(),
                container: Some(container),
                committed_token,
                pending,
                tail: Entry::new(),
            },
        }
    }

    /// A scope Layer pushed to resolve `pending`'s own requirement
    /// (§11.3): unbound, exactly like the root — its candidates come from
    /// every Provider (`Core::render_scope`'s existing `search_all`),
    /// filtered down to items carrying `pending.required` before this
    /// Layer ever stores them (`Core::render_scope`'s new filtering
    /// step). Drilling from here binds it to a container the same way
    /// any Scope layer does (`scope_bound_to`), carrying `pending`
    /// forward unchanged.
    fn scope_pending(pending: PendingArgument) -> Self {
        Self {
            awaiting: BTreeMap::new(),
            kind: LayerKind::Scope {
                items: Vec::new(),
                promoted_actions: Vec::new(),
                display_order: Vec::new(),
                authors: Vec::new(),
                searched_for: None,
                cursor: Cursor::new(),
                selection: Selection::new(),
                container: None,
                committed_token: None,
                pending: Some(pending),
                tail: Entry::new(),
            },
        }
    }

    fn action(
        subject: Vec<ItemId>,
        actions: Vec<Action>,
        action_authors: BTreeMap<ActionId, usize>,
        related: Vec<(String, Item)>,
        panel: PanelSpec,
        committed_token: Option<CommittedToken>,
    ) -> Self {
        let (related, relations) = Relations::of(related);
        Self {
            awaiting: BTreeMap::new(),
            kind: LayerKind::Item {
                subject,
                actions,
                action_authors,
                related,
                relations,
                panel,
                committed_token,
                cursor: Cursor::new(),
                selection: Selection::new(),
                tail: Entry::new(),
            },
        }
    }

    fn new_confirmation(pending: PendingArgument, prompt: String) -> Self {
        Self {
            awaiting: BTreeMap::new(),
            kind: LayerKind::Confirmation {
                pending,
                prompt,
                cursor: Cursor::new(),
                selection: Selection::new(),
                tail: Entry::new(),
            },
        }
    }

    /// Shows `path` as the panel's picture, where this is an item Layer whose
    /// panel has a place for one. Whether anything changed.
    pub(crate) fn set_panel_picture(&mut self, path: &std::path::Path) -> bool {
        let LayerKind::Item { panel, .. } = &mut self.kind else {
            return false;
        };
        let Some(visual) = &mut panel.visual else {
            return false;
        };
        visual.prominence = manifold_vocab::VisualProminence::Prominent;
        visual.image.value = path.to_string_lossy().into_owned();
        true
    }

    pub fn kind(&self) -> &LayerKind {
        &self.kind
    }

    /// This Layer's own Cursor (§2, §9.1) — every kind carries one, so
    /// this always answers, never `Option`: §2 says the Cursor is always
    /// exactly one card, on whichever Layer is asking.
    pub fn cursor(&self) -> &Cursor {
        match &self.kind {
            LayerKind::Scope { cursor, .. } => cursor,
            LayerKind::Item { cursor, .. } => cursor,
            LayerKind::Confirmation { cursor, .. } => cursor,
            LayerKind::Inspection { cursor, .. } => cursor,
        }
    }

    /// This Layer's own Selection (§2, §9.1) — every kind carries one,
    /// for the same reason `cursor` always answers.
    pub fn selection(&self) -> &Selection {
        match &self.kind {
            LayerKind::Scope { selection, .. } => selection,
            LayerKind::Item { selection, .. } => selection,
            LayerKind::Confirmation { selection, .. } => selection,
            LayerKind::Inspection { selection, .. } => selection,
        }
    }

    /// This Layer's own result set (§9.1) — a Scope layer's last search,
    /// empty for every other kind. Never read back into a search call;
    /// only rendered and moved over.
    pub fn items(&self) -> &[Item] {
        match &self.kind {
            LayerKind::Scope { items, .. } => items,
            _ => &[],
        }
    }

    /// The relations an item Layer's related Items are under (§13.3).
    pub(crate) fn relations(&self) -> Option<&Relations> {
        match &self.kind {
            LayerKind::Item { relations, .. } => Some(relations),
            _ => None,
        }
    }

    /// The Items this Layer shows as cards a person can commit: a Scope layer's
    /// results, an item Layer's related Items. The same rule on either, so
    /// committing one is not a feature of one Layer kind (§12.4).
    pub fn shown_items(&self) -> &[Item] {
        match &self.kind {
            LayerKind::Scope { items, .. } => items,
            LayerKind::Item { related, .. } => related,
            _ => &[],
        }
    }

    /// Whether a fresh search is warranted for `buffer` (§7's "the query
    /// changed"): the first search ever, or the buffer no longer matches
    /// what `items` was searched for. `false` for every kind but Scope,
    /// since only a Scope layer ever searches.
    pub fn needs_search(&self, buffer: &str) -> bool {
        match &self.kind {
            LayerKind::Scope { searched_for, .. } => searched_for.as_deref() != Some(buffer),
            _ => false,
        }
    }

    /// Forces the next `needs_search` check to answer `true`, without the
    /// Entry buffer having changed (§7's "the query changed" row, met
    /// here by a different cause than a keystroke: §11's outcome
    /// mechanism reporting a subject gone). A no-op on every kind but
    /// Scope, the only kind that ever searches — this exists so
    /// `LayerStack::mark_scope_layers_stale` can call it uniformly across
    /// the whole stack without matching on kind itself.
    pub(crate) fn mark_stale(&mut self) {
        if let LayerKind::Scope { searched_for, .. } = &mut self.kind {
            *searched_for = None;
        }
    }

    /// This Layer's container binding (§8.2), if it is a Scope layer
    /// drilled into one. `None` for every other kind, and for a Scope
    /// layer with no binding — the root, or a Layer reached by typing a
    /// prefix (§8.1's qualifiers are a different narrowing, not this).
    /// Read by `Core::render_scope` to decide whether a re-query goes to
    /// `Provider::search` or `Provider::children`.
    pub fn container(&self) -> Option<&Item> {
        match &self.kind {
            LayerKind::Scope { container, .. } => container.as_ref(),
            _ => None,
        }
    }

    /// The token committed by entering this Layer (§12.3, §12.4), if any.
    /// `None` for the root, for a Confirmation or Inspection Layer, and for
    /// an Action Layer whose subject is not one Item. A Scope
    /// layer whose own Provider declined to commit is `None` too, exactly
    /// like `container` already can be `Some` while nothing was declared
    /// about it.
    pub fn committed_token(&self) -> Option<&CommittedToken> {
        match &self.kind {
            LayerKind::Scope {
                committed_token, ..
            }
            | LayerKind::Item {
                committed_token, ..
            } => committed_token.as_ref(),
            _ => None,
        }
    }

    /// The argument resolution this Layer exists to carry (§11.3), if
    /// any. `None` for every kind but a Scope layer pushed to resolve one
    /// — most Scope layers carry nothing here, the same as `container`.
    /// Read by `Core::render_scope` to filter this Layer's own items down
    /// to candidates, and by `Core::activate_in_scope` to know whether
    /// Enter should pick the cursor's card as the argument (§1.1, §11.3)
    /// rather than resolve a default action.
    pub fn pending_argument(&self) -> Option<&PendingArgument> {
        match &self.kind {
            LayerKind::Scope { pending, .. } => pending.as_ref(),
            _ => None,
        }
    }

    /// The incomplete invocation held by a confirmation Layer (§11.3),
    /// together with the Layer-owned prompt that will move to the context
    /// panel once that surface exists (§11.4).
    pub fn confirmation(&self) -> Option<(&PendingArgument, &str)> {
        match &self.kind {
            LayerKind::Confirmation {
                pending, prompt, ..
            } => Some((pending, prompt)),
            _ => None,
        }
    }

    /// This Layer's own editable tail (§2, §12.3) — every kind carries
    /// one, for the same reason `cursor` and `selection` always answer:
    /// the tail is Selection-View-adjacent state that belongs to whichever
    /// Layer is current, not a single buffer shared across the stack.
    pub fn tail(&self) -> &Entry {
        match &self.kind {
            LayerKind::Scope { tail, .. } => tail,
            LayerKind::Item { tail, .. } => tail,
            LayerKind::Confirmation { tail, .. } => tail,
            LayerKind::Inspection { tail, .. } => tail,
        }
    }

    /// Mutable access to this Layer's own tail (§12.3) — used by
    /// `Interaction::handle` to route typing to whichever Layer is
    /// current, and by `Core::set_buffer` for the non-interactive path.
    pub(crate) fn tail_mut(&mut self) -> &mut Entry {
        match &mut self.kind {
            LayerKind::Scope { tail, .. } => tail,
            LayerKind::Item { tail, .. } => tail,
            LayerKind::Confirmation { tail, .. } => tail,
            LayerKind::Inspection { tail, .. } => tail,
        }
    }

    /// Replaces this Layer's result set with `next`, reanchoring the
    /// Cursor by identity and shrinking the Selection to its survivors
    /// (§7.1) against the set being replaced — never by position, and
    /// never against anything but this Layer's own prior set. A no-op on
    /// anything but a Scope layer: only Core's `render_scope` calls this,
    /// and only while the top Layer is one.
    pub fn refresh_items(&mut self, buffer: &str, next: Vec<Item>) {
        self.refresh_authored_items(buffer, next.into_iter().map(|item| (0, item)).collect());
    }

    pub fn refresh_authored_items(&mut self, buffer: &str, next: Vec<(usize, Item)>) {
        let LayerKind::Scope {
            items,
            promoted_actions: _,
            display_order,
            authors,
            searched_for,
            cursor,
            selection,
            container: _,
            committed_token: _,
            pending: _,
            tail: _,
        } = &mut self.kind
        else {
            return;
        };
        let previous_keys: Vec<CardKey> = items
            .iter()
            .map(|item| CardKey::Item(item.identity.clone()))
            .collect();
        let next_ids: Vec<ItemId> = next.iter().map(|(_, item)| item.identity.clone()).collect();
        let next_keys: Vec<CardKey> = next_ids.iter().cloned().map(CardKey::Item).collect();
        cursor.reanchor(&previous_keys, &next_keys);
        selection.retain_survivors(&next_keys);
        *authors = next.iter().map(|(author, _)| *author).collect();
        *items = next.into_iter().map(|(_, item)| item).collect();
        *display_order = items
            .iter()
            .map(|item| CardKey::Item(item.identity.clone()))
            .collect();
        *searched_for = Some(buffer.to_string());
    }

    pub(crate) fn replace_promoted_actions(&mut self, actions: Vec<PromotedAction>) {
        if let LayerKind::Scope {
            promoted_actions, ..
        } = &mut self.kind
        {
            *promoted_actions = actions;
        }
    }

    pub(crate) fn replace_display_order(&mut self, keys: Vec<CardKey>) {
        if let LayerKind::Scope { display_order, .. } = &mut self.kind {
            *display_order = keys;
        }
    }

    pub(crate) fn promoted_actions(&self) -> &[PromotedAction] {
        match &self.kind {
            LayerKind::Scope {
                promoted_actions, ..
            } => promoted_actions,
            _ => &[],
        }
    }

    pub fn refresh_live_authored_items(
        &mut self,
        buffer: &str,
        replacements: Vec<(usize, Vec<Item>, LiveOrdering)>,
    ) {
        let LayerKind::Scope {
            items,
            display_order,
            authors,
            searched_for,
            cursor: _,
            selection,
            ..
        } = &mut self.kind
        else {
            return;
        };
        let previous: Vec<_> = authors.iter().copied().zip(items.iter().cloned()).collect();
        let mut next = previous;
        for (author, replacement, ordering) in replacements {
            if ordering == LiveOrdering::Volatile {
                next.retain(|(candidate, _)| *candidate != author);
                let insertion = next
                    .iter()
                    .rposition(|(candidate, _)| *candidate < author)
                    .map_or(0, |index| index + 1);
                next.splice(
                    insertion..insertion,
                    replacement.into_iter().map(|item| (author, item)),
                );
                continue;
            }
            let returned: BTreeSet<_> = replacement
                .iter()
                .map(|item| item.identity.clone())
                .collect();
            next.retain(|(candidate, item)| {
                *candidate != author || returned.contains(&item.identity)
            });
            for (rank, item) in replacement.iter().cloned().enumerate() {
                if let Some((owner, current)) = next
                    .iter_mut()
                    .find(|(_, current)| current.identity == item.identity)
                {
                    if *owner == author {
                        *current = item;
                    }
                    continue;
                }
                let later: BTreeSet<_> = replacement[rank + 1..]
                    .iter()
                    .map(|later| later.identity.clone())
                    .collect();
                let insertion = next
                    .iter()
                    .position(|(candidate, current)| {
                        *candidate == author && later.contains(&current.identity)
                    })
                    .unwrap_or_else(|| {
                        next.iter()
                            .rposition(|(candidate, _)| *candidate == author)
                            .map_or(next.len(), |index| index + 1)
                    });
                next.insert(insertion, (author, item));
            }
        }
        let next_keys: Vec<_> = next
            .iter()
            .map(|(_, item)| CardKey::Item(item.identity.clone()))
            .collect();
        selection.retain_survivors(&next_keys);
        *authors = next.iter().map(|(author, _)| *author).collect();
        *items = next.into_iter().map(|(_, item)| item).collect();
        *display_order = items
            .iter()
            .map(|item| CardKey::Item(item.identity.clone()))
            .collect();
        *searched_for = Some(buffer.to_string());
    }

    pub(crate) fn reanchor_cursor(&mut self, previous: &[CardKey]) {
        let next = self.own_keys();
        self.cursor_mut().reanchor(previous, &next);
    }

    /// Replaces this Layer's result set after its query changed (§7.1).
    /// The old cursor belonged to the abandoned query, so clearing it lets
    /// Core establish the first eligible card in the replacement.
    pub fn replace_items(&mut self, buffer: &str, next: Vec<Item>) {
        self.cursor_mut().clear();
        self.refresh_items(buffer, next);
    }

    pub fn replace_authored_items(&mut self, buffer: &str, next: Vec<(usize, Item)>) {
        self.cursor_mut().clear();
        self.refresh_authored_items(buffer, next);
    }

    pub(crate) fn item_authors(&self) -> &[usize] {
        match &self.kind {
            LayerKind::Scope { authors, .. } => authors,
            _ => &[],
        }
    }

    pub(crate) fn action_author(&self, action: &ActionId) -> Option<usize> {
        match &self.kind {
            LayerKind::Item { action_authors, .. } => action_authors.get(action).copied(),
            _ => None,
        }
    }

    /// The Subject (§2, §4.4) of *this* Layer's own Cursor and
    /// Selection, narrowed to items: §4.4's Subject is what an action
    /// targets, and only Items are ever targeted, so this filters
    /// `subject`'s `CardKey`s down to the `Item` variant rather than
    /// assuming the Cursor or Selection holds only items. On a Scope
    /// layer today that filter is a no-op — nothing but Items is in play
    /// until Controls exist (§4.2, §9.1) —
    /// and on an Action layer it always empties out, because that
    /// Layer's own Cursor/Selection move over its bid cards
    /// (`CardKey::Action`), which is a different thing from a Subject
    /// and also different from `LayerKind::Item`'s stored `subject`,
    /// the fixed target computed once from the Layer beneath at push
    /// time — not to be confused with either.
    pub fn item_subject(&self) -> Vec<&ItemId> {
        subject(self.cursor(), self.selection())
            .into_iter()
            .filter_map(|key| match key {
                CardKey::Item(id) => Some(id),
                CardKey::Action(_) | CardKey::Control(_) | CardKey::Modifier(_) => None,
            })
            .collect()
    }

    /// This Layer's own cards, before any Controls Core prepends (§4.2,
    /// §9.1): a Scope layer's result set, an Action layer's bid cards,
    /// nothing for the two kinds not built yet. Pulled out of
    /// `move_down`/`move_up` so both it and the Core-authored leading
    /// cards those two need combine in one place instead of two;
    /// `pub(crate)` because Core also needs it to establish a default
    /// Cursor (§2, §7.1) over the same combined list.
    pub(crate) fn own_keys(&self) -> Vec<CardKey> {
        match &self.kind {
            LayerKind::Scope { display_order, .. } => display_order.clone(),
            LayerKind::Item { .. } => self.cards().into_iter().map(|card| card.key()).collect(),
            LayerKind::Confirmation { .. } | LayerKind::Inspection { .. } => Vec::new(),
        }
    }

    /// The visible action cards, narrowed by this Action Layer's own tail.
    /// Core owns these cards, so it performs this small local match rather
    /// than asking a Provider to re-query them.
    pub(crate) fn cards(&self) -> Vec<ActionCard<'_>> {
        let LayerKind::Item {
            actions,
            related,
            relations,
            tail,
            ..
        } = &self.kind
        else {
            return Vec::new();
        };
        let query = tail.buffer().to_lowercase();
        let mut cards: Vec<_> = actions
            .iter()
            .map(ActionCard::Action)
            .chain(related.iter().map(ActionCard::Item))
            .filter(|card| card.label().to_lowercase().contains(&query))
            .collect();
        let listing = query.is_empty();
        cards.sort_by(|left, right| {
            let left_primary = left.label().to_lowercase();
            let right_primary = right.label().to_lowercase();
            // Actions are shown above what is related (§13.3), whatever the
            // query, and each relation is a section of its own in the order
            // it was offered, so the order the cursor walks is the order
            // drawn.
            let under = |card: &ActionCard| match card {
                ActionCard::Item(item) => Some(relations.of_item(&item.identity)),
                ActionCard::Action(_) => None,
            };
            let kinds = matches!(left, ActionCard::Item(_))
                .cmp(&matches!(right, ActionCard::Item(_)))
                .then_with(|| under(left).cmp(&under(right)));
            // Nothing typed: what is related stays in the order its Provider
            // resolved it, which is the order that means something (skin
            // tones in sequence, nearest neighbours first). Ranking is for
            // narrowing, and `sort_by` is stable so ties keep that order.
            if listing
                && matches!(left, ActionCard::Item(_))
                && matches!(right, ActionCard::Item(_))
            {
                return std::cmp::Ordering::Equal;
            }
            kinds
                .then_with(|| {
                    right_primary
                        .starts_with(&query)
                        .cmp(&left_primary.starts_with(&query))
                })
                .then_with(|| left_primary.len().cmp(&right_primary.len()))
                .then_with(|| left_primary.cmp(&right_primary))
                .then_with(|| left.label().cmp(right.label()))
        });
        cards
    }

    /// Mutable access to this Layer's own Cursor (§2, §9.1) — used by
    /// `move_down`/`move_up`/`*_between` below, and by Core when a
    /// Control it authored is activated (§4.2) and the Cursor needs to
    /// keep pointing at whatever survives.
    pub(crate) fn cursor_mut(&mut self) -> &mut Cursor {
        match &mut self.kind {
            LayerKind::Scope { cursor, .. } => cursor,
            LayerKind::Item { cursor, .. } => cursor,
            LayerKind::Confirmation { cursor, .. } => cursor,
            LayerKind::Inspection { cursor, .. } => cursor,
        }
    }

    fn move_down(&mut self) {
        let keys = self.own_keys();
        self.cursor_mut().move_down(&keys);
    }

    fn move_up(&mut self) {
        let keys = self.own_keys();
        self.cursor_mut().move_up(&keys);
    }

    /// Same as `move_down`, but with Core's own Controls (§4.2, §9.1)
    /// prepended ahead of this Layer's own cards before the Cursor moves
    /// over them — Back is placed first (§10.6), so the Cursor must be
    /// able to reach it the same way it reaches anything else. `leading`
    /// is empty on every Layer that gets no Controls, which makes this
    /// identical to `move_down` in that case.
    pub(crate) fn move_down_between(&mut self, leading: &[CardKey], trailing: &[CardKey]) {
        let mut keys = leading.to_vec();
        keys.extend(self.own_keys());
        keys.extend_from_slice(trailing);
        self.cursor_mut().move_down(&keys);
    }

    pub(crate) fn move_up_between(&mut self, leading: &[CardKey], trailing: &[CardKey]) {
        let mut keys = leading.to_vec();
        keys.extend(self.own_keys());
        keys.extend_from_slice(trailing);
        self.cursor_mut().move_up(&keys);
    }

    /// `move_down_between` / `move_up_between`, wrapping at either end.
    pub(crate) fn cycle_between(
        &mut self,
        leading: &[CardKey],
        trailing: &[CardKey],
        delta: isize,
    ) {
        let mut keys = leading.to_vec();
        keys.extend(self.own_keys());
        keys.extend_from_slice(trailing);
        if delta >= 0 {
            self.cursor_mut().cycle_down(&keys);
        } else {
            self.cursor_mut().cycle_up(&keys);
        }
    }

    /// Toggles the Cursor's card into or out of the Selection — but only
    /// when it is an Item. §4.4 makes the Subject the Selection-or-Cursor,
    /// and the Subject is items (`Layer::item_subject`); a Selection
    /// holding an Action or a Control would have nothing for an action to
    /// act on. Rather than reject that with an error, toggling on a
    /// non-Item card does nothing, the same way backspace on an empty tail
    /// does nothing: the operation has no meaning there, not a meaning
    /// that failed.
    fn deselect(&mut self, keys: &[CardKey]) {
        let (LayerKind::Scope { selection, .. }
        | LayerKind::Item { selection, .. }
        | LayerKind::Confirmation { selection, .. }
        | LayerKind::Inspection { selection, .. }) = &mut self.kind;
        for key in keys {
            if selection.contains(key) {
                selection.toggle(key.clone());
            }
        }
    }

    fn toggle_selection(&mut self) {
        match &mut self.kind {
            LayerKind::Scope {
                cursor, selection, ..
            }
            | LayerKind::Item {
                cursor, selection, ..
            }
            | LayerKind::Confirmation {
                cursor, selection, ..
            }
            | LayerKind::Inspection {
                cursor, selection, ..
            } => {
                if let Some(key @ CardKey::Item(_)) = cursor.current().cloned() {
                    selection.toggle(key);
                }
            }
        }
    }
}

pub(crate) enum ActionCard<'a> {
    Action(&'a Action),
    Item(&'a Item),
}

impl ActionCard<'_> {
    pub(crate) fn key(&self) -> CardKey {
        match self {
            Self::Action(action) => CardKey::Action(action.id.clone()),
            Self::Item(item) => CardKey::Item(item.identity.clone()),
        }
    }

    pub(crate) fn label(&self) -> &str {
        match self {
            Self::Action(action) => &action.label,
            Self::Item(item) => &item.presentation_hints.primary,
        }
    }
}

/// Escape semantics (§9.1): what happened when `LayerStack::pop` was
/// asked to act.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PopOutcome {
    Popped,
    /// The stack had only its root. Popping the root exits (§9.1) —
    /// signalled here rather than decided, because deciding how a
    /// Frontend shuts down is not Core's to make.
    ExitedAtRoot,
}

/// The navigation stack (§9.1). Never empty: constructed with one Scope
/// layer as its root, and `pop` refuses to remove it — "the stack has a
/// root" is an invariant of this type, not a case every caller must
/// remember to check.
#[derive(Debug, Clone)]
pub struct LayerStack {
    stack: Vec<Layer>,
}

impl LayerStack {
    /// The author of the listing that offered `identity`, and the text typed
    /// on it: the topmost result list holding it. A list picking an argument
    /// offers destinations, not choices of its own.
    pub(crate) fn listing_of(&self, identity: &ItemId) -> Option<(usize, &str)> {
        self.stack
            .iter()
            .rev()
            .filter(|layer| layer.pending_argument().is_none())
            .find_map(|layer| {
                let at = layer
                    .items()
                    .iter()
                    .position(|item| item.identity == *identity)?;
                Some((*layer.item_authors().get(at)?, layer.tail().buffer()))
            })
    }

    pub fn new() -> Self {
        Self {
            stack: vec![Layer::scope()],
        }
    }

    pub fn depth(&self) -> usize {
        self.stack.len()
    }

    pub fn top(&self) -> &Layer {
        self.stack
            .last()
            .expect("the root Layer is never popped, so the stack is never empty")
    }

    /// Mutable access to the top Layer (§9.1) — used by `Core::render` to
    /// replace a Scope layer's result set in place, so the Layer beneath
    /// an action Layer keeps its own copy across a push and pop rather
    /// than Core holding one centrally.
    pub(crate) fn top_mut(&mut self) -> &mut Layer {
        self.stack
            .last_mut()
            .expect("the root Layer is never popped, so the stack is never empty")
    }

    /// Pushes an action Layer (§9.1) whose subject and cards are fixed at
    /// this moment, from the Layer beneath (§4.4, §5.13) — never
    /// recomputed later from a Layer that may have moved on.
    pub fn push_item_layer(&mut self, subject: Vec<ItemId>, actions: Vec<Action>) {
        self.push_item_layer_with_relations(
            subject,
            actions,
            BTreeMap::new(),
            Vec::new(),
            PanelSpec {
                heading: manifold_vocab::PanelValue {
                    value: String::new(),
                    binding: None,
                },
                visual: None,
                fields: Vec::new(),
            },
            None,
        );
    }

    pub fn push_item_layer_with_relations(
        &mut self,
        subject: Vec<ItemId>,
        actions: Vec<Action>,
        action_authors: BTreeMap<ActionId, usize>,
        related: Vec<(String, Item)>,
        panel: PanelSpec,
        committed_token: Option<CommittedToken>,
    ) {
        self.stack.push(Layer::action(
            subject,
            actions,
            action_authors,
            related,
            panel,
            committed_token,
        ));
    }

    /// Pushes a scope Layer bound to `container` (§8.2) — drilling in.
    /// Its result set starts empty and unsearched, the same as any fresh
    /// Layer; the first `render` after this call is what actually lists
    /// `container`'s children (§7's "the query changed" row covers the
    /// first search too). `committed_token` is `container`'s commit
    /// answer, already resolved by the caller (§12.3, §12.4) — this
    /// method only stores it, alongside a fresh, empty tail (§12.3's
    /// "entering a container leaves the parent's tail behind and starts
    /// the child with an empty one").
    ///
    /// `pending` is the argument resolution in progress on the Layer
    /// being drilled from, if any (§11.3) — the caller reads it off that
    /// Layer via `Layer::pending_argument` and passes it straight
    /// through, so a person browsing several directories deep while
    /// picking a destination keeps the same fixed subject and the same
    /// facet filter at every depth. `None` for ordinary navigation, which
    /// is most of it.
    pub fn push_scope(
        &mut self,
        container: Item,
        committed_token: Option<CommittedToken>,
        pending: Option<PendingArgument>,
    ) {
        self.stack
            .push(Layer::scope_bound_to(container, committed_token, pending));
    }

    /// Pushes an unbound Scope layer for a committed request Modifier. The
    /// token is the Layer's identity; the parent retains its editable text so
    /// the ordinary pop restores it without a second uncommit mechanism.
    /// `pending` carries an argument resolution forward (§11.3), so a
    /// Modifier committed while choosing an argument narrows that picker
    /// rather than abandoning its incomplete invocation.
    pub fn push_scope_with_token(
        &mut self,
        committed_token: CommittedToken,
        pending: Option<PendingArgument>,
    ) {
        self.stack.push(Layer {
            awaiting: BTreeMap::new(),
            kind: LayerKind::Scope {
                items: Vec::new(),
                promoted_actions: Vec::new(),
                display_order: Vec::new(),
                authors: Vec::new(),
                searched_for: None,
                cursor: Cursor::new(),
                selection: Selection::new(),
                container: None,
                committed_token: Some(committed_token),
                pending,
                tail: Entry::new(),
            },
        });
    }

    /// Pushes a scope Layer to resolve `pending`'s own requirement
    /// (§11.3) — Core's response to activating an action whose
    /// `Action::argument` is `Some`: instead of invoking, a Layer opens
    /// constrained to candidates carrying `pending.required`, with
    /// `pending.action` and `pending.subject` fixed for whenever a
    /// candidate is picked (`Core::show_actions`'s pending arm).
    pub fn push_scope_for_pending(&mut self, pending: PendingArgument) {
        self.stack.push(Layer::scope_pending(pending));
    }

    /// Pushes the flow Layer that resolves a confirmation requirement
    /// (§9.1, §11.3). The pending invocation is fixed before this point;
    /// Confirm fills it and Cancel simply drops this Layer.
    pub fn push_confirmation(&mut self, pending: PendingArgument, prompt: String) {
        self.stack.push(Layer::new_confirmation(pending, prompt));
    }

    /// Escape pops; popping the root exits (§9.1) — uniform, no special
    /// case for how the session began.
    pub fn pop(&mut self) -> PopOutcome {
        if self.stack.len() == 1 {
            return PopOutcome::ExitedAtRoot;
        }
        self.stack.pop();
        PopOutcome::Popped
    }

    /// Pops every Layer atop the stack whose fixed subject (§4.4, §5.13)
    /// is entirely contained in `gone` (§11's last paragraph: an
    /// Integrator reported a subject vanished, and this is the one place
    /// Core acts on that). Only an Action layer ever has a fixed subject
    /// to compare against — `LayerKind::Item`'s own doc comment — so
    /// every other kind is left alone and this stops there. Loops rather
    /// than popping once: nothing built yet stacks two Action layers, but
    /// nothing here assumes that either. Uses the ordinary `pop` this
    /// type already exposes (§9.1) — not a second path to the same
    /// effect. Returns whether anything was popped, so a caller knows
    /// whether the eager re-query in `mark_scope_layers_stale` is even
    /// warranted.
    pub(crate) fn pop_layers_with_subject(&mut self, gone: &BTreeSet<ItemId>) -> bool {
        let mut popped_any = false;
        loop {
            let should_pop = match self.top().kind() {
                LayerKind::Item { subject, .. } => {
                    !subject.is_empty() && subject.iter().all(|id| gone.contains(id))
                }
                _ => false,
            };
            if !should_pop {
                break;
            }
            self.pop();
            popped_any = true;
        }
        popped_any
    }

    /// Clears every Scope layer's captured result set as stale (§7.1,
    /// §11's popping section): the Layer just landed on gets the
    /// re-query this makes possible on the very next render — already
    /// scheduled by whoever calls this, so "immediately" costs nothing
    /// extra here — and every deeper Layer gets the same flag without
    /// being asked to re-query yet, since nothing is looking at it.
    /// Re-running the whole stack here would consult a Provider for
    /// Layers nobody has reached (§7.1's own reasoning against that).
    pub(crate) fn mark_scope_layers_stale(&mut self) {
        for layer in &mut self.stack {
            layer.mark_stale();
        }
    }

    pub fn move_down(&mut self) {
        self.top_mut().move_down();
    }

    pub fn move_up(&mut self) {
        self.top_mut().move_up();
    }

    /// A move that wraps, over the top Layer's own cards.
    pub fn cycle(&mut self, delta: isize) {
        self.top_mut().cycle_between(&[], &[], delta);
    }

    /// Same as `move_down`/`move_up`, but with Core's own Controls
    /// prepended ahead of the top Layer's own cards (§4.2, §9.1) — see
    /// `Layer::move_down_between`. Only Core calls these: computing
    /// `leading` needs the Providers Core holds, which this type does
    /// not.
    pub(crate) fn move_down_between(&mut self, leading: &[CardKey], trailing: &[CardKey]) {
        self.top_mut().move_down_between(leading, trailing);
    }

    pub(crate) fn move_up_between(&mut self, leading: &[CardKey], trailing: &[CardKey]) {
        self.top_mut().move_up_between(leading, trailing);
    }

    pub(crate) fn cycle_between(
        &mut self,
        leading: &[CardKey],
        trailing: &[CardKey],
        delta: isize,
    ) {
        self.top_mut().cycle_between(leading, trailing, delta);
    }

    /// The Layer beneath the top (§9.1) — the destination a Back Control
    /// on the top Layer would return to. `None` only when the top is the
    /// root, where nothing is beneath it; a caller asking this for a
    /// container-bound top Layer always gets `Some`, since a
    /// container-bound Layer is never the root (§9.1's own root/spatial
    /// distinction).
    pub fn beneath_top(&self) -> Option<&Layer> {
        if self.stack.len() < 2 {
            return None;
        }
        self.stack.get(self.stack.len() - 2)
    }

    /// Mutable access to the Layer beneath the top. Only Core uses this
    /// after completion pushes a Layer, to restore that Layer's
    /// pre-completion tail.
    pub(crate) fn beneath_top_mut(&mut self) -> Option<&mut Layer> {
        if self.stack.len() < 2 {
            return None;
        }
        let index = self.stack.len() - 2;
        self.stack.get_mut(index)
    }

    /// Unmarks `keys` in the top Layer's Selection (§4.4).
    pub(crate) fn deselect(&mut self, keys: &[CardKey]) {
        self.top_mut().deselect(keys);
    }

    pub fn toggle_selection(&mut self) {
        self.top_mut().toggle_selection();
    }

    /// Every committed token currently visible in the Entry (§12.3,
    /// §12.4), root to top, in the order the stack holds them. Walking
    /// the stack fresh each time is sufficient — and correct — because
    /// popping a Layer already discards its own `committed_token` with it
    /// (`pop` simply drops the `Layer`), so there is no separate list to
    /// keep in sync with the stack: the stack *is* the list.
    pub fn committed_tokens(&self) -> Vec<CommittedToken> {
        self.stack
            .iter()
            .filter_map(|layer| layer.committed_token().cloned())
            .collect()
    }

    pub fn committed_modifiers(&self) -> Vec<manifold_vocab::ModifierId> {
        // §11.3: a destination picker answers "where does this go", not
        // the search that led to the action. Its pending Layer is therefore
        // the argument-resolution boundary: modifiers below it do not
        // narrow the picker, while modifiers committed above it remain
        // active within the resolution. Without a pending Layer, ordinary
        // Scope Layers retain every committed Modifier below them.
        let start = self
            .stack
            .iter()
            .position(|layer| layer.pending_argument().is_some())
            .unwrap_or(0);
        self.stack[start..]
            .iter()
            .filter_map(|layer| layer.committed_token())
            .filter_map(|token| match &token.key {
                CardKey::Modifier(id) => Some(id.clone()),
                CardKey::Item(_) | CardKey::Action(_) | CardKey::Control(_) => None,
            })
            .collect()
    }
}

impl Default for LayerStack {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use manifold_vocab::ActionId;

    fn ids(values: &[&str]) -> Vec<ItemId> {
        values.iter().map(|v| ItemId::from_str(v)).collect()
    }

    fn item_keys(values: &[&str]) -> Vec<CardKey> {
        ids(values).into_iter().map(CardKey::Item).collect()
    }

    fn items(names: &[&str]) -> Vec<Item> {
        names
            .iter()
            .map(|name| Item {
                identity: ItemId::from_str(name),
                kind: "Line".to_string(),
                facets: Default::default(),
                attributes: Default::default(),
                provenance: "test".to_string(),
                presentation_hints: manifold_vocab::PresentationHints {
                    found_in: None,
                    gauges: Default::default(),
                    glyph: ">".to_string(),
                    primary: name.to_string(),
                    supporting: Vec::new(),
                    bound_slots: Vec::new(),
                    trailing: Vec::new(),
                    visual: None,
                },
            })
            .collect()
    }

    #[test]
    fn a_new_stack_has_one_scope_layer_at_the_root() {
        let stack = LayerStack::new();
        assert_eq!(stack.depth(), 1);
        assert!(matches!(stack.top().kind(), LayerKind::Scope { .. }));
    }

    #[test]
    fn popping_the_root_signals_exit_rather_than_emptying_the_stack() {
        let mut stack = LayerStack::new();
        assert_eq!(stack.pop(), PopOutcome::ExitedAtRoot);
        assert_eq!(stack.depth(), 1, "the root must still be there");
    }

    #[test]
    fn pushing_and_popping_an_action_layer_restores_the_scope_layers_cursor() {
        let results = ids(&["a", "b", "c"]);
        let keys = item_keys(&["a", "b", "c"]);
        let mut stack = LayerStack::new();
        stack.top_mut().refresh_items("", items(&["a", "b", "c"]));
        stack.move_down(); // scope cursor -> a
        stack.move_down(); // scope cursor -> b
        assert_eq!(stack.top().cursor().current(), Some(&keys[1]));

        stack.push_item_layer(vec![results[1].clone()], Vec::new());
        assert_eq!(stack.depth(), 2);
        assert_eq!(
            stack.top().cursor().current(),
            None,
            "a fresh Layer starts with its own cursor"
        );

        assert_eq!(stack.pop(), PopOutcome::Popped);
        assert_eq!(stack.depth(), 1);
        assert_eq!(
            stack.top().cursor().current(),
            Some(&keys[1]),
            "the scope Layer's cursor must be exactly where it was left"
        );
    }

    #[test]
    fn moving_in_an_action_layer_does_not_move_the_scope_layer_beneath() {
        let results = ids(&["a", "b", "c"]);
        let keys = item_keys(&["a", "b", "c"]);
        let mut stack = LayerStack::new();
        stack.top_mut().refresh_items("", items(&["a", "b", "c"]));
        stack.move_down(); // scope cursor -> a

        stack.push_item_layer(vec![results[0].clone()], Vec::new());
        stack.move_down(); // moves the action Layer's own (empty) cursor

        stack.pop();
        assert_eq!(
            stack.top().cursor().current(),
            Some(&keys[0]),
            "the scope Layer's cursor must be untouched by movement in the Layer above it"
        );
    }

    #[test]
    fn an_action_layers_subject_is_fixed_regardless_of_what_the_layer_beneath_does_next() {
        let results = ids(&["a", "b", "c"]);
        let mut stack = LayerStack::new();
        stack.top_mut().refresh_items("", items(&["a", "b", "c"]));
        stack.move_down(); // scope cursor -> a

        stack.push_item_layer(vec![results[0].clone()], Vec::new());

        let LayerKind::Item { subject, .. } = stack.top().kind() else {
            panic!("expected an Action layer");
        };
        assert_eq!(subject, &vec![results[0].clone()]);
    }

    #[test]
    fn an_action_layers_items_and_subject_are_unaffected_by_its_own_cursor_moving() {
        let results = ids(&["a", "b", "c"]);
        let mut stack = LayerStack::new();
        stack.top_mut().refresh_items("", items(&["a", "b", "c"]));
        stack.move_down(); // scope cursor -> a

        let actions = vec![Action {
            id: ActionId::from_str("copy"),
            label: "Copy".to_string(),
            glyph: ">".to_string(),
            performer: manifold_vocab::Performer::Integrator,
            disposition: manifold_vocab::Disposition::Stay,
            exposure: manifold_vocab::Exposure::ActionLayer,
            premises: Vec::new(),
            unavailable: None,
            argument: None,
        }];
        stack.push_item_layer(vec![results[0].clone()], actions.clone());

        stack.move_down(); // moves the action Layer's own cursor over its bid cards
        stack.toggle_selection();

        let LayerKind::Item {
            subject,
            actions: bid,
            ..
        } = stack.top().kind()
        else {
            panic!("expected an Action layer");
        };
        assert_eq!(
            subject,
            &vec![results[0].clone()],
            "the fixed subject must not change"
        );
        assert_eq!(bid, &actions, "the fixed bid cards must not change");
    }

    #[test]
    fn an_action_id_and_an_item_id_with_the_same_bytes_produce_different_cursor_positions() {
        let mut stack = LayerStack::new();
        stack.push_item_layer(
            Vec::new(),
            vec![Action {
                id: ActionId::from_str("a"),
                label: "A".to_string(),
                glyph: ">".to_string(),
                performer: manifold_vocab::Performer::Integrator,
                disposition: manifold_vocab::Disposition::Stay,
                exposure: manifold_vocab::Exposure::ActionLayer,
                premises: Vec::new(),
                unavailable: None,
                argument: None,
            }],
        );
        stack.move_down(); // action cursor -> CardKey::Action(ActionId::from_str("a"))

        // `CardKey::Action(ActionId::from_str("a"))` and
        // `CardKey::Item(ItemId::from_str("a"))` carry identical bytes but
        // are different `CardKey` variants (§3.3: an Action is not an
        // Item), so the Cursor built from bid cards must not compare equal
        // to one built from an Item of the same name.
        assert_eq!(
            stack.top().cursor().current(),
            Some(&CardKey::Action(ActionId::from_str("a")))
        );
        assert_ne!(
            stack.top().cursor().current(),
            Some(&CardKey::Item(ItemId::from_str("a")))
        );
    }

    #[test]
    fn toggling_selection_on_a_control_changes_nothing() {
        let mut stack = LayerStack::new();
        let leading = vec![CardKey::Control(manifold_vocab::ControlId::from_str(
            "back",
        ))];
        stack.move_down_between(&leading, &[]); // cursor -> Back
        assert_eq!(stack.top().cursor().current(), Some(&leading[0]));

        stack.toggle_selection();

        // §4.4: a Selection feeds the Subject, and the Subject is items.
        // Toggling on a Control has nothing to feed, so it is a no-op —
        // not an error, the same way backspace on an empty tail does
        // nothing.
        assert!(stack.top().selection().is_empty());
    }

    #[test]
    fn toggling_selection_on_an_action_inside_an_action_layer_changes_nothing() {
        let mut stack = LayerStack::new();
        stack.push_item_layer(
            Vec::new(),
            vec![Action {
                id: ActionId::from_str("a"),
                label: "A".to_string(),
                glyph: ">".to_string(),
                performer: manifold_vocab::Performer::Integrator,
                disposition: manifold_vocab::Disposition::Stay,
                exposure: manifold_vocab::Exposure::ActionLayer,
                premises: Vec::new(),
                unavailable: None,
                argument: None,
            }],
        );
        stack.move_down(); // action cursor -> CardKey::Action(ActionId::from_str("a"))

        stack.toggle_selection();

        assert!(
            stack.top().selection().is_empty(),
            "an Action has nothing for a Subject to feed"
        );
    }

    #[test]
    fn toggling_selection_on_an_item_still_works() {
        let mut stack = LayerStack::new();
        stack.top_mut().refresh_items("", items(&["a", "b"]));
        stack.move_down(); // scope cursor -> a

        stack.toggle_selection();

        assert!(stack.top().selection().contains(&item_keys(&["a"])[0]));
    }

    #[test]
    fn two_selected_items_still_form_a_subject_of_two() {
        let mut stack = LayerStack::new();
        stack.top_mut().refresh_items("", items(&["a", "b", "c"]));
        stack.move_down(); // scope cursor -> a
        stack.toggle_selection();
        stack.move_down(); // scope cursor -> b
        stack.toggle_selection();

        let subject = stack.top().item_subject();
        assert_eq!(subject.len(), 2);
        assert!(subject.contains(&&ItemId::from_str("a")));
        assert!(subject.contains(&&ItemId::from_str("b")));
    }
}
