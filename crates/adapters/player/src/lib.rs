//! What a media player that is one of several affords (§4.1). Each command
//! names the player it is for, so it cannot land on another one.

use manifold_adapter::Adapter;
use manifold_protocols::{PlayerCommand, PlayerCommandRequest};
use manifold_vocab::{
    Action, ActionId, Attribute, AttributeName, Disposition, Exposure, Facet, InvocationRequest,
    Item, Performer, RequestKind,
};

const PLAYER_FACET: &str = "media-player";
const ID_ATTRIBUTE: &str = "player-id";
/// Which of `playing`, `next` and `previous` hold, comma separated.
const STATE_ATTRIBUTE: &str = "player-state";

pub struct PlayerAdapter;

fn text<'a>(item: &'a Item, name: &str) -> Option<&'a str> {
    match item.attributes.get(&AttributeName::new(name)) {
        Some(Attribute::Text(text)) => Some(text),
        _ => None,
    }
}

/// The player a subject of one is, and what holds of it.
fn one(subject: &[Item]) -> Option<(&str, Vec<&str>)> {
    let [item] = subject else {
        return None;
    };
    if !item.facets.contains(&Facet(PLAYER_FACET.to_string())) {
        return None;
    }
    let state = text(item, STATE_ATTRIBUTE).unwrap_or_default();
    Some((text(item, ID_ATTRIBUTE)?, state.split(',').collect()))
}

impl Adapter for PlayerAdapter {
    fn actions(&self, subject: &[Item]) -> Vec<Action> {
        let Some((_, state)) = one(subject) else {
            return Vec::new();
        };
        let (label, glyph) = if state.contains(&"playing") {
            ("Pause", "\u{f04c}")
        } else {
            ("Play", "\u{f04b}")
        };
        [
            state.contains(&"volume-up").then_some((
                "player-louder",
                "Player volume +5%",
                "\u{f067}",
            )),
            state.contains(&"volume-down").then_some((
                "player-quieter",
                "Player volume -5%",
                "\u{f068}",
            )),
            state
                .contains(&"toggle")
                .then_some(("play-pause", label, glyph)),
            state
                .contains(&"next")
                .then_some(("player-next", "Next", "\u{f051}")),
            state
                .contains(&"previous")
                .then_some(("player-previous", "Previous", "\u{f048}")),
        ]
        .into_iter()
        .flatten()
        .map(|(id, label, glyph)| Action {
            id: ActionId::from_str(id),
            label: label.to_string(),
            glyph: glyph.to_string(),
            performer: Performer::Integrator,
            disposition: Disposition::Stay,
            exposure: Exposure::ActionLayer,
            premises: Vec::new(),
            unavailable: None,
            argument: None,
        })
        .collect()
    }

    fn invoke(
        &self,
        action: &ActionId,
        subject: &[Item],
        _: Option<manifold_vocab::Argument<'_>>,
    ) -> Vec<InvocationRequest> {
        let Some((id, _)) = one(subject) else {
            return Vec::new();
        };
        let Some(owner) = text(&subject[0], "player-owner") else {
            return vec![];
        };
        [
            ("player-louder", PlayerCommand::AdjustVolume(5000)),
            ("player-quieter", PlayerCommand::AdjustVolume(-5000)),
            ("play-pause", PlayerCommand::PlayPause),
            ("player-next", PlayerCommand::Next),
            ("player-previous", PlayerCommand::Previous),
        ]
        .into_iter()
        .find(|(name, _)| action == &ActionId::from_str(name))
        .map(|(_, command)| InvocationRequest {
            kind: RequestKind("player-command".into()),
            payload: Box::new(PlayerCommandRequest {
                id: id.to_string(),
                owner: owner.into(),
                command,
            }),
        })
        .into_iter()
        .collect()
    }

    fn default_for_kinds(&self) -> Vec<(String, ActionId)> {
        vec![("MediaPlayer".to_string(), ActionId::from_str("play-pause"))]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player(id: &str, state: &str) -> Item {
        let text = |name: &str, value: &str| {
            (AttributeName::new(name), Attribute::Text(value.to_string()))
        };
        Item {
            identity: manifold_vocab::ItemId::from_str(id),
            kind: "MediaPlayer".to_string(),
            facets: [Facet(PLAYER_FACET.to_string())].into(),
            attributes: [
                text(ID_ATTRIBUTE, id),
                text("player-owner", ":1.5"),
                text(STATE_ATTRIBUTE, state),
            ]
            .into(),
            provenance: "test".to_string(),
            presentation_hints: Default::default(),
        }
    }

    #[test]
    fn a_command_names_the_player_it_was_offered_on() {
        let subject = [player("second", "playing,toggle,next")];
        let labels: Vec<_> = PlayerAdapter
            .actions(&subject)
            .into_iter()
            .map(|action| action.label)
            .collect();
        assert_eq!(labels, ["Pause", "Next"]);
        let requests = PlayerAdapter.invoke(&ActionId::from_str("player-next"), &subject, None);
        assert_eq!(
            requests[0].payload.downcast_ref::<PlayerCommandRequest>(),
            Some(&PlayerCommandRequest {
                id: "second".into(),
                owner: ":1.5".into(),
                command: PlayerCommand::Next,
            })
        );
        // Two at once are not one player.
        let two = [player("a", ""), player("b", "")];
        assert!(PlayerAdapter.actions(&two).is_empty());
    }
}
