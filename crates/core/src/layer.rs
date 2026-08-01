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
//! **Cursor and Selection are generic over the key type** (`crate::interaction`),
//! and each `LayerKind` variant owns one instantiated for its own content:
//! a Scope layer's Cursor is a `Cursor<ItemId>`, because it moves over
//! Items; an Action layer's is a `Cursor<ActionId>`, because it moves
//! over its own bid cards. This used to be a single `Cursor<ItemId>` on
//! `Layer` itself, with an Action layer's cards standing in behind an
//! `ItemId` built from their `id` string — a misuse §3.3 rules out
//! (an Action is not an Item), made visible once `ActionId` existed to
//! contrast it with. Folding the Cursor and Selection into the variant
//! that owns the content they move over is what makes the mismatch a
//! compile error instead of a convention.

use manifold_vocab::{Action, ActionId, Item, ItemId};

use crate::interaction::{Cursor, Selection, subject};

/// What a Layer is showing (§9.1), and what its own Cursor and Selection
/// move over. Scope and Confirmation and Inspection carry nothing extra
/// beyond that; an Action layer also carries the subject it was pushed
/// for, because it is fixed at push time (§4.4, §5.13) rather than
/// recomputed later.
#[derive(Debug, Clone)]
pub enum LayerKind {
    Scope {
        items: Vec<Item>,
        /// The Entry buffer text `items` was last searched for, if any.
        /// `None` until the first search. Re-query is warranted exactly
        /// when the current buffer differs from this (§7's "the query
        /// changed" row).
        searched_for: Option<String>,
        cursor: Cursor<ItemId>,
        selection: Selection<ItemId>,
    },
    /// `subject` is fixed at push time from the Layer beneath (§4.4: "An
    /// action Layer's subject is fixed at the moment it is pushed") —
    /// never recomputed from this Layer's own cursor, which points at an
    /// action card, not at the subject.
    Action {
        subject: Vec<ItemId>,
        actions: Vec<Action>,
        cursor: Cursor<ActionId>,
        selection: Selection<ActionId>,
    },
    /// Not constructed in this slice: §11.3's argument resolution does
    /// not exist yet.
    Confirmation,
    /// Not constructed in this slice: §13.1's inspection does not exist
    /// yet.
    Inspection,
}

/// One entry in the stack (§9.1, §2): a source, plus its own Cursor,
/// Selection and (for a Scope layer) result set — all folded into
/// `LayerKind` now, so that pushing a Layer cannot disturb the Layer
/// beneath it, and popping restores it exactly by never having touched
/// it (§7.1, §9.1's "no cache, no invalidation").
#[derive(Debug, Clone)]
pub struct Layer {
    kind: LayerKind,
}

impl Layer {
    fn scope() -> Self {
        Self {
            kind: LayerKind::Scope {
                items: Vec::new(),
                searched_for: None,
                cursor: Cursor::new(),
                selection: Selection::new(),
            },
        }
    }

    fn action(subject: Vec<ItemId>, actions: Vec<Action>) -> Self {
        Self {
            kind: LayerKind::Action {
                subject,
                actions,
                cursor: Cursor::new(),
                selection: Selection::new(),
            },
        }
    }

    pub fn kind(&self) -> &LayerKind {
        &self.kind
    }

    /// This Layer's own Cursor over `ItemId` — present only on a Scope
    /// layer, the only kind whose content is addressed by one.
    pub fn item_cursor(&self) -> Option<&Cursor<ItemId>> {
        match &self.kind {
            LayerKind::Scope { cursor, .. } => Some(cursor),
            _ => None,
        }
    }

    /// This Layer's own Selection over `ItemId` — present only on a
    /// Scope layer.
    pub fn item_selection(&self) -> Option<&Selection<ItemId>> {
        match &self.kind {
            LayerKind::Scope { selection, .. } => Some(selection),
            _ => None,
        }
    }

    /// This Layer's own Cursor over `ActionId` — present only on an
    /// Action layer.
    pub fn action_cursor(&self) -> Option<&Cursor<ActionId>> {
        match &self.kind {
            LayerKind::Action { cursor, .. } => Some(cursor),
            _ => None,
        }
    }

    /// This Layer's own Selection over `ActionId` — present only on an
    /// Action layer.
    pub fn action_selection(&self) -> Option<&Selection<ActionId>> {
        match &self.kind {
            LayerKind::Action { selection, .. } => Some(selection),
            _ => None,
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

    /// Replaces this Layer's result set with `next`, reanchoring the
    /// Cursor by identity and shrinking the Selection to its survivors
    /// (§7.1) against the set being replaced — never by position, and
    /// never against anything but this Layer's own prior set. A no-op on
    /// anything but a Scope layer: only Core's `render_scope` calls this,
    /// and only while the top Layer is one.
    pub fn refresh_items(&mut self, buffer: &str, next: Vec<Item>) {
        let LayerKind::Scope {
            items,
            searched_for,
            cursor,
            selection,
        } = &mut self.kind
        else {
            return;
        };
        let previous_ids: Vec<ItemId> = items.iter().map(|item| item.identity.clone()).collect();
        let next_ids: Vec<ItemId> = next.iter().map(|item| item.identity.clone()).collect();
        cursor.reanchor(&previous_ids, &next_ids);
        selection.retain_survivors(&next_ids);
        *items = next;
        *searched_for = Some(buffer.to_string());
    }

    /// The Subject (§2, §4.4) of *this* Layer's own Cursor and
    /// Selection — meaningful only for a Scope layer, since §4.4's
    /// Subject is what an action targets, and only Items are ever
    /// targeted. Empty for every other kind: an Action layer's own
    /// Cursor/Selection move over its bid cards (`action_cursor`,
    /// `action_selection`), which is a different thing from a Subject
    /// and also different from `LayerKind::Action`'s stored `subject`,
    /// the fixed target computed once from the Layer beneath at push
    /// time — not to be confused with either.
    pub fn item_subject(&self) -> Vec<&ItemId> {
        match &self.kind {
            LayerKind::Scope { cursor, selection, .. } => subject(cursor, selection),
            _ => Vec::new(),
        }
    }

    fn move_down(&mut self) {
        match &mut self.kind {
            LayerKind::Scope { items, cursor, .. } => {
                let ids: Vec<ItemId> = items.iter().map(|item| item.identity.clone()).collect();
                cursor.move_down(&ids);
            }
            LayerKind::Action { actions, cursor, .. } => {
                let ids: Vec<ActionId> = actions.iter().map(|action| action.id.clone()).collect();
                cursor.move_down(&ids);
            }
            LayerKind::Confirmation | LayerKind::Inspection => {}
        }
    }

    fn move_up(&mut self) {
        match &mut self.kind {
            LayerKind::Scope { items, cursor, .. } => {
                let ids: Vec<ItemId> = items.iter().map(|item| item.identity.clone()).collect();
                cursor.move_up(&ids);
            }
            LayerKind::Action { actions, cursor, .. } => {
                let ids: Vec<ActionId> = actions.iter().map(|action| action.id.clone()).collect();
                cursor.move_up(&ids);
            }
            LayerKind::Confirmation | LayerKind::Inspection => {}
        }
    }

    fn toggle_selection(&mut self) {
        match &mut self.kind {
            LayerKind::Scope { cursor, selection, .. } => {
                if let Some(id) = cursor.current().cloned() {
                    selection.toggle(id);
                }
            }
            LayerKind::Action { cursor, selection, .. } => {
                if let Some(id) = cursor.current().cloned() {
                    selection.toggle(id);
                }
            }
            LayerKind::Confirmation | LayerKind::Inspection => {}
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
    pub fn new() -> Self {
        Self { stack: vec![Layer::scope()] }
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
    pub fn push_action(&mut self, subject: Vec<ItemId>, actions: Vec<Action>) {
        self.stack.push(Layer::action(subject, actions));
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

    pub fn move_down(&mut self) {
        self.top_mut().move_down();
    }

    pub fn move_up(&mut self) {
        self.top_mut().move_up();
    }

    pub fn toggle_selection(&mut self) {
        self.top_mut().toggle_selection();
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

    fn ids(values: &[&str]) -> Vec<ItemId> {
        values.iter().map(|v| ItemId::from_str(v)).collect()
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
                    glyph: ">".to_string(),
                    primary: name.to_string(),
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
        let mut stack = LayerStack::new();
        stack.top_mut().refresh_items("", items(&["a", "b", "c"]));
        stack.move_down(); // scope cursor -> a
        stack.move_down(); // scope cursor -> b
        assert_eq!(stack.top().item_cursor().unwrap().current(), Some(&results[1]));

        stack.push_action(vec![results[1].clone()], Vec::new());
        assert_eq!(stack.depth(), 2);
        assert_eq!(
            stack.top().action_cursor().unwrap().current(),
            None,
            "a fresh Layer starts with its own cursor"
        );

        assert_eq!(stack.pop(), PopOutcome::Popped);
        assert_eq!(stack.depth(), 1);
        assert_eq!(
            stack.top().item_cursor().unwrap().current(),
            Some(&results[1]),
            "the scope Layer's cursor must be exactly where it was left"
        );
    }

    #[test]
    fn moving_in_an_action_layer_does_not_move_the_scope_layer_beneath() {
        let results = ids(&["a", "b", "c"]);
        let mut stack = LayerStack::new();
        stack.top_mut().refresh_items("", items(&["a", "b", "c"]));
        stack.move_down(); // scope cursor -> a

        stack.push_action(vec![results[0].clone()], Vec::new());
        stack.move_down(); // moves the action Layer's own (empty) cursor

        stack.pop();
        assert_eq!(
            stack.top().item_cursor().unwrap().current(),
            Some(&results[0]),
            "the scope Layer's cursor must be untouched by movement in the Layer above it"
        );
    }

    #[test]
    fn an_action_layers_subject_is_fixed_regardless_of_what_the_layer_beneath_does_next() {
        let results = ids(&["a", "b", "c"]);
        let mut stack = LayerStack::new();
        stack.top_mut().refresh_items("", items(&["a", "b", "c"]));
        stack.move_down(); // scope cursor -> a

        stack.push_action(vec![results[0].clone()], Vec::new());

        let LayerKind::Action { subject, .. } = stack.top().kind() else {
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
        }];
        stack.push_action(vec![results[0].clone()], actions.clone());

        stack.move_down(); // moves the action Layer's own cursor over its bid cards
        stack.toggle_selection();

        let LayerKind::Action { subject, actions: bid, .. } = stack.top().kind() else {
            panic!("expected an Action layer");
        };
        assert_eq!(subject, &vec![results[0].clone()], "the fixed subject must not change");
        assert_eq!(bid, &actions, "the fixed bid cards must not change");
    }

    #[test]
    fn an_action_layers_cursor_and_an_item_cursor_with_the_same_bytes_are_not_interchangeable() {
        let mut stack = LayerStack::new();
        stack.push_action(Vec::new(), vec![Action {
            id: ActionId::from_str("a"),
            label: "A".to_string(),
            glyph: ">".to_string(),
        }]);
        stack.move_down(); // action cursor -> ActionId::from_str("a")

        // A Scope layer's Cursor<ItemId> is simply absent on an Action
        // layer — `item_cursor` cannot return a Cursor<ActionId> wearing
        // an ItemId's name, because the two are different types, not a
        // shared representation that happens to compare unequal.
        assert!(stack.top().item_cursor().is_none());
        assert_eq!(stack.top().action_cursor().unwrap().current(), Some(&ActionId::from_str("a")));
    }
}
