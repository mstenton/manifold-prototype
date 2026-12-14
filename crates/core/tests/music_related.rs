//! The item Layer for a song (§9.4, §13.3): what is related to it, and its
//! picture. A song relates to its album and its artist only where it names
//! them; with neither, nothing is shown, and nothing says nothing is.

use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use manifold_core::{Core, Intent};
use manifold_integrator::Integrator;
use manifold_protocols::{
    MusicArtwork, MusicArtworkRequest, MusicLibraryRequest, MusicLibraryResult, MusicTrack,
};
use manifold_provider_music::MusicProvider;
use manifold_vocab::{
    InvocationRequest, Outcome, RequestKind, SourceRequest, SourceResponse, SubscriptionName,
    Unavailable,
};

/// A server holding one song, with whatever it is asked to say about it.
struct OneSong {
    track: MusicTrack,
    picture: Option<PathBuf>,
    /// While false, artwork cannot be had in time, as when the server is slow.
    ready: Arc<AtomicBool>,
}

impl Integrator for OneSong {
    fn serves(&self) -> Vec<RequestKind> {
        vec![
            RequestKind("music-library".to_string()),
            RequestKind("music-artwork".to_string()),
        ]
    }

    fn invoke(&self, _: &InvocationRequest) -> Result<Outcome, Unavailable> {
        Err(Unavailable::NotApplicable)
    }

    fn subscriptions(&self) -> Vec<SubscriptionName> {
        // The player panel's, which the Provider registers whether or not
        // anything is playing.
        [
            "music.mpd.player",
            "music.mpd.playlist",
            "music.mpd.artwork",
        ]
        .map(|name| SubscriptionName(name.to_string()))
        .to_vec()
    }

    fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        if request
            .payload
            .downcast_ref::<MusicArtworkRequest>()
            .is_some()
        {
            if !self.ready.load(Ordering::SeqCst) {
                return Err(Unavailable::TimedOut);
            }
            return Ok(SourceResponse {
                payload: Box::new(MusicArtwork {
                    path: self.picture.clone(),
                }),
            });
        }
        let Some(MusicLibraryRequest::Search { .. }) =
            request.payload.downcast_ref::<MusicLibraryRequest>()
        else {
            return Err(Unavailable::Failed);
        };
        Ok(SourceResponse {
            payload: Box::new(MusicLibraryResult::Search {
                artists: Vec::new(),
                albums: Vec::new(),
                playlists: Vec::new(),
                tracks: vec![self.track.clone()],
                artist_descendants: Vec::new(),
                album_descendants: Vec::new(),
            }),
        })
    }
}

fn song(artist: Option<&str>, album: Option<&str>) -> MusicTrack {
    MusicTrack {
        id: "dir/song.flac".to_string(),
        title: "Zebra Song".to_string(),
        artist: artist.map(str::to_string),
        album: album.map(str::to_string),
        year: None,
        duration_seconds: Some(245),
        file: None,
    }
}

/// Opens the song's Layer with Tab and returns `(section headings, card
/// labels in the order shown, panel picture)`.
fn open_song(
    track: MusicTrack,
    picture: Option<PathBuf>,
) -> (Vec<Option<String>>, Vec<String>, Option<String>) {
    let mut core = Core::new(
        vec![Box::new(MusicProvider::new())],
        Vec::new(),
        vec![Box::new(OneSong {
            track,
            picture,
            ready: Arc::new(AtomicBool::new(true)),
        })],
    )
    .unwrap();
    let found = core.set_buffer("zebra");
    assert!(
        found
            .cards
            .iter()
            .any(|card| card.spec.primary == "Zebra Song"),
        "the song must be found before its Layer is opened"
    );
    core.handle_intent(Intent::Complete);
    let shown = core.render();
    let headings = shown
        .sections
        .iter()
        .map(|section| section.heading.clone())
        .collect();
    let labels = shown
        .cards
        .iter()
        .map(|card| card.spec.primary.clone())
        .collect();
    let image = shown.panel.and_then(|panel| {
        panel
            .spec
            .visual
            .as_ref()
            .map(|visual| visual.image.value.clone())
    });
    (headings, labels, image)
}

#[test]
fn a_song_with_an_album_and_an_artist_relates_to_both() {
    let (headings, labels, _) = open_song(song(Some("Aria"), Some("Opera")), None);
    assert_eq!(
        headings,
        [Some("Album".to_string()), Some("Artist".to_string())]
    );
    assert_eq!(labels.len(), 2);
    assert!(labels.contains(&"Opera".to_string()), "{labels:?}");
    assert!(labels.contains(&"Aria".to_string()), "{labels:?}");
}

#[test]
fn a_song_relates_only_to_what_it_names() {
    let (_, labels, _) = open_song(song(None, Some("Opera")), None);
    assert_eq!(labels, ["Opera"]);
    let (_, labels, _) = open_song(song(Some("Aria"), None), None);
    assert_eq!(labels, ["Aria"]);
}

#[test]
fn a_song_that_names_neither_shows_nothing_related_and_says_nothing_about_it() {
    let (headings, labels, _) = open_song(song(None, None), None);
    assert!(labels.is_empty(), "no cards at all: {labels:?}");
    assert!(
        headings.is_empty(),
        "no heading, and no note that nothing is related: {headings:?}"
    );
}

#[test]
fn a_song_shows_its_picture_where_the_library_has_one() {
    let path = PathBuf::from("/run/user/1000/manifold/artwork/abc");
    let (_, _, image) = open_song(song(Some("Aria"), Some("Opera")), Some(path.clone()));
    assert_eq!(image.as_deref(), path.to_str());

    let (_, _, image) = open_song(song(Some("Aria"), Some("Opera")), None);
    assert_eq!(image.as_deref(), Some(""), "no picture, so only the glyph");
}

/// §12.4: Tab commits an Item wherever it is shown. A related card is no
/// exception, so the chip stacks on the song's and Backspace removes only it.
#[test]
fn tab_on_a_related_item_commits_it_like_any_other() {
    let mut core = Core::new(
        vec![Box::new(MusicProvider::new())],
        Vec::new(),
        vec![Box::new(OneSong {
            track: song(Some("Aria"), Some("Opera")),
            picture: None,
            ready: Arc::new(AtomicBool::new(true)),
        })],
    )
    .unwrap();
    core.set_buffer("zebra");
    core.handle_intent(Intent::Complete);
    let shown = core.render();
    let related = shown.cards[0].spec.primary.clone();
    assert_eq!(core.committed_tokens().len(), 1);

    core.handle_intent(Intent::Complete);
    let heading = core
        .render()
        .panel
        .expect("a panel")
        .spec
        .heading
        .value
        .clone();
    let tokens = core.committed_tokens();
    assert_eq!(
        tokens.len(),
        2,
        "the related item's chip follows the song's"
    );
    assert_eq!(tokens[1].label, related);
    // Its own Layer, with its own panel naming it.
    assert_eq!(heading, related);

    core.handle_intent(Intent::DeleteBackward);
    core.render();
    assert_eq!(
        core.committed_tokens().len(),
        1,
        "only the newest chip goes"
    );
}

/// §6.2, §10.5: leaving the player panel for a song's Layer releases its
/// lease, and coming back must not show the declared fallback ("Nothing
/// playing") while the Integrator catches up. The last value stays until a
/// fresher one arrives.
#[test]
fn returning_to_the_player_panel_shows_its_last_values_not_its_fallback() {
    use manifold_core::VisibilityReport;
    use manifold_vocab::{BindValue, Lease, LeaseElement};

    let mut core = Core::new(
        vec![Box::new(MusicProvider::new())],
        Vec::new(),
        vec![Box::new(OneSong {
            track: song(Some("Aria"), Some("Opera")),
            picture: None,
            ready: Arc::new(AtomicBool::new(true)),
        })],
    )
    .unwrap();
    let in_view = || VisibilityReport {
        cards: Default::default(),
        context_panel: true,
    };
    core.set_buffer("zebra");
    core.report_visibility(in_view());
    core.render();
    let lease = Lease {
        element: LeaseElement::ContextPanel,
        subscription: SubscriptionName("music.mpd.player".to_string()),
    };
    let (send, events) = std::sync::mpsc::channel();
    let batch = manifold_vocab::PendingValues::default();
    for title in ["Earlier", "Playing Now"] {
        batch.publish(
            &send,
            BindValue {
                lease: lease.clone(),
                field: "title".to_string(),
                value: Ok(title.to_string()),
            },
        );
    }
    assert!(core.handle_event(events.try_recv().unwrap()));
    assert!(events.try_recv().is_err());
    assert_eq!(
        core.render()
            .panel
            .expect("the player panel")
            .spec
            .heading
            .value,
        "Playing Now"
    );

    core.handle_intent(Intent::Complete);
    core.report_visibility(in_view());
    core.render();
    core.handle_intent(Intent::DeleteBackward);
    core.report_visibility(in_view());
    let back = core
        .render()
        .panel
        .expect("the player panel")
        .spec
        .heading
        .value
        .clone();
    assert_eq!(back, "Playing Now");
}

/// §6.2: a picture the source could not give in time arrives on the open
/// panel, without the Layer being reopened. The panel holds a lease for it
/// only while it is outstanding, and nothing is searched again.
#[test]
fn a_picture_that_arrives_late_is_shown_in_the_open_panel() {
    use manifold_core::VisibilityReport;
    use manifold_vocab::{IntegratorEvent, Lease, LeaseElement};

    let path = PathBuf::from("/run/user/1000/manifold/artwork/late");
    let ready = Arc::new(AtomicBool::new(false));
    let mut core = Core::new(
        vec![Box::new(MusicProvider::new())],
        Vec::new(),
        vec![Box::new(OneSong {
            track: song(Some("Aria"), Some("Opera")),
            picture: Some(path.clone()),
            ready: Arc::clone(&ready),
        })],
    )
    .unwrap();
    let in_view = || VisibilityReport {
        cards: Default::default(),
        context_panel: true,
    };
    let image = |core: &mut Core| {
        core.render().panel.and_then(|panel| {
            panel
                .spec
                .visual
                .as_ref()
                .map(|visual| visual.image.value.clone())
        })
    };
    let lease = Lease {
        element: LeaseElement::ContextPanel,
        subscription: SubscriptionName("music.mpd.artwork".to_string()),
    };
    core.set_buffer("zebra");
    core.handle_intent(Intent::Complete);
    core.report_visibility(in_view());
    assert_eq!(image(&mut core).as_deref(), Some(""), "none yet");

    // Before the lease is wanted nothing is listening, and a stray event
    // after it is released changes nothing.
    assert!(
        !core.handle_event(IntegratorEvent::Invalidate(Lease {
            subscription: SubscriptionName("music.mpd.player".to_string()),
            ..lease.clone()
        })),
        "only the artwork's own subscription is heard"
    );
    // Told too soon, the source still cannot answer: nothing changes, and the
    // wait goes on.
    assert!(!core.handle_event(IntegratorEvent::Invalidate(lease.clone())));
    assert_eq!(image(&mut core).as_deref(), Some(""));

    ready.store(true, Ordering::SeqCst);
    assert!(core.handle_event(IntegratorEvent::Invalidate(lease.clone())));
    assert_eq!(image(&mut core).as_deref(), path.to_str());

    // Arrived, so the wait is over and a repeat changes nothing.
    assert!(!core.handle_event(IntegratorEvent::Invalidate(lease)));
}

/// Leaving the Layer ends the wait: a picture landing afterwards is not
/// painted into whatever panel is showing now.
#[test]
fn a_late_picture_is_not_shown_once_the_layer_is_left() {
    use manifold_core::VisibilityReport;
    use manifold_vocab::{IntegratorEvent, Lease, LeaseElement};

    let ready = Arc::new(AtomicBool::new(false));
    let mut core = Core::new(
        vec![Box::new(MusicProvider::new())],
        Vec::new(),
        vec![Box::new(OneSong {
            track: song(Some("Aria"), Some("Opera")),
            picture: Some(PathBuf::from("/x")),
            ready: Arc::clone(&ready),
        })],
    )
    .unwrap();
    let in_view = || VisibilityReport {
        cards: Default::default(),
        context_panel: true,
    };
    core.set_buffer("zebra");
    core.handle_intent(Intent::Complete);
    core.report_visibility(in_view());
    core.handle_intent(Intent::DeleteBackward);
    core.report_visibility(in_view());
    ready.store(true, Ordering::SeqCst);
    assert!(!core.handle_event(IntegratorEvent::Invalidate(Lease {
        element: LeaseElement::ContextPanel,
        subscription: SubscriptionName("music.mpd.artwork".to_string()),
    })));
}
