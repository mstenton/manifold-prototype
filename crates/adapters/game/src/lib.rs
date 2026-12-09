//! What an installed game affords (§4.1): playing it, reading about it, and
//! looking at its files. Which library holds it is not known here (§4.2).

use std::path::PathBuf;

use manifold_adapter::Adapter;
use manifold_protocols::{GamePage, LaunchGameRequest, OpenPathRequest, ShowGameRequest};
use manifold_vocab::{
    Action, ActionId, Attribute, AttributeName, Disposition, Exposure, Facet, InvocationRequest,
    Item, Performer, RequestKind,
};

const GAME_FACET: &str = "game";
const SOURCE_ATTRIBUTE: &str = "game-source";
const ID_ATTRIBUTE: &str = "game-id";
const DIRECTORY_ATTRIBUTE: &str = "game-directory";

const LAUNCH: &str = "launch-game";
const LIBRARY: &str = "game-library-page";
const STORE: &str = "game-store-page";
const FOLDER: &str = "game-folder";

pub struct GameAdapter;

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
            (FOLDER, "Install folder", "\u{f07b}"),
        ]
        .into_iter()
        .map(|(id, label, glyph)| Action {
            id: ActionId::from_str(id),
            label: label.to_string(),
            glyph: glyph.to_string(),
            performer: Performer::Integrator,
            disposition: Disposition::DismissOnSuccess,
            exposure: Exposure::ActionLayer,
            premises: Vec::new(),
            unavailable: None,
            argument: None,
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
