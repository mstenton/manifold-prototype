//! The Adapter role (§4). Declares what a shape affords.

use manifold_vocab::{Action, ActionId, Item, Registrations};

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

    /// Which of this Adapter's own actions is the default for a kind
    /// (§3.2, §4.3): kind's only mechanical job is supplying the default
    /// action, and the Adapter that offers the action is the one that
    /// says so — a Provider naming an Adapter's action would reach across
    /// §5.2. A static declaration on the same terms as `registrations`:
    /// known before this role runs, checked once at load (two Adapters
    /// claiming the same kind is a load-time conflict, the same shape as
    /// a facet disagreement), never queried per item. Most Adapters claim
    /// no default; the empty default reflects that.
    fn default_for_kinds(&self) -> Vec<(String, ActionId)> {
        Vec::new()
    }
}
