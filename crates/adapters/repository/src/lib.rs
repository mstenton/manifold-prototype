//! The repository capability (§4, §4.1, §17): declares what a `path`
//! shape affords once version control enters the picture.
//!
//! Named for the shape it acts on, never for the program that serves it
//! (§4.1) — `git` would be an Adapter named after a tool: the day a
//! second version control system is served, either the name lies or a
//! near-identical second Adapter appears. `repository` names what is
//! acted on; which Integrator serves it is resolved by Core (§4.2),
//! never by this crate. Nothing here names git, a binary, or a path to
//! one, and nothing ever should.
//!
//! This is deliberately not the file capability (`manifold-adapter-file`):
//! §17 lists git as one of stage one's four capabilities in its own
//! right, and a file capability that also knew about repositories would
//! be two capabilities sharing a crate.
//!
//! Offered unconditionally on anything carrying `path` (§11.1: an Adapter
//! stays silent only on actions whose premise is about *shape*, and bids
//! whenever the premise is about the world). Nothing declares "this is a
//! worktree" here — that premise, and the narrowing it would let this bid
//! skip, is §6/§11.1 work for the next slice, not this one.

use manifold_adapter::Adapter;
use manifold_vocab::{Action, ActionId, Attribute, AttributeName, Facet, InvocationRequest, Item, Performer};

const PATH_FACET: &str = "path";
const PATH_ATTRIBUTE: &str = "path";
const REPOSITORY_STATE_ACTION: &str = "repository-state";

/// What a `path` affords once repository state is in scope (§4.3, §17).
/// One placeholder action — reading repository state — offered and never
/// more: no repository Provider, no commits as items, exactly the one
/// operation this slice proves end to end.
pub struct RepositoryAdapter;

impl Adapter for RepositoryAdapter {
    /// Bids only if every item in the subject carries `path` (§4.3, and
    /// like `FileAdapter`/`ContainerAdapter`, deliberately not §4.4's
    /// facet-intersection-over-a-set — multi-select does not exist yet,
    /// so this only needs to be correct for the one-item subject Core
    /// actually passes).
    fn actions(&self, subject: &[Item]) -> Vec<Action> {
        let path_facet = Facet(PATH_FACET.to_string());
        let matches = !subject.is_empty() && subject.iter().all(|item| item.facets.contains(&path_facet));

        if matches {
            vec![Action {
                id: ActionId::from_str(REPOSITORY_STATE_ACTION),
                label: "Repository state".to_string(),
                glyph: "%".to_string(),
                // Reading repository state reaches outside the process —
                // it asks an Integrator to read the filesystem's git
                // metadata — so this touches nothing Core owns (§4).
                performer: Performer::Integrator,
            }]
        } else {
            Vec::new()
        }
    }

    /// Produces the invocation request in domain terms (§4.2): which path
    /// to read state for, nothing about how. `None` if `action_id` is not
    /// `repository-state` (not this Adapter's action), if the subject is
    /// not exactly one item (§4.4's per-member validation for a set
    /// subject is not built yet, so a multi-item subject has no defined
    /// meaning here rather than a guessed one), or if that one item lacks
    /// the `path` attribute `actions` already required to bid.
    fn invoke(&self, action_id: &ActionId, subject: &[Item]) -> Option<InvocationRequest> {
        if action_id != &ActionId::from_str(REPOSITORY_STATE_ACTION) {
            return None;
        }

        let [item] = subject else {
            return None;
        };

        let path_attribute = AttributeName::new(PATH_ATTRIBUTE);
        match item.attributes.get(&path_attribute) {
            Some(Attribute::Path(path)) => Some(InvocationRequest::RepositoryState { path: path.clone() }),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::PathBuf;

    fn item_with_path(path: &str) -> Item {
        let mut attributes = BTreeMap::new();
        attributes.insert(AttributeName::new(PATH_ATTRIBUTE), Attribute::Path(PathBuf::from(path)));
        Item {
            identity: manifold_vocab::ItemId::from_str(path),
            kind: "File".to_string(),
            facets: BTreeSet::from([Facet(PATH_FACET.to_string())]),
            attributes,
            provenance: "test".to_string(),
            presentation_hints: manifold_vocab::PresentationHints::default(),
        }
    }

    fn item_without_path() -> Item {
        Item {
            identity: manifold_vocab::ItemId::from_str("no-path"),
            kind: "Line".to_string(),
            facets: BTreeSet::new(),
            attributes: BTreeMap::new(),
            provenance: "test".to_string(),
            presentation_hints: manifold_vocab::PresentationHints::default(),
        }
    }

    #[test]
    fn bids_on_an_item_carrying_the_path_facet() {
        let item = item_with_path("/home/marcus/notes.md");
        let actions = RepositoryAdapter.actions(&[item]);
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0].id, ActionId::from_str(REPOSITORY_STATE_ACTION));
    }

    #[test]
    fn does_not_bid_on_an_item_without_the_path_facet() {
        let actions = RepositoryAdapter.actions(&[item_without_path()]);
        assert!(actions.is_empty());
    }

    #[test]
    fn produces_a_request_naming_the_subjects_path() {
        let item = item_with_path("/home/marcus/notes.md");
        let request = RepositoryAdapter.invoke(&ActionId::from_str(REPOSITORY_STATE_ACTION), &[item]);
        assert_eq!(
            request,
            Some(InvocationRequest::RepositoryState { path: PathBuf::from("/home/marcus/notes.md") })
        );
    }

    #[test]
    fn produces_no_request_for_an_action_id_it_does_not_offer() {
        let item = item_with_path("/home/marcus/notes.md");
        let request = RepositoryAdapter.invoke(&ActionId::from_str("copy"), &[item]);
        assert_eq!(request, None);
    }

    /// The one boundary this whole crate exists to hold (§4.1): the
    /// action(s) this Adapter actually offers must not name a program or
    /// an Integrator. This checks the artifact a Frontend would actually
    /// see — id, label, glyph — rather than scanning prose comments,
    /// which are free to discuss git as the rationale for this design
    /// without that turning into a program name baked into the
    /// capability itself. (This crate also takes no dependency on `gix`
    /// or any Integrator crate — see `Cargo.toml` — which is the other
    /// half of this boundary, enforced by the build graph rather than a
    /// test.)
    #[test]
    fn the_offered_actions_name_no_program_or_integrator() {
        let item = item_with_path("/home/marcus/notes.md");
        let actions = RepositoryAdapter.actions(&[item]);
        assert!(!actions.is_empty());
        for action in &actions {
            let text = format!("{:?} {} {}", action.id, action.label, action.glyph).to_lowercase();
            assert!(!text.contains("git"), "an offered action must not name git: {text}");
        }
    }

    #[test]
    fn registers_nothing_new_reusing_the_files_capabilitys_path_contract() {
        // The repository capability conforms to the same `path` contract
        // `manifold-adapter-file` already registers (§3.2) — it does not
        // register anything of its own, the same way `ContainerAdapter`
        // conforms to `container` rather than redeclaring it.
        let registrations = RepositoryAdapter.registrations();
        assert!(registrations.facets.is_empty());
        assert!(registrations.attribute_names.is_empty());
    }
}
