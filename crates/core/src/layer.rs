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

use manifold_vocab::{Action, Identity};

use crate::interaction::{Cursor, Selection, subject};

/// What a Layer is showing (§9.1). Scope and Confirmation and Inspection
/// carry nothing extra yet; an Action layer carries the subject it was
/// pushed for and the cards it bid, because both are fixed at push time
/// (§4.4, §5.13) rather than recomputed later.
#[derive(Debug, Clone)]
pub enum LayerKind {
    Scope,
    /// `subject` is fixed at push time from the Layer beneath (§4.4: "An
    /// action Layer's subject is fixed at the moment it is pushed") —
    /// never recomputed from this Layer's own cursor, which points at an
    /// action card, not at the subject.
    Action {
        subject: Vec<Identity>,
        actions: Vec<Action>,
    },
    /// Not constructed in this slice: §11.3's argument resolution does
    /// not exist yet.
    Confirmation,
    /// Not constructed in this slice: §13.1's inspection does not exist
    /// yet.
    Inspection,
}

/// One entry in the stack (§9.1, §2): a source (`LayerKind`) plus its own
/// Cursor and Selection. Cursor and Selection used to be fields on Core;
/// they move here so that pushing a Layer cannot disturb the Layer
/// beneath it, and popping restores it exactly by never having touched it.
#[derive(Debug, Clone)]
pub struct Layer {
    kind: LayerKind,
    cursor: Cursor,
    selection: Selection,
}

impl Layer {
    fn new(kind: LayerKind) -> Self {
        Self {
            kind,
            cursor: Cursor::new(),
            selection: Selection::new(),
        }
    }

    pub fn kind(&self) -> &LayerKind {
        &self.kind
    }

    pub fn cursor(&self) -> &Cursor {
        &self.cursor
    }

    pub fn selection(&self) -> &Selection {
        &self.selection
    }

    /// The Subject (§2, §4.4) of *this* Layer's own Cursor and Selection —
    /// not to be confused with `LayerKind::Action`'s stored `subject`,
    /// which is the fixed target of an action Layer, computed once from
    /// the Layer beneath at push time.
    pub fn subject(&self) -> Vec<&Identity> {
        subject(&self.cursor, &self.selection)
    }

    /// Which identities this Layer's Cursor and Selection move over.
    /// `scope_results` is the current provider search, threaded in by
    /// the caller exactly as it was before Layers existed (`query` does
    /// not retain its own output — see `Core::query`'s doc comment); a
    /// Scope layer moves over it directly. An Action layer moves over its
    /// own bid cards instead, which it already owns — an action has no
    /// `Identity` of its own (§3 gives that to Item), so its `id` string
    /// stands in for one here, the same way `Cursor` treats `Identity` as
    /// a pure comparison key and never reads it back out as text.
    fn movement_set(&self, scope_results: &[Identity]) -> Vec<Identity> {
        match &self.kind {
            LayerKind::Scope => scope_results.to_vec(),
            LayerKind::Action { actions, .. } => {
                actions.iter().map(|action| Identity::from_str(&action.id)).collect()
            }
            LayerKind::Confirmation | LayerKind::Inspection => Vec::new(),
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
        Self {
            stack: vec![Layer::new(LayerKind::Scope)],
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

    fn top_mut(&mut self) -> &mut Layer {
        self.stack
            .last_mut()
            .expect("the root Layer is never popped, so the stack is never empty")
    }

    /// Pushes an action Layer (§9.1) whose subject and cards are fixed at
    /// this moment, from the Layer beneath (§4.4, §5.13) — never
    /// recomputed later from a Layer that may have moved on.
    pub fn push_action(&mut self, subject: Vec<Identity>, actions: Vec<Action>) {
        self.stack.push(Layer::new(LayerKind::Action { subject, actions }));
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

    pub fn move_down(&mut self, scope_results: &[Identity]) {
        let set = self.top().movement_set(scope_results);
        self.top_mut().cursor.move_down(&set);
    }

    pub fn move_up(&mut self, scope_results: &[Identity]) {
        let set = self.top().movement_set(scope_results);
        self.top_mut().cursor.move_up(&set);
    }

    pub fn toggle_selection(&mut self) {
        if let Some(id) = self.top().cursor.current().cloned() {
            self.top_mut().selection.toggle(id);
        }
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

    fn ids(values: &[&str]) -> Vec<Identity> {
        values.iter().map(|v| Identity::from_str(v)).collect()
    }

    #[test]
    fn a_new_stack_has_one_scope_layer_at_the_root() {
        let stack = LayerStack::new();
        assert_eq!(stack.depth(), 1);
        assert!(matches!(stack.top().kind(), LayerKind::Scope));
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
        stack.move_down(&results); // scope cursor -> a
        stack.move_down(&results); // scope cursor -> b
        assert_eq!(stack.top().cursor().current(), Some(&results[1]));

        stack.push_action(vec![results[1].clone()], Vec::new());
        assert_eq!(stack.depth(), 2);
        assert_eq!(stack.top().cursor().current(), None, "a fresh Layer starts with its own cursor");

        assert_eq!(stack.pop(), PopOutcome::Popped);
        assert_eq!(stack.depth(), 1);
        assert_eq!(
            stack.top().cursor().current(),
            Some(&results[1]),
            "the scope Layer's cursor must be exactly where it was left"
        );
    }

    #[test]
    fn moving_in_an_action_layer_does_not_move_the_scope_layer_beneath() {
        let results = ids(&["a", "b", "c"]);
        let mut stack = LayerStack::new();
        stack.move_down(&results); // scope cursor -> a

        stack.push_action(vec![results[0].clone()], Vec::new());
        stack.move_down(&[]); // moves the action Layer's own (empty) cursor

        stack.pop();
        assert_eq!(
            stack.top().cursor().current(),
            Some(&results[0]),
            "the scope Layer's cursor must be untouched by movement in the Layer above it"
        );
    }

    #[test]
    fn an_action_layers_subject_is_fixed_regardless_of_what_the_layer_beneath_does_next() {
        let results = ids(&["a", "b", "c"]);
        let mut stack = LayerStack::new();
        stack.move_down(&results); // scope cursor -> a

        stack.push_action(vec![results[0].clone()], Vec::new());

        let LayerKind::Action { subject, .. } = stack.top().kind() else {
            panic!("expected an Action layer");
        };
        assert_eq!(subject, &vec![results[0].clone()]);
    }
}
