//! The query capability (§4, §4.1, §12.5): declares what a `query` shape
//! affords. An Item carrying query text can be run, which puts that text in the
//! Entry. Named after the shape, never after a Provider or a program (§4.1):
//! anything that offers a query, saved or suggested, gets this.

use manifold_adapter::Adapter;
use manifold_vocab::{
    Action, ActionId, AttributeName, AttributeShape, CoreEffect, Disposition, Exposure, Facet,
    FacetContract, Item, Performer, QUERY_ATTRIBUTE, QUERY_FACET, Registrations,
};

const SEARCH_KIND: &str = "Search";
const RUN: &str = "run";

pub struct QueryAdapter;

impl Adapter for QueryAdapter {
    /// Bids only if every item in the subject carries `query`.
    fn actions(&self, subject: &[Item]) -> Vec<Action> {
        let facet = Facet(QUERY_FACET.to_string());
        let matches =
            !subject.is_empty() && subject.iter().all(|item| item.facets.contains(&facet));
        if !matches {
            return Vec::new();
        }
        vec![Action {
            id: ActionId::from_str(RUN),
            label: "Run".to_string(),
            glyph: "\u{f002}".to_string(),
            // Putting text in the Entry is Core's own state change (§11.1):
            // nothing outside the process, so nothing to resolve first.
            performer: Performer::Core(CoreEffect::ApplyQuery),
            disposition: Disposition::Stay,
            exposure: Exposure::ActionLayer,
            premises: Vec::new(),
            unavailable: None,
            argument: None,
        }]
    }

    /// Running a search is what choosing one means.
    fn default_for_kinds(&self) -> Vec<(String, ActionId)> {
        vec![(SEARCH_KIND.to_string(), ActionId::from_str(RUN))]
    }

    /// The facet and attribute it matches, with the contract a Provider that
    /// offers one must also state (§3.2). Two roles registering one name the
    /// same way both succeed.
    fn registrations(&self) -> Registrations {
        Registrations {
            facets: vec![(
                Facet(QUERY_FACET.to_string()),
                FacetContract::RequiresAttribute {
                    name: AttributeName::new(QUERY_ATTRIBUTE),
                    shape: AttributeShape::Text,
                },
            )],
            attribute_names: vec![(AttributeName::new(QUERY_ATTRIBUTE), AttributeShape::Text)],
            ..Registrations::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use manifold_vocab::{ItemId, PresentationHints};

    fn item(facets: &[&str]) -> Item {
        Item {
            identity: ItemId::from_str("x"),
            kind: SEARCH_KIND.to_string(),
            facets: facets.iter().map(|f| Facet((*f).to_string())).collect(),
            attributes: Default::default(),
            provenance: "test".to_string(),
            presentation_hints: PresentationHints::default(),
        }
    }

    #[test]
    fn an_item_with_a_query_can_be_run() {
        let actions = QueryAdapter.actions(&[item(&[QUERY_FACET])]);
        assert_eq!(actions.len(), 1);
        assert_eq!(
            actions[0].performer,
            Performer::Core(CoreEffect::ApplyQuery)
        );
    }

    #[test]
    fn an_item_without_one_has_nothing_to_run() {
        assert!(QueryAdapter.actions(&[item(&["path"])]).is_empty());
        assert!(QueryAdapter.actions(&[]).is_empty());
    }

    #[test]
    fn a_mixed_subject_bids_nothing() {
        assert!(
            QueryAdapter
                .actions(&[item(&[QUERY_FACET]), item(&["path"])])
                .is_empty()
        );
    }

    #[test]
    fn a_search_runs_by_default() {
        assert_eq!(
            QueryAdapter.default_for_kinds(),
            [("Search".to_string(), ActionId::from_str("run"))]
        );
    }
}
