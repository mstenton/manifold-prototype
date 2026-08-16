use std::collections::BTreeSet;

use manifold_protocols::{MusicQueue, MusicQueueRequest, MusicTrack};
use manifold_provider::{Provider, SearchResult, SourceAccess};
use manifold_vocab::{
    Facet, FacetContract, Item, ItemId, LiveOrdering, LiveResultSet, PanelBinding, PanelField,
    PanelSpec, PanelValue, PresentationHints, Registrations, Section, SectionId, SourceRequest,
    SubscriptionName, Unavailable,
};

const PROVENANCE: &str = "music";
const PLAYBACK_SECTION: &str = "playback";
const QUEUE_SECTION: &str = "music-queue";
const PLAYLIST_SUBSCRIPTION: &str = "music.mpd.playlist";
const PLAYER_SUBSCRIPTION: &str = "music.mpd.player";
const MEDIA_FACET: &str = "media";
const AUDIO_FACET: &str = "audio";
const QUEUE_ENTRY_FACET: &str = "queue-entry";

pub struct MusicProvider;

impl MusicProvider {
    pub fn new() -> Self {
        Self
    }
}

impl Default for MusicProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl Provider for MusicProvider {
    fn registrations(&self) -> Registrations {
        Registrations {
            facets: vec![
                (Facet(MEDIA_FACET.to_string()), FacetContract::None),
                (Facet(AUDIO_FACET.to_string()), FacetContract::None),
                (Facet(QUEUE_ENTRY_FACET.to_string()), FacetContract::None),
            ],
            ..Registrations::default()
        }
    }

    fn sections(&self) -> Vec<Section> {
        vec![
            Section {
                id: SectionId(PLAYBACK_SECTION.to_string()),
                heading: "MPD".to_string(),
            },
            Section {
                id: SectionId(QUEUE_SECTION.to_string()),
                heading: "Queue".to_string(),
            },
        ]
    }

    fn live_result_sets(&self) -> Vec<LiveResultSet> {
        vec![
            LiveResultSet {
                section: SectionId(PLAYBACK_SECTION.to_string()),
                subscription: SubscriptionName(PLAYER_SUBSCRIPTION.to_string()),
                ordering: LiveOrdering::Stable,
            },
            LiveResultSet {
                section: SectionId(QUEUE_SECTION.to_string()),
                subscription: SubscriptionName(PLAYLIST_SUBSCRIPTION.to_string()),
                ordering: LiveOrdering::Stable,
            },
        ]
    }

    fn section_for(&self, item: &Item) -> Option<SectionId> {
        if item.facets.contains(&Facet(MEDIA_FACET.to_string())) {
            Some(SectionId(PLAYBACK_SECTION.to_string()))
        } else {
            Some(SectionId(QUEUE_SECTION.to_string()))
        }
    }

    fn context_panel(&self, _: Option<&Item>) -> Option<PanelSpec> {
        Some(PanelSpec {
            heading: PanelValue {
                value: "Now playing".to_string(),
                binding: None,
            },
            visual: None,
            fields: vec![
                PanelField {
                    label: "Track".to_string(),
                    value: PanelValue {
                        value: "Nothing playing".to_string(),
                        binding: Some(PanelBinding {
                            subscription: SubscriptionName(PLAYER_SUBSCRIPTION.to_string()),
                            field: "now-playing".to_string(),
                        }),
                    },
                },
                PanelField {
                    label: "Elapsed".to_string(),
                    // The fixed-width fallback reserves the same text form as an
                    // elapsed update, so a value crossing ten seconds cannot reflow.
                    value: PanelValue {
                        value: "0:00".to_string(),
                        binding: Some(PanelBinding {
                            subscription: SubscriptionName(PLAYER_SUBSCRIPTION.to_string()),
                            field: "elapsed".to_string(),
                        }),
                    },
                },
            ],
        })
    }

    fn search(
        &self,
        _: &str,
        _: &[manifold_vocab::ModifierId],
        source: &dyn SourceAccess,
    ) -> SearchResult {
        let queue = source.source(&SourceRequest {
            kind: manifold_vocab::RequestKind("music-queue".to_string()),
            payload: Box::new(MusicQueueRequest),
        });
        let queue = match queue {
            Ok(response) => match response.payload.downcast::<MusicQueue>() {
                Ok(queue) => *queue,
                Err(_) => {
                    return SearchResult {
                        items: Vec::new(),
                        reason: Some(Unavailable::Failed),
                    };
                }
            },
            Err(reason) => {
                return SearchResult {
                    items: Vec::new(),
                    reason: Some(reason),
                };
            }
        };

        SearchResult {
            items: std::iter::once(item_for_player())
                .chain(queue.tracks.into_iter().map(item_for_track))
                .collect(),
            reason: None,
        }
    }
}

fn item_for_track(track: MusicTrack) -> Item {
    let primary = match &track.artist {
        Some(artist) => format!("{artist} - {}", track.title),
        None => track.title.clone(),
    };
    let mut supporting = Vec::new();
    if let Some(album) = track.album {
        supporting.push(album);
    }
    if let Some(seconds) = track.duration_seconds {
        supporting.push(format_duration(seconds));
    }
    Item {
        identity: ItemId::from_str(&format!("mpd-queue:{}", track.id)),
        kind: "Track".to_string(),
        facets: BTreeSet::from([Facet(QUEUE_ENTRY_FACET.to_string())]),
        attributes: Default::default(),
        provenance: PROVENANCE.to_string(),
        presentation_hints: PresentationHints {
            glyph: "\u{f001}".to_string(),
            primary,
            supporting,
            bound_slots: Vec::new(),
        },
    }
}

fn item_for_player() -> Item {
    Item {
        identity: ItemId::from_str("mpd-player"),
        kind: "Player".to_string(),
        facets: BTreeSet::from([
            Facet(MEDIA_FACET.to_string()),
            Facet(AUDIO_FACET.to_string()),
        ]),
        attributes: Default::default(),
        provenance: PROVENANCE.to_string(),
        presentation_hints: PresentationHints {
            glyph: "\u{f001}".to_string(),
            primary: "MPD".to_string(),
            supporting: Vec::new(),
            bound_slots: Vec::new(),
        },
    }
}

fn format_duration(seconds: u64) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn player_carries_transport_facets_while_queue_entries_do_not() {
        let provider = MusicProvider;
        let registrations = provider.registrations();
        let names: BTreeSet<_> = registrations
            .facets
            .into_iter()
            .map(|(facet, _)| facet)
            .collect();
        assert_eq!(names.len(), 3);
        assert!(!names.contains(&Facet("path".to_string())));

        let queue_entry = item_for_track(MusicTrack {
            id: "12".to_string(),
            title: "Track".to_string(),
            artist: None,
            album: None,
            duration_seconds: None,
        });
        assert_eq!(
            queue_entry.facets,
            BTreeSet::from([Facet(QUEUE_ENTRY_FACET.to_string())])
        );
        assert_eq!(
            item_for_player().facets,
            BTreeSet::from([
                Facet(MEDIA_FACET.to_string()),
                Facet(AUDIO_FACET.to_string()),
            ])
        );
    }

    #[test]
    fn declares_the_static_mpd_section() {
        assert_eq!(
            MusicProvider.sections()[0].heading,
            "MPD",
            "one MPD player has one static Provider-declared section"
        );
    }
}
