//! The container capability (§4, §4.1): declares what a `container`
//! shape affords.
//!
//! Named after the shape it matches, never after a program (§4.1) — no
//! file manager or command is named anywhere in this crate.

use manifold_adapter::Adapter;
use manifold_vocab::{Action, ActionId, Facet, FacetContract, Item, Registrations};

const CONTAINER_FACET: &str = "container";

/// What a `container` affords (§4.3). Two placeholder actions — open,
/// and copy (deliberately the same id `manifold-adapter-file` offers, so
/// deduplication by id is actually exercised rather than assumed).
/// Nothing invokes them: declared and offered only (§11).
pub struct ContainerAdapter;

impl Adapter for ContainerAdapter {
    /// Bids only if every item in the subject carries `container` (§4.3;
    /// not §4.4's set-intersection, which is for multi-select and does
    /// not exist yet — this only needs to be correct for the one-item
    /// subject Core actually passes).
    fn actions(&self, subject: &[Item]) -> Vec<Action> {
        let container_facet = Facet(CONTAINER_FACET.to_string());
        let matches =
            !subject.is_empty() && subject.iter().all(|item| item.facets.contains(&container_facet));

        if matches {
            vec![
                Action {
                    id: ActionId::from_str("open"),
                    label: "Open".to_string(),
                    glyph: "o".to_string(),
                },
                // Same id, label and glyph as manifold-adapter-file's
                // copy: the two capabilities did not coordinate to make
                // this identical, they merely happen to mean the same
                // thing, which is exactly what §4.3's "one card appears"
                // depends on.
                Action {
                    id: ActionId::from_str("copy"),
                    label: "Copy".to_string(),
                    glyph: "c".to_string(),
                },
            ]
        } else {
            Vec::new()
        }
    }

    /// Registers `container` with exactly the contract the files
    /// Provider already registered (§3.2) — no required attribute. Two
    /// independent capabilities registering the same facet the same way
    /// both succeed; this is what proves that, rather than assuming it.
    fn registrations(&self) -> Registrations {
        Registrations {
            facets: vec![(Facet(CONTAINER_FACET.to_string()), FacetContract::None)],
            attribute_names: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn item_with_facets(facets: &[&str]) -> Item {
        Item {
            identity: manifold_vocab::ItemId::from_str("test"),
            kind: "Directory".to_string(),
            facets: facets.iter().map(|f| Facet(f.to_string())).collect::<BTreeSet<_>>(),
            attributes: Default::default(),
            provenance: "test".to_string(),
            presentation_hints: manifold_vocab::PresentationHints::default(),
        }
    }

    #[test]
    fn bids_on_an_item_with_the_container_facet() {
        let item = item_with_facets(&["path", "container"]);
        let actions = ContainerAdapter.actions(&[item]);
        assert!(!actions.is_empty());
    }

    #[test]
    fn does_not_bid_on_an_item_without_the_container_facet() {
        let item = item_with_facets(&["path"]);
        let actions = ContainerAdapter.actions(&[item]);
        assert!(actions.is_empty());
    }
}
