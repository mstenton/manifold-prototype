//! The file capability (§4, §4.1): declares what a `path` shape affords.
//!
//! Named after the shape it matches, never after a program (§4.1) — no
//! editor, file manager, or command is named anywhere in this crate, and
//! none should ever be added here. Choosing *which* program performs an
//! action is Core's job, resolved through provenance and config, not an
//! Adapter's (§4.2).

use std::collections::BTreeSet;

use manifold_adapter::Adapter;
use manifold_protocols::{
    CopyFileRequest, DeleteFileRequest, EditPathRequest, OpenPathRequest, OpenTerminalRequest,
    PathsExistRequest,
};
use manifold_vocab::{
    Action, ActionId, ArgumentRequirement, Attribute, AttributeName, AttributeShape, Disposition,
    Exposure, Facet, FacetContract, InvocationRequest, Item, Performer, PremiseFailure,
    PremiseRequest, Registrations, RequestKind,
};

const PATH_FACET: &str = "path";
const CONTAINER_FACET: &str = "container";
const PATH_ATTRIBUTE: &str = "path";
const COPY_ACTION: &str = "copy";
const DELETE_ACTION: &str = "delete";
const TERMINAL_ACTION: &str = "open-terminal";
/// Declared by a path its emitter expects to be opened as it is.
const OPENABLE_FACET: &str = "openable";
const OPEN_ACTION: &str = "open-file";
/// Declared by a path that holds writing, which is opened to be edited.
const TEXT_FACET: &str = "text-file";
/// Where in it, when the emitter knows.
const LINE_ATTRIBUTE: &str = "line";

/// Copy's argument requirement (§11.3, this crate's own task brief): a
/// destination carrying both `path` and `container` — `path` alone is any
/// file, `container` alone only means "you may ask me for children"
/// (a zip archive has it with no `path` to speak of), and it takes both
/// together to mean a place on the filesystem that holds things. **Not
/// kind** — the task brief is explicit that expressing this as a kind
/// would make a Provider's differently-kinded container (a `Vault`, say)
/// invisible as a destination despite being a valid one.
fn copy_destination_requirement() -> ArgumentRequirement {
    ArgumentRequirement::Selection {
        facets: [
            Facet(PATH_FACET.to_string()),
            Facet(CONTAINER_FACET.to_string()),
        ]
        .into_iter()
        .collect::<BTreeSet<_>>(),
    }
}

/// Delete's world premise (§6.1, §11.4): every fixed subject member still
/// exists. The Adapter only names the question; the filesystem Integrator
/// answers it at both checkpoints.
fn delete_premise(subject: &[Item]) -> Option<PremiseRequest> {
    let path_attribute = AttributeName::new(PATH_ATTRIBUTE);
    let paths = subject
        .iter()
        .map(|item| match item.attributes.get(&path_attribute) {
            Some(Attribute::Path(path)) => Some(path.clone()),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    (!paths.is_empty()).then_some(PremiseRequest::new(
        RequestKind("paths-exist".into()),
        PremiseFailure::Unavailable,
        PathsExistRequest { paths },
    ))
}

fn open(item: &Item, path: std::path::PathBuf) -> InvocationRequest {
    if !item.facets.contains(&Facet(TEXT_FACET.to_string())) {
        return InvocationRequest {
            kind: RequestKind("path-open".into()),
            payload: Box::new(OpenPathRequest { path }),
        };
    }
    let line = match item.attributes.get(&AttributeName::new(LINE_ATTRIBUTE)) {
        Some(Attribute::Text(line)) => line.parse().ok(),
        _ => None,
    };
    InvocationRequest {
        kind: RequestKind("path-edit".into()),
        payload: Box::new(EditPathRequest { path, line }),
    }
}

/// Where a folder on the filesystem is.
fn directory(item: &Item) -> Option<&std::path::Path> {
    if !item.facets.contains(&Facet(CONTAINER_FACET.to_string())) {
        return None;
    }
    match item.attributes.get(&AttributeName::new(PATH_ATTRIBUTE)) {
        Some(Attribute::Path(path)) => Some(path),
        _ => None,
    }
}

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
        let matches =
            !subject.is_empty() && subject.iter().all(|item| item.facets.contains(&path_facet));

        if matches {
            let mut actions = vec![
                // Copying and deleting a file touch nothing Core owns
                // (§4): no Layer moves, no cursor moves. Only an
                // Integrator can carry either out.
                Action {
                    id: ActionId::from_str(COPY_ACTION),
                    label: "Copy".to_string(),
                    glyph: "\u{f0c5}".to_string(),
                    performer: Performer::Integrator,
                    disposition: Disposition::Stay,
                    exposure: Exposure::ActionLayer,
                    // Copy has no world premise. Its source may still
                    // vanish later; that is the Integrator's invocation
                    // result, not a condition to offer copy on (§11.1).
                    premises: Vec::new(),
                    unavailable: None,
                    // §11.3: copy needs a destination before it can
                    // invoke — Core resolves it by pushing a scope Layer
                    // constrained to items carrying both `path` and
                    // `container` (this Adapter names the facets, never
                    // the source).
                    argument: Some(copy_destination_requirement()),
                },
            ];

            // A malformed path-facet item cannot name the world question,
            // so Delete is not declared for it rather than pretending its
            // premise holds. Registered items always carry this attribute.
            if let Some(premise) = delete_premise(subject) {
                actions.push(Action {
                    id: ActionId::from_str(DELETE_ACTION),
                    label: "Delete".to_string(),
                    glyph: "\u{f1f8}".to_string(),
                    performer: Performer::Integrator,
                    disposition: Disposition::Stay,
                    exposure: Exposure::ActionLayer,
                    premises: vec![premise],
                    unavailable: None,
                    // §11.3: confirmation is a requirement like Copy's
                    // destination. Core holds this incomplete invocation
                    // until Confirm fills it, or Cancel abandons it.
                    argument: Some(ArgumentRequirement::Confirmation),
                });
            }
            // A folder on the filesystem: both facets, as for a copy's
            // destination. One, because a window each is not what a marked
            // set is for.
            if matches!(subject, [item] if directory(item).is_some()) {
                actions.push(Action {
                    id: ActionId::from_str(TERMINAL_ACTION),
                    label: "Open terminal here".to_string(),
                    glyph: "\u{f120}".to_string(),
                    performer: Performer::Integrator,
                    disposition: Disposition::DismissOnSuccess,
                    exposure: Exposure::ActionLayer,
                    premises: Vec::new(),
                    unavailable: None,
                    argument: None,
                });
            }
            let openable = Facet(OPENABLE_FACET.to_string());
            if subject.iter().all(|item| item.facets.contains(&openable)) {
                let text = Facet(TEXT_FACET.to_string());
                let editing = subject.iter().all(|item| item.facets.contains(&text));
                let (label, glyph) = if editing {
                    ("Edit", "\u{f044}")
                } else {
                    ("Open", "\u{f08e}")
                };
                // First, as what is most often wanted.
                actions.insert(
                    0,
                    Action {
                        id: ActionId::from_str(OPEN_ACTION),
                        label: label.to_string(),
                        glyph: glyph.to_string(),
                        performer: Performer::Integrator,
                        disposition: Disposition::DismissOnSuccess,
                        exposure: Exposure::ActionLayer,
                        premises: Vec::new(),
                        unavailable: None,
                        argument: None,
                    },
                );
            }
            actions
        } else {
            Vec::new()
        }
    }

    fn default_for_kinds(&self) -> Vec<(String, ActionId)> {
        ["Download", "File"]
            .map(|kind| (kind.to_string(), ActionId::from_str(OPEN_ACTION)))
            .to_vec()
    }

    /// Produces one delete request per subject member (§4.2, multi-item-
    /// subject task brief): deleting four files is four requests, because
    /// deleting is a per-file filesystem call and this Adapter is the one
    /// role that knows that — not a property Core asked for or that this
    /// Adapter declares anywhere else. A subject of one still produces
    /// exactly one request; nothing here special-cases that count.
    ///
    /// Copy produces one `CopyFile` request per subject member once Core
    /// has resolved a destination (§11.3), the same per-member shape
    /// delete already uses and for the same reason: copying four files
    /// into one directory is four filesystem calls, and this Adapter is
    /// the one role that knows that. `to` is `argument`'s own `path`
    /// joined with each source's file name — the same thing a shell's
    /// `cp src1 src2 destdir/` does, decided here because only this
    /// Adapter's own operation has that shape (`Adapter::invoke`'s own
    /// doc comment). No `argument` (§11.3's pending state never resolved,
    /// or this Adapter is asked about a subject with no name to copy
    /// from) produces no requests — Core reports that as unavailability
    /// (§11.5), not as an error.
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
    fn invoke(
        &self,
        action_id: &ActionId,
        subject: &[Item],
        argument: Option<manifold_vocab::Argument<'_>>,
    ) -> Vec<InvocationRequest> {
        if action_id == &ActionId::from_str(TERMINAL_ACTION) {
            return subject
                .iter()
                .filter_map(directory)
                .map(|directory| InvocationRequest {
                    kind: RequestKind("terminal-open".into()),
                    payload: Box::new(OpenTerminalRequest {
                        directory: directory.to_path_buf(),
                    }),
                })
                .collect();
        }
        let path_facet = Facet(PATH_FACET.to_string());
        if subject.is_empty() || !subject.iter().all(|item| item.facets.contains(&path_facet)) {
            return Vec::new();
        }
        let path_attribute = AttributeName::new(PATH_ATTRIBUTE);

        if action_id == &ActionId::from_str(OPEN_ACTION) {
            return subject
                .iter()
                .filter_map(|item| match item.attributes.get(&path_attribute) {
                    Some(Attribute::Path(path)) => Some(open(item, path.clone())),
                    _ => None,
                })
                .collect();
        }

        if action_id == &ActionId::from_str(DELETE_ACTION) {
            return subject
                .iter()
                .filter_map(|item| match item.attributes.get(&path_attribute) {
                    Some(Attribute::Path(path)) => Some(InvocationRequest {
                        kind: RequestKind("delete-file".into()),
                        payload: Box::new(DeleteFileRequest { path: path.clone() }),
                    }),
                    _ => None,
                })
                .collect();
        }

        if action_id == &ActionId::from_str(COPY_ACTION) {
            let Some(Attribute::Path(destination)) = (match argument {
                Some(manifold_vocab::Argument::Item(item)) => item.attributes.get(&path_attribute),
                _ => None,
            }) else {
                return Vec::new();
            };

            return subject
                .iter()
                .filter_map(|item| match item.attributes.get(&path_attribute) {
                    Some(Attribute::Path(from)) => {
                        let to = destination.join(from.file_name()?);
                        Some(InvocationRequest {
                            kind: RequestKind("copy-file".into()),
                            payload: Box::new(CopyFileRequest {
                                from: from.clone(),
                                to,
                            }),
                        })
                    }
                    _ => None,
                })
                .collect();
        }

        Vec::new()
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
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::PathBuf;

    fn item_with_facets(facets: &[&str]) -> Item {
        Item {
            identity: manifold_vocab::ItemId::from_str("test"),
            kind: "File".to_string(),
            facets: facets
                .iter()
                .map(|f| Facet(f.to_string()))
                .collect::<BTreeSet<_>>(),
            attributes: Default::default(),
            provenance: "test".to_string(),
            presentation_hints: manifold_vocab::PresentationHints::default(),
        }
    }

    fn item_with_path(path: &str) -> Item {
        let mut item = item_with_facets(&["path"]);
        let mut attributes = BTreeMap::new();
        attributes.insert(
            AttributeName::new(PATH_ATTRIBUTE),
            Attribute::Path(PathBuf::from(path)),
        );
        item.attributes = attributes;
        item
    }

    fn assert_delete_request(request: &InvocationRequest, path: &str) {
        assert_eq!(request.kind, RequestKind("delete-file".into()));
        assert_eq!(
            request.payload.downcast_ref::<DeleteFileRequest>(),
            Some(&DeleteFileRequest {
                path: PathBuf::from(path)
            })
        );
    }

    fn assert_copy_request(request: &InvocationRequest, from: &str, to: &str) {
        assert_eq!(request.kind, RequestKind("copy-file".into()));
        assert_eq!(
            request.payload.downcast_ref::<CopyFileRequest>(),
            Some(&CopyFileRequest {
                from: PathBuf::from(from),
                to: PathBuf::from(to),
            })
        );
    }

    #[test]
    fn bids_on_an_item_with_the_path_facet() {
        let item = item_with_facets(&["path"]);
        let actions = FileAdapter.actions(&[item]);
        assert!(!actions.is_empty());
    }

    #[test]
    fn offers_nothing_on_a_container_without_a_path() {
        let item = item_with_facets(&["container"]);
        let actions = FileAdapter.actions(&[item]);
        assert!(actions.is_empty());
    }

    #[test]
    fn invoking_delete_produces_a_request_naming_the_subjects_path() {
        let item = item_with_path("/tmp/example.txt");
        let requests = FileAdapter.invoke(&ActionId::from_str(DELETE_ACTION), &[item], None);
        assert_delete_request(&requests[0], "/tmp/example.txt");
    }

    /// §11.3: copy requires an argument (its destination), and this
    /// Adapter is only ever asked with `None` when Core has not resolved
    /// one — the pending state (§11) never started this invocation, so
    /// it produces no request rather than guessing a destination.
    #[test]
    fn invoking_copy_with_no_resolved_argument_produces_no_request() {
        let item = item_with_path("/tmp/example.txt");
        let requests = FileAdapter.invoke(&ActionId::from_str(COPY_ACTION), &[item], None);
        assert!(requests.is_empty());
    }

    /// §11.3's argument-resolution task: once Core has resolved a
    /// destination, copy produces a request naming both the source and
    /// where it lands — the destination's own path joined with the
    /// source's file name, the same shape a shell's `cp` gives each file.
    #[test]
    fn invoking_copy_with_a_resolved_argument_produces_a_request_naming_both_paths() {
        let item = item_with_path("/tmp/example.txt");
        let destination = item_with_path("/tmp/dest");
        let requests = FileAdapter.invoke(
            &ActionId::from_str(COPY_ACTION),
            &[item],
            Some(manifold_vocab::Argument::Item(&destination)),
        );
        assert_copy_request(&requests[0], "/tmp/example.txt", "/tmp/dest/example.txt");
    }

    /// The multi-item-subject task brief's own worked example: deleting
    /// several files is several requests, one per file, because deleting
    /// is a per-file operation this Adapter — not Core — decided has that
    /// shape.
    #[test]
    fn invoking_delete_on_several_items_produces_one_request_per_item() {
        let a = item_with_path("/tmp/a.txt");
        let b = item_with_path("/tmp/b.txt");
        let requests = FileAdapter.invoke(&ActionId::from_str(DELETE_ACTION), &[a, b], None);
        assert_eq!(requests.len(), 2);
        assert_delete_request(&requests[0], "/tmp/a.txt");
        assert_delete_request(&requests[1], "/tmp/b.txt");
    }

    /// Copying several selected files into one directory is one request
    /// per source file, each landing under the same destination with its
    /// own name preserved — the multi-item-subject shape, exercised for
    /// copy the same way it already is for delete.
    #[test]
    fn invoking_copy_on_several_items_produces_one_request_per_item_sharing_the_destination() {
        let a = item_with_path("/tmp/a.txt");
        let b = item_with_path("/tmp/b.txt");
        let destination = item_with_path("/tmp/dest");
        let requests = FileAdapter.invoke(
            &ActionId::from_str(COPY_ACTION),
            &[a, b],
            Some(manifold_vocab::Argument::Item(&destination)),
        );
        assert_eq!(requests.len(), 2);
        assert_copy_request(&requests[0], "/tmp/a.txt", "/tmp/dest/a.txt");
        assert_copy_request(&requests[1], "/tmp/b.txt", "/tmp/dest/b.txt");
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
                assert!(
                    !text.contains(forbidden),
                    "an offered action must not name {forbidden}: {text}"
                );
            }
        }
    }

    /// §11.3's own boundary: copy's argument requirement names facets and
    /// nothing else — never the files Provider, a path, or a program. The
    /// requirement is exactly `{path, container}`, the facets §4 already
    /// registers, not a third name this Adapter invented.
    #[test]
    fn copys_argument_requirement_names_only_the_path_and_container_facets() {
        let item = item_with_facets(&["path"]);
        let actions = FileAdapter.actions(&[item]);
        let copy = actions
            .iter()
            .find(|action| action.id == ActionId::from_str(COPY_ACTION))
            .expect("copy must be offered");

        let Some(ArgumentRequirement::Selection { facets }) = &copy.argument else {
            panic!("expected copy to declare a selection requirement");
        };
        let mut names: Vec<&str> = facets.iter().map(|facet| facet.0.as_str()).collect();
        names.sort();
        assert_eq!(names, vec!["container", "path"]);
    }

    #[test]
    fn delete_declares_confirmation_and_an_existence_premise() {
        let item = item_with_path("/tmp/example.txt");
        let actions = FileAdapter.actions(&[item]);
        let delete = actions
            .iter()
            .find(|action| action.id == ActionId::from_str(DELETE_ACTION))
            .expect("a path item with its required attribute affords Delete");

        assert_eq!(delete.argument, Some(ArgumentRequirement::Confirmation));
        let premise = delete.premises.first().expect("delete must have a premise");
        assert_eq!(premise.kind, RequestKind("paths-exist".into()));
        assert_eq!(
            premise.payload.downcast_ref::<PathsExistRequest>(),
            Some(&PathsExistRequest {
                paths: vec![PathBuf::from("/tmp/example.txt")],
            })
        );
    }

    #[test]
    fn only_one_folder_offers_a_terminal() {
        let item = |facets: &[&str]| Item {
            identity: manifold_vocab::ItemId::from_str("/tmp/x"),
            kind: "Directory".to_string(),
            facets: facets.iter().map(|f| Facet(f.to_string())).collect(),
            attributes: [(
                AttributeName::new(PATH_ATTRIBUTE),
                Attribute::Path("/tmp/x".into()),
            )]
            .into(),
            provenance: "test".to_string(),
            presentation_hints: Default::default(),
        };
        let offers = |subject: &[Item]| {
            FileAdapter
                .actions(subject)
                .iter()
                .any(|action| action.id == ActionId::from_str(TERMINAL_ACTION))
        };
        let folder = item(&["path", "container"]);
        assert!(offers(std::slice::from_ref(&folder)));
        assert!(!offers(&[item(&["path"])]));
        assert!(!offers(&[folder.clone(), folder]));
    }
}
