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
//! Bid on anything carrying `path` (§11.1: an Adapter stays silent only
//! on actions whose premise is about *shape*, and bids whenever the
//! premise is about the world), but the bid carries a premise (§6.1,
//! §11.1) — "this path is inside a worktree" — that Core resolves before
//! the action is actually offered. Nothing in this crate resolves that
//! premise itself: it names the question, in domain terms, the same way
//! `invoke` below names the request for the action itself. Only an
//! Integrator answers either one (§4.2).

use std::path::{Path, PathBuf};

use manifold_adapter::Adapter;
use manifold_protocols::{RepositoryStateRequest, WorktreeRequest};
use manifold_vocab::{
    Action, ActionId, Attribute, AttributeName, Disposition, Exposure, Facet, InvocationRequest,
    Item, Performer, PremiseFailure, PremiseRequest, RequestKind,
};

const PATH_FACET: &str = "path";
const PATH_ATTRIBUTE: &str = "path";
const CONTAINER_FACET: &str = "container";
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
    ///
    /// The bid still requires the `path` *attribute*, not only the
    /// facet, because the premise this action carries (§6.1) is a
    /// question about a real filesystem path — without one there is
    /// nothing to ask an Integrator, and offering the action
    /// unconditionally in that case would be exactly the un-premised bid
    /// this whole capability exists to stop being (see this crate's own
    /// history: the bid used to be unconditional, which is the defect
    /// §17 names).
    fn actions(&self, subject: &[Item]) -> Vec<Action> {
        let path_facet = Facet(PATH_FACET.to_string());
        let matches =
            !subject.is_empty() && subject.iter().all(|item| item.facets.contains(&path_facet));
        if !matches {
            return Vec::new();
        }

        let [item] = subject else {
            // §4.4's set case is out of scope for this Adapter today (see
            // `invoke`'s own doc comment) — a multi-item subject bids
            // nothing rather than guessing whose path the premise is
            // about.
            return Vec::new();
        };
        let Some(premise) = worktree_premise(item) else {
            return Vec::new();
        };

        vec![Action {
            id: ActionId::from_str(REPOSITORY_STATE_ACTION),
            label: "Repository state".to_string(),
            glyph: "\u{e702}".to_string(),
            // Reading repository state reaches outside the process —
            // it asks an Integrator to read the filesystem's git
            // metadata — so this touches nothing Core owns (§4).
            performer: Performer::Integrator,
            disposition: Disposition::Stay,
            exposure: Exposure::ActionLayer,
            premises: vec![premise],
            unavailable: None,
            // Reading state needs nothing beyond its subject (§11.3's
            // "Nothing" row) — it invokes as soon as its premise holds.
            argument: None,
        }]
    }

    /// Produces the invocation request in domain terms (§4.2): which path
    /// to read state for, nothing about how. Empty if `action_id` is not
    /// `repository-state` (not this Adapter's action), if the subject is
    /// not exactly one item — this Adapter's own decision, unlike
    /// `FileAdapter`'s delete: a single premise names one path (`actions`
    /// above already declines to bid at all on a multi-item subject for
    /// the same reason), so there is exactly one request to produce or
    /// none, never several — or if that one item lacks the `path`
    /// attribute `actions` already required to bid.
    fn invoke(
        &self,
        action_id: &ActionId,
        subject: &[Item],
        _argument: Option<manifold_vocab::Argument<'_>>,
    ) -> Vec<InvocationRequest> {
        if action_id != &ActionId::from_str(REPOSITORY_STATE_ACTION) {
            return Vec::new();
        }

        let [item] = subject else {
            return Vec::new();
        };

        let path_attribute = AttributeName::new(PATH_ATTRIBUTE);
        match item.attributes.get(&path_attribute) {
            Some(Attribute::Path(path)) => {
                vec![InvocationRequest {
                    kind: RequestKind("repository-state".into()),
                    payload: Box::new(RepositoryStateRequest { path: path.clone() }),
                }]
            }
            _ => Vec::new(),
        }
    }
}

/// The repository action's premise, for one item (§6.1): whether a
/// worktree contains it. `None` if `item` carries no `path` attribute —
/// `actions` treats that the same as not bidding at all.
///
/// The path asked about is `item`'s own path when `item` is itself a
/// container (it carries the `container` facet another capability
/// registered — reading a facet this crate did not register is §4.5's
/// bidirectional relation, not a boundary crossing), and its *parent*
/// directory otherwise. This is not a directory-grouping special case:
/// it is what the question actually means — a plain file cannot itself
/// contain a `.git`, so "is this file inside a worktree" and "is this
/// file's directory inside a worktree" are the same question, and asking
/// it in the second form is what lets two files in one directory produce
/// the identical `PremiseRequest`, and therefore share Core's cached
/// answer (§6.2), without either of them, or Core, ever grouping them by
/// directory on purpose.
fn worktree_premise(item: &Item) -> Option<PremiseRequest> {
    let path_attribute = AttributeName::new(PATH_ATTRIBUTE);
    let Some(Attribute::Path(path)) = item.attributes.get(&path_attribute) else {
        return None;
    };

    let container_facet = Facet(CONTAINER_FACET.to_string());
    let probed = if item.facets.contains(&container_facet) {
        path.clone()
    } else {
        parent_or_self(path)
    };

    Some(PremiseRequest::new(
        RequestKind("worktree".into()),
        PremiseFailure::NotRelevant,
        WorktreeRequest { path: probed },
    ))
}

fn parent_or_self(path: &Path) -> PathBuf {
    path.parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::PathBuf;

    fn item_with_path(path: &str) -> Item {
        let mut attributes = BTreeMap::new();
        attributes.insert(
            AttributeName::new(PATH_ATTRIBUTE),
            Attribute::Path(PathBuf::from(path)),
        );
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
        let requests =
            RepositoryAdapter.invoke(&ActionId::from_str(REPOSITORY_STATE_ACTION), &[item], None);
        let [request] = requests.as_slice() else {
            panic!("expected one request");
        };
        assert_eq!(request.kind, RequestKind("repository-state".into()));
        assert_eq!(
            request.payload.downcast_ref::<RepositoryStateRequest>(),
            Some(&RepositoryStateRequest {
                path: PathBuf::from("/home/marcus/notes.md")
            })
        );
    }

    #[test]
    fn produces_no_request_for_an_action_id_it_does_not_offer() {
        let item = item_with_path("/home/marcus/notes.md");
        let requests = RepositoryAdapter.invoke(&ActionId::from_str("copy"), &[item], None);
        assert!(requests.is_empty());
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
            assert!(
                !text.contains("git"),
                "an offered action must not name git: {text}"
            );
        }
    }

    #[test]
    fn does_not_bid_when_the_path_facet_is_present_without_the_attribute() {
        // A facet without its backing attribute never happens through the
        // registry's own contract, but `actions` must not guess a premise
        // out of nothing if it ever does.
        let item = Item {
            identity: manifold_vocab::ItemId::from_str("facet-only"),
            kind: "File".to_string(),
            facets: BTreeSet::from([Facet(PATH_FACET.to_string())]),
            attributes: BTreeMap::new(),
            provenance: "test".to_string(),
            presentation_hints: manifold_vocab::PresentationHints::default(),
        };
        let actions = RepositoryAdapter.actions(&[item]);
        assert!(actions.is_empty());
    }

    #[test]
    fn the_bid_carries_a_worktree_premise() {
        let item = item_with_path("/home/marcus/notes.md");
        let actions = RepositoryAdapter.actions(&[item]);
        let premise = actions[0].premises.first().expect("expected a premise");
        assert_eq!(premise.kind, RequestKind("worktree".into()));
        assert_eq!(premise.failure, PremiseFailure::NotRelevant);
        assert_eq!(
            premise.payload.downcast_ref::<WorktreeRequest>(),
            Some(&WorktreeRequest {
                path: PathBuf::from("/home/marcus")
            }),
            "a plain file's premise is about the directory that would hold its worktree's `.git`"
        );
    }

    #[test]
    fn a_directory_items_premise_is_about_its_own_path_not_its_parent() {
        let mut attributes = BTreeMap::new();
        attributes.insert(
            AttributeName::new(PATH_ATTRIBUTE),
            Attribute::Path(PathBuf::from("/home/marcus/project")),
        );
        let item = Item {
            identity: manifold_vocab::ItemId::from_str("/home/marcus/project"),
            kind: "Directory".to_string(),
            facets: BTreeSet::from([
                Facet(PATH_FACET.to_string()),
                Facet(CONTAINER_FACET.to_string()),
            ]),
            attributes,
            provenance: "test".to_string(),
            presentation_hints: manifold_vocab::PresentationHints::default(),
        };
        let actions = RepositoryAdapter.actions(&[item]);
        let premise = actions[0].premises.first().expect("expected a premise");
        assert_eq!(
            premise.payload.downcast_ref::<WorktreeRequest>(),
            Some(&WorktreeRequest {
                path: PathBuf::from("/home/marcus/project")
            }),
            "a directory that is itself a worktree's root must not have its own path discarded for its parent's"
        );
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
