//! The Adapter role (§4). Declares what a shape affords.

use manifold_vocab::{Action, Item, Registrations};

/// What a shape affords: which actions a subject supports (§4, §4.1).
pub trait Adapter {
    fn actions(&self, subject: &[Item]) -> Vec<Action>;

    /// The facets and attribute names this Adapter needs registered
    /// (§3.2). A static declaration, never a query — no I/O, no
    /// connection, known before this role runs. Most Adapters match
    /// facets someone else already registered and register nothing
    /// themselves; the default reflects that.
    fn registrations(&self) -> Registrations {
        Registrations::default()
    }
}
