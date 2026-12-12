//! The editor domain (§4): what is open, what was edited lately, what is to be
//! done, and a place to write something down.

mod capture;

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};

use manifold_protocols::{
    AgendaEntry, AgendaRequest, CaptureTarget, CaptureTargetsRequest, EditorBuffer, EditorState,
    EditorStateRequest,
};
use manifold_provider::{
    Presents, Provider, SearchResult, SigilCandidate, SourceAccess,
    score::{Score, Used, matched},
};
use manifold_vocab::{
    Attribute, AttributeName, AttributeShape, CardKey, CommittedToken, CommittedTokenKind,
    Conditions, Detail, Facet, FacetContract, IdentityKey, Item, ItemId, Meaning, Modifier,
    ModifierId, PanelField, PanelSpec, PanelValue, PresentationHints, Registrations, RequestKind,
    ScopeName, Section, SectionId, Sighting, SourceRequest, Unavailable,
};

const PROVENANCE: &str = "editor";
const CONTAINER_ATTRIBUTE: &str = "editor-container";
/// Marks what is listed inside a container, which needs no heading.
const CHILD_FACET: &str = "editor-child";
const SHOWN: usize = 4;
/// Each filter, by what an item already is: its id, its name, its glyph, what
/// it means, and the facet an item must carry. Together they intersect.
const FILTERS: [(&str, &str, &str, &str, &str); 4] = [
    (
        "editor:buffers",
        "buffers",
        "\u{f044}",
        "Open buffers",
        "buffer",
    ),
    (
        "editor:recent",
        "recent",
        "\u{f1da}",
        "Recent files",
        "editor-recent",
    ),
    (
        "editor:agenda",
        "agenda",
        "\u{f073}",
        "Agenda entries",
        "agenda-entry",
    ),
    (
        "editor:unsaved",
        "unsaved",
        "\u{f0c7}",
        "Unsaved buffers",
        "unsaved",
    ),
];
/// A shorter query is not worth waking the agenda for.
const AGENDA_QUERY: usize = 3;

#[derive(Default)]
pub struct EditorProvider {
    /// Kept for the panel and containers, which are not handed one.
    source: OnceLock<Arc<dyn SourceAccess>>,
}

fn ask<Q: Send + Sync + 'static, A: 'static>(
    source: &dyn SourceAccess,
    kind: &str,
    question: Q,
) -> Result<A, Unavailable> {
    source
        .source(&SourceRequest {
            kind: RequestKind(kind.into()),
            payload: Box::new(question),
        })?
        .payload
        .downcast::<A>()
        .map(|answer| *answer)
        .map_err(|_| Unavailable::Failed)
}

fn state(source: &dyn SourceAccess) -> Result<EditorState, Unavailable> {
    ask(source, "editor-state", EditorStateRequest)
}

fn agenda(source: &dyn SourceAccess) -> Result<Vec<AgendaEntry>, Unavailable> {
    let mut entries: Vec<AgendaEntry> = ask(source, "agenda-list", AgendaRequest)?;
    // Dated before undated, the longest overdue first.
    entries.sort_by_key(|entry| (entry.days.is_none(), entry.days));
    Ok(entries)
}

fn text(name: &str, value: impl Into<String>) -> (AttributeName, Attribute) {
    (AttributeName::new(name), Attribute::Text(value.into()))
}

fn path(name: &str, value: PathBuf) -> (AttributeName, Attribute) {
    (AttributeName::new(name), Attribute::Path(value))
}

fn item(
    identity: String,
    kind: &str,
    facets: &[&str],
    attributes: Vec<(AttributeName, Attribute)>,
    (glyph, primary, supporting): (&str, String, Option<String>),
) -> Item {
    Item {
        identity: ItemId::from_str(&identity),
        kind: kind.to_string(),
        facets: facets
            .iter()
            .map(|facet| Facet(facet.to_string()))
            .collect(),
        attributes: attributes.into_iter().collect(),
        provenance: PROVENANCE.to_string(),
        presentation_hints: PresentationHints {
            found_in: None,
            gauges: Default::default(),
            glyph: glyph.to_string(),
            primary,
            supporting: supporting.into_iter().collect(),
            bound_slots: Vec::new(),
            trailing: Vec::new(),
            visual: None,
        },
    }
}

/// A directory as a person would write it.
fn location(file: &Path) -> Option<String> {
    let directory = file.parent()?;
    let home = std::env::var_os("HOME").map(PathBuf::from);
    Some(
        match home.and_then(|home| directory.strip_prefix(home).ok()) {
            Some(rest) if rest.as_os_str().is_empty() => "~".to_string(),
            Some(rest) => format!("~/{}", rest.to_string_lossy()),
            None => directory.to_string_lossy().into_owned(),
        },
    )
}

/// A file as a person would write it, home as `~`.
fn location_of(file: &Path) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    match home.and_then(|home| file.strip_prefix(home).ok().map(Path::to_path_buf)) {
        Some(rest) => format!("~/{}", rest.to_string_lossy()),
        None => file.to_string_lossy().into_owned(),
    }
}

/// A buffer on a file is also that file, and offers what a file does.
fn buffer_item(buffer: &EditorBuffer) -> Item {
    let mut facets = vec!["buffer"];
    let mut attributes = vec![text("buffer-name", &buffer.name)];
    if let Some(file) = &buffer.file {
        facets.extend(["path", "openable", "text-file"]);
        attributes.push(path("path", file.clone()));
    }
    if buffer.unsaved {
        facets.push("unsaved");
    }
    let mut item = item(
        format!("buffer:{}", buffer.name),
        "Buffer",
        &facets,
        attributes,
        (
            "\u{f044}",
            buffer.name.clone(),
            buffer.file.as_deref().and_then(location),
        ),
    );
    item.presentation_hints.trailing = buffer
        .unsaved
        .then(|| "unsaved".to_string())
        .into_iter()
        .chain(["buffer".to_string()])
        .collect();
    item
}

fn recent_item(file: &Path) -> Item {
    let name = file
        .file_name()
        .unwrap_or(file.as_os_str())
        .to_string_lossy()
        .into_owned();
    let mut item = item(
        format!("recent:{}", file.display()),
        "File",
        &["path", "openable", "text-file", "editor-recent"],
        vec![path("path", file.to_path_buf())],
        ("\u{f1da}", name, location(file)),
    );
    item.presentation_hints.trailing = vec!["recent".to_string()];
    item
}

/// Files edited lately that are not open now.
fn recent(state: &EditorState) -> impl Iterator<Item = Item> {
    let open: BTreeSet<&Path> = state
        .buffers
        .iter()
        .filter_map(|buffer| buffer.file.as_deref())
        .collect();
    state
        .recent
        .iter()
        .filter(move |file| !open.contains(file.as_path()))
        .map(|file| recent_item(file))
}

fn when(entry: &AgendaEntry) -> Option<String> {
    let days = entry.days?;
    let what = if entry.deadline { "due" } else { "scheduled" };
    Some(match days {
        0 => format!("{what} today"),
        1 => format!("{what} tomorrow"),
        -1 => format!("{what} yesterday"),
        2.. => format!("{what} in {days} days"),
        _ => format!("{what} {} days ago", -days),
    })
}

fn agenda_item(entry: &AgendaEntry) -> Item {
    let file = entry
        .file
        .file_name()
        .map(|name| name.to_string_lossy().into_owned());
    let supporting: Vec<String> = [when(entry), file].into_iter().flatten().collect();
    let mut item = item(
        format!("agenda:{}:{}", entry.file.display(), entry.line),
        "Agenda",
        &["agenda-entry"],
        vec![
            path("agenda-file", entry.file.clone()),
            text("agenda-line", entry.line.to_string()),
        ],
        (
            "\u{f073}",
            entry.title.clone(),
            Some(supporting.join(" · ")),
        ),
    );
    item.presentation_hints.trailing = entry.state.clone().into_iter().collect();
    item
}

/// "Directory" is the kind whose default is to open and drill (§7.1).
fn container(name: &str, label: &str, glyph: &str, holds: String) -> Item {
    item(
        format!("editor-container:{name}"),
        "Directory",
        &["container"],
        vec![text(CONTAINER_ATTRIBUTE, name)],
        (glyph, label.to_string(), Some(holds)),
    )
}

fn capture_container() -> Item {
    container(
        "capture",
        "Capture",
        "\u{f0fe}",
        "A task, note or journal entry".to_string(),
    )
}

/// The home screen: a way to write, what is due, what is open, what was open.
fn home(state: &EditorState, agenda: &[AgendaEntry]) -> Vec<Item> {
    let mut items = vec![capture_container()];
    items.extend(agenda.iter().take(SHOWN).map(agenda_item));
    // Buffers on files first: they are what is being worked on.
    let (files, others): (Vec<_>, Vec<_>) = state
        .buffers
        .iter()
        .partition(|buffer| buffer.file.is_some());
    items.extend(files.into_iter().chain(others).take(SHOWN).map(buffer_item));
    items.extend(recent(state).take(SHOWN));
    for (name, label, glyph, count) in [
        ("agenda", "All of the agenda", "\u{f073}", agenda.len()),
        ("buffers", "All buffers", "\u{f044}", state.buffers.len()),
        ("recent", "All recent files", "\u{f1da}", state.recent.len()),
    ] {
        items.push(container(name, label, glyph, format!("{count} here")));
    }
    items
}

fn matches(item: &Item, query: &str) -> bool {
    query.is_empty() || matched(&item.presentation_hints.primary, query) > 0
}

fn found(result: Result<Vec<Item>, Unavailable>) -> SearchResult {
    match result {
        Ok(items) => SearchResult {
            items,
            reason: None,
        },
        Err(reason) => SearchResult {
            items: Vec::new(),
            reason: Some(reason),
        },
    }
}

fn ours(container: Option<&Item>) -> bool {
    container.is_none_or(|container| container.provenance == PROVENANCE)
}

impl Provider for EditorProvider {
    fn ranks(&self) -> Option<&dyn manifold_provider::Ranks> {
        Some(self)
    }

    fn completes(&self) -> Option<&dyn manifold_provider::Completes> {
        Some(self)
    }

    fn relates(&self) -> Option<&dyn manifold_provider::Relates> {
        Some(self)
    }

    fn arranges(&self) -> Option<&dyn manifold_provider::Arranges> {
        Some(self)
    }

    fn browses(&self) -> Option<&dyn manifold_provider::Browses> {
        Some(self)
    }

    fn presents(&self) -> Option<&dyn manifold_provider::Presents> {
        Some(self)
    }

    fn initialize(&self, source: Arc<dyn SourceAccess>) {
        let _ = self.source.set(source);
    }

    fn registrations(&self) -> Registrations {
        Registrations {
            facets: [
                "path",
                "openable",
                "text-file",
                "container",
                "buffer",
                "unsaved",
                "agenda-entry",
                "capture",
                "editor-recent",
                "editor-hub",
                CHILD_FACET,
            ]
            .map(|facet| {
                let contract = if facet == "path" {
                    FacetContract::RequiresAttribute {
                        name: AttributeName::new("path"),
                        shape: AttributeShape::Path,
                    }
                } else {
                    FacetContract::None
                };
                (Facet(facet.to_string()), contract)
            })
            .to_vec(),
            attribute_names: [
                ("path", AttributeShape::Path),
                ("agenda-file", AttributeShape::Path),
                ("agenda-line", AttributeShape::Text),
                ("buffer-name", AttributeShape::Text),
                ("capture-target", AttributeShape::Text),
                ("capture-title", AttributeShape::Text),
                ("capture-body", AttributeShape::Text),
                ("capture-when", AttributeShape::Text),
                ("capture-tags", AttributeShape::Text),
                (CONTAINER_ATTRIBUTE, AttributeShape::Text),
            ]
            .map(|(name, shape)| (AttributeName::new(name), shape))
            .to_vec(),
            scope: Some(ScopeName("editor".to_string())),
            scope_card: Some(manifold_vocab::ScopeCard::new("\u{f044}", "Editor")),
            ..Registrations::default()
        }
    }

    fn search(
        &self,
        query: &str,
        modifiers: &[ModifierId],
        source: &dyn SourceAccess,
    ) -> SearchResult {
        self.search_under(query, modifiers, &Conditions::default(), source, usize::MAX)
    }

    /// Each filter is a facet an item must carry, declared, so Core composes
    /// them (they intersect) and this reads which were asked.
    fn search_under(
        &self,
        query: &str,
        modifiers: &[ModifierId],
        conditions: &Conditions,
        source: &dyn SourceAccess,
        _limit: usize,
    ) -> SearchResult {
        // Anything still forwarded is another Provider's, and cannot be honoured
        // (§10.1).
        if !modifiers.is_empty() {
            return SearchResult::default();
        }
        let facets: Vec<&str> = FILTERS
            .iter()
            .map(|(.., facet)| *facet)
            .filter(|facet| conditions.facet(&Facet((*facet).to_string())) == Some(true))
            .collect();
        let query = query.trim().to_lowercase();
        if !facets.is_empty() {
            return found(state(source).map(|state| {
                let agenda = facets
                    .contains(&"agenda-entry")
                    .then(|| agenda(source).ok())
                    .flatten()
                    .unwrap_or_default();
                state
                    .buffers
                    .iter()
                    .map(buffer_item)
                    .chain(recent(&state))
                    .chain(agenda.iter().map(agenda_item))
                    .filter(|item| {
                        facets
                            .iter()
                            .all(|facet| item.facets.contains(&Facet(facet.to_string())))
                    })
                    .filter(|item| matches(item, &query))
                    .collect()
            }));
        }
        found(state(source).map(|state| {
            // An editor without an agenda still has its buffers.
            let wanted = query.is_empty() || query.chars().count() >= AGENDA_QUERY;
            let agenda = wanted
                .then(|| agenda(source).ok())
                .flatten()
                .unwrap_or_default();
            if query.is_empty() {
                return home(&state, &agenda);
            }
            state
                .buffers
                .iter()
                .map(buffer_item)
                .chain(recent(&state))
                .chain(agenda.iter().map(agenda_item))
                .chain([capture_container()])
                .filter(|item| matches(item, &query))
                .collect()
        }))
    }
}

impl manifold_provider::Ranks for EditorProvider {
    fn weight(&self, item: &Item, query: &str, used: Used) -> i64 {
        let kind = match item.kind.as_str() {
            "Buffer" => 30,
            "Agenda" => 25,
            "File" => 15,
            _ => 20,
        };
        let saved = match item.attributes.get(&AttributeName::new("path")) {
            Some(Attribute::Path(file)) if item.kind == "File" => std::fs::metadata(file)
                .and_then(|file| file.modified())
                .ok(),
            _ => None,
        };
        Score::new(query)
            .used(used)
            .name(&item.presentation_hints.primary)
            .kind(kind)
            .recent(saved)
            .total()
    }
}

impl manifold_provider::Completes for EditorProvider {
    fn modifier_candidates(&self, partial: &str) -> Vec<SigilCandidate> {
        FILTERS
            .iter()
            .filter(|(_, name, ..)| name.starts_with(partial))
            .map(|(id, name, glyph, detail, facet)| {
                SigilCandidate::Modifier(
                    Modifier::new(ModifierId::from_str(id), &format!("#{name}"), glyph)
                        .titled(name)
                        .about(detail)
                        .meaning(Meaning::Facet {
                            facet: Facet((*facet).to_string()),
                            present: true,
                        }),
                )
            })
            .collect()
    }
}

impl manifold_provider::Relates for EditorProvider {
    fn sighting(&self, item: &Item) -> Option<Sighting> {
        match item.attributes.get(&AttributeName::new("path")) {
            Some(Attribute::Path(file)) => {
                Some(Sighting::Recognised(IdentityKey::Path(file.clone())))
            }
            _ => None,
        }
    }
}

impl manifold_provider::Arranges for EditorProvider {
    fn sections(&self) -> Vec<Section> {
        [
            ("editor-start", "Write"),
            ("editor-agenda", "Agenda"),
            ("editor-buffers", "Open"),
            ("editor-recent", "Recent"),
            ("editor-more", "Everything"),
        ]
        .map(|(id, heading)| Section {
            id: SectionId(id.to_string()),
            heading: heading.to_string(),
            holds_in_search: false,
        })
        .to_vec()
    }
    fn section_for(&self, item: &Item) -> Option<SectionId> {
        let has = |facet: &str| item.facets.contains(&Facet(facet.to_string()));
        let section = if has(CHILD_FACET) || has("capture") {
            return None;
        } else if has("buffer") {
            "editor-buffers"
        } else if has("editor-recent") {
            "editor-recent"
        } else if has("agenda-entry") {
            "editor-agenda"
        } else if item.identity == capture_container().identity {
            "editor-start"
        } else {
            "editor-more"
        };
        Some(SectionId(section.to_string()))
    }
}

impl manifold_provider::Browses for EditorProvider {
    fn children(
        &self,
        container: &Item,
        query: &str,
        modifiers: &[ModifierId],
    ) -> Option<SearchResult> {
        if container.provenance != PROVENANCE {
            return None;
        }
        let Some(Attribute::Text(name)) = container
            .attributes
            .get(&AttributeName::new(CONTAINER_ATTRIBUTE))
        else {
            return None;
        };
        if !modifiers.is_empty() {
            return Some(SearchResult::default());
        }
        let source = self.source.get()?.as_ref();
        if name == "capture" {
            // What is typed here is the entry itself, not a filter.
            let targets: Result<Vec<CaptureTarget>, _> =
                ask(source, "capture-targets", CaptureTargetsRequest);
            return Some(found(
                targets.map(|targets| capture::cards(query, &targets)),
            ));
        }
        let lower = query.trim().to_lowercase();
        let listed = match name.as_str() {
            "agenda" => agenda(source).map(|entries| entries.iter().map(agenda_item).collect()),
            "buffers" => state(source).map(|state| state.buffers.iter().map(buffer_item).collect()),
            _ => state(source)
                .map(|state| state.recent.iter().map(|file| recent_item(file)).collect()),
        };
        Some(found(listed.map(|items: Vec<Item>| {
            items
                .into_iter()
                .filter(|item| matches(item, &lower))
                .map(|mut item| {
                    item.facets.insert(Facet(CHILD_FACET.to_string()));
                    item
                })
                .collect()
        })))
    }
    fn commit(&self, item: &Item) -> Option<CommittedToken> {
        (item.provenance == PROVENANCE
            && item
                .attributes
                .contains_key(&AttributeName::new(CONTAINER_ATTRIBUTE)))
        .then(|| CommittedToken {
            key: CardKey::Item(item.identity.clone()),
            label: item.presentation_hints.primary.clone(),
            glyph: item.presentation_hints.glyph.clone(),
            kind: CommittedTokenKind::Container,
        })
    }
    fn standing_subject(&self, container: Option<&Item>) -> Option<Item> {
        ours(container).then(|| {
            item(
                "editor-hub".to_string(),
                "Library",
                &["editor-hub"],
                Vec::new(),
                ("\u{f044}", "Editor".to_string(), None),
            )
        })
    }
}

impl Presents for EditorProvider {
    /// What Emacs knows of an item that is its own: that a file is one it has
    /// been editing, which buffer a file is open in, and where in a file an
    /// agenda entry is. What the file itself is — its size, its type, its
    /// lines — is the files Provider's to say, since a recent file is also a
    /// file (§13.1).
    fn details(&self, item: &Item, source: &dyn SourceAccess) -> Vec<Detail> {
        let has = |facet: &str| item.facets.contains(&Facet(facet.to_string()));
        let detail = |label: &str, value: String| Detail {
            label: label.to_string(),
            value,
        };
        if has("buffer") {
            let name = match item.attributes.get(&AttributeName::new("buffer-name")) {
                Some(Attribute::Text(name)) => name.clone(),
                _ => item.presentation_hints.primary.clone(),
            };
            return vec![
                detail("In Emacs", format!("Open as {name}")),
                detail(
                    "Changes",
                    if has("unsaved") { "Unsaved" } else { "Saved" }.to_string(),
                ),
            ];
        }
        if has("editor-recent") {
            let mut said = vec![detail("In Emacs", "Edited lately, not open".to_string())];
            if let (Some(Attribute::Path(file)), Ok(state)) = (
                item.attributes.get(&AttributeName::new("path")),
                state(source),
            ) && let Some(place) = state.recent.iter().position(|recent| recent == file)
            {
                said.push(detail(
                    "Recent",
                    format!("{} of {}", place + 1, state.recent.len()),
                ));
            }
            return said;
        }
        if has("agenda-entry") {
            let mut said = Vec::new();
            if let Some(Attribute::Path(file)) =
                item.attributes.get(&AttributeName::new("agenda-file"))
            {
                said.push(detail("File", location_of(file)));
            }
            if let Some(Attribute::Text(line)) =
                item.attributes.get(&AttributeName::new("agenda-line"))
            {
                said.push(detail("Line", line.clone()));
            }
            return said;
        }
        Vec::new()
    }
    fn context_panel(&self, container: Option<&Item>) -> Option<PanelSpec> {
        if !ours(container) {
            return None;
        }
        let source = self.source.get()?.as_ref();
        let (state, agenda) = (state(source).ok()?, agenda(source).ok()?);
        let fixed = |value: String| PanelValue {
            value,
            binding: None,
        };
        let count = |label: &str, count: usize| PanelField {
            label: label.to_string(),
            value: fixed(count.to_string()),
            progress: None,
        };
        let days = |wanted: fn(i64) -> bool| {
            agenda
                .iter()
                .filter(|entry| entry.days.is_some_and(wanted))
                .count()
        };
        Some(PanelSpec {
            heading: fixed(match days(|days| days == 0) {
                0 => "Nothing due today".to_string(),
                today => format!("{today} due today"),
            }),
            visual: None,
            fields: vec![
                count("Overdue", days(|days| days < 0)),
                count("Open buffers", state.buffers.len()),
                count(
                    "Unsaved",
                    state.buffers.iter().filter(|buffer| buffer.unsaved).count(),
                ),
            ],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use manifold_provider::Completes;

    struct Emacs(EditorState);

    impl SourceAccess for Emacs {
        fn source(
            &self,
            request: &SourceRequest,
        ) -> Result<manifold_vocab::SourceResponse, Unavailable> {
            match request.kind.0.as_str() {
                "editor-state" => Ok(manifold_vocab::SourceResponse {
                    payload: Box::new(self.0.clone()),
                }),
                _ => Err(Unavailable::NotApplicable),
            }
        }
    }

    fn names(modifiers: &[&str], query: &str) -> Vec<String> {
        let state = EditorState {
            buffers: vec![
                EditorBuffer {
                    name: "saved.org".to_string(),
                    file: Some("/n/saved.org".into()),
                    unsaved: false,
                },
                EditorBuffer {
                    name: "dirty.org".to_string(),
                    file: Some("/n/dirty.org".into()),
                    unsaved: true,
                },
            ],
            recent: vec!["/n/old.org".into()],
        };
        // As Core hands them over: a declared filter becomes a condition, and
        // anything else is still an identity this Provider cannot honour.
        let declared: Vec<manifold_vocab::Predicate> = modifiers
            .iter()
            .filter_map(|id| FILTERS.iter().find(|(held, ..)| held == id))
            .map(|(.., facet)| manifold_vocab::Predicate::Facet {
                facet: Facet((*facet).to_string()),
                present: true,
            })
            .collect();
        let foreign: Vec<ModifierId> = modifiers
            .iter()
            .filter(|id| !FILTERS.iter().any(|(held, ..)| held == *id))
            .map(|id| ModifierId::from_str(id))
            .collect();
        let (conditions, _) = Conditions::compose(declared, None);
        EditorProvider::default()
            .search_under(query, &foreign, &conditions, &Emacs(state), usize::MAX)
            .items
            .into_iter()
            .map(|item| item.presentation_hints.primary)
            .collect()
    }

    #[test]
    fn filters_narrow_by_what_an_item_is_and_intersect() {
        assert_eq!(names(&["editor:buffers"], ""), ["saved.org", "dirty.org"]);
        assert_eq!(names(&["editor:recent"], ""), ["old.org"]);
        assert_eq!(names(&["editor:unsaved"], ""), ["dirty.org"]);
        assert_eq!(
            names(&["editor:buffers", "editor:unsaved"], ""),
            ["dirty.org"]
        );
        assert!(names(&["editor:recent", "editor:unsaved"], "").is_empty());
        assert_eq!(names(&["editor:buffers"], "dir"), ["dirty.org"]);
        // Another Provider's filter is not this one's to honour.
        assert!(names(&["files:hidden"], "").is_empty());
        assert_eq!(EditorProvider::default().modifier_candidates("").len(), 4);
    }

    #[test]
    fn an_open_file_is_not_also_listed_as_recent() {
        let state = EditorState {
            buffers: vec![EditorBuffer {
                name: "a.org".to_string(),
                file: Some("/n/a.org".into()),
                unsaved: true,
            }],
            recent: vec!["/n/a.org".into(), "/n/b.org".into()],
        };

        let names: Vec<_> = recent(&state)
            .map(|item| item.presentation_hints.primary)
            .collect();

        assert_eq!(names, ["b.org"]);
    }
}
