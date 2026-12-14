//! The applications domain (§4): what is installed, and what is already open.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::OnceLock,
};

use manifold_desktop_entry::{DesktopEntry, Icons};
use manifold_protocols::{Window, WindowListRequest};
use manifold_provider::{
    Presents, Provider, SearchResult, SigilCandidate, SourceAccess,
    score::{Score, Used, matched},
};
use manifold_vocab::{
    Attribute, AttributeName, AttributeShape, CardVisual, Detail, Facet, FacetContract,
    IdentityKey, Item, ItemId, Modifier, ModifierId, PresentationHints, Registrations, RequestKind,
    ScopeName, Sighting, SourceRequest, Unavailable, VisualProminence,
};

mod workspaces;
pub use workspaces::WorkspacesProvider;

const PROVENANCE: &str = "applications";
const APPLICATION: &str = "Application";
const WINDOW: &str = "Window";
const LAUNCHABLE_FACET: &str = "launchable";
const WINDOW_FACET: &str = "window";
/// Narrows the list to what is open, and nothing that would open another.
const RUNNING_MODIFIER: &str = "apps:running";
/// The entry's own actions, `id<TAB>name` to a line.
const ACTIONS_ATTRIBUTE: &str = "desktop-actions";
const ENTRY_ATTRIBUTE: &str = "desktop-entry";
const LINK_ATTRIBUTE: &str = "launch-link";
const ID_ATTRIBUTE: &str = "window-id";
const TITLE_ATTRIBUTE: &str = "window-title";
const CLASS_ATTRIBUTE: &str = "window-application";
const WORKSPACE_ATTRIBUTE: &str = "window-workspace";
const SEPARATOR: &str = " · ";

pub struct ApplicationsProvider {
    dirs: Vec<PathBuf>,
    icons: Icons,
    /// Read on the first search, not at start-up (§1.2).
    entries: OnceLock<Vec<Application>>,
}

struct Application {
    entry: DesktopEntry,
    icon: Option<PathBuf>,
}

impl Application {
    /// Whether a window of this class is one of this application's.
    fn owns(&self, class: &str) -> bool {
        let named = self.entry.path.file_stem().and_then(|stem| stem.to_str());
        self.entry
            .window_class
            .as_deref()
            .into_iter()
            .chain(named)
            .any(|name| name.eq_ignore_ascii_case(class))
    }
}

impl ApplicationsProvider {
    pub fn from_environment() -> Self {
        Self::new(
            manifold_desktop_entry::application_dirs(),
            Icons::from_environment(),
        )
    }

    pub fn new(dirs: Vec<PathBuf>, icons: Icons) -> Self {
        Self {
            dirs,
            icons,
            entries: OnceLock::new(),
        }
    }

    fn entries(&self) -> &[Application] {
        self.entries.get_or_init(|| {
            let mut entries = manifold_desktop_entry::discover(&self.dirs);
            entries.sort_by_cached_key(|entry| entry.name.to_lowercase());
            entries
                .into_iter()
                .map(|entry| Application {
                    icon: entry.icon.as_deref().and_then(|icon| self.icons.find(icon)),
                    entry,
                })
                .collect()
        })
    }
}

fn open_windows(source: &dyn SourceAccess) -> Result<Vec<Window>, Unavailable> {
    source
        .source(&SourceRequest {
            kind: RequestKind("window-list".into()),
            payload: Box::new(WindowListRequest),
        })?
        .payload
        .downcast::<Vec<Window>>()
        .map(|windows| *windows)
        .map_err(|_| Unavailable::Failed)
}

/// Names a person might type for an application besides its title.
fn also_matches(entry: &DesktopEntry, query: &str) -> bool {
    entry
        .generic_name
        .iter()
        .chain(&entry.keywords)
        .map(String::as_str)
        .chain(
            entry
                .command
                .first()
                .and_then(|program| program.rsplit('/').next()),
        )
        .any(|name| name.to_lowercase().contains(query))
}

/// The application's own icon, beside a glyph that stands where it cannot be
/// shown (§10.2, §10.4). An accessory, so it never changes a card's shape.
fn icon_visual(icon: Option<&PathBuf>) -> Option<CardVisual> {
    icon.map(|image| CardVisual {
        image: image.clone(),
        prominence: VisualProminence::Accessory,
        badge: None,
    })
}

fn window_item(window: Window, icon: Option<&PathBuf>) -> Item {
    let primary = match (window.title.is_empty(), window.application.is_empty()) {
        (false, false) => format!("{}{SEPARATOR}{}", window.title, window.application),
        (false, true) => window.title.clone(),
        _ => window.application.clone(),
    };
    Item {
        identity: ItemId::from_str(&format!("window:{}", window.id)),
        kind: WINDOW.to_string(),
        facets: BTreeSet::from([Facet(WINDOW_FACET.to_string())]),
        attributes: BTreeMap::from([
            (AttributeName::new(ID_ATTRIBUTE), Attribute::Text(window.id)),
            (
                AttributeName::new(TITLE_ATTRIBUTE),
                Attribute::Text(window.title.clone()),
            ),
            (
                AttributeName::new(CLASS_ATTRIBUTE),
                Attribute::Text(window.application.clone()),
            ),
            (
                AttributeName::new(WORKSPACE_ATTRIBUTE),
                Attribute::Text(window.workspace.clone()),
            ),
        ]),
        provenance: PROVENANCE.to_string(),
        presentation_hints: PresentationHints {
            found_in: None,
            gauges: Default::default(),
            glyph: "\u{f2d0}".to_string(),
            primary,
            supporting: Vec::new(),
            bound_slots: Vec::new(),
            trailing: vec![format!("\u{f24d} {}", window.workspace)],
            visual: icon_visual(icon),
        },
    }
}

/// The link a shortcut stands for: one that does nothing but hand a program a
/// link. Anything with more to say is its own thing.
fn shortcut_link(entry: &DesktopEntry) -> Option<&str> {
    match entry.command.as_slice() {
        [_, link] if link.contains("://") => Some(link),
        _ => None,
    }
}

fn application_item(application: &Application) -> Item {
    let entry = &application.entry;
    let mut item = Item {
        identity: ItemId::from_str(&format!("application:{}", entry.path.display())),
        kind: APPLICATION.to_string(),
        facets: BTreeSet::from([Facet(LAUNCHABLE_FACET.to_string())]),
        attributes: BTreeMap::from([(
            AttributeName::new(ENTRY_ATTRIBUTE),
            Attribute::Path(entry.path.clone()),
        )]),
        provenance: PROVENANCE.to_string(),
        presentation_hints: PresentationHints {
            found_in: None,
            gauges: Default::default(),
            glyph: "\u{f135}".to_string(),
            primary: entry.name.clone(),
            supporting: entry.generic_name.iter().cloned().collect(),
            bound_slots: Vec::new(),
            trailing: Vec::new(),
            visual: icon_visual(application.icon.as_ref()),
        },
    };
    if !entry.actions.is_empty() {
        let lines: Vec<String> = entry
            .actions
            .iter()
            .map(|action| format!("{}\t{}", action.id, action.name))
            .collect();
        item.attributes.insert(
            AttributeName::new(ACTIONS_ATTRIBUTE),
            Attribute::Text(lines.join("\n")),
        );
    }
    if let Some(link) = shortcut_link(entry) {
        item.attributes.insert(
            AttributeName::new(LINK_ATTRIBUTE),
            Attribute::Text(link.to_string()),
        );
    }
    item
}

impl Provider for ApplicationsProvider {
    fn end_launch(&mut self) {
        // Something may be installed or removed before the next one.
        self.entries.take();
    }

    fn ranks(&self) -> Option<&dyn manifold_provider::Ranks> {
        Some(self)
    }

    fn completes(&self) -> Option<&dyn manifold_provider::Completes> {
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
            facets: vec![
                (Facet(LAUNCHABLE_FACET.to_string()), FacetContract::None),
                (Facet(WINDOW_FACET.to_string()), FacetContract::None),
            ],
            attribute_names: vec![
                (AttributeName::new(ENTRY_ATTRIBUTE), AttributeShape::Path),
                (AttributeName::new(ACTIONS_ATTRIBUTE), AttributeShape::Text),
                (AttributeName::new(ID_ATTRIBUTE), AttributeShape::Text),
                (AttributeName::new(TITLE_ATTRIBUTE), AttributeShape::Text),
                (AttributeName::new(CLASS_ATTRIBUTE), AttributeShape::Text),
                (
                    AttributeName::new(WORKSPACE_ATTRIBUTE),
                    AttributeShape::Text,
                ),
                (AttributeName::new(LINK_ATTRIBUTE), AttributeShape::Text),
            ],
            scope: Some(ScopeName("apps".to_string())),
            scope_card: Some(manifold_vocab::ScopeCard::new("\u{f009}", "Applications")),
            ..Registrations::default()
        }
    }

    /// Open windows, then applications. Under a Modifier it does not
    /// understand it contributes nothing (§10.1).
    fn search(
        &self,
        query: &str,
        modifiers: &[ModifierId],
        source: &dyn SourceAccess,
    ) -> SearchResult {
        // Only `#running` is understood, and it keeps the windows in the order
        // the window system gives them (most recently focused first).
        let running = ModifierId::from_str(RUNNING_MODIFIER);
        if modifiers.iter().any(|modifier| *modifier != running) {
            return SearchResult::default();
        }
        let running = !modifiers.is_empty();
        let query = query.trim().to_lowercase();
        // A window list that cannot be read costs the windows, not the
        // applications, and says why (§11.5).
        let (windows, reason) = match open_windows(source) {
            Ok(windows) => (windows, None),
            Err(reason) => (Vec::new(), Some(reason)),
        };
        let windows = windows
            .into_iter()
            .filter(|window| {
                window.title.to_lowercase().contains(&query)
                    || window.application.to_lowercase().contains(&query)
            })
            .map(|window| {
                let application = self
                    .entries()
                    .iter()
                    .find(|application| application.owns(&window.application));
                window_item(window, application.and_then(|found| found.icon.as_ref()))
            });

        let mut applications: Vec<(i64, &Application)> = self
            .entries()
            .iter()
            .filter(|_| !running)
            .map(|application| (matched(&application.entry.name, &query), application))
            .filter(|(tier, application)| *tier > 0 || also_matches(&application.entry, &query))
            .collect();
        // Best first, so a result budget drops the weakest. Stable, so names
        // stay alphabetical within a tier.
        applications.sort_by_key(|(tier, _)| std::cmp::Reverse(*tier));

        SearchResult {
            items: windows
                .chain(
                    applications
                        .into_iter()
                        .map(|(_, application)| application_item(application)),
                )
                .collect(),
            reason,
        }
    }
}

impl manifold_provider::Ranks for ApplicationsProvider {
    /// A window's identity ends with it, so choosing one counts for the
    /// application that owns it.
    fn usage_key(&self, item: &Item) -> Option<Vec<u8>> {
        if item.kind != WINDOW {
            return Some(item.identity.recorded().to_vec());
        }
        let class = item.presentation_hints.primary.rsplit(SEPARATOR).next()?;
        let owner = self.entries().iter().find(|app| app.owns(class))?;
        Some(format!("application:{}", owner.entry.path.display()).into_bytes())
    }
    /// A window ranks just ahead of the application that would open another.
    fn weight(&self, item: &Item, query: &str, used: Used) -> i64 {
        let mut score = Score::new(query).used(used);
        for name in item.presentation_hints.primary.split(SEPARATOR) {
            score = score.name(name);
        }
        if item.kind == WINDOW {
            return score.kind(40).total();
        }
        let path = item.attributes.get(&AttributeName::new(ENTRY_ATTRIBUTE));
        let entry = self.entries().iter().find(|application| {
            matches!(path, Some(Attribute::Path(path)) if *path == application.entry.path)
        });
        if let Some(application) = entry {
            let entry = &application.entry;
            for other in entry.generic_name.iter().chain(&entry.keywords) {
                score = score.also(other);
            }
        }
        score.kind(39).total()
    }
}

impl manifold_provider::Completes for ApplicationsProvider {
    fn modifier_candidates(&self, partial: &str) -> Vec<SigilCandidate> {
        "running"
            .starts_with(partial)
            .then(|| {
                SigilCandidate::Modifier(
                    Modifier::new(
                        ModifierId::from_str(RUNNING_MODIFIER),
                        "#running",
                        "\u{f144}",
                    )
                    .titled("running")
                    .about("Open applications"),
                )
            })
            .into_iter()
            .collect()
    }
}

impl manifold_provider::Relates for ApplicationsProvider {
    fn sighting(&self, item: &Item) -> Option<Sighting> {
        match item.attributes.get(&AttributeName::new(LINK_ATTRIBUTE)) {
            Some(Attribute::Text(link)) => Some(Sighting::Raw(IdentityKey::Link(link.clone()))),
            _ => None,
        }
    }
}

impl Presents for ApplicationsProvider {
    /// A window's panel shows the window: the id is the window system's name for
    /// it (§9.4, §10.5).
    fn window_view(&self, item: &Item) -> Option<String> {
        if !item.facets.contains(&Facet(WINDOW_FACET.to_string())) {
            return None;
        }
        match item.attributes.get(&AttributeName::new(ID_ATTRIBUTE))? {
            Attribute::Text(id) => Some(id.clone()),
            _ => None,
        }
    }

    /// What a desktop entry says of an application, and where a window is.
    fn details(&self, item: &Item, _source: &dyn SourceAccess) -> Vec<Detail> {
        let detail = |label: &str, value: String| Detail {
            label: label.to_string(),
            value,
        };
        let text = |name: &str| match item.attributes.get(&AttributeName::new(name)) {
            Some(Attribute::Text(value)) if !value.is_empty() => Some(value.clone()),
            _ => None,
        };
        if item.facets.contains(&Facet(WINDOW_FACET.to_string())) {
            return [
                ("Application", CLASS_ATTRIBUTE),
                ("Title", TITLE_ATTRIBUTE),
                ("Workspace", WORKSPACE_ATTRIBUTE),
            ]
            .into_iter()
            .filter_map(|(label, name)| text(name).map(|value| detail(label, value)))
            .collect();
        }
        let Some(Attribute::Path(path)) = item.attributes.get(&AttributeName::new(ENTRY_ATTRIBUTE))
        else {
            return Vec::new();
        };
        let Some(application) = self
            .entries
            .get()
            .and_then(|entries| entries.iter().find(|a| &a.entry.path == path))
        else {
            return Vec::new();
        };
        let entry = &application.entry;
        let mut said = Vec::new();
        if let Some(generic) = &entry.generic_name {
            said.push(detail("Kind", generic.clone()));
        }
        if !entry.command.is_empty() {
            said.push(detail("Command", entry.command.join(" ")));
        }
        if entry.terminal {
            said.push(detail("Runs in", "A terminal".to_string()));
        }
        if let Some(directory) = &entry.directory {
            said.push(detail(
                "Starts in",
                directory.to_string_lossy().into_owned(),
            ));
        }
        if let Some(class) = &entry.window_class {
            said.push(detail("Window class", class.clone()));
        }
        if !entry.keywords.is_empty() {
            said.push(detail("Keywords", entry.keywords.join(", ")));
        }
        said.push(detail("Entry", entry.path.to_string_lossy().into_owned()));
        said
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use manifold_provider::{Completes, Ranks};
    use manifold_vocab::SourceResponse;
    use std::fs;

    struct Windows(Vec<Window>);

    impl SourceAccess for Windows {
        fn source(&self, _: &SourceRequest) -> Result<SourceResponse, Unavailable> {
            Ok(SourceResponse {
                payload: Box::new(self.0.clone()),
            })
        }
    }

    struct NoWindows;

    impl SourceAccess for NoWindows {
        fn source(&self, _: &SourceRequest) -> Result<SourceResponse, Unavailable> {
            Err(Unavailable::NotRunning)
        }
    }

    fn provider(test: &str, names: &[&str]) -> ApplicationsProvider {
        let dir = std::env::temp_dir().join(format!("manifold-apps-{}-{test}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        for name in names {
            fs::write(
                dir.join(format!("{name}.desktop")),
                format!("[Desktop Entry]\nType=Application\nName={name}\nExec=run-{name}\n"),
            )
            .unwrap();
        }
        ApplicationsProvider::new(vec![dir], Icons::new(Vec::new(), None, Vec::new()))
    }

    fn primaries(result: &SearchResult) -> Vec<&str> {
        result
            .items
            .iter()
            .map(|item| item.presentation_hints.primary.as_str())
            .collect()
    }

    #[test]
    fn windows_come_first_and_better_matches_lead_applications() {
        let provider = provider("order", &["Unfire", "Firefox"]);
        let windows = Windows(vec![Window {
            id: "0x1".to_string(),
            title: "News".to_string(),
            application: "firefox".to_string(),
            workspace: "1".to_string(),
        }]);
        let result = provider.search("fire", &[], &windows);
        assert_eq!(primaries(&result), ["News · firefox", "Firefox", "Unfire"]);
        let weights: Vec<_> = result
            .items
            .iter()
            .map(|item| provider.weight(item, "fire", Default::default()))
            .collect();
        assert_eq!(weights, [240, 239, 139]);
    }

    #[test]
    fn running_lists_only_windows_in_the_order_it_was_given_and_other_modifiers_nothing() {
        let window = |id: &str, title: &str| Window {
            id: id.to_string(),
            title: title.to_string(),
            application: "firefox".to_string(),
            workspace: "1".to_string(),
        };
        let windows = Windows(vec![window("0x2", "Zed"), window("0x1", "Alpha")]);
        let provider = provider("running", &["Firefox", "Editor"]);
        let running = [ModifierId::from_str(RUNNING_MODIFIER)];
        // Not alphabetical: the order is the window system's (most recent
        // first), and no application is offered, even one that matches.
        assert_eq!(
            primaries(&provider.search("", &running, &windows)),
            ["Zed · firefox", "Alpha · firefox"]
        );
        assert_eq!(
            primaries(&provider.search("fire", &running, &windows)),
            ["Zed · firefox", "Alpha · firefox"]
        );
        // Without it, the applications are there too; with another, nothing.
        assert_eq!(provider.search("fire", &[], &windows).items.len(), 3);
        let other = [ModifierId::from_str("files:hidden")];
        assert!(provider.search("", &other, &windows).items.is_empty());
    }

    #[test]
    fn running_is_offered_with_a_short_meaning() {
        let provider = provider("offered", &[]);
        let offered = provider.modifier_candidates("run");
        let [SigilCandidate::Modifier(running)] = offered.as_slice() else {
            panic!("one modifier: {offered:?}");
        };
        assert_eq!(running.label, "#running");
        assert_eq!(running.detail.as_deref(), Some("Open applications"));
        assert!(provider.modifier_candidates("x").is_empty());
    }

    #[test]
    fn applications_survive_an_unreadable_window_list_and_say_why() {
        let result = provider("reason", &["Editor"]).search("edit", &[], &NoWindows);
        assert_eq!(primaries(&result), ["Editor"]);
        assert_eq!(result.reason, Some(Unavailable::NotRunning));
    }

    #[test]
    fn a_foreign_modifier_removes_every_contribution() {
        let result = provider("modifier", &["Editor"]).search(
            "edit",
            &[ModifierId::from_str("files:lua")],
            &NoWindows,
        );
        assert!(result.items.is_empty());
    }

    #[test]
    fn a_window_states_its_application_title_and_workspace() {
        let window = window_item(
            Window {
                id: "7".to_string(),
                title: "notes".to_string(),
                application: "kitty".to_string(),
                workspace: "3".to_string(),
            },
            None,
        );
        let said: Vec<(String, String)> =
            ApplicationsProvider::new(Vec::new(), Icons::new(Vec::new(), None, Vec::new()))
                .details(&window, &manifold_provider::NoSource)
                .into_iter()
                .map(|d| (d.label, d.value))
                .collect();
        assert_eq!(
            said,
            [
                ("Application".to_string(), "kitty".to_string()),
                ("Title".to_string(), "notes".to_string()),
                ("Workspace".to_string(), "3".to_string()),
            ]
        );
    }

    #[test]
    fn a_window_names_itself_for_its_panel_and_an_application_does_not() {
        let window = window_item(
            Window {
                id: "0x55e1".into(),
                title: "inbox".into(),
                application: "emacs".into(),
                workspace: "1".into(),
            },
            None,
        );
        let provider =
            ApplicationsProvider::new(Vec::new(), Icons::new(Vec::new(), None, Vec::new()));
        assert_eq!(provider.window_view(&window), Some("0x55e1".to_string()));
        let mut not_a_window = window.clone();
        not_a_window.facets.clear();
        assert_eq!(provider.window_view(&not_a_window), None);
    }
}
