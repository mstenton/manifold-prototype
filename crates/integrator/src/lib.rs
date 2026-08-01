//! The Integrator role (§4). Everything about talking to one specific
//! external program: its protocol, its live state, its invocation. The
//! only role permitted to originate events (§5's invariant 7) — nothing
//! built against this trait yet does, because this slice's one operation
//! is a query, not a subscription.

use manifold_vocab::{InvocationRequest, InvocationRequestKind, Unavailable};

/// Carries out an invocation request Core has already resolved to this
/// Integrator (§4.2). An Integrator never sees a request it does not
/// serve — Core matches on `serves()` before ever calling `invoke` — so
/// this trait itself never has to decline a request it is handed.
pub trait Integrator {
    /// Which request kinds this Integrator serves (§4.2) — a static
    /// declaration, the same footing as `Adapter::registrations` and
    /// `Provider::registrations`: no I/O, no connection, known before this
    /// role runs. This is the declaration pattern §4.2 asks for: the
    /// Integrator states a fact about itself, and Core resolves against
    /// that fact — never the reverse, and never a request naming a
    /// concrete Integrator to route to.
    fn serves(&self) -> Vec<InvocationRequestKind>;

    /// Carries out `request` (§11: invoked is "fire and forget" from the
    /// caller's side). `Ok(())` on success, including a request that
    /// legitimately finds nothing (§11.5: "empty is not unavailability" —
    /// a path outside any repository is this, not an error). `Err` is one
    /// of §11.5's closed reasons: a condition a person encounters, never
    /// a development state.
    fn invoke(&self, request: &InvocationRequest) -> Result<(), Unavailable>;
}
