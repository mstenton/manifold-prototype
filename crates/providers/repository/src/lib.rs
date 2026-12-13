//! The repository Provider (§4, §7): discovers worktrees by composing the
//! filesystem enumeration and repository-description source contracts.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use manifold_protocols::{
    FilesystemBatch, FilesystemEntry, FilesystemExclusion, FilesystemSnapshot,
    FilesystemSnapshotReadRequest, RepositoryDescription, RepositoryDescriptionRequest,
};
use manifold_provider::{
    Presents, Provider, SearchResult, SourceAccess,
    score::{Score, Used},
};
use manifold_vocab::{
    Attribute, AttributeName, AttributeShape, Detail, Facet, FacetContract, Item, ItemId,
    PresentationHints, Registrations, RelationName, RelationOffer, RequestKind, ScopeName,
    SourceRequest, Unavailable,
};

const PROVENANCE: &str = "repository";
const REPOSITORY_GLYPH: &str = "\u{e702}";
const PATH_FACET: &str = "path";
const CONTAINER_FACET: &str = "container";
const REPOSITORY_FACET: &str = "repository";
const PATH_ATTRIBUTE: &str = "path";
const BRANCH_ATTRIBUTE: &str = "branch";
const REPOSITORY_RELATION: &str = "repository";
// As the files Provider: wait this long from the start of the walk, then
// answer with what has been reached (§1.2, §6.2).
const WALK_WAIT: Duration = Duration::from_millis(20);

/// Where no worktree of the user's is found: inside git's own storage, and in
/// build and dependency output. `.git` itself is kept, as it marks a worktree.
fn holds_no_worktree(entry: &FilesystemEntry) -> bool {
    let inside_git = entry
        .path
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|parent| parent == ".git");
    inside_git
        || (entry.is_directory
            && entry
                .path
                .file_name()
                .is_some_and(|name| name == "target" || name == "node_modules"))
}

/// One policy for the process, so that every read finds the same collection.
static POLICY: LazyLock<Arc<dyn FilesystemExclusion>> =
    LazyLock::new(|| Arc::new(holds_no_worktree));

pub struct RepositoryProvider {
    root: PathBuf,
    described: Mutex<Described>,
}

/// What has been learned from the snapshot so far. Its batches are only ever
/// appended, so each one is examined, and each worktree described, once.
#[derive(Default)]
struct Described {
    batches: usize,
    /// The first batch of the snapshot they are counted in. A new walk of the
    /// files is a different one, and everything is looked at again.
    walk: Option<Arc<FilesystemBatch>>,
    // `None` records a candidate that could not be described.
    worktrees: BTreeMap<PathBuf, Option<Item>>,
}

impl RepositoryProvider {
    /// Uses a provisional setting until projects-directory discovery has a
    /// widely-adopted XDG default; then this should use that rather than a
    /// Manifold-specific variable.
    pub fn from_environment() -> Self {
        let root = std::env::var_os("MANIFOLD_REPOSITORY_ROOT")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Projects")))
            .unwrap_or_else(|| PathBuf::from("~/Projects"));
        Self::from_root(root)
    }

    pub fn from_root(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            described: Mutex::default(),
        }
    }
}

impl Provider for RepositoryProvider {
    fn ranks(&self) -> Option<&dyn manifold_provider::Ranks> {
        Some(self)
    }

    fn relates(&self) -> Option<&dyn manifold_provider::Relates> {
        Some(self)
    }

    fn browses(&self) -> Option<&dyn manifold_provider::Browses> {
        Some(self)
    }

    fn presents(&self) -> Option<&dyn manifold_provider::Presents> {
        Some(self)
    }

    fn initialize(&self, source: Arc<dyn SourceAccess>) {
        // Starts the walk without waiting for it.
        let _ = read_snapshot(&self.root, source.as_ref(), Duration::ZERO);
    }

    fn search(
        &self,
        query: &str,
        modifiers: &[manifold_vocab::ModifierId],
        source: &dyn SourceAccess,
    ) -> SearchResult {
        if !modifiers.is_empty() {
            return SearchResult::default();
        }
        let Some(snapshot) = read_snapshot(&self.root, source, WALK_WAIT) else {
            return SearchResult::default();
        };
        let mut described = self
            .described
            .lock()
            .expect("repository descriptions mutex poisoned");
        let walk = snapshot.batches.first();
        if described.walk.as_ref().map(Arc::as_ptr) != walk.map(Arc::as_ptr) {
            *described = Described {
                walk: walk.cloned(),
                ..Described::default()
            };
        }
        for path in candidates(&snapshot, described.batches) {
            described.worktrees.entry(path).or_insert_with_key(|path| {
                describe_candidate(path, source).map(item_from_description)
            });
        }
        described.batches = snapshot.batches.len();
        let query = query.to_lowercase();
        let items = described
            .worktrees
            .values()
            .flatten()
            .filter(|item| {
                item.presentation_hints
                    .primary
                    .to_lowercase()
                    .contains(&query)
            })
            .cloned()
            .collect();
        SearchResult {
            items,
            reason: (!snapshot.complete).then_some(Unavailable::TimedOut),
        }
    }

    fn registrations(&self) -> Registrations {
        Registrations {
            facets: vec![
                (
                    Facet(PATH_FACET.to_string()),
                    FacetContract::RequiresAttribute {
                        name: AttributeName::new(PATH_ATTRIBUTE),
                        shape: AttributeShape::Path,
                    },
                ),
                (Facet(CONTAINER_FACET.to_string()), FacetContract::None),
                (Facet(REPOSITORY_FACET.to_string()), FacetContract::None),
            ],
            attribute_names: vec![
                (AttributeName::new(PATH_ATTRIBUTE), AttributeShape::Path),
                (AttributeName::new(BRANCH_ATTRIBUTE), AttributeShape::Text),
            ],
            lazy_attribute_names: Vec::new(),
            relation_names: vec![RelationName::new(REPOSITORY_RELATION)],
            scope: Some(ScopeName("repository".to_string())),
            scope_card: Some(manifold_vocab::ScopeCard::new("\u{f126}", "Repositories")),
            ..Registrations::default()
        }
    }
}

impl manifold_provider::Ranks for RepositoryProvider {
    fn weight(&self, item: &Item, query: &str, used: Used) -> i64 {
        // Git's own folder changes with every commit, checkout and fetch.
        let touched = match item.attributes.get(&AttributeName::new(PATH_ATTRIBUTE)) {
            Some(Attribute::Path(path)) => std::fs::metadata(path.join(".git"))
                .and_then(|git| git.modified())
                .ok(),
            _ => None,
        };
        Score::new(query)
            .used(used)
            .name(&item.presentation_hints.primary)
            .kind(30)
            .recent(touched)
            .total()
    }
}

impl manifold_provider::Relates for RepositoryProvider {
    fn relations(&self, item: &Item) -> Vec<RelationOffer> {
        item.attributes
            .contains_key(&AttributeName::new(PATH_ATTRIBUTE))
            .then(|| RelationOffer {
                volatile: false,
                name: RelationName::new(REPOSITORY_RELATION),
                label: "Repository".to_string(),
            })
            .into_iter()
            .collect()
    }
    fn resolve_relation(
        &self,
        item: &Item,
        relation: &RelationName,
        source: &dyn SourceAccess,
    ) -> Option<Vec<Item>> {
        if relation != &RelationName::new(REPOSITORY_RELATION) {
            return None;
        }
        let Attribute::Path(path) = item.attributes.get(&AttributeName::new(PATH_ATTRIBUTE))?
        else {
            return None;
        };
        describe_candidate(path, source)
            .map(item_from_description)
            .map(|item| vec![item])
    }
}

impl manifold_provider::Browses for RepositoryProvider {
    fn children(
        &self,
        container: &Item,
        _query: &str,
        _modifiers: &[manifold_vocab::ModifierId],
    ) -> Option<SearchResult> {
        (container.provenance == PROVENANCE).then_some(SearchResult::default())
    }
}

impl Presents for RepositoryProvider {
    /// What the repository itself says; the folder it is, and what is in it,
    /// is the files Provider's to say, since a repository has a path (§13.1).
    fn details(&self, item: &Item, _source: &dyn SourceAccess) -> Vec<Detail> {
        if !item.facets.contains(&Facet(REPOSITORY_FACET.to_string())) {
            return Vec::new();
        }
        match item.attributes.get(&AttributeName::new(BRANCH_ATTRIBUTE)) {
            Some(Attribute::Text(branch)) => vec![Detail {
                label: "Branch".to_string(),
                value: branch.clone(),
            }],
            _ => Vec::new(),
        }
    }
}

/// Candidate selection is deliberately based on the raw enumeration, not git:
/// every directory with a `.git` entry is checked. This includes nested
/// worktrees, which are emitted independently rather than pruned by ancestry.
fn candidates(snapshot: &FilesystemSnapshot, seen: usize) -> BTreeSet<PathBuf> {
    snapshot
        .batches
        .iter()
        .skip(seen)
        .flat_map(|batch| batch.entries())
        .filter(|entry| entry.path.file_name().is_some_and(|name| name == ".git"))
        .filter_map(|entry| entry.path.parent().map(Path::to_path_buf))
        .collect()
}

fn read_snapshot(
    root: &Path,
    source: &dyn SourceAccess,
    wait: Duration,
) -> Option<FilesystemSnapshot> {
    source
        .source(&SourceRequest {
            kind: RequestKind("filesystem-snapshot-read".into()),
            payload: Box::new(
                FilesystemSnapshotReadRequest::new(root, Arc::clone(&POLICY)).waiting(wait),
            ),
        })
        .ok()?
        .payload
        .downcast::<FilesystemSnapshot>()
        .ok()
        .map(|snapshot| *snapshot)
}

fn describe_candidate(path: &Path, source: &dyn SourceAccess) -> Option<RepositoryDescription> {
    let response = source
        .source(&SourceRequest {
            kind: RequestKind("repository-description".into()),
            payload: Box::new(RepositoryDescriptionRequest {
                path: path.to_path_buf(),
            }),
        })
        .ok()?;
    response
        .payload
        .downcast::<RepositoryDescription>()
        .ok()
        .map(|description| *description)
}

/// Where it is, with the home directory abbreviated.
fn location(path: &Path) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    match home.and_then(|home| path.strip_prefix(home).ok()) {
        Some(rest) => format!("~/{}", rest.to_string_lossy()),
        None => path.to_string_lossy().into_owned(),
    }
}

fn item_from_description(description: RepositoryDescription) -> Item {
    let path = description.worktree;
    let name = path
        .file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned();
    let mut attributes = BTreeMap::from([(
        AttributeName::new(PATH_ATTRIBUTE),
        Attribute::Path(path.clone()),
    )]);
    let trailing = description
        .branch
        .iter()
        .map(|branch| format!("\u{e725} {branch}"))
        .collect();
    let location = location(&path);
    if let Some(branch) = description.branch {
        attributes.insert(
            AttributeName::new(BRANCH_ATTRIBUTE),
            Attribute::Text(branch),
        );
    }
    Item {
        identity: ItemId::from_os_str(path.as_os_str()),
        kind: "Repository".to_string(),
        facets: BTreeSet::from([
            Facet(PATH_FACET.to_string()),
            Facet(CONTAINER_FACET.to_string()),
            Facet(REPOSITORY_FACET.to_string()),
        ]),
        attributes,
        provenance: PROVENANCE.to_string(),
        presentation_hints: PresentationHints {
            found_in: None,
            gauges: Default::default(),
            glyph: REPOSITORY_GLYPH.to_string(),
            primary: name,
            supporting: vec![location],
            bound_slots: Vec::new(),
            trailing,
            visual: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use manifold_provider::{Browses, Relates};

    struct FixtureSource {
        entries: Result<Vec<FilesystemEntry>, Unavailable>,
        descriptions: BTreeMap<PathBuf, Result<RepositoryDescription, Unavailable>>,
        described: Mutex<Vec<PathBuf>>,
    }

    impl SourceAccess for FixtureSource {
        fn source(
            &self,
            request: &SourceRequest,
        ) -> Result<manifold_vocab::SourceResponse, Unavailable> {
            if request.kind == RequestKind("filesystem-snapshot-read".into()) {
                return self
                    .entries
                    .clone()
                    .map(|entries| manifold_vocab::SourceResponse {
                        payload: Box::new(FilesystemSnapshot::completed(entries)),
                    });
            }
            let request = request
                .payload
                .downcast_ref::<RepositoryDescriptionRequest>()
                .ok_or(Unavailable::Failed)?;
            self.described.lock().unwrap().push(request.path.clone());
            self.descriptions
                .get(&request.path)
                .cloned()
                .unwrap_or(Err(Unavailable::NotApplicable))
                .map(|description| manifold_vocab::SourceResponse {
                    payload: Box::new(description),
                })
        }
    }

    fn entry(path: &str, is_directory: bool) -> FilesystemEntry {
        FilesystemEntry {
            path: PathBuf::from(path),
            is_directory,
            measure: None,
        }
    }

    fn provider_with(source: Arc<FixtureSource>) -> RepositoryProvider {
        let provider = RepositoryProvider::from_root("/projects");
        provider.initialize(source);
        provider
    }

    #[test]
    fn the_walk_keeps_the_git_marker_but_not_what_is_inside_it() {
        assert!(!holds_no_worktree(&entry("/p/app/.git", true)));
        assert!(holds_no_worktree(&entry("/p/app/.git/objects", true)));
        assert!(holds_no_worktree(&entry("/p/app/target", true)));
        assert!(holds_no_worktree(&entry("/p/app/node_modules", true)));
        assert!(!holds_no_worktree(&entry("/p/app/target", false)));
        assert!(!holds_no_worktree(&entry("/p/app/src", true)));
    }

    #[test]
    fn discovers_only_git_marked_directories_and_keeps_nested_repositories() {
        let outer = PathBuf::from("/projects/outer");
        let nested = outer.join("nested");
        let source = Arc::new(FixtureSource {
            entries: Ok(vec![
                entry("/projects/plain", true),
                entry("/projects/outer/.git", true),
                entry("/projects/outer/nested/.git", true),
                entry("/projects/bare/.git", true),
            ]),
            descriptions: BTreeMap::from([
                (
                    outer.clone(),
                    Ok(RepositoryDescription {
                        worktree: outer.clone(),
                        branch: Some("main".to_string()),
                    }),
                ),
                (
                    nested.clone(),
                    Ok(RepositoryDescription {
                        worktree: nested.clone(),
                        branch: None,
                    }),
                ),
                (PathBuf::from("/projects/bare"), Err(Unavailable::Failed)),
            ]),
            described: Mutex::new(Vec::new()),
        });
        let provider = provider_with(Arc::clone(&source));
        let result = provider.search("", &[], source.as_ref());

        assert_eq!(result.items.len(), 2);
        assert_eq!(result.items[0].presentation_hints.primary, "outer");
        assert_eq!(result.items[1].presentation_hints.primary, "nested");
        assert!(
            !result.items[1]
                .attributes
                .contains_key(&AttributeName::new(BRANCH_ATTRIBUTE)),
            "a source response without a branch does not trigger another lookup"
        );
        assert_eq!(source.described.lock().unwrap().len(), 3);
    }

    #[test]
    fn registers_and_carries_the_repository_shape_and_branch() {
        let path = PathBuf::from("/projects/manifold");
        let source = Arc::new(FixtureSource {
            entries: Ok(vec![entry("/projects/manifold/.git", true)]),
            descriptions: BTreeMap::from([(
                path.clone(),
                Ok(RepositoryDescription {
                    worktree: path.clone(),
                    branch: Some("main".to_string()),
                }),
            )]),
            described: Mutex::new(Vec::new()),
        });
        let provider = provider_with(Arc::clone(&source));
        let item = provider
            .search("", &[], source.as_ref())
            .items
            .pop()
            .unwrap();

        assert!(item.facets.contains(&Facet(PATH_FACET.to_string())));
        assert!(item.facets.contains(&Facet(CONTAINER_FACET.to_string())));
        assert!(item.facets.contains(&Facet(REPOSITORY_FACET.to_string())));
        assert_eq!(
            item.attributes.get(&AttributeName::new(BRANCH_ATTRIBUTE)),
            Some(&Attribute::Text("main".to_string()))
        );
        let children = provider
            .children(&item, "", &[])
            .expect("repository containers are recognised");
        assert!(children.items.is_empty());
        assert_eq!(children.reason, None);
    }

    #[test]
    fn enumeration_failure_produces_no_items() {
        let source = Arc::new(FixtureSource {
            entries: Err(Unavailable::Failed),
            descriptions: BTreeMap::new(),
            described: Mutex::new(Vec::new()),
        });
        let provider = provider_with(Arc::clone(&source));

        assert!(provider.search("", &[], source.as_ref()).items.is_empty());
    }

    #[test]
    fn unavailable_repository_descriptions_produce_no_items() {
        let source = Arc::new(FixtureSource {
            entries: Ok(vec![entry("/projects/worktree/.git", true)]),
            descriptions: BTreeMap::from([(
                PathBuf::from("/projects/worktree"),
                Err(Unavailable::NotApplicable),
            )]),
            described: Mutex::new(Vec::new()),
        });
        let provider = provider_with(Arc::clone(&source));

        assert!(provider.search("", &[], source.as_ref()).items.is_empty());
    }

    #[test]
    fn resolves_a_repository_for_a_path_item_emitted_by_another_provider() {
        let file = PathBuf::from("/projects/manifold/src/lib.rs");
        let worktree = PathBuf::from("/projects/manifold");
        let source = FixtureSource {
            entries: Ok(Vec::new()),
            descriptions: BTreeMap::from([(
                file.clone(),
                Ok(RepositoryDescription {
                    worktree: worktree.clone(),
                    branch: Some("main".to_string()),
                }),
            )]),
            described: Mutex::new(Vec::new()),
        };
        let item = Item {
            identity: ItemId::from_os_str(file.as_os_str()),
            kind: "File".to_string(),
            facets: BTreeSet::from([Facet(PATH_FACET.to_string())]),
            attributes: BTreeMap::from([(
                AttributeName::new(PATH_ATTRIBUTE),
                Attribute::Path(file),
            )]),
            provenance: "files".to_string(),
            presentation_hints: PresentationHints::default(),
        };
        let provider = RepositoryProvider::from_root("/projects");

        let resolved = provider
            .resolve_relation(&item, &RelationName::new(REPOSITORY_RELATION), &source)
            .expect("a path item is a repository relation candidate");

        assert_eq!(resolved.len(), 1);
        assert_eq!(resolved[0].provenance, PROVENANCE);
        assert_eq!(
            resolved[0]
                .attributes
                .get(&AttributeName::new(PATH_ATTRIBUTE)),
            Some(&Attribute::Path(worktree))
        );
        assert_eq!(
            source.described.lock().unwrap().as_slice(),
            &[PathBuf::from("/projects/manifold/src/lib.rs")]
        );
    }

    #[test]
    fn a_repository_states_its_branch() {
        let item = item_from_description(RepositoryDescription {
            worktree: "/work/manifold".into(),
            branch: Some("main".to_string()),
        });
        let said =
            RepositoryProvider::from_root("/projects").details(&item, &manifold_provider::NoSource);
        assert_eq!(said.len(), 1);
        assert_eq!(
            (said[0].label.as_str(), said[0].value.as_str()),
            ("Branch", "main")
        );
    }
}
