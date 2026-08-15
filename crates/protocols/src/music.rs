/// Requests the current MPD queue in domain terms. Core routes this opaque
/// request to the Integrator; the Provider never names MPD (§4.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MusicQueueRequest;

/// The current queue, as supplied by the music Integrator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MusicQueue {
    pub tracks: Vec<MusicTrack>,
}

/// One queue entry. `id` is MPD's queue identity, not a library path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MusicTrack {
    pub id: String,
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub duration_seconds: Option<u64>,
}
