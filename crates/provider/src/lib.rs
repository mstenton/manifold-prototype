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

    /// Lists `container`'s children, filtered by `query` (§8.2). `Core`
    /// asks every Provider in turn and takes the first `Some` — cheap,
    /// because there is one Provider in this slice, and correct for more
    /// than one because `container.provenance` is the routing key (§4.2):
    /// a Provider recognises a container as its own the same way it
    /// would recognise any other Item it emitted, and this is the one
    /// place that recognition is required to happen, not assumed.
    ///
    /// `None` covers two things a Provider must not conflate: "I support
    /// no containers at all" (the default below) and "I was asked about a
    /// container I did not emit" (an override's own job to detect, by
    /// checking `container.provenance` or an attribute only this
    /// Provider's own Items carry — never by guessing).
    fn children(&self, container: &Item, query: &str) -> Option<SearchResult> {
        let _ = (container, query);
        None
    }
}
