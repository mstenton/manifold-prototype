//! Workspaces (§4): the places windows are, each related to what is on it,
//! and each window to its place (§13.3).

use std::collections::{BTreeMap, BTreeSet};

use manifold_protocols::{Workspace, WorkspaceListRequest};
use manifold_provider::{
    Presents, Provider, SearchResult, SourceAccess,
    score::{Score, Used},
};
use manifold_vocab::{
    Arrangement, Attribute, AttributeName, AttributeShape, Detail, Facet, FacetContract, Item,
    ItemId, ModifierId, PresentationHints, Registrations, RelationName, RelationOffer, RequestKind,
    ScopeName, SourceRequest, Tile, Unavailable,
};

use super::{ApplicationsProvider, WINDOW_FACET, WORKSPACE_ATTRIBUTE, window_item};

const PROVENANCE: &str = "workspaces";
const WORKSPACE: &str = "Workspace";
const WORKSPACE_FACET: &str = "workspace";
const ID_ATTRIBUTE: &str = "workspace-id";
const NAME_ATTRIBUTE: &str = "workspace-name";
const WINDOWS_RELATION: &str = "workspace-windows";
const WORKSPACE_RELATION: &str = "window-on-workspace";

pub struct WorkspacesProvider {
    /// For the names and icons of what a window belongs to.
    applications: ApplicationsProvider,
}

fn list(source: &dyn SourceAccess) -> Result<Vec<Workspace>, Unavailable> {
    source
        .source(&SourceRequest {
            kind: RequestKind("workspace-list".into()),
            payload: Box::new(WorkspaceListRequest),
        })?
        .payload
        .downcast::<Vec<Workspace>>()
        .map(|workspaces| *workspaces)
        .map_err(|_| Unavailable::Failed)
}

fn text<'a>(item: &'a Item, name: &str) -> Option<&'a str> {
    match item.attributes.get(&AttributeName::new(name)) {
        Some(Attribute::Text(value)) => Some(value),
        _ => None,
    }
}

fn is(item: &Item, facet: &str) -> bool {
    item.facets.contains(&Facet(facet.to_string()))
}

impl WorkspacesProvider {
    pub fn from_environment() -> Self {
        Self::new(ApplicationsProvider::from_environment())
    }

    pub fn new(applications: ApplicationsProvider) -> Self {
        Self { applications }
    }

    /// The applications on `workspace`, each named once, in focus order.
    fn occupants(&self, workspace: &Workspace) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for placed in &workspace.windows {
            let class = &placed.window.application;
            let name = self
                .applications
                .entries()
                .iter()
                .find(|application| application.owns(class))
                .map_or_else(|| class.clone(), |found| found.entry.name.clone());
            if !name.is_empty() && !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }

    fn item(&self, workspace: &Workspace) -> Item {
        let occupants = self.occupants(workspace);
        let mut trailing = Vec::new();
        if workspace.shown {
            trailing.push("shown".to_string());
        }
        trailing.push(workspace.monitor.clone());
        Item {
            identity: ItemId::from_str(&format!("workspace:{}", workspace.id)),
            kind: WORKSPACE.to_string(),
            facets: BTreeSet::from([Facet(WORKSPACE_FACET.to_string())]),
            attributes: BTreeMap::from([
                (
                    AttributeName::new(ID_ATTRIBUTE),
                    Attribute::Text(workspace.id.clone()),
                ),
                (
                    AttributeName::new(NAME_ATTRIBUTE),
                    Attribute::Text(workspace.name.clone()),
                ),
            ]),
            provenance: PROVENANCE.to_string(),
            presentation_hints: PresentationHints {
                found_in: None,
                gauges: Default::default(),
                glyph: "\u{f24d}".to_string(),
                primary: format!("Workspace {}", workspace.name),
                supporting: vec![if occupants.is_empty() {
                    "Empty".to_string()
                } else {
                    occupants.join(", ")
                }],
                bound_slots: Vec::new(),
                trailing,
                visual: None,
            },
        }
    }

    /// The workspace `item` names, as it is now.
    fn current(&self, item: &Item, source: &dyn SourceAccess) -> Option<Workspace> {
        let id = text(item, ID_ATTRIBUTE)?;
        list(source).ok()?.into_iter().find(|w| w.id == id)
    }
}

impl Provider for WorkspacesProvider {
    fn ranks(&self) -> Option<&dyn manifold_provider::Ranks> {
        Some(self)
    }

    fn relates(&self) -> Option<&dyn manifold_provider::Relates> {
        Some(self)
    }

    fn presents(&self) -> Option<&dyn manifold_provider::Presents> {
        Some(self)
    }

    fn registrations(&self) -> Registrations {
        Registrations {
            facets: vec![(Facet(WORKSPACE_FACET.to_string()), FacetContract::None)],
            attribute_names: vec![
                (AttributeName::new(ID_ATTRIBUTE), AttributeShape::Text),
                (AttributeName::new(NAME_ATTRIBUTE), AttributeShape::Text),
            ],
            relation_names: vec![
                RelationName::new(WINDOWS_RELATION),
                RelationName::new(WORKSPACE_RELATION),
            ],
            scope: Some(ScopeName("workspaces".to_string())),
            scope_card: Some(manifold_vocab::ScopeCard::new("\u{f24d}", "Workspaces")),
            ..Registrations::default()
        }
    }

    /// A workspace is found by its number or by what is on it.
    fn search(
        &self,
        query: &str,
        modifiers: &[ModifierId],
        source: &dyn SourceAccess,
    ) -> SearchResult {
        if !modifiers.is_empty() {
            return SearchResult::default();
        }
        let query = query.trim().to_lowercase();
        let (workspaces, reason) = match list(source) {
            Ok(workspaces) => (workspaces, None),
            Err(reason) => (Vec::new(), Some(reason)),
        };
        let items = workspaces
            .iter()
            .map(|workspace| (self.item(workspace), workspace))
            .filter(|(item, workspace)| {
                let hints = &item.presentation_hints;
                hints.primary.to_lowercase().contains(&query)
                    || hints.supporting[0].to_lowercase().contains(&query)
                    || workspace
                        .windows
                        .iter()
                        .any(|p| p.window.title.to_lowercase().contains(&query))
            })
            .map(|(item, _)| item)
            .collect();
        SearchResult { items, reason }
    }
}

impl manifold_provider::Ranks for WorkspacesProvider {
    fn weight(&self, item: &Item, query: &str, used: Used) -> i64 {
        Score::new(query)
            .used(used)
            .name(&item.presentation_hints.primary)
            .also(&item.presentation_hints.supporting.join(" "))
            .kind(38)
            .total()
    }
}

impl manifold_provider::Relates for WorkspacesProvider {
    /// A workspace has windows; a window, whoever listed it, has a workspace.
    fn relations(&self, item: &Item) -> Vec<RelationOffer> {
        let offer = |name: &str, label: &str| RelationOffer {
            name: RelationName::new(name),
            label: label.to_string(),
            volatile: true,
        };
        if is(item, WORKSPACE_FACET) {
            vec![offer(WINDOWS_RELATION, "Windows")]
        } else if is(item, WINDOW_FACET) && text(item, WORKSPACE_ATTRIBUTE).is_some() {
            vec![offer(WORKSPACE_RELATION, "Workspace")]
        } else {
            Vec::new()
        }
    }

    fn resolve_relation(
        &self,
        item: &Item,
        relation: &RelationName,
        source: &dyn SourceAccess,
    ) -> Option<Vec<Item>> {
        if relation == &RelationName::new(WINDOWS_RELATION) {
            let workspace = self.current(item, source)?;
            return Some(
                workspace
                    .windows
                    .into_iter()
                    .map(|placed| {
                        let icon = self
                            .applications
                            .entries()
                            .iter()
                            .find(|a| a.owns(&placed.window.application))
                            .and_then(|a| a.icon.as_ref());
                        window_item(placed.window, icon)
                    })
                    .collect(),
            );
        }
        if relation == &RelationName::new(WORKSPACE_RELATION) {
            let name = text(item, WORKSPACE_ATTRIBUTE)?;
            return Some(
                list(source)
                    .ok()?
                    .iter()
                    .filter(|workspace| workspace.name == name)
                    .map(|workspace| self.item(workspace))
                    .collect(),
            );
        }
        None
    }
}

impl Presents for WorkspacesProvider {
    fn window_arrangement(&self, item: &Item, source: &dyn SourceAccess) -> Option<Arrangement> {
        let workspace = self.current(item, source)?;
        (!workspace.windows.is_empty() && workspace.width > 0 && workspace.height > 0).then(|| {
            Arrangement {
                width: workspace.width,
                height: workspace.height,
                tiles: workspace
                    .windows
                    .into_iter()
                    .map(|p| Tile {
                        window: p.window.id,
                        x: p.x,
                        y: p.y,
                        width: p.width,
                        height: p.height,
                    })
                    .collect(),
            }
        })
    }

    /// The words for the picture (§10.4).
    fn details(&self, item: &Item, source: &dyn SourceAccess) -> Vec<Detail> {
        if !is(item, WORKSPACE_FACET) {
            return Vec::new();
        }
        let Some(workspace) = self.current(item, source) else {
            return Vec::new();
        };
        let detail = |label: &str, value: String| Detail {
            label: label.to_string(),
            value,
        };
        let occupants = self.occupants(&workspace);
        let mut said = vec![
            detail("Monitor", workspace.monitor.clone()),
            detail("Windows", workspace.windows.len().to_string()),
        ];
        if !occupants.is_empty() {
            said.push(detail("Running", occupants.join(", ")));
        }
        said
    }
}
