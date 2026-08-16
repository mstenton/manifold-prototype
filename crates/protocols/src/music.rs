/// Requests the current MPD queue in domain terms. Core routes this opaque
/// request to the Integrator; the Provider never names MPD (§4.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MusicQueueRequest;

/// A library read requested by the music Provider. The Provider names domain
/// data while the Integrator translates it to its concrete protocol (§4.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MusicLibraryRequest {
    Search {
        query: String,
    },
    Artists,
    Albums,
    Playlists,
    Tracks,
    Artist {
        artist: String,
    },
    Album {
        artist: Option<String>,
        album: String,
    },
    Playlist {
        playlist: String,
    },
}

/// The answer to a music library read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MusicLibraryResult {
    Search {
        artists: Vec<String>,
        albums: Vec<MusicTrack>,
        tracks: Vec<MusicTrack>,
        artist_descendants: Vec<MusicTrack>,
        album_descendants: Vec<MusicTrack>,
    },
    Names(Vec<String>),
    Tracks(Vec<MusicTrack>),
}

/// The current queue, as supplied by the music Integrator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MusicQueue {
    pub tracks: Vec<MusicTrack>,
}

/// One music track. `id` is the source identity: MPD's queue id for a queue
/// entry, or its file name for a library track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MusicTrack {
    pub id: String,
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub duration_seconds: Option<u64>,
}
