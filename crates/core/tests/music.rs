use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
};

use manifold_adapter::Adapter;
use manifold_adapter_container::ContainerAdapter;
use manifold_adapter_media::{MediaAdapter, MusicLibraryAdapter};
use manifold_core::{Core, Intent, Key, VisibilityReport};
use manifold_integrator::Integrator;
use manifold_integrator_filesystem::FilesystemIntegrator;
use manifold_protocols::{
    MUSIC_LIBRARY_TARGET_ATTRIBUTE, MusicLibraryRequest, MusicLibraryResult, MusicPlaybackRequest,
    MusicQueue, MusicQueueRequest, MusicTrack, PlaybackAvailabilityRequest, PlaybackStateRequest,
    PlaybackTransport,
};
use manifold_provider::{Provider, SearchResult, SourceAccess};
use manifold_provider_files::FilesProvider;
use manifold_provider_music::MusicProvider;
use manifold_vocab::{
    ActionId, Attribute, AttributeName, Facet, InvocationRequest, Item, ItemId, Lease,
    LeaseElement, Outcome, PresentationHints, RequestKind, SectionId, SourceRequest,
    SourceResponse, SubscriptionName, Unavailable,
};

const PLAYER: &str = "music.mpd.player";
const PLAYLIST: &str = "music.mpd.playlist";

#[test]
fn music_scope_narrows_a_global_files_and_music_listing_and_escape_restores_it() {
    let directory =
        std::env::temp_dir().join(format!("manifold-music-scope-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("only-files.txt"), b"files").unwrap();
    let leases = Arc::new(Mutex::new(Vec::new()));
    let mut core = Core::new(
        vec![
            Box::new(FilesProvider::from_dir(&directory).unwrap()),
            Box::new(MusicProvider::new()),
        ],
        Vec::new(),
        vec![
            Box::new(FilesystemIntegrator::default()),
            Box::new(MusicSource { leases }),
        ],
    )
    .unwrap();

    let global = core.render();
    assert!(
        global.cards.is_empty(),
        "an unscoped, empty query at global shows no cards (Commit 3)"
    );

    let fanned_out = core.set_buffer("only");
    assert!(
        fanned_out
            .cards
            .iter()
            .any(|card| card.spec.primary == "only-files.txt"),
        "a non-empty query at global still fans out to every Provider"
    );

    let candidates = core.set_buffer("@");
    assert_eq!(
        candidates
            .cards
            .iter()
            .map(|card| card.spec.primary.as_str())
            .collect::<Vec<_>>(),
        ["Files", "Music"],
        "a bare scope sigil lists every loaded Provider scope"
    );
    // The `@name` that is typed stays beneath the name.
    assert_eq!(
        candidates
            .cards
            .iter()
            .map(|card| card.spec.supporting.clone())
            .collect::<Vec<_>>(),
        [["@files"], ["@music"]]
    );

    let _ = core.set_buffer("@music");
    core.handle_intent(Intent::Complete);
    let scoped = core.render();
    assert!(
        scoped
            .cards
            .iter()
            .any(|card| card.spec.primary == "Artists"),
        "the selected Provider still contributes its own idle state"
    );
    assert!(
        scoped
            .cards
            .iter()
            .all(|card| card.spec.primary != "only-files.txt"),
        "Core must not call the files Provider for an active @music scope"
    );

    let modifiers = core.set_buffer("#");
    assert_eq!(
        modifiers
            .cards
            .iter()
            .map(|card| card.spec.primary.as_str())
            .collect::<Vec<_>>(),
        ["#artist", "#album", "#track", "#playlist"],
        "only Providers contributing to @music may contribute request Modifiers"
    );

    core.handle_intent(Intent::Back);
    assert_eq!(core.entry().buffer(), "@music");
    assert_eq!(core.committed_tokens().len(), 0);
    for _ in "@music".chars() {
        core.handle_intent(Intent::DeleteBackward);
    }
    let restored = core.render();
    assert!(
        restored.cards.is_empty(),
        "clearing the uncommitted scope token restores the unscoped, empty-query root, \
         which itself shows nothing (Commit 3)"
    );
    let restored_fan_out = core.set_buffer("only");
    assert!(
        restored_fan_out
            .cards
            .iter()
            .any(|card| card.spec.primary == "only-files.txt"),
        "clearing the uncommitted scope token restores global Provider fan-out for a \
         non-empty query"
    );
    let _ = std::fs::remove_dir_all(directory);
}

/// A third Provider with no relation to files or music — Commit 3's
/// scenario (`MANIFOLD_PROVIDER=files,repository,music`) is about
/// Provider *count*, not about which three are loaded, so a minimal
/// stub stands in for `repository` here rather than pulling in a fourth
/// crate for one test.
struct ThirdProvider;

impl Provider for ThirdProvider {
    fn search(
        &self,
        query: &str,
        _: &[manifold_vocab::ModifierId],
        _: &dyn SourceAccess,
    ) -> SearchResult {
        SearchResult {
            items: if query.is_empty() {
                vec![library_third_item()]
            } else {
                Vec::new()
            },
            reason: None,
        }
    }
}

fn library_third_item() -> Item {
    Item {
        identity: ItemId::from_str("third"),
        kind: "Item".to_string(),
        facets: BTreeSet::new(),
        attributes: Default::default(),
        provenance: "third".to_string(),
        presentation_hints: PresentationHints {
            found_in: None,
            gauges: Default::default(),
            glyph: String::new(),
            primary: "third-provider-card".to_string(),
            supporting: Vec::new(),
            bound_slots: Vec::new(),
            trailing: Vec::new(),
            visual: None,
        },
    }
}

/// Commit 3's own driving scenario: `files`, `repository` and `music`
/// loaded together, matching `MANIFOLD_PROVIDER=files,repository,music`
/// (`ThirdProvider` standing in for `repository` — see its own doc
/// comment). At fifty Providers an unscoped, empty-query root stacking
/// every one of them is noise; three is enough to prove Core stops
/// doing that rather than picking a Provider count to special-case.
#[test]
fn empty_query_at_global_scope_with_three_providers_shows_nothing() {
    let directory = std::env::temp_dir().join(format!(
        "manifold-three-provider-blank-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("readme.txt"), b"files").unwrap();
    let leases = Arc::new(Mutex::new(Vec::new()));
    let mut core = Core::new(
        vec![
            Box::new(FilesProvider::from_dir(&directory).unwrap()),
            Box::new(ThirdProvider),
            Box::new(MusicProvider::new()),
        ],
        Vec::new(),
        vec![
            Box::new(FilesystemIntegrator::default()),
            Box::new(MusicSource { leases }),
        ],
    )
    .unwrap();

    assert!(
        core.render().cards.is_empty(),
        "an unscoped, empty query at global shows no cards with three Providers loaded"
    );

    let fanned_out = core.set_buffer("readme");
    assert!(
        fanned_out
            .cards
            .iter()
            .any(|card| card.spec.primary == "readme.txt"),
        "a non-empty query at global still fans out to every Provider, unchanged"
    );

    let _ = std::fs::remove_dir_all(directory);
}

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
                playlists: vec!["Aria Playlist".to_string()],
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
        ["Queued track", "Artists", "Albums", "Playlists", "Tracks"]
    );
    core.handle_intent(Intent::CursorDown);
    core.handle_intent(Intent::Activate);

    let listing = core.render();
    assert_eq!(
        listing
            .panel
            .expect("music owns its drilled-in layer")
            .spec
            .heading
            .value,
        "Nothing playing"
    );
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
        year: None,
        duration_seconds: None,
        file: None,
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
        [Some("Queue"), Some("Library")]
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
                "Aria Playlist",
                "Aria Song",
                "BAria",
                "Artist album",
                "Descendant",
            ],
            "direct matches rank above descendants; names starting with the query outrank the substring album"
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

#[test]
fn editing_a_music_modifier_removes_its_root_search_filter() {
    let leases = Arc::new(Mutex::new(Vec::new()));
    let mut core = Core::new(
        vec![Box::new(MusicProvider::new())],
        Vec::new(),
        vec![Box::new(MusicSource { leases })],
    )
    .unwrap();

    let filtered = core.set_buffer("#artist ar");
    assert_eq!(
        filtered
            .cards
            .iter()
            .map(|card| card.spec.primary.as_str())
            .collect::<Vec<_>>(),
        ["Aria"]
    );

    for _ in "#artist ar".chars() {
        core.handle_intent(Intent::DeleteBackward);
    }
    core.handle_intent(Intent::Insert('a'));
    core.handle_intent(Intent::Insert('r'));
    let unfiltered = core.render();
    assert_eq!(
        unfiltered
            .cards
            .iter()
            .map(|card| card.spec.primary.as_str())
            .collect::<Vec<_>>(),
        [
            "Aria",
            "Aria Playlist",
            "Aria Song",
            "BAria",
            "Artist album",
            "Descendant",
        ]
    );
}

#[test]
fn a_committed_music_modifier_narrows_idle_state_to_matching_cards() {
    let leases = Arc::new(Mutex::new(Vec::new()));
    let mut core = Core::new(
        vec![Box::new(MusicProvider::new())],
        Vec::new(),
        vec![Box::new(MusicSource { leases })],
    )
    .unwrap();

    let _ = core.set_buffer("@music");
    core.handle_intent(Intent::Complete);
    let _ = core.set_buffer("#artist");
    core.handle_intent(Intent::Complete);

    let narrowed = core.render();
    assert_eq!(
        narrowed
            .cards
            .iter()
            .map(|card| card.spec.primary.as_str())
            .collect::<Vec<_>>(),
        ["Aria"],
        "a committed Modifier must narrow idle-state cards (player, queue, Library \
         containers), not only search results (§10.1)"
    );
}

#[test]
fn an_out_of_scope_files_modifier_cannot_be_committed_under_an_active_music_scope() {
    let directory =
        std::env::temp_dir().join(format!("manifold-scope-commit-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let leases = Arc::new(Mutex::new(Vec::new()));
    let mut core = Core::new(
        vec![
            Box::new(FilesProvider::from_dir(&directory).unwrap()),
            Box::new(MusicProvider::new()),
        ],
        Vec::new(),
        vec![
            Box::new(FilesystemIntegrator::default()),
            Box::new(MusicSource { leases }),
        ],
    )
    .unwrap();

    let _ = core.set_buffer("@music");
    core.handle_intent(Intent::Complete);
    assert_eq!(
        core.set_buffer("#")
            .cards
            .iter()
            .map(|card| card.spec.primary.as_str())
            .collect::<Vec<_>>(),
        ["#artist", "#album", "#track", "#playlist"],
        "files' #dir must not be offered as a candidate under @music (43e3fa3)"
    );

    let _ = core.set_buffer("#dir");
    core.handle_intent(Intent::Complete);
    assert_eq!(
        core.committed_tokens()
            .iter()
            .map(|token| token.label.as_str())
            .collect::<Vec<_>>(),
        ["Music"],
        "a Modifier declared by a Provider the active scope excludes must not commit, \
         even when typed in full and Completed directly rather than picked from candidates"
    );
    assert_eq!(core.entry().buffer(), "#dir");

    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn a_modifier_committed_before_entering_a_scope_that_excludes_its_provider_leaves_that_provider_inert()
 {
    let directory =
        std::env::temp_dir().join(format!("manifold-scope-precommit-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let leases = Arc::new(Mutex::new(Vec::new()));
    let mut core = Core::new(
        vec![
            Box::new(FilesProvider::from_dir(&directory).unwrap()),
            Box::new(MusicProvider::new()),
        ],
        Vec::new(),
        vec![
            Box::new(FilesystemIntegrator::default()),
            Box::new(MusicSource { leases }),
        ],
    )
    .unwrap();

    // §10.1's own scope-addressing text: "@" narrows the contributing
    // Providers; it says nothing about a request Modifier committed
    // beforehand, which remains active per the ordinary Layer stack
    // (`LayerStack::committed_modifiers`). files' #dir and music's own
    // @-scope Modifier legitimately coexist on the stack (Commit 2's
    // brief, case "coexist") — this is not a bug to fix, only a case to
    // confirm.
    let _ = core.set_buffer("#dir");
    core.handle_intent(Intent::Complete);
    let _ = core.set_buffer("@music");
    core.handle_intent(Intent::Complete);
    assert_eq!(
        core.committed_tokens()
            .iter()
            .map(|token| token.label.as_str())
            .collect::<Vec<_>>(),
        ["folders", "Music"],
        "the two committed tokens coexist rather than one invalidating the other"
    );

    // music cannot honour files' #dir (§10.1: "a Provider that cannot
    // honour it does not contribute to the result set"), and files is
    // already excluded from an @music scope — so the surface goes empty
    // rather than showing music's idle state as though #dir were absent.
    let rendered = core.render();
    assert!(
        rendered.cards.is_empty(),
        "an already-committed out-of-scope Modifier renders the entered scope's Provider \
         inert rather than being silently dropped or ignored"
    );

    let _ = std::fs::remove_dir_all(directory);
}

struct LibraryActionProvider;

impl Provider for LibraryActionProvider {
    fn browses(&self) -> Option<&dyn manifold_provider::Browses> {
        Some(self)
    }

    fn search(
        &self,
        _: &str,
        _: &[manifold_vocab::ModifierId],
        _: &dyn SourceAccess,
    ) -> SearchResult {
        SearchResult {
            items: vec![
                library_item("one", "Track", "track|8:one.flac"),
                library_item("two", "Track", "track|8:two.flac"),
                library_item("album", "Directory", "album|4:Aria|4:Dawn"),
                library_item("artist", "Directory", "artist|4:Aria"),
                player_item(),
            ],
            reason: None,
        }
    }
}

impl manifold_provider::Browses for LibraryActionProvider {
    fn children(
        &self,
        item: &Item,
        _: &str,
        _: &[manifold_vocab::ModifierId],
    ) -> Option<SearchResult> {
        (item.kind == "Directory").then_some(SearchResult::default())
    }
}

fn library_item(identity: &str, kind: &str, target: &str) -> Item {
    Item {
        identity: ItemId::from_str(identity),
        kind: kind.to_string(),
        facets: std::iter::once(Facet("music-library-playable".to_string()))
            .chain((kind == "Directory").then(|| Facet("container".to_string())))
            .collect(),
        attributes: std::collections::BTreeMap::from([(
            AttributeName::new(MUSIC_LIBRARY_TARGET_ATTRIBUTE),
            Attribute::Text(target.to_string()),
        )]),
        provenance: "test".to_string(),
        presentation_hints: PresentationHints {
            found_in: None,
            gauges: Default::default(),
            glyph: String::new(),
            primary: identity.to_string(),
            supporting: Vec::new(),
            bound_slots: Vec::new(),
            trailing: Vec::new(),
            visual: None,
        },
    }
}

fn player_item() -> Item {
    Item {
        identity: ItemId::from_str("player"),
        kind: "Player".to_string(),
        facets: BTreeSet::from([Facet("media".to_string()), Facet("audio".to_string())]),
        attributes: Default::default(),
        provenance: "test".to_string(),
        presentation_hints: PresentationHints::default(),
    }
}

struct LibraryActionIntegrator {
    available: bool,
    invoked: Arc<Mutex<Vec<MusicPlaybackRequest>>>,
}

impl Integrator for LibraryActionIntegrator {
    fn serves(&self) -> Vec<RequestKind> {
        vec![RequestKind("music-library-playback".to_string())]
    }

    fn invoke(&self, request: &InvocationRequest) -> Result<Outcome, Unavailable> {
        let request = request
            .payload
            .downcast_ref::<MusicPlaybackRequest>()
            .ok_or(Unavailable::Failed)?;
        self.invoked.lock().unwrap().push(request.clone());
        Ok(Outcome::Succeeded)
    }

    fn probes(&self) -> Vec<RequestKind> {
        vec![RequestKind("playback-available".to_string())]
    }

    fn probe(&self, request: &manifold_vocab::PremiseRequest) -> Result<bool, Unavailable> {
        if request
            .payload
            .downcast_ref::<PlaybackAvailabilityRequest>()
            .is_none()
        {
            return Err(Unavailable::Failed);
        }
        self.available
            .then_some(true)
            .ok_or(Unavailable::NotRunning)
    }
}

fn library_core(
    available: bool,
    with_transport: bool,
    invoked: Arc<Mutex<Vec<MusicPlaybackRequest>>>,
) -> Core {
    let mut adapters: Vec<Box<dyn Adapter>> =
        vec![Box::new(ContainerAdapter), Box::new(MusicLibraryAdapter)];
    if with_transport {
        adapters.push(Box::new(MediaAdapter));
    }
    Core::new(
        vec![Box::new(LibraryActionProvider)],
        adapters,
        vec![Box::new(LibraryActionIntegrator { available, invoked })],
    )
    .unwrap()
}

#[test]
fn track_play_is_default_while_album_and_artist_keep_container_enter_default() {
    let invoked = Arc::new(Mutex::new(Vec::new()));
    let mut track_core = library_core(true, false, Arc::clone(&invoked));
    track_core.render();
    track_core.handle_intent(Intent::Activate);
    assert_eq!(
        invoked.lock().unwrap().len(),
        1,
        "Enter on a track plays it"
    );

    for cursor_down in [2, 3] {
        let invoked = Arc::new(Mutex::new(Vec::new()));
        let mut core = library_core(true, false, Arc::clone(&invoked));
        core.render();
        for _ in 0..cursor_down {
            core.handle_intent(Intent::CursorDown);
        }
        core.handle_intent(Intent::Activate);
        assert!(
            invoked.lock().unwrap().is_empty(),
            "Enter on a container must enter, not play"
        );
    }

    let default_declarations = [
        ContainerAdapter.default_for_kinds(),
        MusicLibraryAdapter.default_for_kinds(),
    ]
    .into_iter()
    .flatten()
    .filter(|(kind, _)| kind == "Directory")
    .count();
    assert_eq!(default_declarations, 1, "an album has one declared default");
}

#[test]
fn selecting_open_from_an_action_layer_enters_a_music_album() {
    let invoked = Arc::new(Mutex::new(Vec::new()));
    let mut core = library_core(true, false, invoked);
    core.render();
    core.handle_intent(Intent::CursorDown);
    core.handle_intent(Intent::CursorDown);
    core.handle_intent(Intent::ShowActions);
    let _ = core.set_buffer("Open");

    core.handle_intent(Intent::Activate);

    assert_eq!(
        core.top_layer().container().map(|item| &item.identity),
        Some(&ItemId::from_str("album"))
    );
}

#[test]
fn two_selected_tracks_offer_library_actions_and_withhold_transport() {
    let invoked = Arc::new(Mutex::new(Vec::new()));
    let mut core = library_core(true, true, invoked);
    core.render();
    core.handle_intent(Intent::ToggleSelection);
    core.handle_intent(Intent::CursorDown);
    core.handle_intent(Intent::ToggleSelection);
    core.handle_intent(Intent::ShowActions);
    let labels = core
        .render()
        .cards
        .iter()
        .map(|card| card.spec.primary.as_str())
        .collect::<Vec<_>>();
    assert!(labels.contains(&"Play"));
    assert!(labels.contains(&"Queue"));
    assert!(!labels.contains(&"Pause"));
    assert!(!labels.contains(&"Next"));
}

#[test]
fn unreachable_library_actions_remain_offered_with_a_reason() {
    let invoked = Arc::new(Mutex::new(Vec::new()));
    let mut core = library_core(false, false, invoked);
    let track = library_item("one", "Track", "track|8:one.flac");
    let actions = core.actions_for(&[track]);
    assert_eq!(actions.len(), 3);
    assert!(
        actions
            .iter()
            .all(|action| action.unavailable == Some(Unavailable::NotRunning))
    );
    assert!(
        actions
            .iter()
            .any(|action| action.id == ActionId::from_str("play"))
    );
    assert!(
        actions
            .iter()
            .any(|action| action.id == ActionId::from_str("queue"))
    );
    assert!(
        actions
            .iter()
            .any(|action| action.id == ActionId::from_str("play-next"))
    );
}

/// A player that really changes state, so the hints can be seen to follow it.
struct Transport {
    playing: Arc<Mutex<bool>>,
}

impl Integrator for Transport {
    fn serves(&self) -> Vec<RequestKind> {
        vec![RequestKind("playback-transport".to_string())]
    }

    fn invoke(&self, _request: &InvocationRequest) -> Result<Outcome, Unavailable> {
        let mut playing = self.playing.lock().unwrap();
        *playing = !*playing;
        Ok(Outcome::Succeeded)
    }

    fn probes(&self) -> Vec<RequestKind> {
        vec![
            RequestKind("playback-available".to_string()),
            RequestKind("playback-state".to_string()),
        ]
    }

    fn probe(&self, request: &manifold_vocab::PremiseRequest) -> Result<bool, Unavailable> {
        let Some(state) = request.payload.downcast_ref::<PlaybackStateRequest>() else {
            return Ok(true);
        };
        let playing = *self.playing.lock().unwrap();
        Ok(match state.transport {
            PlaybackTransport::Play => !playing,
            PlaybackTransport::Pause => playing,
            PlaybackTransport::Next => true,
            PlaybackTransport::Previous => false,
        })
    }

    // Long, so that only eviction can explain a changed answer.
    fn probe_freshness(&self, _kind: RequestKind) -> std::time::Duration {
        std::time::Duration::from_secs(60)
    }
}

#[test]
fn the_player_is_driven_from_the_hint_bar_and_is_not_a_row() {
    let playing = Arc::new(Mutex::new(true));
    let mut core = Core::new(
        vec![Box::new(MusicProvider::new())],
        vec![Box::new(ContainerAdapter), Box::new(MediaAdapter)],
        vec![
            Box::new(MusicSource {
                leases: Arc::new(Mutex::new(Vec::new())),
            }),
            Box::new(Transport {
                playing: Arc::clone(&playing),
            }),
        ],
    )
    .unwrap();
    let hints = |core: &mut Core| {
        core.render()
            .hints
            .iter()
            .map(|hint| format!("{} {}", hint.key, hint.label))
            .collect::<Vec<_>>()
    };

    assert_eq!(hints(&mut core), ["Ctrl+P Pause", "Ctrl+N Next"]);
    assert!(
        core.render()
            .cards
            .iter()
            .all(|card| card.spec.primary != "MPD")
    );

    let key = Key::char('p').with_control();
    let intent = core.resolve_key(key).expect("a shown hint is bound");
    core.handle_intent(intent);
    assert!(!*playing.lock().unwrap());
    assert_eq!(hints(&mut core), ["Ctrl+P Play", "Ctrl+N Next"]);
    // Previous is not relevant, so its key means nothing.
    assert_eq!(core.resolve_key(Key::char('b').with_control()), None);

    // The person's keys win over the suggested ones, and may take one away
    // (§14). Here `play` is moved onto what `next` suggests, so `next` goes
    // without.
    core.set_key_overrides([(
        ActionId::from_str("play"),
        Some(Key::char('n').with_control()),
    )]);
    assert_eq!(hints(&mut core), ["Ctrl+N Play"]);
    core.set_key_overrides([(ActionId::from_str("play"), None)]);
    assert_eq!(hints(&mut core), ["Ctrl+N Next"]);
}

#[test]
fn a_committed_scope_is_its_domains_glyph_and_name_and_a_modifier_says_what_it_does() {
    let directory =
        std::env::temp_dir().join(format!("manifold-chip-words-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let mut core = Core::new(
        vec![Box::new(FilesProvider::from_dir(&directory).unwrap())],
        Vec::new(),
        Vec::new(),
    )
    .unwrap();

    // Listed: the typed form leads, so it completes; the meaning follows.
    let offered = core.set_buffer("#di");
    let dir = offered
        .cards
        .iter()
        .find(|card| card.spec.primary == "#dir")
        .expect("the #dir modifier is offered");
    assert_eq!(dir.spec.supporting, ["folders · Folders"]);

    // Committed: the domain's own glyph and name, never the `@` typed.
    let _ = core.set_buffer("@files");
    core.handle_intent(Intent::Complete);
    let token = core.committed_tokens().remove(0);
    assert_eq!(token.label, "Files");
    assert_ne!(token.glyph, "@");
    assert!(!token.glyph.is_empty());
    let _ = std::fs::remove_dir_all(directory);
}
