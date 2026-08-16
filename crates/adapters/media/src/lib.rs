//! The media capability (§4.1): declares playback transport for a player.

use manifold_adapter::Adapter;
use manifold_protocols::{
    MUSIC_LIBRARY_TARGET_ATTRIBUTE, MusicPlaybackOperation, MusicPlaybackRequest,
    MusicPlaybackTarget, PlaybackAvailabilityRequest, PlaybackStateRequest, PlaybackTransport,
    PlaybackTransportRequest,
};
use manifold_vocab::{
    Action, ActionId, Attribute, AttributeName, Disposition, Exposure, Facet, InvocationRequest,
    Item, Performer, PremiseFailure, PremiseRequest, RequestKind, SectionId,
};

const MEDIA_FACET: &str = "media";
const AUDIO_FACET: &str = "audio";
const AVAILABILITY_REQUEST: &str = "playback-available";
const STATE_REQUEST: &str = "playback-state";
const TRANSPORT_REQUEST: &str = "playback-transport";
const LIBRARY_PLAYBACK_REQUEST: &str = "music-library-playback";
const LIBRARY_PLAYABLE_FACET: &str = "music-library-playable";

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
            (
                "transport-play",
                "Play",
                "\u{f04b}",
                PlaybackTransport::Play,
            ),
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
        subject: &[Item],
        _argument: Option<&Item>,
    ) -> Vec<InvocationRequest> {
        let media = Facet(MEDIA_FACET.to_string());
        let audio = Facet(AUDIO_FACET.to_string());
        if subject.is_empty()
            || !subject
                .iter()
                .all(|item| item.facets.contains(&media) && item.facets.contains(&audio))
        {
            return Vec::new();
        }
        let transport = [
            ("transport-play", PlaybackTransport::Play),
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

/// What a playable music-library target affords (§4.3). This remains separate
/// from player transport: it bids on library items, while transport bids only
/// on the player Item and is therefore withheld for a library multi-selection.
pub struct MusicLibraryAdapter;

impl Adapter for MusicLibraryAdapter {
    fn actions(&self, subject: &[Item]) -> Vec<Action> {
        if targets(subject).is_none() {
            return Vec::new();
        }
        [
            ("play", "Play", "\u{f04b}", MusicPlaybackOperation::Play),
            ("queue", "Queue", "\u{f0ca}", MusicPlaybackOperation::Queue),
            (
                "play-next",
                "Play next",
                "\u{f051}",
                MusicPlaybackOperation::PlayNext,
            ),
            (
                "replace-queue",
                "Replace queue",
                "\u{f00d}",
                MusicPlaybackOperation::ReplaceQueue,
            ),
        ]
        .into_iter()
        .map(|(id, label, glyph, _)| Action {
            id: ActionId::from_str(id),
            label: label.to_string(),
            glyph: glyph.to_string(),
            performer: Performer::Integrator,
            disposition: Disposition::Stay,
            exposure: Exposure::ActionLayer,
            premises: vec![PremiseRequest::new(
                RequestKind(AVAILABILITY_REQUEST.into()),
                PremiseFailure::Unavailable,
                PlaybackAvailabilityRequest,
            )],
            unavailable: None,
            argument: None,
        })
        .collect()
    }

    fn invoke(
        &self,
        action_id: &ActionId,
        subject: &[Item],
        _argument: Option<&Item>,
    ) -> Vec<InvocationRequest> {
        let operation = [
            ("play", MusicPlaybackOperation::Play),
            ("queue", MusicPlaybackOperation::Queue),
            ("play-next", MusicPlaybackOperation::PlayNext),
            ("replace-queue", MusicPlaybackOperation::ReplaceQueue),
        ]
        .into_iter()
        .find_map(|(id, operation)| (action_id == &ActionId::from_str(id)).then_some(operation));
        let (Some(operation), Some(targets)) = (operation, targets(subject)) else {
            return Vec::new();
        };
        vec![InvocationRequest {
            kind: RequestKind(LIBRARY_PLAYBACK_REQUEST.into()),
            // A multi-item Subject is one ordered queue operation, not one
            // unrelated request per track (§4.4).
            payload: Box::new(MusicPlaybackRequest { operation, targets }),
        }]
    }

    fn default_for_kinds(&self) -> Vec<(String, ActionId)> {
        // Directory is claimed by ContainerAdapter, so only leaf tracks make
        // Play the default (§4.3, §11.1).
        vec![("Track".to_string(), ActionId::from_str("play"))]
    }
}

fn targets(subject: &[Item]) -> Option<Vec<MusicPlaybackTarget>> {
    let playable = Facet(LIBRARY_PLAYABLE_FACET.to_string());
    subject
        .iter()
        .map(|item| {
            if !item.facets.contains(&playable) {
                return None;
            }
            let Attribute::Text(target) = item
                .attributes
                .get(&AttributeName::new(MUSIC_LIBRARY_TARGET_ATTRIBUTE))?
            else {
                return None;
            };
            MusicPlaybackTarget::decode(target)
        })
        .collect()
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

    #[test]
    fn transport_invocation_rejects_a_non_player_subject() {
        assert!(
            MediaAdapter
                .invoke(
                    &ActionId::from_str("transport-play"),
                    &[queue_entry()],
                    None
                )
                .is_empty()
        );
    }

    fn library_item(kind: &str, target: MusicPlaybackTarget) -> Item {
        Item {
            identity: manifold_vocab::ItemId::from_str(kind),
            kind: kind.to_string(),
            facets: BTreeSet::from([Facet(LIBRARY_PLAYABLE_FACET.to_string())]),
            attributes: std::collections::BTreeMap::from([(
                AttributeName::new(MUSIC_LIBRARY_TARGET_ATTRIBUTE),
                Attribute::Text(target.encode()),
            )]),
            provenance: "test".to_string(),
            presentation_hints: Default::default(),
        }
    }

    #[test]
    fn library_actions_stay_and_play_is_default_only_for_tracks() {
        let track = library_item(
            "Track",
            MusicPlaybackTarget::Track {
                path: "song.flac".to_string(),
            },
        );
        let album = library_item(
            "Directory",
            MusicPlaybackTarget::Album {
                artist: Some("Aria".to_string()),
                album: "Dawn".to_string(),
            },
        );
        let actions = MusicLibraryAdapter.actions(&[track]);
        assert_eq!(actions.len(), 4);
        assert!(
            actions
                .iter()
                .all(|action| action.disposition == Disposition::Stay)
        );
        assert_eq!(
            MusicLibraryAdapter.default_for_kinds(),
            vec![("Track".to_string(), ActionId::from_str("play"))]
        );
        assert_eq!(MusicLibraryAdapter.actions(&[album]).len(), 4);
    }

    #[test]
    fn multi_track_play_is_one_ordered_queue_replacement_request() {
        let tracks = ["one.flac", "two.flac"].map(|path| {
            library_item(
                "Track",
                MusicPlaybackTarget::Track {
                    path: path.to_string(),
                },
            )
        });
        let requests = MusicLibraryAdapter.invoke(&ActionId::from_str("play"), &tracks, None);
        assert_eq!(requests.len(), 1);
        assert_eq!(
            requests[0].payload.downcast_ref::<MusicPlaybackRequest>(),
            Some(&MusicPlaybackRequest {
                operation: MusicPlaybackOperation::Play,
                targets: vec![
                    MusicPlaybackTarget::Track {
                        path: "one.flac".to_string()
                    },
                    MusicPlaybackTarget::Track {
                        path: "two.flac".to_string()
                    },
                ],
            })
        );
    }

    #[test]
    fn replace_queue_declares_its_own_operation() {
        let track = library_item(
            "Track",
            MusicPlaybackTarget::Track {
                path: "song.flac".to_string(),
            },
        );
        let request =
            MusicLibraryAdapter.invoke(&ActionId::from_str("replace-queue"), &[track], None);
        assert_eq!(
            request[0].payload.downcast_ref::<MusicPlaybackRequest>(),
            Some(&MusicPlaybackRequest {
                operation: MusicPlaybackOperation::ReplaceQueue,
                targets: vec![MusicPlaybackTarget::Track {
                    path: "song.flac".to_string()
                }],
            })
        );
    }
}
