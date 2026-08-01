//! The Adapter role (§4). Declares what a shape affords.

use manifold_vocab::{Action, ActionId, InvocationRequest, Item, Registrations};

/// What a shape affords: which actions a subject supports (§4, §4.1).
pub trait Adapter {
    fn actions(&self, subject: &[Item]) -> Vec<Action>;

    /// Produces the invocation request for one of this Adapter's own
    /// actions, in domain terms (§4.2) — never a program, a binary, or a
    /// concrete Integrator. Asked only when Core actually carries out
    /// `action_id` against `subject`, never at bid time (`actions`
    /// above): most bids are never invoked, and building a request for
    /// each would spend `§1.2`'s budget on cards nobody activates.
    ///
    /// `None` covers two things this method must not conflate, the same
    /// distinction `Provider::children`'s doc comment draws: `action_id`
    /// is not one this Adapter offers at all, or it is one this Adapter
    /// offers but declares no request for (`manifold-adapter-file`'s
    /// `copy`/`delete` today — declared and offered, never invoked, so
    /// neither has a request to produce yet). Either way Core reports
    /// unavailability (§11.5) rather than treating this as an error; an
    /// override tells the two apart by checking `action_id`, never by
    /// guessing from `subject`.
    fn invoke(&self, action_id: &ActionId, subject: &[Item]) -> Option<InvocationRequest> {
        let _ = (action_id, subject);
        None
    }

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
