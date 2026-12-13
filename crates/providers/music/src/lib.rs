use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
};

use manifold_protocols::{
    MUSIC_LIBRARY_TARGET_ATTRIBUTE, MusicArtwork, MusicArtworkRequest, MusicLibraryRequest,
    MusicLibraryResult, MusicNowPlaying, MusicNowPlayingRequest, MusicPlaybackTarget, MusicQueue,
    MusicQueueRequest, MusicTrack,
};
use manifold_provider::{
    Presents, Provider, SearchResult, SourceAccess,
    score::{Score, Used},
};
use manifold_vocab::{
    Attribute, AttributeName, AttributeShape, CardKey, CommittedToken, CommittedTokenKind,
    Conditions, Detail, Facet, FacetContract, IdentityKey, Item, ItemId, LiveOrdering,
    LiveResultSet, Meaning, Modifier, ModifierId, PanelBinding, PanelField, PanelSpec, PanelValue,
    PanelVisual, PresentationHints, Registrations, RelationName, RelationOffer, ScopeName, Section,
    SectionId, Sighting, SourceRequest, SubscriptionName, Unavailable, Unit, VisualProminence,
};

const PROVENANCE: &str = "music";
/// What an item is in the library (an artist, an album, a playlist, a track),
/// which `#artist`, `#album`... are declared over. Stacked, they mean either
/// (§10.1).
const KIND_ATTRIBUTE: &str = "music-kind";
/// Marks a card that opens onto more.
const FILE_ATTRIBUTE: &str = "music-file";
const ARTIST_ATTRIBUTE: &str = "music-artist";
const ALBUM_ATTRIBUTE: &str = "music-album";
const YEAR_ATTRIBUTE: &str = "music-year";
const DURATION_ATTRIBUTE: &str = "music-duration";
const CHEVRON: &str = "\u{f105}";
/// How many upcoming songs the idle view lists.
const QUEUE_SHOWN: usize = 3;
const QUEUE_SECTION: &str = "music-queue";
const LIBRARY_SECTION: &str = "music-library";
const PLAYLIST_SUBSCRIPTION: &str = "music.mpd.playlist";
const PLAYER_SUBSCRIPTION: &str = "music.mpd.player";
/// Says that artwork asked for earlier has landed (§6.2).
const ARTWORK_SUBSCRIPTION: &str = "music.mpd.artwork";
const MEDIA_FACET: &str = "media";
const AUDIO_FACET: &str = "audio";
const QUEUE_ENTRY_FACET: &str = "queue-entry";
const CONTAINER_FACET: &str = "container";
const SEARCH_RESULT_FACET: &str = "music-search-result";
const CONTAINER_CHILD_FACET: &str = "music-container-child";
const SEARCH_DESCENDANT_FACET: &str = "music-search-descendant";
const CONTAINER_ATTRIBUTE: &str = "music-container";
const LIBRARY_REQUEST: &str = "music-library";
const ARTWORK_REQUEST: &str = "music-artwork";
const NOW_PLAYING_REQUEST: &str = "music-now-playing";
const ALBUM_RELATION: &str = "music-album";
const ARTIST_RELATION: &str = "music-artist";
const LIBRARY_PLAYABLE_FACET: &str = "music-library-playable";
const ARTIST_MODIFIER: &str = "music:artist";
const ALBUM_MODIFIER: &str = "music:album";
const TRACK_MODIFIER: &str = "music:track";
const PLAYLIST_MODIFIER: &str = "music:playlist";

pub struct MusicProvider {
    source: Mutex<Option<Arc<dyn SourceAccess>>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum LibraryContainer {
    Artists,
    Artist {
        artist: String,
    },
    Albums,
    Album {
        artist: Option<String>,
        album: String,
    },
    Playlists,
    Playlist {
        playlist: String,
    },
    Tracks,
}

impl MusicProvider {
    pub fn new() -> Self {
        Self {
            source: Mutex::new(None),
        }
    }

    fn library(&self, request: MusicLibraryRequest) -> Result<MusicLibraryResult, Unavailable> {
        let Some(source) = self.source.lock().unwrap().clone() else {
            return Err(Unavailable::Failed);
        };
        let response = source.source(&SourceRequest {
            kind: manifold_vocab::RequestKind(LIBRARY_REQUEST.to_string()),
            payload: Box::new(request),
        })?;
        response
            .payload
            .downcast::<MusicLibraryResult>()
            .map(|result| *result)
            .map_err(|_| Unavailable::Failed)
    }

    fn library_search(&self, query: &str) -> Result<MusicLibraryResult, Unavailable> {
        self.library(MusicLibraryRequest::Search {
            query: query.to_string(),
        })
    }
}

impl Default for MusicProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl Provider for MusicProvider {
    fn ranks(&self) -> Option<&dyn manifold_provider::Ranks> {
        Some(self)
    }

    fn completes(&self) -> Option<&dyn manifold_provider::Completes> {
        Some(self)
    }

    fn relates(&self) -> Option<&dyn manifold_provider::Relates> {
        Some(self)
    }

    fn arranges(&self) -> Option<&dyn manifold_provider::Arranges> {
        Some(self)
    }

    fn browses(&self) -> Option<&dyn manifold_provider::Browses> {
        Some(self)
    }

    fn presents(&self) -> Option<&dyn manifold_provider::Presents> {
        Some(self)
    }

    fn initialize(&self, source: Arc<dyn SourceAccess>) {
        *self.source.lock().unwrap() = Some(source);
    }

    fn registrations(&self) -> Registrations {
        Registrations {
            facets: vec![
                (Facet(MEDIA_FACET.to_string()), FacetContract::None),
                (Facet(AUDIO_FACET.to_string()), FacetContract::None),
                (Facet(QUEUE_ENTRY_FACET.to_string()), FacetContract::None),
                (Facet(CONTAINER_FACET.to_string()), FacetContract::None),
                (Facet(SEARCH_RESULT_FACET.to_string()), FacetContract::None),
                (
                    Facet(SEARCH_DESCENDANT_FACET.to_string()),
                    FacetContract::None,
                ),
                (
                    Facet(CONTAINER_CHILD_FACET.to_string()),
                    FacetContract::None,
                ),
                (
                    Facet(LIBRARY_PLAYABLE_FACET.to_string()),
                    FacetContract::None,
                ),
            ],
            attribute_names: vec![
                (AttributeName::new(KIND_ATTRIBUTE), AttributeShape::Text),
                (AttributeName::new(FILE_ATTRIBUTE), AttributeShape::Path),
                (AttributeName::new(ARTIST_ATTRIBUTE), AttributeShape::Text),
                (AttributeName::new(ALBUM_ATTRIBUTE), AttributeShape::Text),
                (AttributeName::new(YEAR_ATTRIBUTE), AttributeShape::Text),
                (
                    AttributeName::new(DURATION_ATTRIBUTE),
                    AttributeShape::Integer,
                ),
                (
                    AttributeName::new(CONTAINER_ATTRIBUTE),
                    AttributeShape::Text,
                ),
                (
                    AttributeName::new(MUSIC_LIBRARY_TARGET_ATTRIBUTE),
                    AttributeShape::Text,
                ),
            ],
            lazy_attribute_names: Vec::new(),
            relation_names: vec![
                RelationName::new(ALBUM_RELATION),
                RelationName::new(ARTIST_RELATION),
            ],
            scope: Some(ScopeName("music".to_string())),
            scope_card: Some(manifold_vocab::ScopeCard::new("\u{f001}", "Music")),
            ..Registrations::default()
        }
    }

    fn search(
        &self,
        query: &str,
        modifiers: &[ModifierId],
        source: &dyn SourceAccess,
    ) -> SearchResult {
        self.search_under(query, modifiers, &Conditions::default(), source, usize::MAX)
    }

    fn search_under(
        &self,
        query: &str,
        modifiers: &[ModifierId],
        conditions: &Conditions,
        source: &dyn SourceAccess,
        _limit: usize,
    ) -> SearchResult {
        // §10.1: a committed Modifier narrows every card this Provider
        // contributes, not only cards produced while the query is
        // non-empty — so an active Modifier routes here even on an empty
        // query, trading the idle summary below (player, queue, Library
        // roots) for the actual matching items the conditions keep.
        // Every Modifier this Provider offers is declared, so anything still
        // forwarded is another domain's and there is nothing to ask the
        // library, and so nothing to report as failing (§10.1).
        if !modifiers.is_empty() {
            return SearchResult::default();
        }
        if !query.is_empty() || !conditions.is_empty() {
            return match self.library_search(query) {
                Ok(MusicLibraryResult::Search {
                    artists,
                    albums,
                    playlists,
                    tracks,
                    artist_descendants,
                    album_descendants,
                }) => {
                    let direct = artists
                        .into_iter()
                        .map(|artist| {
                            search_result(container_item(LibraryContainer::Artist { artist }))
                        })
                        .chain(album_items(albums).into_iter().map(search_result))
                        .chain(
                            playlists
                                .into_iter()
                                .map(|playlist| {
                                    container_item(LibraryContainer::Playlist { playlist })
                                })
                                .map(search_result),
                        )
                        .chain(
                            tracks
                                .into_iter()
                                .map(|track| search_result(item_for_track(track, "search"))),
                        )
                        .collect::<Vec<_>>();
                    let descendants = album_items(artist_descendants.clone())
                        .into_iter()
                        .chain(
                            artist_descendants
                                .into_iter()
                                .map(|track| item_for_track(track, "search")),
                        )
                        .chain(
                            album_descendants
                                .into_iter()
                                .map(|track| item_for_track(track, "search")),
                        )
                        .map(search_descendant);
                    let mut identities = direct
                        .iter()
                        .map(|item| item.identity.clone())
                        .collect::<BTreeSet<_>>();
                    SearchResult {
                        items: direct
                            .into_iter()
                            .chain(
                                descendants.filter(|item| identities.insert(item.identity.clone())),
                            )
                            .filter(|item| !conditions.refutes(item, |_| false))
                            .collect(),
                        reason: None,
                    }
                }
                Ok(_) => failed(),
                Err(reason) => unavailable(reason),
            };
        }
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
            items: queue
                .tracks
                .into_iter()
                .take(QUEUE_SHOWN)
                .map(|track| item_for_track(track, "queue"))
                .chain(query.is_empty().then(library_roots).into_iter().flatten())
                .collect(),
            reason: None,
        }
    }
}

impl manifold_provider::Ranks for MusicProvider {
    /// A track is known by its file: queued or found in the library, it is the
    /// same track, and a place in the queue means nothing tomorrow.
    fn usage_key(&self, item: &Item) -> Option<Vec<u8>> {
        match item.kind.as_str() {
            "Track" => match item.attributes.get(&AttributeName::new(FILE_ATTRIBUTE)) {
                Some(Attribute::Path(file)) => Some(file.as_os_str().as_encoded_bytes().to_vec()),
                _ => None,
            },
            "Player" => None,
            _ => Some(item.identity.recorded().to_vec()),
        }
    }
    fn weight(&self, item: &Item, query: &str, used: Used) -> i64 {
        if item
            .facets
            .contains(&Facet(SEARCH_DESCENDANT_FACET.to_string()))
        {
            return 0;
        }
        let kind = match (item.kind.as_str(), container_binding(item)) {
            ("Track", _) => 20,
            (_, Some(LibraryContainer::Album { .. })) => 22,
            (_, Some(LibraryContainer::Artist { .. } | LibraryContainer::Playlist { .. })) => 25,
            _ => return 0,
        };
        let mut score = Score::new(query)
            .used(used)
            .name(&item.presentation_hints.primary)
            .kind(kind);
        for line in &item.presentation_hints.supporting {
            score = score.also(line);
        }
        score.total()
    }
}

impl manifold_provider::Completes for MusicProvider {
    fn modifier_candidates(&self, partial: &str) -> Vec<manifold_provider::SigilCandidate> {
        [
            (ARTIST_MODIFIER, "#artist", "\u{f2bd}", "artists", "Artists"),
            (ALBUM_MODIFIER, "#album", "\u{f0025}", "albums", "Albums"),
            (TRACK_MODIFIER, "#track", "\u{f001}", "tracks", "Tracks"),
            (
                PLAYLIST_MODIFIER,
                "#playlist",
                "\u{f03a}",
                "playlists",
                "Playlists",
            ),
        ]
        .into_iter()
        .filter(|(_, label, ..)| label[1..].starts_with(partial))
        .map(|(id, label, glyph, title, detail)| {
            manifold_provider::SigilCandidate::Modifier(
                Modifier::new(ModifierId::from_str(id), label, glyph)
                    .titled(title)
                    .about(detail)
                    .meaning(Meaning::Is {
                        attribute: AttributeName::new(KIND_ATTRIBUTE),
                        word: label[1..].to_string(),
                    }),
            )
        })
        .collect()
    }
}

impl manifold_provider::Relates for MusicProvider {
    fn sighting(&self, item: &Item) -> Option<Sighting> {
        match item.attributes.get(&AttributeName::new(FILE_ATTRIBUTE)) {
            Some(Attribute::Path(file)) => {
                Some(Sighting::Recognised(IdentityKey::Path(file.clone())))
            }
            _ => None,
        }
    }
    /// A song relates to its album and to its artist, each only where the song
    /// says one. A song that names neither offers nothing at all, so nothing
    /// is shown for it, and not a note that nothing is related (§13.3).
    fn relations(&self, item: &Item) -> Vec<RelationOffer> {
        let Some(track) = recorded_track(item) else {
            return Vec::new();
        };
        let mut offers = Vec::new();
        if track.album.is_some() {
            offers.push(RelationOffer {
                volatile: false,
                name: RelationName::new(ALBUM_RELATION),
                label: "Album".to_string(),
            });
        }
        if track.artist.is_some() {
            offers.push(RelationOffer {
                volatile: false,
                name: RelationName::new(ARTIST_RELATION),
                label: "Artist".to_string(),
            });
        }
        offers
    }
    fn resolve_relation(
        &self,
        item: &Item,
        relation: &RelationName,
        _source: &dyn SourceAccess,
    ) -> Option<Vec<Item>> {
        let track = recorded_track(item)?;
        let binding = if *relation == RelationName::new(ALBUM_RELATION) {
            LibraryContainer::Album {
                artist: track.artist,
                album: track.album?,
            }
        } else if *relation == RelationName::new(ARTIST_RELATION) {
            LibraryContainer::Artist {
                artist: track.artist?,
            }
        } else {
            return None;
        };
        Some(vec![container_item(binding)])
    }
}

impl manifold_provider::Arranges for MusicProvider {
    fn sections(&self) -> Vec<Section> {
        vec![
            Section {
                id: SectionId(QUEUE_SECTION.to_string()),
                heading: "Queue".to_string(),
                holds_in_search: false,
            },
            Section {
                id: SectionId(LIBRARY_SECTION.to_string()),
                heading: "Library".to_string(),
                holds_in_search: false,
            },
        ]
    }
    fn section_for(&self, item: &Item) -> Option<SectionId> {
        if item
            .facets
            .contains(&Facet(SEARCH_RESULT_FACET.to_string()))
            || item
                .facets
                .contains(&Facet(CONTAINER_CHILD_FACET.to_string()))
        {
            None
        } else if item.facets.contains(&Facet(CONTAINER_FACET.to_string())) {
            Some(SectionId(LIBRARY_SECTION.to_string()))
        } else {
            Some(SectionId(QUEUE_SECTION.to_string()))
        }
    }
    fn live_result_sets(&self) -> Vec<LiveResultSet> {
        // What is next follows the song as well as the queue, and its order
        // is the point of it.
        vec![
            LiveResultSet {
                section: Some(SectionId(QUEUE_SECTION.to_string())),
                subscription: SubscriptionName(PLAYLIST_SUBSCRIPTION.to_string()),
                ordering: LiveOrdering::Volatile,
            },
            LiveResultSet {
                section: Some(SectionId(QUEUE_SECTION.to_string())),
                subscription: SubscriptionName(PLAYER_SUBSCRIPTION.to_string()),
                ordering: LiveOrdering::Volatile,
            },
        ]
    }
}

impl manifold_provider::Browses for MusicProvider {
    fn children(
        &self,
        container: &Item,
        query: &str,
        modifiers: &[manifold_vocab::ModifierId],
    ) -> Option<SearchResult> {
        if container.provenance != PROVENANCE {
            return None;
        }
        let binding = container_binding(container)?;
        if !modifiers.is_empty() {
            return Some(SearchResult::default());
        }
        let result = match binding {
            LibraryContainer::Artists => match self.library(MusicLibraryRequest::Artists) {
                Ok(MusicLibraryResult::Names(names)) => {
                    items(names, |artist| LibraryContainer::Artist { artist })
                }
                Ok(_) => failed(),
                Err(reason) => unavailable(reason),
            },
            LibraryContainer::Artist { artist } => {
                match self.library(MusicLibraryRequest::Artist {
                    artist: artist.clone(),
                }) {
                    Ok(MusicLibraryResult::Tracks(tracks)) => artist_contents(tracks, query),
                    Ok(_) => failed(),
                    Err(reason) => unavailable(reason),
                }
            }
            LibraryContainer::Albums => match self.library(MusicLibraryRequest::Albums) {
                Ok(MusicLibraryResult::Tracks(tracks)) => albums(tracks),
                Ok(_) => failed(),
                Err(reason) => unavailable(reason),
            },
            LibraryContainer::Album { artist, album } => {
                match self.library(MusicLibraryRequest::Album { artist, album }) {
                    Ok(MusicLibraryResult::Tracks(tracks)) => track_items(tracks),
                    Ok(_) => failed(),
                    Err(reason) => unavailable(reason),
                }
            }
            LibraryContainer::Playlists => match self.library(MusicLibraryRequest::Playlists) {
                Ok(MusicLibraryResult::Names(names)) => {
                    items(names, |playlist| LibraryContainer::Playlist { playlist })
                }
                Ok(_) => failed(),
                Err(reason) => unavailable(reason),
            },
            LibraryContainer::Playlist { playlist } => {
                match self.library(MusicLibraryRequest::Playlist { playlist }) {
                    Ok(MusicLibraryResult::Tracks(tracks)) => track_items(tracks),
                    Ok(_) => failed(),
                    Err(reason) => unavailable(reason),
                }
            }
            LibraryContainer::Tracks => match self.library(MusicLibraryRequest::Tracks) {
                Ok(MusicLibraryResult::Tracks(tracks)) => track_items(tracks),
                Ok(_) => failed(),
                Err(reason) => unavailable(reason),
            },
        };
        Some(container_children(filter_result(result, query)))
    }
    fn commit(&self, item: &Item) -> Option<CommittedToken> {
        let _ = container_binding(item)?;
        Some(CommittedToken {
            key: CardKey::Item(item.identity.clone()),
            label: item.presentation_hints.primary.clone(),
            glyph: item.presentation_hints.glyph.clone(),
            kind: CommittedTokenKind::Container,
        })
    }
    fn standing_subject(&self, container: Option<&Item>) -> Option<Item> {
        container
            .is_none_or(|container| container.provenance == PROVENANCE)
            .then(item_for_player)
    }
}

impl Presents for MusicProvider {
    /// The player's panel is the player: what the music scope shows, live.
    fn item_panel(&self, item: &Item) -> Option<PanelSpec> {
        (item.provenance == PROVENANCE && item.kind == "Player")
            .then(|| self.context_panel(None))
            .flatten()
    }

    /// The player, while it has a song on: its title and artist as they change
    /// (bound to the player's own subscription, so a track that ends is seen to
    /// change under the line) and the transport an item of the player has. Gone
    /// when nothing is playing or paused, or the player is not there.
    fn standing(&self, source: &dyn SourceAccess) -> Vec<Item> {
        let Ok(response) = source.source(&SourceRequest {
            kind: manifold_vocab::RequestKind(NOW_PLAYING_REQUEST.to_string()),
            payload: Box::new(MusicNowPlayingRequest),
        }) else {
            return Vec::new();
        };
        match response.payload.downcast::<Option<MusicNowPlaying>>() {
            Ok(now) => (*now)
                .map(|now| item_for_now_playing(&now))
                .into_iter()
                .collect(),
            Err(_) => Vec::new(),
        }
    }

    fn details(&self, item: &Item, _source: &dyn SourceAccess) -> Vec<Detail> {
        if item.provenance != PROVENANCE || item.kind != "Track" {
            return Vec::new();
        }
        let text = |name: &str| match item.attributes.get(&AttributeName::new(name)) {
            Some(Attribute::Text(value)) => Some(value.clone()),
            _ => None,
        };
        let duration = match item.attributes.get(&AttributeName::new(DURATION_ATTRIBUTE)) {
            Some(Attribute::Integer { value, .. }) => {
                u64::try_from(*value).ok().map(format_duration)
            }
            _ => None,
        };
        [
            ("Artist", text(ARTIST_ATTRIBUTE)),
            ("Album", text(ALBUM_ATTRIBUTE)),
            ("Year", text(YEAR_ATTRIBUTE)),
            ("Length", duration),
        ]
        .into_iter()
        .filter_map(|(label, value)| {
            value.map(|value| Detail {
                label: label.to_string(),
                value,
            })
        })
        .collect()
    }
    fn picture(
        &self,
        item: &Item,
        source: &dyn SourceAccess,
    ) -> Result<Option<std::path::PathBuf>, Unavailable> {
        // Only a library song is named by its file; a queue entry is named by
        // the player's own id, which the library cannot look a picture up by.
        let Some(Attribute::Text(target)) = item
            .attributes
            .get(&AttributeName::new(MUSIC_LIBRARY_TARGET_ATTRIBUTE))
        else {
            return Ok(None);
        };
        let Some(MusicPlaybackTarget::Track { path: song }) = MusicPlaybackTarget::decode(target)
        else {
            return Ok(None);
        };
        if item.provenance != PROVENANCE {
            return Ok(None);
        }
        let response = source.source(&SourceRequest {
            kind: manifold_vocab::RequestKind(ARTWORK_REQUEST.to_string()),
            payload: Box::new(MusicArtworkRequest { song }),
        })?;
        response
            .payload
            .downcast::<MusicArtwork>()
            .map(|artwork| artwork.path)
            .map_err(|_| Unavailable::Failed)
    }
    fn picture_subscription(&self) -> Option<manifold_vocab::SubscriptionName> {
        Some(manifold_vocab::SubscriptionName(
            ARTWORK_SUBSCRIPTION.to_string(),
        ))
    }
    fn context_panel(&self, container: Option<&Item>) -> Option<PanelSpec> {
        // Core asks every Provider about a drilled container, so another
        // domain's container is declined here (§9.4, §5.5).
        if container.is_some_and(|container| container.provenance != PROVENANCE) {
            return None;
        }
        // The values the player fills, each with what shows before it does.
        let bound = |field: &str, fallback: &str| PanelValue {
            value: fallback.to_string(),
            binding: Some(PanelBinding {
                subscription: SubscriptionName(PLAYER_SUBSCRIPTION.to_string()),
                field: field.to_string(),
            }),
        };
        let field = |label: &str, name: &str, fallback: &str| PanelField {
            label: label.to_string(),
            value: bound(name, fallback),
            progress: None,
        };
        Some(PanelSpec {
            heading: bound("title", "Nothing playing"),
            visual: Some(PanelVisual {
                arrangement: None,
                glyph: "\u{f001}".to_string(),
                prominence: VisualProminence::Prominent,
                image: bound("artwork", ""),
                window: None,
            }),
            fields: vec![
                field("Artist", "artist", ""),
                field("Album", "album", ""),
                field("Details", "details", ""),
                PanelField {
                    progress: Some(bound("progress", "")),
                    ..field("Time", "time", "")
                },
            ],
        })
    }
}

fn library_roots() -> Vec<Item> {
    [
        LibraryContainer::Artists,
        LibraryContainer::Albums,
        LibraryContainer::Playlists,
        LibraryContainer::Tracks,
    ]
    .into_iter()
    .map(container_item)
    .collect()
}

fn items(names: Vec<String>, binding: impl Fn(String) -> LibraryContainer) -> SearchResult {
    SearchResult {
        items: names
            .into_iter()
            .map(|name| container_item(binding(name)))
            .collect(),
        reason: None,
    }
}

fn albums(tracks: Vec<MusicTrack>) -> SearchResult {
    SearchResult {
        items: album_items(tracks),
        reason: None,
    }
}

/// One card per album the tracks belong to, saying whose it is, when it is
/// from and how many songs it holds.
fn album_items(tracks: Vec<MusicTrack>) -> Vec<Item> {
    let mut albums = BTreeMap::<(Option<String>, String), (usize, Option<String>)>::new();
    for track in tracks {
        let Some(album) = track.album else { continue };
        let (songs, year) = albums.entry((track.artist, album)).or_default();
        *songs += 1;
        *year = year.take().or(track.year);
    }
    albums
        .into_iter()
        .map(|((artist, album), (songs, year))| {
            let mut item = container_item(LibraryContainer::Album {
                artist: artist.clone(),
                album,
            });
            let hints = &mut item.presentation_hints;
            hints.supporting = joined([artist, year]);
            let count = format!("{songs} track{}", if songs == 1 { "" } else { "s" });
            hints.trailing.insert(0, count);
            item
        })
        .collect()
}

/// An artist's albums, joined by their matching songs once something is typed.
fn artist_contents(tracks: Vec<MusicTrack>, query: &str) -> SearchResult {
    let mut items = album_items(tracks.clone());
    if !query.is_empty() {
        let query = query.to_lowercase();
        items.extend(
            tracks
                .into_iter()
                .filter(|track| track.title.to_lowercase().contains(&query))
                .map(|track| item_for_track(track, "library")),
        );
    }
    SearchResult {
        items,
        reason: None,
    }
}

fn track_items(tracks: Vec<MusicTrack>) -> SearchResult {
    SearchResult {
        items: tracks
            .into_iter()
            .map(|track| item_for_track(track, "library"))
            .collect(),
        reason: None,
    }
}

fn failed() -> SearchResult {
    unavailable(Unavailable::Failed)
}

/// Passes on why the source could not answer, rather than flattening every
/// cause to a failure (§11.5).
fn unavailable(reason: Unavailable) -> SearchResult {
    SearchResult {
        items: Vec::new(),
        reason: Some(reason),
    }
}

fn filter_result(mut result: SearchResult, query: &str) -> SearchResult {
    if query.is_empty() {
        return result;
    }
    result.items.retain(|item| matches_query(item, query));
    result
}

fn search_result(mut item: Item) -> Item {
    item.facets.insert(Facet(SEARCH_RESULT_FACET.to_string()));
    item
}

fn search_descendant(mut item: Item) -> Item {
    item.facets.insert(Facet(SEARCH_RESULT_FACET.to_string()));
    item.facets
        .insert(Facet(SEARCH_DESCENDANT_FACET.to_string()));
    item
}

fn container_children(mut result: SearchResult) -> SearchResult {
    for item in &mut result.items {
        item.facets.insert(Facet(CONTAINER_CHILD_FACET.to_string()));
    }
    result
}

fn matches_query(item: &Item, query: &str) -> bool {
    let query = query.to_lowercase();
    item.presentation_hints
        .primary
        .to_lowercase()
        .contains(&query)
        || item
            .presentation_hints
            .supporting
            .iter()
            .any(|value| value.to_lowercase().contains(&query))
}

fn container_item(binding: LibraryContainer) -> Item {
    let encoded = encode_binding(&binding);
    let (glyph, primary, supporting) = match &binding {
        LibraryContainer::Artists => ("\u{f2bd}", "Artists".to_string(), Vec::new()),
        LibraryContainer::Artist { artist } => ("\u{f2bd}", artist.clone(), Vec::new()),
        LibraryContainer::Albums => ("\u{f0025}", "Albums".to_string(), Vec::new()),
        LibraryContainer::Album { artist, album } => (
            "\u{f0025}",
            album.clone(),
            artist.clone().into_iter().collect(),
        ),
        LibraryContainer::Playlists => ("\u{f03a}", "Playlists".to_string(), Vec::new()),
        LibraryContainer::Playlist { playlist } => ("\u{f03a}", playlist.clone(), Vec::new()),
        LibraryContainer::Tracks => ("\u{f001}", "Tracks".to_string(), Vec::new()),
    };
    let playback_target = match &binding {
        LibraryContainer::Artist { artist } => Some(MusicPlaybackTarget::Artist {
            artist: artist.clone(),
        }),
        LibraryContainer::Album { artist, album } => Some(MusicPlaybackTarget::Album {
            artist: artist.clone(),
            album: album.clone(),
        }),
        _ => None,
    };
    let mut facets = BTreeSet::from([Facet(CONTAINER_FACET.to_string())]);
    let mut attributes = BTreeMap::from([(
        AttributeName::new(CONTAINER_ATTRIBUTE),
        Attribute::Text(encoded.clone()),
    )]);
    let kind = match &binding {
        LibraryContainer::Artist { .. } => Some("artist"),
        LibraryContainer::Album { .. } => Some("album"),
        LibraryContainer::Playlist { .. } => Some("playlist"),
        _ => None,
    };
    if let Some(kind) = kind {
        attributes.insert(
            AttributeName::new(KIND_ATTRIBUTE),
            Attribute::Text(kind.to_string()),
        );
    }
    if let Some(target) = playback_target {
        facets.insert(Facet(LIBRARY_PLAYABLE_FACET.to_string()));
        attributes.insert(
            AttributeName::new(MUSIC_LIBRARY_TARGET_ATTRIBUTE),
            Attribute::Text(target.encode()),
        );
    }
    Item {
        identity: ItemId::from_str(&format!("music-container:{encoded}")),
        // The existing container Adapter declares Open as the default for this
        // kind. The binding attribute carries music's finer container state.
        kind: "Directory".to_string(),
        facets,
        attributes,
        provenance: PROVENANCE.to_string(),
        presentation_hints: PresentationHints {
            found_in: None,
            gauges: Default::default(),
            glyph: glyph.to_string(),
            primary,
            supporting,
            bound_slots: Vec::new(),
            trailing: vec![CHEVRON.to_string()],
            visual: None,
        },
    }
}

fn encode_binding(binding: &LibraryContainer) -> String {
    match binding {
        LibraryContainer::Artists => "artists".to_string(),
        LibraryContainer::Artist { artist } => format!("artist|{}", encode_part(artist)),
        LibraryContainer::Albums => "albums".to_string(),
        LibraryContainer::Album { artist, album } => match artist {
            Some(artist) => format!("album|artist|{}{}", encode_part(artist), encode_part(album)),
            None => format!("album|none|{}", encode_part(album)),
        },
        LibraryContainer::Playlists => "playlists".to_string(),
        LibraryContainer::Playlist { playlist } => format!("playlist|{}", encode_part(playlist)),
        LibraryContainer::Tracks => "tracks".to_string(),
    }
}

fn encode_part(value: &str) -> String {
    format!("{}:{value}", value.len())
}

fn container_binding(item: &Item) -> Option<LibraryContainer> {
    if item.provenance != PROVENANCE {
        return None;
    }
    let Attribute::Text(encoded) = item
        .attributes
        .get(&AttributeName::new(CONTAINER_ATTRIBUTE))?
    else {
        return None;
    };
    match encoded.as_str() {
        "artists" => Some(LibraryContainer::Artists),
        "albums" => Some(LibraryContainer::Albums),
        "playlists" => Some(LibraryContainer::Playlists),
        "tracks" => Some(LibraryContainer::Tracks),
        _ => {
            let (kind, tail) = encoded.split_once('|')?;
            match kind {
                "artist" => Some(LibraryContainer::Artist {
                    artist: decode_part(tail)?.0,
                }),
                "playlist" => Some(LibraryContainer::Playlist {
                    playlist: decode_part(tail)?.0,
                }),
                "album" => {
                    let (artist, tail) = tail.split_once('|')?;
                    let (artist, album, rest) = match artist {
                        "artist" => {
                            let (artist, tail) = decode_part(tail)?;
                            let (album, rest) = decode_part(tail)?;
                            (Some(artist), album, rest)
                        }
                        "none" => {
                            let (album, rest) = decode_part(tail)?;
                            (None, album, rest)
                        }
                        _ => return None,
                    };
                    rest.is_empty()
                        .then_some(LibraryContainer::Album { artist, album })
                }
                _ => None,
            }
        }
    }
}

fn decode_part(value: &str) -> Option<(String, &str)> {
    let (length, tail) = value.split_once(':')?;
    let length = length.parse::<usize>().ok()?;
    let part = tail.get(..length)?;
    Some((part.to_string(), &tail[length..]))
}

/// What a song of this Provider's says of its artist and album, read back from
/// the attributes it was emitted with. `None` for anything else.
struct RecordedTrack {
    artist: Option<String>,
    album: Option<String>,
}

fn recorded_track(item: &Item) -> Option<RecordedTrack> {
    if item.provenance != PROVENANCE || item.kind != "Track" {
        return None;
    }
    let text = |name: &str| match item.attributes.get(&AttributeName::new(name)) {
        Some(Attribute::Text(value)) => Some(value.clone()),
        _ => None,
    };
    Some(RecordedTrack {
        artist: text(ARTIST_ATTRIBUTE),
        album: text(ALBUM_ATTRIBUTE),
    })
}

fn item_for_track(track: MusicTrack, source: &str) -> Item {
    let primary = track.title.clone();
    let mut attributes = BTreeMap::from([(
        AttributeName::new(KIND_ATTRIBUTE),
        Attribute::Text("track".to_string()),
    )]);
    for (name, value) in [
        (ARTIST_ATTRIBUTE, &track.artist),
        (ALBUM_ATTRIBUTE, &track.album),
        (YEAR_ATTRIBUTE, &track.year),
    ] {
        if let Some(value) = value {
            attributes.insert(AttributeName::new(name), Attribute::Text(value.clone()));
        }
    }
    if let Some(seconds) = track.duration_seconds {
        attributes.insert(
            AttributeName::new(DURATION_ATTRIBUTE),
            Attribute::Integer {
                value: seconds as i64,
                unit: Unit::new("seconds"),
            },
        );
    }
    let supporting = joined([track.artist, track.album]);
    let trailing = track
        .duration_seconds
        .map(|seconds| format!("\u{f017} {}", format_duration(seconds)))
        .into_iter()
        .collect();
    let library_track = source != "queue";
    let mut facets = BTreeSet::from([Facet(QUEUE_ENTRY_FACET.to_string())]);
    if let Some(file) = track.file {
        attributes.insert(AttributeName::new(FILE_ATTRIBUTE), Attribute::Path(file));
    }
    if library_track {
        facets.insert(Facet(LIBRARY_PLAYABLE_FACET.to_string()));
        attributes.insert(
            AttributeName::new(MUSIC_LIBRARY_TARGET_ATTRIBUTE),
            Attribute::Text(
                MusicPlaybackTarget::Track {
                    path: track.id.clone(),
                }
                .encode(),
            ),
        );
    }
    Item {
        identity: ItemId::from_str(&format!("mpd-{source}:{}", track.id)),
        kind: "Track".to_string(),
        facets,
        attributes,
        provenance: PROVENANCE.to_string(),
        presentation_hints: PresentationHints {
            found_in: None,
            gauges: Default::default(),
            glyph: "\u{f001}".to_string(),
            primary,
            supporting,
            bound_slots: Vec::new(),
            trailing,
            visual: None,
        },
    }
}

/// Whichever parts are known, as one supporting line.
fn joined<const N: usize>(parts: [Option<String>; N]) -> Vec<String> {
    let line = parts.into_iter().flatten().collect::<Vec<_>>().join(" · ");
    (!line.is_empty()).then_some(line).into_iter().collect()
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
            found_in: None,
            gauges: Default::default(),
            glyph: "\u{f001}".to_string(),
            primary: "MPD".to_string(),
            supporting: Vec::new(),
            bound_slots: Vec::new(),
            trailing: Vec::new(),
            visual: None,
        },
    }
}

/// The player as a line that says what it is on. The title and artist are
/// bound, so they follow the player; what is shown at first is what was read.
fn item_for_now_playing(now: &MusicNowPlaying) -> Item {
    let mut item = item_for_player();
    item.presentation_hints.glyph = if now.playing { "\u{f001}" } else { "\u{f04c}" }.to_string();
    item.presentation_hints.primary = now.title.clone();
    item.presentation_hints.supporting = vec![now.artist.clone()];
    item.presentation_hints.bound_slots = vec![
        manifold_vocab::BoundSlot {
            slot: manifold_vocab::CardSlot::Primary,
            subscription: SubscriptionName(PLAYER_SUBSCRIPTION.to_string()),
            field: "title".to_string(),
        },
        manifold_vocab::BoundSlot {
            slot: manifold_vocab::CardSlot::Supporting(0),
            subscription: SubscriptionName(PLAYER_SUBSCRIPTION.to_string()),
            field: "artist".to_string(),
        },
    ];
    item
}

fn format_duration(seconds: u64) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use manifold_provider::{Arranges, Browses, Completes, Ranks};

    struct LibrarySource;

    struct AbsentSource;

    impl SourceAccess for AbsentSource {
        fn source(&self, _: &SourceRequest) -> Result<manifold_vocab::SourceResponse, Unavailable> {
            Err(Unavailable::NotRunning)
        }
    }

    #[test]
    fn a_library_search_reports_why_the_source_could_not_answer() {
        let provider = MusicProvider::new();
        provider.initialize(Arc::new(AbsentSource));
        let result = provider.search("a", &[], &AbsentSource);
        assert_eq!(result.reason, Some(Unavailable::NotRunning));
    }

    #[test]
    fn another_domains_modifier_is_answered_with_nothing_and_no_failure() {
        // Uninitialized, so asking the library would report a failure.
        let result = MusicProvider::new().search(
            "",
            &[ModifierId::from_str("files:type:lua")],
            &LibrarySource,
        );
        assert!(result.items.is_empty());
        assert_eq!(result.reason, None);
    }

    struct TransitiveSearchSource;

    impl SourceAccess for LibrarySource {
        fn source(
            &self,
            request: &SourceRequest,
        ) -> Result<manifold_vocab::SourceResponse, Unavailable> {
            if request
                .payload
                .downcast_ref::<MusicQueueRequest>()
                .is_some()
            {
                return Ok(manifold_vocab::SourceResponse {
                    payload: Box::new(MusicQueue { tracks: Vec::new() }),
                });
            }
            let Some(request) = request.payload.downcast_ref::<MusicLibraryRequest>() else {
                return Err(Unavailable::Failed);
            };
            let track = || MusicTrack {
                id: "library/sunset.flac".to_string(),
                title: "Sunset".to_string(),
                artist: Some("Aurora".to_string()),
                album: Some("Dawn".to_string()),
                year: None,
                duration_seconds: Some(180),
                file: None,
            };
            let result = match request {
                MusicLibraryRequest::Search { .. } => MusicLibraryResult::Search {
                    artists: vec!["Aurora".to_string()],
                    albums: vec![track()],
                    playlists: vec!["Favourites".to_string()],
                    tracks: vec![track()],
                    artist_descendants: vec![track()],
                    album_descendants: vec![track()],
                },
                MusicLibraryRequest::Artists => {
                    MusicLibraryResult::Names(vec!["Aurora".to_string()])
                }
                MusicLibraryRequest::Playlists => {
                    MusicLibraryResult::Names(vec!["Favourites".to_string()])
                }
                MusicLibraryRequest::Albums
                | MusicLibraryRequest::Tracks
                | MusicLibraryRequest::Artist { .. }
                | MusicLibraryRequest::Album { .. }
                | MusicLibraryRequest::Playlist { .. } => MusicLibraryResult::Tracks(vec![track()]),
            };
            Ok(manifold_vocab::SourceResponse {
                payload: Box::new(result),
            })
        }
    }

    impl SourceAccess for TransitiveSearchSource {
        fn source(
            &self,
            request: &SourceRequest,
        ) -> Result<manifold_vocab::SourceResponse, Unavailable> {
            let Some(MusicLibraryRequest::Search { query }) =
                request.payload.downcast_ref::<MusicLibraryRequest>()
            else {
                return Err(Unavailable::Failed);
            };
            let track = |id: &str, album: &str, title: &str| MusicTrack {
                id: id.to_string(),
                title: title.to_string(),
                artist: Some("Maphra".to_string()),
                album: Some(album.to_string()),
                year: None,
                duration_seconds: None,
                file: None,
            };
            let result = match query.as_str() {
                "maphra" => MusicLibraryResult::Search {
                    artists: vec!["Maphra".to_string()],
                    albums: Vec::new(),
                    playlists: Vec::new(),
                    tracks: vec![track("direct", "Direct", "Maphra song")],
                    artist_descendants: vec![track("descendant", "Tide", "Other song")],
                    album_descendants: Vec::new(),
                },
                "tide" => MusicLibraryResult::Search {
                    artists: Vec::new(),
                    albums: vec![track("album-match", "Tide", "Other song")],
                    playlists: Vec::new(),
                    tracks: Vec::new(),
                    artist_descendants: Vec::new(),
                    album_descendants: vec![
                        track("album-track-one", "Tide", "First song"),
                        track("album-track-two", "Tide", "Second song"),
                    ],
                },
                _ => return Err(Unavailable::Failed),
            };
            Ok(manifold_vocab::SourceResponse {
                payload: Box::new(result),
            })
        }
    }

    fn item_named<'a>(items: &'a [Item], name: &str) -> &'a Item {
        items
            .iter()
            .find(|item| item.presentation_hints.primary == name)
            .unwrap_or_else(|| panic!("no item named {name}"))
    }

    fn provider() -> MusicProvider {
        let provider = MusicProvider::new();
        provider.initialize(Arc::new(LibrarySource));
        provider
    }

    #[test]
    fn artist_album_tracks_drill_in_keeps_each_container_level_distinct() {
        let provider = provider();
        let root = provider.search("", &[], &LibrarySource);
        let artists = item_named(&root.items, "Artists");
        let artists_listing = provider.children(artists, "", &[]).unwrap();
        let artist = item_named(&artists_listing.items, "Aurora");
        let albums_listing = provider.children(artist, "", &[]).unwrap();
        let album = item_named(&albums_listing.items, "Dawn");
        let tracks = provider.children(album, "", &[]).unwrap();

        assert_eq!(tracks.items[0].presentation_hints.primary, "Sunset");
        assert_ne!(container_binding(artists), container_binding(artist));
        assert_eq!(
            container_binding(artist),
            Some(LibraryContainer::Artist {
                artist: "Aurora".to_string()
            })
        );
    }

    #[test]
    fn all_library_roots_and_playlist_drill_in_return_their_expected_items() {
        let provider = provider();
        let root = provider.search("", &[], &LibrarySource);
        let albums = provider
            .children(item_named(&root.items, "Albums"), "", &[])
            .unwrap();
        let playlists = provider
            .children(item_named(&root.items, "Playlists"), "", &[])
            .unwrap();
        let playlist_tracks = provider
            .children(item_named(&playlists.items, "Favourites"), "", &[])
            .unwrap();
        let all_tracks = provider
            .children(item_named(&root.items, "Tracks"), "", &[])
            .unwrap();

        assert_eq!(albums.items[0].presentation_hints.primary, "Dawn");
        assert_eq!(playlist_tracks.items[0].kind, "Track");
        assert_eq!(
            all_tracks.items[0].facets,
            BTreeSet::from([
                Facet(CONTAINER_CHILD_FACET.to_string()),
                Facet(LIBRARY_PLAYABLE_FACET.to_string()),
                Facet(QUEUE_ENTRY_FACET.to_string()),
            ])
        );
    }

    #[test]
    fn returning_to_an_artist_binding_relists_its_albums_not_root_artists() {
        let provider = provider();
        let root = provider.search("", &[], &LibrarySource);
        let artists = item_named(&root.items, "Artists");
        let artists_listing = provider.children(artists, "", &[]).unwrap();
        let artist = item_named(&artists_listing.items, "Aurora");
        let albums_listing = provider.children(artist, "", &[]).unwrap();
        let album = item_named(&albums_listing.items, "Dawn");
        let _tracks = provider.children(album, "", &[]).unwrap();

        // Back gives Core the destination Layer's binding (§9.1); reusing the
        // artist binding therefore reproduces that Layer's album listing.
        let returned = provider.children(artist, "", &[]).unwrap();
        assert_eq!(returned.items[0].presentation_hints.primary, "Dawn");
    }

    #[test]
    fn player_carries_transport_facets_while_tracks_and_containers_do_not() {
        let registrations = MusicProvider::new().registrations();
        assert!(
            registrations
                .facets
                .contains(&(Facet(CONTAINER_FACET.to_string()), FacetContract::None))
        );

        let queue_entry = item_for_track(
            MusicTrack {
                id: "12".to_string(),
                title: "Track".to_string(),
                artist: None,
                album: None,
                year: None,
                duration_seconds: None,
                file: None,
            },
            "queue",
        );
        assert_eq!(
            queue_entry.facets,
            BTreeSet::from([Facet(QUEUE_ENTRY_FACET.to_string())])
        );
        assert_eq!(container_item(LibraryContainer::Artists).kind, "Directory");
        assert_eq!(
            MusicProvider::new()
                .sections()
                .into_iter()
                .map(|section| section.heading)
                .collect::<Vec<_>>(),
            ["Queue", "Library"]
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
    fn a_query_inside_a_container_filters_that_containers_existing_children() {
        let provider = provider();
        let root = provider.search("", &[], &LibrarySource);
        let tracks = item_named(&root.items, "Tracks");

        let narrowed = provider.children(tracks, "sun", &[]).unwrap();

        assert_eq!(narrowed.items.len(), 1);
        assert_eq!(narrowed.items[0].presentation_hints.primary, "Sunset");
    }

    #[test]
    fn drilled_in_children_are_not_assigned_a_root_section() {
        let provider = provider();
        let root = provider.search("", &[], &LibrarySource);
        let artists = item_named(&root.items, "Artists");
        let artists_listing = provider.children(artists, "", &[]).unwrap();
        let artist = item_named(&artists_listing.items, "Aurora");
        let albums_listing = provider.children(artist, "", &[]).unwrap();

        assert!(
            albums_listing
                .items
                .iter()
                .all(|item| provider.section_for(item).is_none())
        );
    }

    #[test]
    fn artist_match_surfaces_its_albums_and_tracks_after_direct_matches() {
        let provider = MusicProvider::new();
        provider.initialize(Arc::new(TransitiveSearchSource));

        let result = provider.search("maphra", &[], &TransitiveSearchSource);

        assert_eq!(
            result
                .items
                .iter()
                .map(|item| item.presentation_hints.primary.as_str())
                .collect::<Vec<_>>(),
            ["Maphra", "Maphra song", "Tide", "Other song"]
        );
        assert!(
            provider.weight(&result.items[1], "maphra", Default::default())
                > provider.weight(&result.items[3], "maphra", Default::default())
        );
    }

    #[test]
    fn album_match_surfaces_its_tracks() {
        let provider = MusicProvider::new();
        provider.initialize(Arc::new(TransitiveSearchSource));

        let result = provider.search("tide", &[], &TransitiveSearchSource);

        assert_eq!(
            result
                .items
                .iter()
                .map(|item| item.presentation_hints.primary.as_str())
                .collect::<Vec<_>>(),
            ["Tide", "First song", "Second song"]
        );
    }

    #[test]
    fn kind_modifiers_filter_the_mixed_root_search_and_compose() {
        let provider = provider();
        // As Core hands them over: every kind is declared, so what is asked
        // arrives composed as conditions.
        let names = |kinds: &[&str]| {
            let (conditions, _) = Conditions::compose(
                kinds.iter().map(|kind| manifold_vocab::Predicate::Is {
                    attribute: AttributeName::new(KIND_ATTRIBUTE),
                    word: (*kind).to_string(),
                }),
                None,
            );
            let mut names = provider
                .search_under("aurora", &[], &conditions, &LibrarySource, usize::MAX)
                .items
                .into_iter()
                .map(|item| item.presentation_hints.primary)
                .collect::<Vec<_>>();
            names.sort();
            names
        };

        assert_eq!(names(&["artist"]), ["Aurora"]);
        assert_eq!(names(&["album"]), ["Dawn"]);
        assert_eq!(names(&["track"]), ["Sunset"]);
        assert_eq!(names(&["playlist"]), ["Favourites"]);
        // A thing is one kind, so two named kinds can only mean either.
        assert_eq!(names(&["album", "track"]), ["Dawn", "Sunset"]);
    }

    #[test]
    fn album_modifier_retains_albums_reached_through_an_artist_match() {
        let provider = MusicProvider::new();
        provider.initialize(Arc::new(TransitiveSearchSource));

        let (conditions, _) = Conditions::compose(
            [manifold_vocab::Predicate::Is {
                attribute: AttributeName::new(KIND_ATTRIBUTE),
                word: "album".to_string(),
            }],
            None,
        );
        let result = provider.search_under(
            "maphra",
            &[],
            &conditions,
            &TransitiveSearchSource,
            usize::MAX,
        );

        assert_eq!(
            result
                .items
                .iter()
                .map(|item| item.presentation_hints.primary.as_str())
                .collect::<Vec<_>>(),
            ["Tide"]
        );
    }

    #[test]
    fn kind_modifiers_are_offered_from_the_existing_modifier_candidates() {
        let mut labels = MusicProvider::new()
            .modifier_candidates("")
            .into_iter()
            .map(|candidate| match candidate {
                manifold_provider::SigilCandidate::Modifier(modifier) => modifier.label,
                manifold_provider::SigilCandidate::Control(_) => {
                    unreachable!("music offers no controls")
                }
                manifold_provider::SigilCandidate::Scope(_) => {
                    unreachable!("music offers no scopes")
                }
            })
            .collect::<Vec<_>>();
        labels.sort();

        assert_eq!(labels, ["#album", "#artist", "#playlist", "#track"]);
    }

    #[test]
    fn library_kinds_have_distinct_glyphs() {
        let glyphs = [
            container_item(LibraryContainer::Artist {
                artist: "Maphra".to_string(),
            })
            .presentation_hints
            .glyph,
            container_item(LibraryContainer::Album {
                artist: Some("Maphra".to_string()),
                album: "Tide".to_string(),
            })
            .presentation_hints
            .glyph,
            container_item(LibraryContainer::Playlist {
                playlist: "Favourites".to_string(),
            })
            .presentation_hints
            .glyph,
            item_for_track(
                MusicTrack {
                    id: "track".to_string(),
                    title: "Song".to_string(),
                    artist: None,
                    album: None,
                    year: None,
                    duration_seconds: None,
                    file: None,
                },
                "library",
            )
            .presentation_hints
            .glyph,
        ];

        assert_eq!(glyphs.iter().collect::<BTreeSet<_>>().len(), glyphs.len());
    }

    #[test]
    fn another_domains_container_gets_no_now_playing_panel() {
        let provider = MusicProvider::new();
        let mine = container_item(LibraryContainer::Artists);
        let mut theirs = mine.clone();
        theirs.provenance = "files".to_string();

        assert!(provider.context_panel(None).is_some());
        assert!(provider.context_panel(Some(&mine)).is_some());
        assert!(provider.context_panel(Some(&theirs)).is_none());
    }

    #[test]
    fn an_artist_lists_albums_and_a_query_reaches_their_songs() {
        let track = |title: &str, album: &str| MusicTrack {
            id: title.to_string(),
            title: title.to_string(),
            artist: Some("Aurora".to_string()),
            album: Some(album.to_string()),
            year: Some("2019".to_string()),
            duration_seconds: None,
            file: None,
        };
        let tracks = vec![track("Sunset", "Dawn"), track("Noon", "Dawn")];
        let primaries = |result: SearchResult| {
            result
                .items
                .into_iter()
                .map(|item| item.presentation_hints.primary)
                .collect::<Vec<_>>()
        };

        assert_eq!(primaries(artist_contents(tracks.clone(), "")), ["Dawn"]);
        assert_eq!(
            primaries(filter_result(artist_contents(tracks.clone(), "sun"), "sun")),
            ["Sunset"]
        );
        let album = &album_items(tracks)[0].presentation_hints;
        assert_eq!(album.supporting, ["Aurora · 2019"]);
        assert_eq!(album.trailing[0], "2 tracks");
    }

    #[test]
    fn a_track_states_its_artist_album_year_and_length() {
        let item = item_for_track(
            MusicTrack {
                id: "t".into(),
                title: "Song".into(),
                artist: Some("Artist".into()),
                album: Some("Album".into()),
                year: Some("2019".into()),
                duration_seconds: Some(245),
                file: None,
            },
            "library",
        );
        let said: Vec<_> = MusicProvider::new()
            .details(&item, &manifold_provider::NoSource)
            .into_iter()
            .map(|detail| (detail.label, detail.value))
            .collect();
        assert_eq!(
            said,
            [
                ("Artist".to_string(), "Artist".to_string()),
                ("Album".to_string(), "Album".to_string()),
                ("Year".to_string(), "2019".to_string()),
                ("Length".to_string(), "4:05".to_string()),
            ]
        );
    }

    struct Now(Option<MusicNowPlaying>);

    impl SourceAccess for Now {
        fn source(&self, _: &SourceRequest) -> Result<manifold_vocab::SourceResponse, Unavailable> {
            Ok(manifold_vocab::SourceResponse {
                payload: Box::new(self.0.clone()),
            })
        }
    }

    #[test]
    fn a_song_that_is_on_stands_as_the_player_with_its_title_following_the_player() {
        let on = Now(Some(MusicNowPlaying {
            title: "Song".to_string(),
            artist: "Band".to_string(),
            playing: true,
        }));
        let standing = MusicProvider::new().standing(&on);
        assert_eq!(standing.len(), 1);
        let hints = &standing[0].presentation_hints;
        assert_eq!(hints.primary, "Song");
        assert_eq!(hints.supporting, ["Band"]);
        assert_eq!(
            hints.bound_slots.len(),
            2,
            "title and artist follow the player"
        );
        // It is the player: what the transport adapters match.
        assert_eq!(standing[0].facets, item_for_player().facets);
        assert!(MusicProvider::new().standing(&Now(None)).is_empty());
    }

    /// §17: matched by what music is, never by having a path. A track whose
    /// file is known here says where it is, for sighting it as that file, and
    /// still does not claim the `path` facet.
    #[test]
    fn no_music_item_claims_a_path() {
        let track = |file| MusicTrack {
            id: "album/song.flac".to_string(),
            title: "Song".to_string(),
            artist: Some("Aria".to_string()),
            album: Some("Dawn".to_string()),
            year: None,
            duration_seconds: Some(180),
            file,
        };
        let path = manifold_vocab::Facet("path".to_string());
        for item in [
            item_for_track(track(None), "library"),
            item_for_track(track(Some("/music/song.flac".into())), "queue"),
            item_for_player(),
        ] {
            assert!(!item.facets.contains(&path), "{}", item.kind);
        }
        assert!(
            item_for_track(track(None), "library")
                .attributes
                .values()
                .all(|value| !matches!(value, manifold_vocab::Attribute::Path(_)))
        );
    }
}
