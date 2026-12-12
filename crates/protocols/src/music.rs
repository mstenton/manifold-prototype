/// The registered Item attribute that carries a library target from Provider
/// through Adapter to Integrator without either role naming the other (§4.2).
pub const MUSIC_LIBRARY_TARGET_ATTRIBUTE: &str = "music-library-target";

/// Requests the current MPD queue in domain terms. Core routes this opaque
/// request to the Integrator; the Provider never names MPD (§4.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MusicQueueRequest;

/// Asks what is playing right now, if anything is. Answered with
/// `Option<MusicNowPlaying>`: nothing playing is an answer, not a failure
/// (§11.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MusicNowPlayingRequest;

/// What the player is on, playing or paused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MusicNowPlaying {
    pub title: String,
    pub artist: String,
    pub playing: bool,
}

/// Asks for the picture belonging to one library song, as a file a Frontend
/// can read. `song` is the library's own name for it (`MusicTrack::id`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MusicArtworkRequest {
    pub song: String,
}

/// The answer to an artwork request: `None` is a song with no picture, which
/// is an answer and not a failure (§11.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MusicArtwork {
    pub path: Option<std::path::PathBuf>,
}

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
        playlists: Vec<String>,
        tracks: Vec<MusicTrack>,
        artist_descendants: Vec<MusicTrack>,
        album_descendants: Vec<MusicTrack>,
    },
    Names(Vec<String>),
    Tracks(Vec<MusicTrack>),
}

/// What will play after the current song, in order, as far as the player can
/// say. With nothing current, the queue from its start.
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
    pub year: Option<String>,
    pub duration_seconds: Option<u64>,
    /// Where the song is on this machine, when that is knowable.
    pub file: Option<std::path::PathBuf>,
}

/// One library shape a playback request can address. It deliberately mirrors
/// library concepts rather than a concrete player's command vocabulary (§4.2).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum MusicPlaybackTarget {
    Track {
        path: String,
    },
    Album {
        artist: Option<String>,
        album: String,
    },
    Artist {
        artist: String,
    },
}

impl MusicPlaybackTarget {
    pub fn encode(&self) -> String {
        match self {
            Self::Track { path } => format!("track|{}", encode_part(path)),
            Self::Album { artist, album } => format!(
                "album|{}|{}",
                artist
                    .as_ref()
                    .map_or_else(|| "none".to_string(), |artist| encode_part(artist)),
                encode_part(album)
            ),
            Self::Artist { artist } => format!("artist|{}", encode_part(artist)),
        }
    }

    pub fn decode(value: &str) -> Option<Self> {
        let (kind, tail) = value.split_once('|')?;
        match kind {
            "track" => Some(Self::Track {
                path: decode_part(tail)?.0,
            }),
            "artist" => Some(Self::Artist {
                artist: decode_part(tail)?.0,
            }),
            "album" => {
                let (artist, album) = tail.split_once('|')?;
                let artist = if artist == "none" {
                    None
                } else {
                    Some(decode_part(artist)?.0)
                };
                Some(Self::Album {
                    artist,
                    album: decode_part(album)?.0,
                })
            }
            _ => None,
        }
    }
}

fn encode_part(value: &str) -> String {
    format!("{}:{value}", value.len())
}

fn decode_part(value: &str) -> Option<(String, &str)> {
    let (length, tail) = value.split_once(':')?;
    let length = length.parse::<usize>().ok()?;
    let part = tail.get(..length)?;
    Some((part.to_string(), &tail[length..]))
}

/// How a library target changes playback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MusicPlaybackOperation {
    Play,
    Queue,
    PlayNext,
}

/// A single library playback operation. A multi-item Subject stays one request:
/// replacing or extending a queue is one ordered operation, not unrelated work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MusicPlaybackRequest {
    pub operation: MusicPlaybackOperation,
    pub targets: Vec<MusicPlaybackTarget>,
}
