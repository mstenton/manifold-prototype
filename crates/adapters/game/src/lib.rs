//! What the shapes of a game library afford (§4.1): a game can be played and
//! read about, a person messaged, a part of the library opened. Which library
//! it is, is not known here (§4.2).

use std::path::PathBuf;

use manifold_adapter::Adapter;
use manifold_protocols::{
    ContactOperation, ContactRequest, GamePage, GamePlace, InstallGameRequest, LaunchGameRequest,
    OpenGamePlaceRequest, OpenPathRequest, ShowGameRequest, UninstallGameRequest,
};
use manifold_vocab::{
    Action, ActionId, ArgumentRequirement, Attribute, AttributeName, Disposition, Exposure, Facet,
    InvocationRequest, Item, Key, Performer, RequestKind,
};

const GAME_FACET: &str = "game";
const SOURCE_ATTRIBUTE: &str = "game-source";
const ID_ATTRIBUTE: &str = "game-id";
const DIRECTORY_ATTRIBUTE: &str = "game-directory";

const LAUNCH: &str = "launch-game";
const LIBRARY: &str = "game-library-page";
const STORE: &str = "game-store-page";
const FOLDER: &str = "game-folder";
const COMMUNITY: &str = "game-community";
const NEWS: &str = "game-news";
const PROPERTIES: &str = "game-properties";
const UNINSTALL: &str = "uninstall-game";
const INSTALL: &str = "install-game";
/// A game that is owned and not on this machine.
const UNINSTALLED_FACET: &str = "game-uninstalled";

pub struct GameAdapter;

fn action(id: &str, label: &str, glyph: &str, exposure: Exposure) -> Action {
    Action {
        id: ActionId::from_str(id),
        label: label.to_string(),
        glyph: glyph.to_string(),
        performer: Performer::Integrator,
        disposition: Disposition::DismissOnSuccess,
        exposure,
        premises: Vec::new(),
        unavailable: None,
        argument: None,
    }
}

fn text<'a>(item: &'a Item, name: &str) -> Option<&'a str> {
    match item.attributes.get(&AttributeName::new(name)) {
        Some(Attribute::Text(value)) => Some(value),
        _ => None,
    }
}

/// The one item of a subject, if it has `facet`.
fn single<'a>(subject: &'a [Item], facet: &str) -> Option<&'a Item> {
    match subject {
        [item] if item.facets.contains(&Facet(facet.to_string())) => Some(item),
        _ => None,
    }
}

/// A person: someone to write to or look up.
pub struct ContactAdapter;

impl Adapter for ContactAdapter {
    fn actions(&self, subject: &[Item]) -> Vec<Action> {
        if single(subject, "contact").is_none() {
            return Vec::new();
        }
        [
            ("message-contact", "Message", "\u{f075}"),
            ("contact-profile", "Profile", "\u{f007}"),
        ]
        .map(|(id, label, glyph)| action(id, label, glyph, Exposure::ActionLayer))
        .to_vec()
    }

    fn invoke(
        &self,
        action_id: &ActionId,
        subject: &[Item],
        _argument: Option<manifold_vocab::Argument<'_>>,
    ) -> Vec<InvocationRequest> {
        let Some(item) = single(subject, "contact") else {
            return Vec::new();
        };
        let (Some(source), Some(id)) = (text(item, "contact-source"), text(item, "contact-id"))
        else {
            return Vec::new();
        };
        let operation = if action_id == &ActionId::from_str("message-contact") {
            ContactOperation::Message
        } else {
            ContactOperation::Profile
        };
        vec![InvocationRequest {
            kind: RequestKind("contact-open".into()),
            payload: Box::new(ContactRequest {
                source: source.to_string(),
                id: id.to_string(),
                operation,
            }),
        }]
    }

    fn default_for_kinds(&self) -> Vec<(String, ActionId)> {
        vec![("Contact".to_string(), ActionId::from_str("message-contact"))]
    }
}

const PLACES: [(&str, GamePlace); 7] = [
    ("store", GamePlace::Store),
    ("library", GamePlace::Library),
    ("downloads", GamePlace::Downloads),
    ("chat", GamePlace::Chat),
    ("community", GamePlace::Community),
    ("screenshots", GamePlace::Screenshots),
    ("settings", GamePlace::Settings),
];

fn open_place(name: &str) -> Vec<InvocationRequest> {
    PLACES
        .iter()
        .filter(|(place, _)| *place == name)
        .map(|(_, place)| InvocationRequest {
            kind: RequestKind("game-place".into()),
            payload: Box::new(OpenGamePlaceRequest { place: *place }),
        })
        .collect()
}

/// A part of a game library: opened as an item, or, from the library as a
/// whole, reached by key (§9.5).
pub struct GamePlaceAdapter;

impl Adapter for GamePlaceAdapter {
    fn actions(&self, subject: &[Item]) -> Vec<Action> {
        if single(subject, "game-place").is_some() {
            return vec![action(
                "open-game-place",
                "Open",
                "\u{f08e}",
                Exposure::ActionLayer,
            )];
        }
        if single(subject, "game-hub").is_none() {
            return Vec::new();
        }
        [
            ("store", "Store", "\u{f07a}", 's'),
            ("library", "Library", "\u{f02d}", 'l'),
            ("downloads", "Downloads", "\u{f019}", 'd'),
            ("chat", "Chat", "\u{f086}", 'f'),
        ]
        .map(|(id, label, glyph, key)| {
            let exposure = Exposure::Shortcut(Key::char(key).with_control());
            action(id, label, glyph, exposure)
        })
        .to_vec()
    }

    fn invoke(
        &self,
        action_id: &ActionId,
        subject: &[Item],
        _argument: Option<manifold_vocab::Argument<'_>>,
    ) -> Vec<InvocationRequest> {
        if let Some(item) = single(subject, "game-place") {
            return text(item, "game-place").map(open_place).unwrap_or_default();
        }
        if single(subject, "game-hub").is_none() {
            return Vec::new();
        }
        PLACES
            .iter()
            .find(|(place, _)| action_id == &ActionId::from_str(place))
            .map(|(place, _)| open_place(place))
            .unwrap_or_default()
    }

    fn default_for_kinds(&self) -> Vec<(String, ActionId)> {
        vec![("Place".to_string(), ActionId::from_str("open-game-place"))]
    }
}

struct Subject {
    source: String,
    id: String,
    /// Where it is installed; none for a game that is only owned.
    directory: Option<PathBuf>,
    installed: bool,
}

/// One game at a time: playing or opening several at once means nothing useful.
fn game(subject: &[Item]) -> Option<Subject> {
    let [item] = subject else {
        return None;
    };
    if !item.facets.contains(&Facet(GAME_FACET.to_string())) {
        return None;
    }
    let attribute = |name| item.attributes.get(&AttributeName::new(name));
    let (Some(Attribute::Text(source)), Some(Attribute::Text(id))) =
        (attribute(SOURCE_ATTRIBUTE), attribute(ID_ATTRIBUTE))
    else {
        return None;
    };
    let directory = match attribute(DIRECTORY_ATTRIBUTE) {
        Some(Attribute::Path(directory)) => Some(directory.clone()),
        _ => None,
    };
    Some(Subject {
        source: source.clone(),
        id: id.clone(),
        directory,
        installed: !item.facets.contains(&Facet(UNINSTALLED_FACET.to_string())),
    })
}

impl Adapter for GameAdapter {
    fn actions(&self, subject: &[Item]) -> Vec<Action> {
        let Some(subject) = game(subject) else {
            return Vec::new();
        };
        // Owned and not here: it can be installed, and read about, and
        // nothing that needs it on disk.
        let own: &[(&str, &str, &str)] = if subject.installed {
            &[
                (LAUNCH, "Play", "\u{f04b}"),
                (LIBRARY, "Library page", "\u{f02d}"),
                (STORE, "Store page", "\u{f07a}"),
                (COMMUNITY, "Community hub", "\u{f0c0}"),
                (NEWS, "News", "\u{f1ea}"),
                (PROPERTIES, "Properties", "\u{f013}"),
                (FOLDER, "Install folder", "\u{f07b}"),
                (UNINSTALL, "Uninstall", "\u{f1f8}"),
            ]
        } else {
            &[
                (INSTALL, "Install", "\u{f019}"),
                (LIBRARY, "Library page", "\u{f02d}"),
                (STORE, "Store page", "\u{f07a}"),
                (COMMUNITY, "Community hub", "\u{f0c0}"),
                (NEWS, "News", "\u{f1ea}"),
            ]
        };
        own.iter()
            .map(|&(id, label, glyph)| {
                let mut action = action(id, label, glyph, Exposure::ActionLayer);
                if id == UNINSTALL {
                    action.argument = Some(ArgumentRequirement::Confirmation);
                }
                action
            })
            .collect()
    }

    fn invoke(
        &self,
        action_id: &ActionId,
        subject: &[Item],
        _argument: Option<manifold_vocab::Argument<'_>>,
    ) -> Vec<InvocationRequest> {
        let Some(Subject {
            source,
            id,
            directory,
            ..
        }) = game(subject)
        else {
            return Vec::new();
        };
        let is = |action| action_id == &ActionId::from_str(action);
        let show = |source, id, page| InvocationRequest {
            kind: RequestKind("game-show".into()),
            payload: Box::new(ShowGameRequest { source, id, page }),
        };
        let request = if is(INSTALL) {
            InvocationRequest {
                kind: RequestKind("game-install".into()),
                payload: Box::new(InstallGameRequest { source, id }),
            }
        } else if is(LAUNCH) {
            InvocationRequest {
                kind: RequestKind("game-launch".into()),
                payload: Box::new(LaunchGameRequest { source, id }),
            }
        } else if is(LIBRARY) {
            show(source, id, GamePage::Library)
        } else if is(STORE) {
            show(source, id, GamePage::Store)
        } else if is(COMMUNITY) {
            show(source, id, GamePage::Community)
        } else if is(NEWS) {
            show(source, id, GamePage::News)
        } else if is(PROPERTIES) {
            show(source, id, GamePage::Properties)
        } else if is(UNINSTALL) {
            InvocationRequest {
                kind: RequestKind("game-uninstall".into()),
                payload: Box::new(UninstallGameRequest { source, id }),
            }
        } else if is(FOLDER) {
            let Some(path) = directory else {
                return Vec::new();
            };
            InvocationRequest {
                kind: RequestKind("path-open".into()),
                payload: Box::new(OpenPathRequest { path }),
            }
        } else {
            return Vec::new();
        };
        vec![request]
    }

    fn default_for_kinds(&self) -> Vec<(String, ActionId)> {
        vec![
            ("Game".to_string(), ActionId::from_str(LAUNCH)),
            ("UninstalledGame".to_string(), ActionId::from_str(INSTALL)),
        ]
    }
}

#[cfg(test)]
mod owned_tests {
    use super::*;
    use manifold_vocab::{ItemId, PresentationHints};
    use std::collections::BTreeSet;

    fn game_item(kind: &str, uninstalled: bool) -> Item {
        let mut facets = BTreeSet::from([Facet(GAME_FACET.to_string())]);
        if uninstalled {
            facets.insert(Facet(UNINSTALLED_FACET.to_string()));
        }
        Item {
            identity: ItemId::from_str("game:steam:10"),
            kind: kind.to_string(),
            facets,
            attributes: [
                (
                    AttributeName::new(SOURCE_ATTRIBUTE),
                    Attribute::Text("steam".into()),
                ),
                (
                    AttributeName::new(ID_ATTRIBUTE),
                    Attribute::Text("10".into()),
                ),
            ]
            .into(),
            provenance: "games".to_string(),
            presentation_hints: PresentationHints {
                found_in: None,
                gauges: Default::default(),
                glyph: String::new(),
                primary: "A".to_string(),
                supporting: Vec::new(),
                bound_slots: Vec::new(),
                trailing: Vec::new(),
                visual: None,
            },
        }
    }

    fn ids(subject: &[Item]) -> Vec<String> {
        GameAdapter
            .actions(subject)
            .into_iter()
            .map(|action| action.label)
            .collect()
    }

    #[test]
    fn a_game_that_is_only_owned_is_installed_and_not_played_or_uninstalled() {
        let owned = [game_item("UninstalledGame", true)];
        let labels = ids(&owned);
        assert_eq!(labels.first().map(String::as_str), Some("Install"));
        for absent in ["Play", "Uninstall", "Install folder", "Properties"] {
            assert!(!labels.iter().any(|label| label == absent), "{absent}");
        }
        // Read about, which needs nothing on disk.
        assert!(labels.iter().any(|label| label == "Store page"));
        let installed = ids(&[game_item("Game", false)]);
        assert_eq!(installed.first().map(String::as_str), Some("Play"));
        assert!(!installed.iter().any(|label| label == "Install"));
    }

    #[test]
    fn installing_asks_the_library_to_install_that_game_and_the_default_follows_the_kind() {
        let owned = [game_item("UninstalledGame", true)];
        let requests = GameAdapter.invoke(&ActionId::from_str(INSTALL), &owned, None);
        let [request] = requests.as_slice() else {
            panic!("one request: {}", requests.len());
        };
        assert_eq!(request.kind, RequestKind("game-install".into()));
        let install = request
            .payload
            .downcast_ref::<InstallGameRequest>()
            .unwrap();
        assert_eq!(
            (install.source.as_str(), install.id.as_str()),
            ("steam", "10")
        );
        let defaults = GameAdapter.default_for_kinds();
        assert!(defaults.contains(&("UninstalledGame".to_string(), ActionId::from_str(INSTALL))));
        assert!(defaults.contains(&("Game".to_string(), ActionId::from_str(LAUNCH))));
        // The install folder of a game with none opens nothing.
        assert!(
            GameAdapter
                .invoke(&ActionId::from_str(FOLDER), &owned, None)
                .is_empty()
        );
    }
}
