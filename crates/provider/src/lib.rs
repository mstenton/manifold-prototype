//! The Provider role (§4, §7). Finds and describes items.

use manifold_vocab::{Item, Registrations, Unavailable};

/// The answer to one search (§6.2, §7). A search has one answer, not a
/// stream — but that answer may be partial or empty under a time budget,
/// and a budget failure must carry a reason rather than look like an
/// empty result (§11.5).
#[derive(Debug, Clone, Default)]
pub struct SearchResult {
    pub items: Vec<Item>,
    pub reason: Option<Unavailable>,
}

/// A user-facing domain: finds and describes items (§4, §7). One method
/// is the entire default contract.
pub trait Provider {
    fn search(&self, query: &str) -> SearchResult;

    /// The facets and attribute names this Provider needs registered
    /// (§3.2). A static declaration, never a query — no I/O, no
    /// connection, known before this role runs. Most Providers register
    /// nothing; the default reflects that, and a Provider that does
    /// register something has to say so by overriding it.
    fn registrations(&self) -> Registrations {
        Registrations::default()
    }
}
