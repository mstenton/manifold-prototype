//! The media capability (§4.1): declares playback transport for a player.

use manifold_adapter::Adapter;
use manifold_protocols::{
    PlaybackAvailabilityRequest, PlaybackStateRequest, PlaybackTransport, PlaybackTransportRequest,
};
use manifold_vocab::{
    Action, ActionId, Disposition, Exposure, Facet, InvocationRequest, Item, Performer,
    PremiseFailure, PremiseRequest, RequestKind, SectionId,
};

const MEDIA_FACET: &str = "media";
const AUDIO_FACET: &str = "audio";
const AVAILABILITY_REQUEST: &str = "playback-available";
const STATE_REQUEST: &str = "playback-state";
const TRANSPORT_REQUEST: &str = "playback-transport";

/// What an audio-media player affords (§4.3). The premise is a world question at both
/// checkpoints (§6.1); this declaration has no subscription or lease state.
pub struct MediaAdapter;

impl Adapter for MediaAdapter {
    fn actions(&self, subject: &[Item]) -> Vec<Action> {
        let media = Facet(MEDIA_FACET.to_string());
        let audio = Facet(AUDIO_FACET.to_string());
        if subject.is_empty()
            || !subject
                .iter()
                .all(|item| item.facets.contains(&media) && item.facets.contains(&audio))
        {
            return Vec::new();
        }

        [
            ("play", "Play", "\u{f04b}", PlaybackTransport::Play),
            ("pause", "Pause", "\u{f04c}", PlaybackTransport::Pause),
            ("next", "Next", "\u{f051}", PlaybackTransport::Next),
            (
                "previous",
                "Previous",
                "\u{f048}",
                PlaybackTransport::Previous,
            ),
        ]
        .into_iter()
        .map(|(id, label, glyph, transport)| Action {
            id: ActionId::from_str(id),
            label: label.to_string(),
            glyph: glyph.to_string(),
            performer: Performer::Integrator,
            disposition: Disposition::Stay,
            exposure: Exposure::SelectionViewSection(SectionId("playback".to_string())),
            premises: vec![
                PremiseRequest::new(
                    RequestKind(AVAILABILITY_REQUEST.into()),
                    PremiseFailure::Unavailable,
                    PlaybackAvailabilityRequest,
                ),
                PremiseRequest::new(
                    RequestKind(STATE_REQUEST.into()),
                    PremiseFailure::NotRelevant,
                    PlaybackStateRequest { transport },
                ),
            ],
            unavailable: None,
            argument: None,
        })
        .collect()
    }

    fn invoke(
        &self,
        action_id: &ActionId,
        _subject: &[Item],
        _argument: Option<&Item>,
    ) -> Vec<InvocationRequest> {
        let transport = [
            ("play", PlaybackTransport::Play),
            ("pause", PlaybackTransport::Pause),
            ("next", PlaybackTransport::Next),
            ("previous", PlaybackTransport::Previous),
        ]
        .into_iter()
        .find_map(|(id, transport)| (action_id == &ActionId::from_str(id)).then_some(transport));
        let Some(transport) = transport else {
            return Vec::new();
        };
        vec![InvocationRequest {
            kind: RequestKind(TRANSPORT_REQUEST.into()),
            payload: Box::new(PlaybackTransportRequest { transport }),
        }]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn player() -> Item {
        Item {
            identity: manifold_vocab::ItemId::from_str("player"),
            kind: "Player".to_string(),
            facets: BTreeSet::from([Facet("media".to_string()), Facet("audio".to_string())]),
            attributes: Default::default(),
            provenance: "test".to_string(),
            presentation_hints: Default::default(),
        }
    }

    fn queue_entry() -> Item {
        Item {
            identity: manifold_vocab::ItemId::from_str("queue-entry"),
            kind: "Track".to_string(),
            facets: BTreeSet::from([Facet("queue-entry".to_string())]),
            attributes: Default::default(),
            provenance: "test".to_string(),
            presentation_hints: Default::default(),
        }
    }

    #[test]
    fn declares_four_staying_transport_actions_for_the_player_not_queue_entries() {
        let actions = MediaAdapter.actions(&[player()]);
        assert_eq!(actions.len(), 4);
        assert!(
            actions
                .iter()
                .all(|action| action.disposition == Disposition::Stay)
        );
        assert!(actions.iter().all(|action| {
            action.exposure == Exposure::SelectionViewSection(SectionId("playback".to_string())) && matches!(
                action.premises.first(),
                Some(premise)
                    if premise.kind == RequestKind(AVAILABILITY_REQUEST.into())
                        && premise.failure == PremiseFailure::Unavailable
                        && premise.payload.downcast_ref::<PlaybackAvailabilityRequest>().is_some()
            )
        }));
        assert!(MediaAdapter.actions(&[queue_entry()]).is_empty());
    }

    #[test]
    fn invocation_uses_a_playback_transport_request() {
        let request = MediaAdapter.invoke(&ActionId::from_str("next"), &[player()], None);
        assert_eq!(request.len(), 1);
        assert_eq!(request[0].kind, RequestKind(TRANSPORT_REQUEST.into()));
        assert_eq!(
            request[0]
                .payload
                .downcast_ref::<PlaybackTransportRequest>(),
            Some(&PlaybackTransportRequest {
                transport: PlaybackTransport::Next,
            })
        );
    }
}
