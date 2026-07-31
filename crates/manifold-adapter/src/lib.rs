//! The Adapter role (§4). Declares what a shape affords.

use manifold_vocab::{Action, Item};

/// What a shape affords: which actions a subject supports (§4, §4.1).
pub trait Adapter {
    fn actions(&self, subject: &[Item]) -> Vec<Action>;
}
