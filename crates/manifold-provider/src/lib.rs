//! The Provider role (§4, §7). Finds and describes items.

use manifold_vocab::{Item, Unavailable};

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
}
