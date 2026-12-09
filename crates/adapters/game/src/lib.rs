//! What the shapes of a game library afford (§4.1): a game can be played and
//! read about, a person messaged, a part of the library opened. Which library
//! it is, is not known here (§4.2).

use std::path::PathBuf;

use manifold_adapter::Adapter;
use manifold_protocols::{
    ContactOperation, ContactRequest, GamePage, GamePlace, LaunchGameRequest, OpenGamePlaceRequest,
    OpenPathRequest, ShowGameRequest, UninstallGameRequest,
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
    directory: PathBuf,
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
    let (
        Some(Attribute::Text(source)),
        Some(Attribute::Text(id)),
        Some(Attribute::Path(directory)),
    ) = (
        attribute(SOURCE_ATTRIBUTE),
        attribute(ID_ATTRIBUTE),
        attribute(DIRECTORY_ATTRIBUTE),
    )
    else {
        return None;
    };
    Some(Subject {
        source: source.clone(),
        id: id.clone(),
        directory: directory.clone(),
    })
}

impl Adapter for GameAdapter {
    fn actions(&self, subject: &[Item]) -> Vec<Action> {
        if game(subject).is_none() {
            return Vec::new();
        }
        [
            (LAUNCH, "Play", "\u{f04b}"),
            (LIBRARY, "Library page", "\u{f02d}"),
            (STORE, "Store page", "\u{f07a}"),
            (COMMUNITY, "Community hub", "\u{f0c0}"),
            (NEWS, "News", "\u{f1ea}"),
            (PROPERTIES, "Properties", "\u{f013}"),
            (FOLDER, "Install folder", "\u{f07b}"),
            (UNINSTALL, "Uninstall", "\u{f1f8}"),
        ]
        .into_iter()
        .map(|(id, label, glyph)| {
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
        }) = game(subject)
        else {
            return Vec::new();
        };
        let is = |action| action_id == &ActionId::from_str(action);
        let show = |source, id, page| InvocationRequest {
            kind: RequestKind("game-show".into()),
            payload: Box::new(ShowGameRequest { source, id, page }),
        };
        let request = if is(LAUNCH) {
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
            InvocationRequest {
                kind: RequestKind("path-open".into()),
                payload: Box::new(OpenPathRequest { path: directory }),
            }
        } else {
            return Vec::new();
        };
        vec![request]
    }

    fn default_for_kinds(&self) -> Vec<(String, ActionId)> {
        vec![("Game".to_string(), ActionId::from_str(LAUNCH))]
    }
}
