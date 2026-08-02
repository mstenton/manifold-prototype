//! The file capability (§4, §4.1): declares what a `path` shape affords.
//!
//! Named after the shape it matches, never after a program (§4.1) — no
//! editor, file manager, or command is named anywhere in this crate, and
//! none should ever be added here. Choosing *which* program performs an
//! action is Core's job, resolved through provenance and config, not an
//! Adapter's (§4.2).

use manifold_adapter::Adapter;
use manifold_vocab::{
    Action, ActionId, Attribute, AttributeName, AttributeShape, Facet, FacetContract, InvocationRequest,
    Item, Performer, Registrations,
};

const PATH_FACET: &str = "path";
const PATH_ATTRIBUTE: &str = "path";
const COPY_ACTION: &str = "copy";
const DELETE_ACTION: &str = "delete";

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
                    id: ActionId::from_str(COPY_ACTION),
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
                    id: ActionId::from_str(DELETE_ACTION),
                    label: "Delete".to_string(),
                    glyph: "x".to_string(),
                    performer: Performer::Integrator,
                    // Not yet §11.4's confirmation requirement — that
                    // mechanism does not exist (§11.3's table has no row
                    // for it to attach to until Core presents a
                    // confirmation Layer). Delete performs unguarded until
                    // then; this is the attachment point.
                    premise: None,
                },
            ]
        } else {
            Vec::new()
        }
    }

    /// Produces one delete request per subject member (§4.2, multi-item-
    /// subject task brief): deleting four files is four requests, because
    /// deleting is a per-file filesystem call and this Adapter is the one
    /// role that knows that — not a property Core asked for or that this
    /// Adapter declares anywhere else. A subject of one still produces
    /// exactly one request; nothing here special-cases that count.
    ///
    /// Copy has no destination to name yet (§11.3 is the next task's
    /// argument-resolution machinery), so `invoke` declines it here
    /// exactly as the trait default already would — Core reports that as
    /// unavailability (§11.5), not as an error, which is copy's whole
    /// story for now.
    ///
    /// A subject member missing the `path` attribute — never true through
    /// the registry's own contract, since `actions` already required the
    /// facet, but not re-checked there — is skipped rather than aborting
    /// the whole batch: per-member validation, and naming which member was
    /// the problem, is the next-but-one task (§4.4), and Core does not
    /// correlate a returned request back to whichever member produced it
    /// (see `Core::invoke_action`'s own doc comment on why a batch's
    /// outcome is folded to one report rather than kept per member for
    /// now).
    fn invoke(&self, action_id: &ActionId, subject: &[Item]) -> Vec<InvocationRequest> {
        if action_id != &ActionId::from_str(DELETE_ACTION) {
            return Vec::new();
        }

        let path_attribute = AttributeName::new(PATH_ATTRIBUTE);
        subject
            .iter()
            .filter_map(|item| match item.attributes.get(&path_attribute) {
                Some(Attribute::Path(path)) => Some(InvocationRequest::DeleteFile { path: path.clone() }),
                _ => None,
            })
            .collect()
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
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::PathBuf;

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

    fn item_with_path(path: &str) -> Item {
        let mut item = item_with_facets(&["path"]);
        let mut attributes = BTreeMap::new();
        attributes.insert(AttributeName::new(PATH_ATTRIBUTE), Attribute::Path(PathBuf::from(path)));
        item.attributes = attributes;
        item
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

    #[test]
    fn invoking_delete_produces_a_request_naming_the_subjects_path() {
        let item = item_with_path("/tmp/example.txt");
        let requests = FileAdapter.invoke(&ActionId::from_str(DELETE_ACTION), &[item]);
        assert_eq!(
            requests,
            vec![InvocationRequest::DeleteFile { path: PathBuf::from("/tmp/example.txt") }]
        );
    }

    /// §11.3: copy requires an argument (its destination) that argument
    /// resolution does not exist to supply yet, so it produces no
    /// request — the same "declared and offered, never invoked" gap this
    /// crate's own module doc comment already names.
    #[test]
    fn invoking_copy_produces_no_request() {
        let item = item_with_path("/tmp/example.txt");
        let requests = FileAdapter.invoke(&ActionId::from_str(COPY_ACTION), &[item]);
        assert!(requests.is_empty());
    }

    /// The multi-item-subject task brief's own worked example: deleting
    /// several files is several requests, one per file, because deleting
    /// is a per-file operation this Adapter — not Core — decided has that
    /// shape.
    #[test]
    fn invoking_delete_on_several_items_produces_one_request_per_item() {
        let a = item_with_path("/tmp/a.txt");
        let b = item_with_path("/tmp/b.txt");
        let requests = FileAdapter.invoke(&ActionId::from_str(DELETE_ACTION), &[a, b]);
        assert_eq!(
            requests,
            vec![
                InvocationRequest::DeleteFile { path: PathBuf::from("/tmp/a.txt") },
                InvocationRequest::DeleteFile { path: PathBuf::from("/tmp/b.txt") },
            ]
        );
    }

    /// The one boundary this whole crate exists to hold (§4.1): what it
    /// offers must not name a program, a binary, or an Integrator.
    #[test]
    fn the_offered_actions_name_no_program_binary_or_integrator() {
        let item = item_with_facets(&["path"]);
        let actions = FileAdapter.actions(&[item]);
        assert!(!actions.is_empty());
        for action in &actions {
            let text = format!("{:?} {} {}", action.id, action.label, action.glyph).to_lowercase();
            for forbidden in ["rm", "cp", "bash", "sh", "git", "integrator"] {
                assert!(!text.contains(forbidden), "an offered action must not name {forbidden}: {text}");
            }
        }
    }
}
