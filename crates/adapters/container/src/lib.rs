//! The container capability (§4, §4.1): declares what a `container`
//! shape affords.
//!
//! Named after the shape it matches, never after a program (§4.1) — no
//! file manager or command is named anywhere in this crate.

use manifold_adapter::Adapter;
use manifold_vocab::{
    Action, ActionId, CoreEffect, Disposition, Exposure, Facet, FacetContract, Item, Performer,
    Registrations,
};

const CONTAINER_FACET: &str = "container";
const DIRECTORY_KIND: &str = "Directory";

/// What a `container` affords (§4.3): entering it. Nothing invokes it:
/// declared and offered only (§11).
pub struct ContainerAdapter;

impl Adapter for ContainerAdapter {
    /// Bids only if every item in the subject carries `container` (§4.3;
    /// not §4.4's set-intersection, which is for multi-select and does
    /// not exist yet — this only needs to be correct for the one-item
    /// subject Core actually passes).
    fn actions(&self, subject: &[Item]) -> Vec<Action> {
        let container_facet = Facet(CONTAINER_FACET.to_string());
        let matches = !subject.is_empty()
            && subject
                .iter()
                .all(|item| item.facets.contains(&container_facet));

        if matches {
            vec![
                // Opening a container means entering it — pushing a Scope
                // layer with a container binding (§4, §8.2) — which is a
                // change to the Layer stack Core already owns. Core
                // carries this out itself, once drill-in exists.
                Action {
                    id: ActionId::from_str("open"),
                    label: "Open".to_string(),
                    glyph: "\u{f07c}".to_string(),
                    performer: Performer::Core(CoreEffect::EnterContainer),
                    disposition: Disposition::Stay,
                    exposure: Exposure::ActionLayer,
                    premises: Vec::new(),
                    unavailable: None,
                    // Entering a container is Core's own state change
                    // (§11.1) — nothing outside the process, so nothing
                    // to resolve first (§11.3's "Nothing" row).
                    argument: None,
                },
            ]
        } else {
            Vec::new()
        }
    }

    /// Claims `open` as the default for a `Directory` item (§4.3): the
    /// files Provider's `Directory` kind is exactly the items this
    /// Adapter matches (`container`-bearing), and opening — entering —
    /// is what kind's mechanical job (§3.2) exists to select.
    fn default_for_kinds(&self) -> Vec<(String, ActionId)> {
        vec![(DIRECTORY_KIND.to_string(), ActionId::from_str("open"))]
    }

    /// Registers `container` with exactly the contract the files
    /// Provider already registered (§3.2) — no required attribute. Two
    /// independent capabilities registering the same facet the same way
    /// both succeed; this is what proves that, rather than assuming it.
    fn registrations(&self) -> Registrations {
        Registrations {
            facets: vec![(Facet(CONTAINER_FACET.to_string()), FacetContract::None)],
            attribute_names: Vec::new(),
            lazy_attribute_names: Vec::new(),
            relation_names: Vec::new(),
            scope: None,
            ..Registrations::default()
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
            facets: facets
                .iter()
                .map(|f| Facet(f.to_string()))
                .collect::<BTreeSet<_>>(),
            attributes: Default::default(),
            provenance: "test".to_string(),
            presentation_hints: manifold_vocab::PresentationHints::default(),
        }
    }

    #[test]
    fn bids_on_an_item_with_the_container_facet() {
        let item = item_with_facets(&["path", "container"]);
        let actions = ContainerAdapter.actions(&[item]);
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0].id, ActionId::from_str("open"));
    }

    #[test]
    fn does_not_bid_on_an_item_without_the_container_facet() {
        let item = item_with_facets(&["path"]);
        let actions = ContainerAdapter.actions(&[item]);
        assert!(actions.is_empty());
    }
}
