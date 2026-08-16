use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
};

use manifold_adapter_container::ContainerAdapter;
use manifold_core::{Core, Intent, VisibilityReport};
use manifold_integrator::Integrator;
use manifold_protocols::{
    MusicLibraryRequest, MusicLibraryResult, MusicQueue, MusicQueueRequest, MusicTrack,
};
use manifold_provider_music::MusicProvider;
use manifold_vocab::{
    InvocationRequest, Lease, LeaseElement, Outcome, RequestKind, SectionId, SourceRequest,
    SourceResponse, SubscriptionName, Unavailable,
};

const PLAYER: &str = "music.mpd.player";
const PLAYLIST: &str = "music.mpd.playlist";

struct MusicSource {
    leases: Arc<Mutex<Vec<(bool, Lease)>>>,
}

impl Integrator for MusicSource {
    fn serves(&self) -> Vec<RequestKind> {
        vec![
            RequestKind("music-queue".to_string()),
            RequestKind("music-library".to_string()),
        ]
    }

    fn invoke(&self, _: &InvocationRequest) -> Result<Outcome, Unavailable> {
        Err(Unavailable::NotApplicable)
    }

    fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        if request
            .payload
            .downcast_ref::<MusicQueueRequest>()
            .is_some()
        {
            return Ok(SourceResponse {
                payload: Box::new(MusicQueue {
                    tracks: vec![track("queue", "Queued", "Queued track")],
                }),
            });
        }
        let Some(request) = request.payload.downcast_ref::<MusicLibraryRequest>() else {
            return Err(Unavailable::Failed);
        };
        let result = match request {
            MusicLibraryRequest::Search { .. } => MusicLibraryResult::Search {
                artists: vec!["Aria".to_string()],
                albums: vec![track("album", "BAria", "Album match")],
                tracks: vec![track("track", "Aria", "Aria Song")],
                artist_descendants: vec![track("artist-descendant", "Artist album", "Descendant")],
                album_descendants: Vec::new(),
            },
            MusicLibraryRequest::Artists => MusicLibraryResult::Names(vec!["Aria".to_string()]),
            MusicLibraryRequest::Artist { .. }
            | MusicLibraryRequest::Album { .. }
            | MusicLibraryRequest::Albums
            | MusicLibraryRequest::Tracks
            | MusicLibraryRequest::Playlist { .. } => {
                MusicLibraryResult::Tracks(vec![track("library", "Album", "Library track")])
            }
            MusicLibraryRequest::Playlists => MusicLibraryResult::Names(Vec::new()),
        };
        Ok(SourceResponse {
            payload: Box::new(result),
        })
    }

    fn subscriptions(&self) -> Vec<SubscriptionName> {
        vec![
            SubscriptionName(PLAYER.to_string()),
            SubscriptionName(PLAYLIST.to_string()),
        ]
    }

    fn grant_lease(&self, lease: &Lease) {
        self.leases.lock().unwrap().push((true, lease.clone()));
    }

    fn release_lease(&self, lease: &Lease) {
        self.leases.lock().unwrap().push((false, lease.clone()));
    }
}

#[test]
fn drilled_in_music_listing_has_no_section_heading() {
    let leases = Arc::new(Mutex::new(Vec::new()));
    let mut core = Core::new(
        vec![Box::new(MusicProvider::new())],
        vec![Box::new(ContainerAdapter)],
        vec![Box::new(MusicSource { leases })],
    )
    .unwrap();

    let root = core.render();
    assert_eq!(
        root.cards
            .iter()
            .map(|card| card.spec.primary.as_str())
            .collect::<Vec<_>>(),
        [
            "Aria - Queued track",
            "MPD",
            "Artists",
            "Albums",
            "Playlists",
            "Tracks"
        ]
    );
    core.handle_intent(Intent::CursorDown);
    core.handle_intent(Intent::CursorDown);
    core.handle_intent(Intent::Activate);

    let listing = core.render();
    assert!(
        listing
            .sections
            .iter()
            .all(|section| section.heading.is_none())
    );
}

fn track(id: &str, album: &str, title: &str) -> MusicTrack {
    MusicTrack {
        id: id.to_string(),
        title: title.to_string(),
        artist: Some("Aria".to_string()),
        album: Some(album.to_string()),
        duration_seconds: None,
    }
}

#[test]
fn root_search_replaces_sections_ranks_the_merged_list_and_preserves_the_panel_lease() {
    let leases = Arc::new(Mutex::new(Vec::new()));
    let mut core = Core::new(
        vec![Box::new(MusicProvider::new())],
        Vec::new(),
        vec![Box::new(MusicSource {
            leases: Arc::clone(&leases),
        })],
    )
    .unwrap();

    let initial = core.render();
    assert_eq!(
        initial
            .sections
            .iter()
            .map(|section| section.heading.as_deref())
            .collect::<Vec<_>>(),
        [Some("MPD"), Some("Queue"), Some("Library")]
    );
    core.report_visibility(VisibilityReport {
        cards: BTreeSet::new(),
        context_panel: true,
    });

    {
        let searched = core.set_buffer("ar");
        assert_eq!(searched.sections.len(), 1);
        assert_eq!(searched.sections[0].heading, None);
        assert_eq!(
            searched.sections[0]
                .cards
                .iter()
                .map(|card| card.spec.primary.as_str())
                .collect::<Vec<_>>(),
            [
                "Aria",
                "Aria - Aria Song",
                "BAria",
                "Artist album",
                "Aria - Descendant",
            ],
            "direct matches rank above descendants; prefix artist and track outrank the substring album"
        );
    }

    let events = leases.lock().unwrap().clone();
    let panel_events: Vec<_> = events
        .iter()
        .filter(|(_, lease)| lease.element == LeaseElement::ContextPanel)
        .collect();
    assert_eq!(
        panel_events.len(),
        1,
        "the panel lease is untouched by search"
    );
    assert!(events.iter().any(|(granted, lease)| {
        !granted
            && lease.element == LeaseElement::Section(SectionId("music-queue".to_string()))
            && lease.subscription == SubscriptionName(PLAYLIST.to_string())
    }));

    let _ = core.set_buffer("");
    let events = leases.lock().unwrap();
    assert_eq!(
        events
            .iter()
            .filter(|(granted, lease)| {
                *granted
                    && lease.element == LeaseElement::Section(SectionId("music-queue".to_string()))
                    && lease.subscription == SubscriptionName(PLAYLIST.to_string())
            })
            .count(),
        2,
        "the queue lease releases on typing and re-acquires when the query clears"
    );
}
