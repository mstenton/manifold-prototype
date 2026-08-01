//! The file capability (§4, §4.1): declares what a `path` shape affords.
//!
//! Named after the shape it matches, never after a program (§4.1) — no
//! editor, file manager, or command is named anywhere in this crate, and
//! none should ever be added here. Choosing *which* program performs an
//! action is Core's job, resolved through provenance and config, not an
//! Adapter's (§4.2).

use manifold_adapter::Adapter;
use manifold_vocab::{
    Action, ActionId, AttributeName, AttributeShape, Facet, FacetContract, Item, Performer,
    Registrations,
};

const PATH_FACET: &str = "path";
const PATH_ATTRIBUTE: &str = "path";

/// What a `path` affords (§4.3). Two placeholder actions, kept few and
/// obvious — copy and delete. Nothing invokes them: this is declared and
/// offered only (§11), not an action taxonomy.
pub struct FileAdapter;

impl Adapter for FileAdapter {
    /// Bids only if every item in the subject carries `path` (§4.3, and
    /// deliberately not §4.4's facet-intersection-over-a-set: that's for
    /// multi-select, which does not exist yet, so this only needs to be
    /// correct for the one-item subject Core actually passes).
    fn actions(&self, subject: &[Item]) -> Vec<Action> {
        let path_facet = Facet(PATH_FACET.to_string());
        let matches = !subject.is_empty() && subject.iter().all(|item| item.facets.contains(&path_facet));

        if matches {
            vec![
                // Copying and deleting a file touch nothing Core owns
                // (§4): no Layer moves, no cursor moves. Only an
                // Integrator can carry either out.
                Action {
                    id: ActionId::from_str("copy"),
                    label: "Copy".to_string(),
                    glyph: "c".to_string(),
                    performer: Performer::Integrator,
                    // §11.1: copy and delete stay silent on any premise —
                    // their only condition is the `path` facet match this
                    // function already required to reach here, which is a
                    // shape fact, not a world one.
                    premise: None,
                },
                Action {
                    id: ActionId::from_str("delete"),
                    label: "Delete".to_string(),
                    glyph: "x".to_string(),
                    performer: Performer::Integrator,
                    premise: None,
                },
            ]
        } else {
            Vec::new()
        }
    }

    /// Registers `path` with exactly the contract the files Provider
    /// already registered (§3.2: "the Provider owns the contract; the
    /// Adapter conforms to it") — a required `path` attribute shaped
    /// `Path`. Registering anything else here would conflict rather than
    /// conform, which is the load-time failure §3.2 exists to produce.
    fn registrations(&self) -> Registrations {
        Registrations {
            facets: vec![(
                Facet(PATH_FACET.to_string()),
                FacetContract::RequiresAttribute {
                    name: AttributeName::new(PATH_ATTRIBUTE),
                    shape: AttributeShape::Path,
                },
            )],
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
            kind: "File".to_string(),
            facets: facets.iter().map(|f| Facet(f.to_string())).collect::<BTreeSet<_>>(),
            attributes: Default::default(),
            provenance: "test".to_string(),
            presentation_hints: manifold_vocab::PresentationHints::default(),
        }
    }

    #[test]
    fn bids_on_an_item_with_the_path_facet() {
        let item = item_with_facets(&["path"]);
        let actions = FileAdapter.actions(&[item]);
        assert!(!actions.is_empty());
    }

    #[test]
    fn does_not_bid_on_an_item_without_the_path_facet() {
        let item = item_with_facets(&["container"]);
        let actions = FileAdapter.actions(&[item]);
        assert!(actions.is_empty());
    }
}
