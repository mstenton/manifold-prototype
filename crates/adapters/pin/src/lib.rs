//! The keeping capability (§4, §4.1): what a *live* shape affords. An Item whose
//! card has values that keep changing can be kept in view, and let go of.
//! Named after the shape, never a Provider or a program (§4.1): a CPU reading, a
//! timer and a build all get it by saying they are live.
//!
//! Both actions are offered whenever the shape matches. Core, which holds the
//! pinned set, leaves out the one that does not apply (a pinned Item is not
//! offered Pin).

use manifold_adapter::Adapter;
use manifold_vocab::{
    Action, ActionId, CoreEffect, Disposition, Exposure, Facet, FacetContract, Item, LIVE_FACET,
    Performer, Registrations,
};

pub const PIN: &str = "pin";
pub const UNPIN: &str = "unpin";

pub struct PinAdapter;

fn action(id: &str, label: &str, glyph: &str, effect: CoreEffect) -> Action {
    Action {
        id: ActionId::from_str(id),
        label: label.to_string(),
        glyph: glyph.to_string(),
        // Keeping something in view is Core's own state: nothing outside the
        // process is touched, so nothing to resolve first (§11.1).
        performer: Performer::Core(effect),
        disposition: Disposition::Stay,
        exposure: Exposure::ActionLayer,
        premises: Vec::new(),
        unavailable: None,
        argument: None,
    }
}

impl Adapter for PinAdapter {
    /// Bids only if every Item of the subject says it is live.
    fn actions(&self, subject: &[Item]) -> Vec<Action> {
        let live = Facet(LIVE_FACET.to_string());
        if subject.is_empty() || !subject.iter().all(|item| item.facets.contains(&live)) {
            return Vec::new();
        }
        vec![
            action(PIN, "Pin", "\u{f08d}", CoreEffect::Pin),
            action(UNPIN, "Unpin", "\u{f08d}", CoreEffect::Unpin),
        ]
    }

    fn registrations(&self) -> Registrations {
        Registrations {
            facets: vec![(Facet(LIVE_FACET.to_string()), FacetContract::None)],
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
            kind: "Reading".to_string(),
            facets: facets.iter().map(|f| Facet((*f).to_string())).collect(),
            attributes: Default::default(),
            provenance: "test".to_string(),
            presentation_hints: PresentationHints::default(),
        }
    }

    #[test]
    fn a_live_item_can_be_pinned_and_unpinned() {
        let actions = PinAdapter.actions(&[item(&[LIVE_FACET])]);
        assert_eq!(actions.len(), 2);
        assert_eq!(actions[0].performer, Performer::Core(CoreEffect::Pin));
        assert_eq!(actions[1].performer, Performer::Core(CoreEffect::Unpin));
    }

    #[test]
    fn an_item_that_is_not_live_is_offered_neither() {
        assert!(PinAdapter.actions(&[item(&["file"])]).is_empty());
        assert!(
            PinAdapter
                .actions(&[item(&[LIVE_FACET]), item(&["file"])])
                .is_empty()
        );
        assert!(PinAdapter.actions(&[]).is_empty());
    }
}
