//! MPD protocol ownership (§5.1). The command socket serves Provider reads;
//! the separate socket remains in `idle`, because MPD cannot accept a command
//! while an `idle` request is outstanding.

use std::{
    collections::{BTreeMap, BTreeSet},
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, BufRead, BufReader, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex,
        mpsc::{self, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use manifold_integrator::Integrator;
use manifold_protocols::{
    MusicArtwork, MusicArtworkRequest, MusicLibraryRequest, MusicLibraryResult, MusicNowPlaying,
    MusicNowPlayingRequest, MusicPlaybackOperation, MusicPlaybackRequest, MusicPlaybackTarget,
    MusicQueue, MusicQueueRequest, MusicTrack, PlaybackAvailabilityRequest, PlaybackStateRequest,
    PlaybackTransport, PlaybackTransportRequest,
};
use manifold_vocab::{
    BindValue, IntegratorEvent, InvocationRequest, Lease, LeaseElement, Outcome, RequestKind,
    SourceRequest, SourceResponse, SubscriptionName, Unavailable,
};

const QUEUE_REQUEST: &str = "music-queue";
const NOW_PLAYING_REQUEST: &str = "music-now-playing";
const LIBRARY_REQUEST: &str = "music-library";
const ARTWORK_REQUEST: &str = "music-artwork";
const PLAYBACK_AVAILABILITY_REQUEST: &str = "playback-available";
const PLAYBACK_STATE_REQUEST: &str = "playback-state";
const PLAYBACK_TRANSPORT_REQUEST: &str = "playback-transport";
const LIBRARY_PLAYBACK_REQUEST: &str = "music-library-playback";
const PLAYLIST_SUBSCRIPTION: &str = "music.mpd.playlist";
const PLAYER_SUBSCRIPTION: &str = "music.mpd.player";
/// Artwork a Provider asked for and did not get in time has landed.
const ARTWORK_SUBSCRIPTION: &str = "music.mpd.artwork";
/// Anything larger is not worth showing as a thumbnail.
const MAX_PICTURE_BYTES: usize = 20_000_000;
const CONNECT_DEADLINE: Duration = Duration::from_millis(200);
const IO_DEADLINE: Duration = Duration::from_millis(200);
const SOURCE_SNAPSHOT_FRESHNESS: Duration = Duration::from_millis(100);
/// How long a Provider read waits for the worker (§1.2, §6.2). A local server
/// answers a library search in about a millisecond; one that does not answer
/// inside this is reported as timed out.
const SOURCE_WAIT: Duration = Duration::from_millis(20);

#[derive(Clone)]
enum SourceSnapshot {
    Artwork(MusicArtwork),
    Queue(MusicQueue),
    Library(MusicLibraryResult),
}

struct CachedSourceSnapshot {
    snapshot: SourceSnapshot,
    sampled_at: Instant,
}

impl SourceSnapshot {
    fn response(&self) -> SourceResponse {
        let payload: Box<dyn std::any::Any + Send + Sync> = match self {
            Self::Artwork(artwork) => Box::new(artwork.clone()),
            Self::Queue(queue) => Box::new(queue.clone()),
            Self::Library(library) => Box::new(library.clone()),
        };
        SourceResponse { payload }
    }
}

#[derive(Default)]
struct SourceCache {
    snapshots: BTreeMap<String, CachedSourceSnapshot>,
    pending: BTreeSet<String>,
    failures: BTreeMap<String, Unavailable>,
}

/// The condition variable is signalled whenever the worker finishes a job, so
/// a waiting read wakes as soon as its answer lands rather than after the
/// whole deadline.
type SharedSourceCache = Arc<(Mutex<SourceCache>, Condvar)>;

enum SourceJob {
    Artwork {
        key: String,
        song: String,
    },
    Queue {
        key: String,
    },
    Library {
        key: String,
        request: MusicLibraryRequest,
    },
}

pub struct MpdIntegrator {
    address: String,
    /// The library's directory, when the server is on this machine.
    music_directory: Option<PathBuf>,
    command: Arc<Mutex<Option<BufReader<TcpStream>>>>,
    sources: SharedSourceCache,
    source_jobs: Sender<SourceJob>,
    leases: Arc<Mutex<BTreeSet<Lease>>>,
    sender: Arc<Mutex<Option<Sender<IntegratorEvent>>>>,
    idle_started: Mutex<bool>,
    playback_status: Mutex<Option<(PlaybackStatus, Instant)>>,
}

impl MpdIntegrator {
    pub fn new() -> Self {
        let host = std::env::var("MPD_HOST").unwrap_or_else(|_| "127.0.0.1".to_string());
        let port = std::env::var("MPD_PORT").unwrap_or_else(|_| "6600".to_string());
        let mut integrator = Self::at(format!("{host}:{port}"));
        // A remote server's paths mean nothing here.
        if ["127.0.0.1", "localhost", "::1"].contains(&host.as_str()) {
            integrator.music_directory = music_directory();
        }
        integrator
    }

    fn at(address: String) -> Self {
        let sources = SharedSourceCache::default();
        let (source_jobs, source_receiver) = mpsc::channel();
        let leases = Arc::new(Mutex::new(BTreeSet::new()));
        let sender = Arc::new(Mutex::new(None));
        start_source_worker(
            address.clone(),
            source_receiver,
            Arc::clone(&sources),
            Arc::clone(&leases),
            Arc::clone(&sender),
        );
        Self {
            address,
            music_directory: None,
            command: Arc::new(Mutex::new(None)),
            sources,
            source_jobs,
            leases,
            sender,
            idle_started: Mutex::new(false),
            playback_status: Mutex::new(None),
        }
    }

    fn command<T>(
        &self,
        operation: impl FnOnce(&mut BufReader<TcpStream>) -> Result<T, Unavailable>,
    ) -> Result<T, Unavailable> {
        let mut command = self.command.lock().unwrap();
        if command.is_none() {
            *command = Some(connect(&self.address)?);
        }
        let result = operation(command.as_mut().expect("command connection was installed"));
        if result.is_err() {
            *command = None;
        }
        result
    }

    /// Answers from a fresh snapshot, or asks the worker and waits up to
    /// `SOURCE_WAIT`. The socket stays on the worker, so a stalled server
    /// costs the deadline and no more. Past it, an older snapshot is better
    /// than none.
    /// Turns each song's path within the library into one on this machine.
    /// The server will only say where its library is to a local socket, so
    /// that comes from its configuration.
    fn locate(&self, response: SourceResponse) -> SourceResponse {
        let place = |tracks: &mut Vec<MusicTrack>| {
            for track in tracks {
                track.file = track
                    .file
                    .take()
                    .filter(|file| !file.to_string_lossy().contains("://"))
                    .and_then(|file| Some(self.music_directory.as_ref()?.join(file)));
            }
        };
        let payload = match response.payload.downcast::<MusicQueue>() {
            Ok(mut queue) => {
                place(&mut queue.tracks);
                return SourceResponse { payload: queue };
            }
            Err(payload) => payload,
        };
        match payload.downcast::<MusicLibraryResult>() {
            Ok(mut result) => {
                match result.as_mut() {
                    // A song found through its artist or album is as much a
                    // file as one found by title.
                    MusicLibraryResult::Search {
                        albums,
                        tracks,
                        artist_descendants,
                        album_descendants,
                        artists: _,
                        playlists: _,
                    } => [albums, tracks, artist_descendants, album_descendants]
                        .into_iter()
                        .for_each(place),
                    MusicLibraryResult::Tracks(tracks) => place(tracks),
                    MusicLibraryResult::Names(_) => {}
                }
                SourceResponse { payload: result }
            }
            Err(payload) => SourceResponse { payload },
        }
    }

    fn source_snapshot(&self, job: SourceJob, key: String) -> Result<SourceResponse, Unavailable> {
        let (cache, landed) = &*self.sources;
        let mut cache = cache.lock().unwrap();
        let fresh = cache
            .snapshots
            .get(&key)
            .is_some_and(|cached| cached.sampled_at.elapsed() < SOURCE_SNAPSHOT_FRESHNESS);
        if !fresh {
            if cache.pending.insert(key.clone()) {
                cache.failures.remove(&key);
                let _ = self.source_jobs.send(job);
            }
            cache = landed
                .wait_timeout_while(cache, SOURCE_WAIT, |cache| cache.pending.contains(&key))
                .unwrap()
                .0;
        }
        match cache.snapshots.get(&key) {
            Some(cached) => Ok(cached.snapshot.response()),
            None => Err(cache
                .failures
                .get(&key)
                .cloned()
                .unwrap_or(Unavailable::TimedOut)),
        }
    }

    fn start_idle_if_needed(&self) {
        let mut started = self.idle_started.lock().unwrap();
        if *started {
            return;
        }
        *started = true;
        let address = self.address.clone();
        let command = Arc::clone(&self.command);
        let leases = Arc::clone(&self.leases);
        let sender = self.sender.lock().unwrap().clone();
        thread::spawn(move || idle_loop(address, command, leases, sender));
    }

    fn playback_status(&self) -> Result<PlaybackStatus, Unavailable> {
        const FRESHNESS: Duration = Duration::from_millis(100);
        if let Some((status, checked)) = self.playback_status.lock().unwrap().as_ref()
            && checked.elapsed() < FRESHNESS
        {
            return Ok(*status);
        }
        let status = self.command(|stream| {
            write_command(stream, "status")?;
            Ok(playback_status_from_fields(&response_fields(
                read_response(stream)?,
            )))
        })?;
        *self.playback_status.lock().unwrap() = Some((status, Instant::now()));
        Ok(status)
    }
}

impl Default for MpdIntegrator {
    fn default() -> Self {
        Self::new()
    }
}

impl Integrator for MpdIntegrator {
    fn serves(&self) -> Vec<RequestKind> {
        vec![
            RequestKind(QUEUE_REQUEST.to_string()),
            RequestKind(NOW_PLAYING_REQUEST.to_string()),
            RequestKind(LIBRARY_REQUEST.to_string()),
            RequestKind(ARTWORK_REQUEST.to_string()),
            RequestKind(PLAYBACK_TRANSPORT_REQUEST.to_string()),
            RequestKind(LIBRARY_PLAYBACK_REQUEST.to_string()),
        ]
    }

    fn invoke(&self, request: &InvocationRequest) -> Result<Outcome, Unavailable> {
        if let Some(request) = request.payload.downcast_ref::<PlaybackTransportRequest>() {
            let outcome = self.command(|stream| {
                write_command(stream, transport_command(request.transport))?;
                read_response(stream)?;
                Ok(Outcome::Succeeded)
            });
            // What was last read about the player is from before this.
            *self.playback_status.lock().unwrap() = None;
            return outcome;
        }
        let Some(request) = request.payload.downcast_ref::<MusicPlaybackRequest>() else {
            return Err(Unavailable::Failed);
        };
        self.command(|stream| invoke_library_playback(stream, request))
    }

    fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        if request
            .payload
            .downcast_ref::<MusicQueueRequest>()
            .is_some()
        {
            let key = "queue".to_string();
            return self
                .source_snapshot(SourceJob::Queue { key: key.clone() }, key)
                .map(|response| self.locate(response));
        }
        if request
            .payload
            .downcast_ref::<MusicNowPlayingRequest>()
            .is_some()
        {
            // A stopped player, or no server, is "nothing playing" to something
            // asking what is standing: the bar opens with or without music.
            let now = command_playback(&self.address, &self.command)
                .ok()
                .filter(|playback| playback.active)
                .map(|playback| MusicNowPlaying {
                    title: playback.title,
                    artist: playback.artist,
                    playing: playback.elapsed.running,
                });
            return Ok(SourceResponse {
                payload: Box::new(now),
            });
        }
        if let Some(artwork) = request.payload.downcast_ref::<MusicArtworkRequest>() {
            let key = format!("artwork:{}", artwork.song);
            return self.source_snapshot(
                SourceJob::Artwork {
                    key: key.clone(),
                    song: artwork.song.clone(),
                },
                key,
            );
        }
        let Some(library) = request.payload.downcast_ref::<MusicLibraryRequest>() else {
            return Err(Unavailable::Failed);
        };
        let key = format!("library:{library:?}");
        self.source_snapshot(
            SourceJob::Library {
                key: key.clone(),
                request: library.clone(),
            },
            key,
        )
        .map(|response| self.locate(response))
    }

    fn probes(&self) -> Vec<RequestKind> {
        vec![
            RequestKind(PLAYBACK_AVAILABILITY_REQUEST.to_string()),
            RequestKind(PLAYBACK_STATE_REQUEST.to_string()),
        ]
    }

    fn probe(&self, request: &manifold_vocab::PremiseRequest) -> Result<bool, Unavailable> {
        if request
            .payload
            .downcast_ref::<PlaybackAvailabilityRequest>()
            .is_some()
        {
            self.playback_status()?;
            return Ok(true);
        }
        let Some(request) = request.payload.downcast_ref::<PlaybackStateRequest>() else {
            return Err(Unavailable::Failed);
        };
        let status = self.playback_status()?;
        Ok(match request.transport {
            PlaybackTransport::Play => !status.playing,
            PlaybackTransport::Pause => status.playing,
            PlaybackTransport::Next => status.has_next,
            PlaybackTransport::Previous => status.has_previous,
        })
    }

    fn probe_freshness(&self, kind: RequestKind) -> Duration {
        if kind == RequestKind(PLAYBACK_AVAILABILITY_REQUEST.to_string()) {
            Duration::from_secs(1)
        } else if kind == RequestKind(PLAYBACK_STATE_REQUEST.to_string()) {
            Duration::from_millis(100)
        } else {
            Duration::ZERO
        }
    }

    fn subscriptions(&self) -> Vec<SubscriptionName> {
        vec![
            SubscriptionName(PLAYLIST_SUBSCRIPTION.to_string()),
            SubscriptionName(PLAYER_SUBSCRIPTION.to_string()),
            SubscriptionName(ARTWORK_SUBSCRIPTION.to_string()),
        ]
    }

    fn set_event_sender(&self, sender: Sender<IntegratorEvent>) {
        *self.sender.lock().unwrap() = Some(sender);
    }

    fn grant_lease(&self, lease: &Lease) {
        if self.leases.lock().unwrap().insert(lease.clone()) {
            self.start_idle_if_needed();
        }
    }

    fn release_lease(&self, lease: &Lease) {
        self.leases.lock().unwrap().remove(lease);
    }
}

fn connect(address: &str) -> Result<BufReader<TcpStream>, Unavailable> {
    let address = address
        .to_socket_addrs()
        .map_err(|_| Unavailable::NotRunning)?
        .next()
        .ok_or(Unavailable::NotRunning)?;
    let stream = TcpStream::connect_timeout(&address, CONNECT_DEADLINE)
        .map_err(|_| Unavailable::NotRunning)?;
    stream
        .set_nodelay(true)
        .map_err(|_| Unavailable::NotRunning)?;
    stream
        .set_read_timeout(Some(IO_DEADLINE))
        .map_err(|_| Unavailable::NotRunning)?;
    stream
        .set_write_timeout(Some(IO_DEADLINE))
        .map_err(|_| Unavailable::NotRunning)?;
    let mut stream = BufReader::new(stream);
    let greeting = read_line(&mut stream).map_err(|_| Unavailable::NotRunning)?;
    if greeting.starts_with("OK MPD ") {
        Ok(stream)
    } else {
        Err(Unavailable::NotRunning)
    }
}

fn start_source_worker(
    address: String,
    receiver: mpsc::Receiver<SourceJob>,
    sources: SharedSourceCache,
    leases: Arc<Mutex<BTreeSet<Lease>>>,
    sender: Arc<Mutex<Option<Sender<IntegratorEvent>>>>,
) {
    thread::spawn(move || {
        while let Ok(job) = receiver.recv() {
            let landed_artwork = matches!(job, SourceJob::Artwork { .. });
            let key = match &job {
                SourceJob::Artwork { key, .. }
                | SourceJob::Queue { key }
                | SourceJob::Library { key, .. } => key.clone(),
            };
            let result = connect(&address).and_then(|mut stream| match job {
                SourceJob::Queue { .. } => {
                    write_command(&mut stream, "playlistinfo")?;
                    let queue = parse_queue(read_response(&mut stream)?);
                    write_command(&mut stream, "status")?;
                    let status = response_fields(read_response(&mut stream)?);
                    Ok(SourceSnapshot::Queue(MusicQueue {
                        tracks: upcoming(queue, &status),
                    }))
                }
                SourceJob::Library { request, .. } => {
                    read_library(&mut stream, &request).map(SourceSnapshot::Library)
                }
                SourceJob::Artwork { song, .. } => Ok(SourceSnapshot::Artwork(MusicArtwork {
                    path: artwork_directory()
                        .and_then(|directory| save_picture(&address, &song, &directory)),
                })),
            });
            let (cache, landed) = &*sources;
            let mut cache = cache.lock().unwrap();
            // A failed attempt remains retryable: its reason is kept only
            // until the next read schedules a fresh connection.
            cache.pending.remove(&key);
            match result {
                Ok(snapshot) => {
                    cache.snapshots.insert(
                        key,
                        CachedSourceSnapshot {
                            snapshot,
                            sampled_at: Instant::now(),
                        },
                    );
                }
                Err(reason) => {
                    cache.failures.insert(key, reason);
                }
            }
            landed.notify_all();
            drop(cache);
            if landed_artwork {
                invalidate_artwork(&sender, &leases);
            }
        }
    });
}

/// Tells each panel waiting on artwork that some has landed (§6.2). It names
/// no song: the panel asks again and is answered from what was fetched.
fn invalidate_artwork(
    sender: &Mutex<Option<Sender<IntegratorEvent>>>,
    leases: &Mutex<BTreeSet<Lease>>,
) {
    let Some(sender) = sender.lock().unwrap().clone() else {
        return;
    };
    for lease in leases.lock().unwrap().iter().filter(|lease| {
        lease.subscription == SubscriptionName(ARTWORK_SUBSCRIPTION.to_string())
            && lease.element == LeaseElement::ContextPanel
    }) {
        let _ = sender.send(IntegratorEvent::Invalidate(lease.clone()));
    }
}

fn idle_loop(
    address: String,
    command: Arc<Mutex<Option<BufReader<TcpStream>>>>,
    leases: Arc<Mutex<BTreeSet<Lease>>>,
    sender: Option<Sender<IntegratorEvent>>,
) {
    let Some(sender) = sender else { return };
    let mut idle = None;
    let mut playback: Option<Playback> = None;
    let mut artwork = Artwork::default();
    loop {
        if leases.lock().unwrap().is_empty() {
            thread::sleep(Duration::from_millis(50));
            continue;
        }
        if idle.is_none() {
            match connect(&address) {
                Ok(stream) => idle = Some(stream),
                Err(reason) => {
                    send_unavailable(&sender, &leases, reason);
                    thread::sleep(Duration::from_millis(50));
                    continue;
                }
            }
        }
        // `idle` reports only changes, so what is already playing is asked
        // for once before the first wait.
        if playback.is_none() {
            playback = command_playback(&address, &command).ok();
        }
        // After the text has gone out, so a picture never holds it up.
        if let Some(status) = playback.as_ref()
            && artwork.song != status.song
        {
            send_playback(&sender, &leases, status, "");
            artwork = Artwork::fetch(&address, status.song.clone());
        }
        let idle_stream = idle.as_mut().expect("idle connection was installed");
        if write_command(idle_stream, "idle player playlist").is_err() {
            idle = None;
            send_unavailable(&sender, &leases, Unavailable::NotRunning);
            continue;
        }
        if let Some(status) = playback.as_ref() {
            send_playback(&sender, &leases, status, &artwork.path);
        }
        loop {
            match read_line(idle_stream) {
                Ok(line) if line == "OK" => break,
                Ok(line) if line.starts_with("changed: ") => {
                    if line == "changed: playlist" {
                        invalidate_playlist(&sender, &leases);
                    } else if line == "changed: player" {
                        invalidate_player(&sender, &leases);
                    }
                }
                Ok(_) => continue,
                Err(error)
                    if error.kind() == io::ErrorKind::WouldBlock
                        || error.kind() == io::ErrorKind::TimedOut =>
                {
                    if let Some(status) = playback.as_ref() {
                        send_playback(&sender, &leases, status, &artwork.path);
                    }
                }
                Err(_) => {
                    idle = None;
                    send_unavailable(&sender, &leases, Unavailable::NotRunning);
                    break;
                }
            }
        }
        if idle.is_none() {
            continue;
        }
        match command_playback(&address, &command) {
            Ok(status) => {
                // A new song's picture is not the old one's.
                let picture = if artwork.song == status.song {
                    artwork.path.as_str()
                } else {
                    ""
                };
                send_playback(&sender, &leases, &status, picture);
                playback = Some(status);
            }
            Err(reason) => {
                send_unavailable(&sender, &leases, reason);
            }
        }
    }
}

fn command_playback(
    address: &str,
    command: &Mutex<Option<BufReader<TcpStream>>>,
) -> Result<Playback, Unavailable> {
    let mut command = command.lock().unwrap();
    if command.is_none() {
        *command = Some(connect(address)?);
    }
    let stream = command.as_mut().ok_or(Unavailable::NotRunning)?;
    let asked = (|| {
        write_command(stream, "status")?;
        let fields = response_fields(read_response(stream)?);
        let elapsed = fields
            .get("elapsed")
            .and_then(|value| value.parse::<f64>().ok())
            .unwrap_or(0.0);
        write_command(stream, "currentsong")?;
        let song = response_fields(read_response(stream)?);
        Ok(playback_from_fields(&fields, &song, elapsed))
    })();
    // A connection that failed is not kept: the next ask connects again, as
    // `MpdIntegrator::command` does.
    if asked.is_err() {
        *command = None;
    }
    asked
}

fn playback_from_fields(
    status: &BTreeMap<String, String>,
    song: &BTreeMap<String, String>,
    elapsed: f64,
) -> Playback {
    let tag = |name: &str| song.get(name).cloned().unwrap_or_default();
    let title = song
        .get("Title")
        .or_else(|| song.get("file"))
        .cloned()
        .unwrap_or_else(|| "Nothing playing".to_string());
    let duration = status
        .get("duration")
        .or_else(|| song.get("duration"))
        .and_then(|value| value.parse::<f64>().ok())
        .filter(|duration| *duration > 0.0);
    Playback {
        elapsed: Elapsed {
            seconds: elapsed,
            sampled_at: Instant::now(),
            running: status.get("state").is_some_and(|state| state == "play"),
        },
        duration,
        active: status
            .get("state")
            .is_some_and(|state| state == "play" || state == "pause"),
        title,
        artist: tag("Artist"),
        album: tag("Album"),
        details: details(status, song),
        song: song.get("file").cloned(),
    }
}

/// Track number, year, file type and sample rate, as far as they are known.
fn details(status: &BTreeMap<String, String>, song: &BTreeMap<String, String>) -> String {
    // "3/12" names the third of twelve.
    let number = song
        .get("Track")
        .and_then(|track| track.split('/').next())
        .map(|number| format!("Track {number}"));
    let kind = song
        .get("file")
        .and_then(|file| Path::new(file).extension()?.to_str())
        .filter(|kind| kind.len() <= 4)
        .map(str::to_uppercase);
    let rate = status
        .get("audio")
        .and_then(|audio| audio.split(':').next()?.parse::<f64>().ok())
        .map(|hertz| format!("{} kHz", hertz / 1000.0));
    let year = song.get("Date").and_then(|date| year(date));
    [number, year, kind, rate]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
}

/// The time as text and as a fraction of the song, marked when held. Both are
/// empty when nothing is playing.
fn position(playback: &Playback) -> (String, String) {
    if !playback.active {
        return (String::new(), String::new());
    }
    let now = playback.elapsed.seconds_now();
    let now = playback.duration.map_or(now, |duration| now.min(duration));
    let mut text = format_duration(now as u64);
    if let Some(duration) = playback.duration {
        text = format!("{text} / {}", format_duration(duration as u64));
    }
    if !playback.elapsed.running {
        text = format!("\u{f04c} {text}");
    }
    let fraction = playback.duration.map_or(0.0, |duration| now / duration);
    (text, format!("{fraction:.4}"))
}

fn read_library(
    stream: &mut BufReader<TcpStream>,
    library: &MusicLibraryRequest,
) -> Result<MusicLibraryResult, Unavailable> {
    if let MusicLibraryRequest::Search { query } = library {
        // The songs a tag search returns are the contents of everything it
        // matched, so no artist or album is asked about again: the cost is
        // four requests however much of the library matches.
        let mut artist_descendants = parse_queue(search_command("artist", query, stream)?);
        artist_descendants.sort_by(|left, right| left.artist.cmp(&right.artist));
        let artists = artist_descendants
            .iter()
            .filter_map(|track| track.artist.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let albums = parse_queue(search_command("album", query, stream)?);
        let mut album_descendants = albums.clone();
        album_descendants
            .sort_by(|left, right| (&left.artist, &left.album).cmp(&(&right.artist, &right.album)));
        write_command(stream, "listplaylists")?;
        let playlists = tag_values(read_response(stream)?, "playlist")
            .into_iter()
            .filter(|playlist| playlist.to_lowercase().contains(&query.to_lowercase()))
            .collect();
        let tracks = parse_queue(search_command("title", query, stream)?);
        return Ok(MusicLibraryResult::Search {
            artists,
            albums,
            playlists,
            tracks,
            artist_descendants,
            album_descendants,
        });
    }
    write_command(stream, &library_command(library))?;
    let lines = read_response(stream)?;
    Ok(match library {
        MusicLibraryRequest::Artists => MusicLibraryResult::Names(tag_values(lines, "Artist")),
        MusicLibraryRequest::Playlists => MusicLibraryResult::Names(tag_values(lines, "playlist")),
        MusicLibraryRequest::Search { .. } => unreachable!("search returns above"),
        MusicLibraryRequest::Albums
        | MusicLibraryRequest::Tracks
        | MusicLibraryRequest::Artist { .. }
        | MusicLibraryRequest::Album { .. }
        | MusicLibraryRequest::Playlist { .. } => MusicLibraryResult::Tracks(parse_queue(lines)),
    })
}

struct Playback {
    elapsed: Elapsed,
    duration: Option<f64>,
    /// Playing or paused. A stopped player has no position to show.
    active: bool,
    title: String,
    artist: String,
    album: String,
    details: String,
    /// The server's name for the current song.
    song: Option<String>,
}

#[derive(Clone, Copy)]
struct PlaybackStatus {
    playing: bool,
    has_next: bool,
    has_previous: bool,
}

fn playback_status_from_fields(fields: &BTreeMap<String, String>) -> PlaybackStatus {
    PlaybackStatus {
        playing: fields.get("state").is_some_and(|state| state == "play"),
        has_next: fields.contains_key("nextsongid"),
        has_previous: fields
            .get("song")
            .and_then(|song| song.parse::<u64>().ok())
            .is_some_and(|song| song > 0),
    }
}

struct Elapsed {
    seconds: f64,
    sampled_at: Instant,
    /// Time passes only while playing.
    running: bool,
}

impl Elapsed {
    fn seconds_now(&self) -> f64 {
        let since = if self.running {
            self.sampled_at.elapsed().as_secs_f64()
        } else {
            0.0
        };
        self.seconds + since
    }
}

fn send_playback(
    sender: &Sender<IntegratorEvent>,
    leases: &Mutex<BTreeSet<Lease>>,
    playback: &Playback,
    artwork: &str,
) {
    for lease in leases
        .lock()
        .unwrap()
        .iter()
        .filter(|lease| lease.subscription == SubscriptionName(PLAYER_SUBSCRIPTION.to_string()))
    {
        let (time, progress) = position(playback);
        for (field, value) in [
            ("title", playback.title.clone()),
            ("artist", playback.artist.clone()),
            ("album", playback.album.clone()),
            ("details", playback.details.clone()),
            ("time", time),
            ("progress", progress),
            ("artwork", artwork.to_string()),
        ] {
            let _ = sender.send(IntegratorEvent::BindValue(BindValue {
                lease: lease.clone(),
                field: field.to_string(),
                value: Ok(value),
            }));
        }
    }
}

fn invalidate_playlist(sender: &Sender<IntegratorEvent>, leases: &Mutex<BTreeSet<Lease>>) {
    for lease in leases.lock().unwrap().iter().filter(|lease| {
        lease.subscription == SubscriptionName(PLAYLIST_SUBSCRIPTION.to_string())
            && matches!(lease.element, LeaseElement::Section(_))
    }) {
        let _ = sender.send(IntegratorEvent::Invalidate(lease.clone()));
    }
}

fn invalidate_player(sender: &Sender<IntegratorEvent>, leases: &Mutex<BTreeSet<Lease>>) {
    for lease in leases.lock().unwrap().iter().filter(|lease| {
        lease.subscription == SubscriptionName(PLAYER_SUBSCRIPTION.to_string())
            && matches!(lease.element, LeaseElement::Section(_))
    }) {
        let _ = sender.send(IntegratorEvent::Invalidate(lease.clone()));
    }
}

fn send_unavailable(
    sender: &Sender<IntegratorEvent>,
    leases: &Mutex<BTreeSet<Lease>>,
    reason: Unavailable,
) {
    for lease in leases.lock().unwrap().iter() {
        if lease.subscription == SubscriptionName(PLAYER_SUBSCRIPTION.to_string()) {
            for field in ["title", "time"] {
                let _ = sender.send(IntegratorEvent::BindValue(BindValue {
                    lease: lease.clone(),
                    field: field.to_string(),
                    value: Err(reason.clone()),
                }));
            }
        }
    }
}

fn write_command(stream: &mut BufReader<TcpStream>, command: &str) -> Result<(), Unavailable> {
    let command = command_bytes(command);
    stream
        .get_mut()
        .write_all(&command)
        .map_err(|_| Unavailable::NotRunning)
}

fn command_bytes(command: &str) -> Vec<u8> {
    let mut bytes = command.as_bytes().to_vec();
    bytes.push(b'\n');
    bytes
}

fn transport_command(transport: PlaybackTransport) -> &'static str {
    match transport {
        PlaybackTransport::Play => "play",
        PlaybackTransport::Pause => "pause 1",
        PlaybackTransport::Next => "next",
        PlaybackTransport::Previous => "previous",
    }
}

fn invoke_library_playback(
    stream: &mut BufReader<TcpStream>,
    request: &MusicPlaybackRequest,
) -> Result<Outcome, Unavailable> {
    match request.operation {
        MusicPlaybackOperation::Play => {
            for command in play_commands(&request.targets) {
                write_command(stream, &command)?;
            }
            read_response(stream)?;
        }
        MusicPlaybackOperation::Queue => add_targets(stream, &request.targets)?,
        MusicPlaybackOperation::PlayNext => {
            for command in play_next_commands(&request.targets) {
                write_command(stream, &command)?;
                read_response(stream)?;
            }
        }
    }
    Ok(Outcome::Succeeded)
}

fn play_commands(targets: &[MusicPlaybackTarget]) -> Vec<String> {
    let mut commands = vec!["command_list_begin".to_string(), "clear".to_string()];
    commands.extend(
        targets
            .iter()
            .map(|target| library_playback_command(target, None)),
    );
    commands.extend(["play".to_string(), "command_list_end".to_string()]);
    commands
}

fn play_next_commands(targets: &[MusicPlaybackTarget]) -> Vec<String> {
    targets
        .iter()
        .enumerate()
        .map(|(offset, target)| library_playback_command(target, Some(&format!("+{offset}"))))
        .collect()
}

fn add_targets(
    stream: &mut BufReader<TcpStream>,
    targets: &[MusicPlaybackTarget],
) -> Result<(), Unavailable> {
    for target in targets {
        write_command(stream, &library_playback_command(target, None))?;
        read_response(stream)?;
    }
    Ok(())
}

fn library_playback_command(target: &MusicPlaybackTarget, position: Option<&str>) -> String {
    let position = position.unwrap_or_default();
    match target {
        MusicPlaybackTarget::Track { path } => {
            format!("add {}{}", quote(path), position_suffix(position, false))
        }
        // MPD resolves these containers itself in one command. The Adapter
        // never expands them into tracks (§4.2).
        MusicPlaybackTarget::Album { artist, album } => match artist {
            Some(artist) => format!(
                "findadd artist {} album {}{}",
                quote(artist),
                quote(album),
                position_suffix(position, true)
            ),
            None => format!(
                "findadd album {}{}",
                quote(album),
                position_suffix(position, true)
            ),
        },
        MusicPlaybackTarget::Artist { artist } => {
            format!(
                "findadd artist {}{}",
                quote(artist),
                position_suffix(position, true)
            )
        }
    }
}

fn position_suffix(position: &str, named: bool) -> String {
    if position.is_empty() {
        String::new()
    } else if named {
        format!(" position {position}")
    } else {
        format!(" {position}")
    }
}

/// The current song's picture, as a file a Frontend can read.
#[derive(Default)]
struct Artwork {
    song: Option<String>,
    /// Empty when the server has no picture for the song.
    path: String,
}

impl Artwork {
    fn fetch(address: &str, song: Option<String>) -> Self {
        let path = song
            .as_deref()
            .and_then(|song| save_picture(address, song, &artwork_directory()?))
            .and_then(|path| path.into_os_string().into_string().ok())
            .unwrap_or_default();
        Self { song, path }
    }
}

/// Where pictures are kept for a Frontend to read.
fn artwork_directory() -> Option<PathBuf> {
    let runtime = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?);
    Some(runtime.join("manifold/artwork"))
}

/// Writes the song's picture into `directory`, once. Its own connection keeps
/// a large picture from holding up commands.
fn save_picture(address: &str, song: &str, directory: &Path) -> Option<PathBuf> {
    let mut name = DefaultHasher::new();
    song.hash(&mut name);
    let path = directory.join(format!("{:016x}", name.finish()));
    if path.is_file() {
        return Some(path);
    }
    let mut stream = connect(address).ok()?;
    // A cover file beside the song, else one embedded in it.
    let bytes = ["albumart", "readpicture"]
        .iter()
        .find_map(|command| read_picture(&mut stream, command, song))?;
    std::fs::create_dir_all(directory).ok()?;
    // Renamed into place, so no reader sees half a picture.
    let partial = path.with_extension(std::process::id().to_string());
    std::fs::write(&partial, bytes).ok()?;
    std::fs::rename(&partial, &path).ok()?;
    Some(path)
}

/// Reads one of the protocol's chunked binary answers.
fn read_picture(stream: &mut BufReader<TcpStream>, command: &str, song: &str) -> Option<Vec<u8>> {
    let mut picture = Vec::new();
    loop {
        let request = format!("{command} {} {}", quote(song), picture.len());
        write_command(stream, &request).ok()?;
        let mut size = None;
        let chunk = loop {
            let line = read_line(stream).ok()?;
            if let Some(value) = line.strip_prefix("size: ") {
                size = value.parse::<usize>().ok();
            } else if let Some(value) = line.strip_prefix("binary: ") {
                break value.parse::<usize>().ok()?;
            } else if line == "OK" || line.starts_with("ACK ") {
                return None;
            }
        };
        let size = size.filter(|size| *size <= MAX_PICTURE_BYTES)?;
        if chunk == 0 || picture.len() + chunk > size {
            return None;
        }
        let start = picture.len();
        picture.resize(start + chunk, 0);
        stream.read_exact(&mut picture[start..]).ok()?;
        // The newline ending the data, then the answer's own end.
        read_line(stream).ok()?;
        read_response(stream).ok()?;
        if picture.len() == size {
            return Some(picture);
        }
    }
}

fn read_response(stream: &mut BufReader<TcpStream>) -> Result<Vec<String>, Unavailable> {
    let mut lines = Vec::new();
    loop {
        let line = read_line(stream).map_err(|_| Unavailable::NotRunning)?;
        if line == "OK" {
            return Ok(lines);
        }
        if line.starts_with("ACK ") {
            return Err(Unavailable::Failed);
        }
        lines.push(line);
    }
}

fn read_line(stream: &mut BufReader<TcpStream>) -> io::Result<String> {
    let mut bytes = Vec::new();
    // End of stream is not an empty line. Without this a server that has closed
    // the connection (MPD does, after a minute of silence) reads as an endless
    // run of empty lines, and a reader that waits for "OK" never leaves.
    if stream.read_until(b'\n', &mut bytes)? == 0 {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    if bytes.last() == Some(&b'\n') {
        bytes.pop();
    }
    if bytes.last() == Some(&b'\r') {
        bytes.pop();
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn response_fields(lines: Vec<String>) -> BTreeMap<String, String> {
    lines
        .into_iter()
        .filter_map(|line| {
            line.split_once(": ")
                .map(|(key, value)| (key.to_string(), value.to_string()))
        })
        .collect()
}

/// The queue from the song after the current one. Stopped, nothing is coming:
/// a queue that has played out still holds every song. Shuffled, the server names
/// only the next; repeating, the start follows the end.
fn upcoming(mut queue: Vec<MusicTrack>, status: &BTreeMap<String, String>) -> Vec<MusicTrack> {
    if status.get("state").is_some_and(|state| state == "stop") {
        return Vec::new();
    }
    let position = |name: &str| {
        status
            .get(name)
            .and_then(|value| value.parse::<usize>().ok())
            .filter(|position| *position < queue.len())
    };
    let Some(current) = position("song") else {
        return queue;
    };
    let enabled = |name: &str| status.get(name).is_some_and(|value| value == "1");
    if enabled("random") {
        return position("nextsong")
            .map(|next| queue.swap_remove(next))
            .into_iter()
            .collect();
    }
    let mut next = queue.split_off(current + 1);
    if enabled("repeat") {
        queue.truncate(current);
        next.append(&mut queue);
    }
    next
}

fn parse_queue(lines: Vec<String>) -> Vec<MusicTrack> {
    let mut tracks = Vec::new();
    let mut fields = BTreeMap::new();
    for line in lines {
        let Some((key, value)) = line.split_once(": ") else {
            continue;
        };
        if key == "file" && !fields.is_empty() {
            if let Some(track) = track_from_fields(&fields) {
                tracks.push(track);
            }
            fields.clear();
        }
        fields.insert(key.to_string(), value.to_string());
    }
    if let Some(track) = track_from_fields(&fields) {
        tracks.push(track);
    }
    tracks
}

fn track_from_fields(fields: &BTreeMap<String, String>) -> Option<MusicTrack> {
    let id = fields.get("Id").or_else(|| fields.get("file"))?.clone();
    let title = fields
        .get("Title")
        .cloned()
        .or_else(|| fields.get("file").cloned())?;
    Some(MusicTrack {
        id,
        title,
        artist: fields.get("Artist").cloned(),
        album: fields.get("Album").cloned(),
        year: fields.get("Date").and_then(|date| year(date)),
        duration_seconds: fields
            .get("duration")
            .or_else(|| fields.get("Time"))
            .and_then(|value| value.parse::<f64>().ok())
            .map(|seconds| seconds as u64),
        file: fields.get("file").map(PathBuf::from),
    })
}

/// `music_directory` from the first configuration file that sets one.
fn music_directory() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    [
        home.join(".config/mpd/mpd.conf"),
        home.join(".mpdconf"),
        PathBuf::from("/etc/mpd.conf"),
    ]
    .iter()
    .filter_map(|file| std::fs::read_to_string(file).ok())
    .find_map(|config| configured_directory(&config, &home))
}

fn configured_directory(config: &str, home: &Path) -> Option<PathBuf> {
    let value = config.lines().find_map(|line| {
        let rest = line.trim().strip_prefix("music_directory")?;
        rest.trim().strip_prefix('"')?.split('"').next()
    })?;
    Some(match value.strip_prefix("~/") {
        Some(within) => home.join(within),
        None => PathBuf::from(value),
    })
}

/// A date tag begins with its year, whatever else it carries.
fn year(date: &str) -> Option<String> {
    date.get(..4)
        .filter(|year| year.bytes().all(|byte| byte.is_ascii_digit()))
        .map(str::to_string)
}

fn library_command(request: &MusicLibraryRequest) -> String {
    match request {
        MusicLibraryRequest::Search { .. } => unreachable!("search is issued directly"),
        MusicLibraryRequest::Artists => "list Artist".to_string(),
        MusicLibraryRequest::Albums | MusicLibraryRequest::Tracks => "listallinfo".to_string(),
        MusicLibraryRequest::Playlists => "listplaylists".to_string(),
        MusicLibraryRequest::Artist { artist } => format!("find artist {}", quote(artist)),
        MusicLibraryRequest::Album { artist, album } => match artist {
            Some(artist) => format!("find artist {} album {}", quote(artist), quote(album)),
            None => format!("find album {}", quote(album)),
        },
        MusicLibraryRequest::Playlist { playlist } => {
            format!("listplaylistinfo {}", quote(playlist))
        }
    }
}

fn search_command(
    tag: &str,
    query: &str,
    stream: &mut BufReader<TcpStream>,
) -> Result<Vec<String>, Unavailable> {
    write_command(stream, &format!("search {tag} {}", quote(query)))?;
    read_response(stream)
}

fn quote(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('\"', "\\\""))
}

fn tag_values(lines: Vec<String>, tag: &str) -> Vec<String> {
    let prefix = format!("{tag}: ");
    lines
        .into_iter()
        .filter_map(|line| line.strip_prefix(&prefix).map(str::to_string))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn format_duration(seconds: u64) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{net::TcpListener, thread};

    #[test]
    fn command_connection_recovers_after_a_failed_greeting() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (_first, _) = listener.accept().unwrap();
            thread::sleep(IO_DEADLINE + Duration::from_millis(25));
            let (mut second, _) = listener.accept().unwrap();
            second.write_all(b"OK MPD 0.24.0\n").unwrap();
        });
        let integrator = MpdIntegrator::at(address.to_string());

        assert_eq!(
            integrator.command(|_| Ok(())).err(),
            Some(Unavailable::NotRunning)
        );
        assert_eq!(integrator.command(|_| Ok(())).unwrap(), ());

        server.join().unwrap();
    }

    /// A server that answers one `playlistinfo` after `delay`.
    fn queue_server(delay: Duration) -> (String, thread::JoinHandle<()>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.write_all(b"OK MPD 0.24.0\n").unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut command = String::new();
            reader.read_line(&mut command).unwrap();
            assert_eq!(command, "playlistinfo\n");
            thread::sleep(delay);
            stream
                .write_all(b"file: song.flac\nTitle: Song\nId: 1\nOK\n")
                .unwrap();
            command.clear();
            reader.read_line(&mut command).unwrap();
            assert_eq!(command, "status\n");
            stream.write_all(b"state: play\nOK\n").unwrap();
        });
        (address, server)
    }

    fn queue_request() -> SourceRequest {
        SourceRequest {
            kind: RequestKind(QUEUE_REQUEST.to_string()),
            payload: Box::new(MusicQueueRequest),
        }
    }

    /// Two matching artists and albums still cost four requests.
    #[test]
    fn a_library_search_costs_the_same_however_much_matches() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.write_all(b"OK MPD 0.24.0\n").unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut commands = Vec::new();
            let mut command = String::new();
            while reader.read_line(&mut command).unwrap() > 0 {
                let songs: &[u8] = if command.starts_with("listplaylists") {
                    b"OK\n"
                } else {
                    b"file: b.flac\nArtist: B\nAlbum: Two\nfile: a.flac\nArtist: A\nAlbum: One\nOK\n"
                };
                commands.push(std::mem::take(&mut command));
                stream.write_all(songs).unwrap();
            }
            commands.len()
        });
        let mut stream = connect(&address).unwrap();

        let result = read_library(
            &mut stream,
            &MusicLibraryRequest::Search {
                query: "a".to_string(),
            },
        )
        .unwrap();
        drop(stream);

        let MusicLibraryResult::Search {
            artists,
            artist_descendants,
            ..
        } = result
        else {
            panic!("a search answers with search results");
        };
        assert_eq!(artists, ["A", "B"]);
        assert_eq!(artist_descendants[0].artist.as_deref(), Some("A"));
        assert_eq!(server.join().unwrap(), 4);
    }

    #[test]
    fn the_first_read_answers_when_the_server_is_prompt() {
        let (address, server) = queue_server(Duration::ZERO);
        let integrator = MpdIntegrator::at(address);

        let response = integrator.source(&queue_request()).unwrap();

        let queue = response.payload.downcast::<MusicQueue>().unwrap();
        assert_eq!(queue.tracks[0].title, "Song");
        server.join().unwrap();
    }

    #[test]
    fn a_slow_server_costs_the_deadline_and_answers_a_later_read() {
        let (address, server) = queue_server(Duration::from_millis(100));
        let integrator = MpdIntegrator::at(address);

        let started = Instant::now();
        assert_eq!(
            integrator.source(&queue_request()).err(),
            Some(Unavailable::TimedOut)
        );
        assert!(started.elapsed() < Duration::from_millis(80));

        server.join().unwrap();
        assert!(integrator.source(&queue_request()).is_ok());
    }

    #[test]
    fn an_absent_server_is_reported_as_not_running() {
        let address = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .to_string();
        let integrator = MpdIntegrator::at(address);

        assert_eq!(
            integrator.source(&queue_request()).err(),
            Some(Unavailable::NotRunning)
        );
    }

    #[test]
    fn playlistinfo_is_grouped_by_file_and_uses_queue_identity() {
        let queue = parse_queue(vec![
            "file: one.flac".to_string(),
            "Title: One".to_string(),
            "Id: 7".to_string(),
            "file: two.flac".to_string(),
            "Id: 8".to_string(),
        ]);
        assert_eq!(queue[0].title, "One");
        assert_eq!(queue[1].title, "two.flac");
        assert_eq!(queue[1].id, "8");
    }

    #[test]
    fn library_commands_preserve_the_provider_request_without_exposing_mpd_to_it() {
        assert_eq!(
            library_command(&MusicLibraryRequest::Artists),
            "list Artist"
        );
        assert_eq!(
            library_command(&MusicLibraryRequest::Artist {
                artist: "A \"Quote\"".to_string()
            }),
            "find artist \"A \\\"Quote\\\"\""
        );
        assert_eq!(
            library_command(&MusicLibraryRequest::Album {
                artist: Some("Aurora".to_string()),
                album: "Sunset".to_string(),
            }),
            "find artist \"Aurora\" album \"Sunset\""
        );
        assert_eq!(
            library_command(&MusicLibraryRequest::Playlist {
                playlist: "Favourites".to_string(),
            }),
            "listplaylistinfo \"Favourites\""
        );
    }

    #[test]
    fn library_tracks_use_file_identity_when_mpd_has_no_queue_id() {
        let tracks = parse_queue(vec![
            "file: library/song.flac".to_string(),
            "Title: Song".to_string(),
        ]);
        assert_eq!(tracks[0].id, "library/song.flac");
    }

    #[test]
    fn declares_playback_transport_routing_and_availability_probe() {
        let integrator = MpdIntegrator::at("127.0.0.1:9".to_string());
        assert!(
            integrator
                .serves()
                .contains(&RequestKind(PLAYBACK_TRANSPORT_REQUEST.to_string()))
        );
        assert!(
            integrator
                .serves()
                .contains(&RequestKind(LIBRARY_PLAYBACK_REQUEST.to_string()))
        );
        assert!(
            integrator
                .probes()
                .contains(&RequestKind(PLAYBACK_AVAILABILITY_REQUEST.to_string()))
        );
        assert_eq!(
            integrator.probe_freshness(RequestKind(PLAYBACK_AVAILABILITY_REQUEST.to_string())),
            Duration::from_secs(1)
        );
    }

    #[test]
    fn maps_each_transport_to_its_protocol_command() {
        assert_eq!(transport_command(PlaybackTransport::Play), "play");
        assert_eq!(transport_command(PlaybackTransport::Pause), "pause 1");
        assert_eq!(transport_command(PlaybackTransport::Next), "next");
        assert_eq!(transport_command(PlaybackTransport::Previous), "previous");
    }

    #[test]
    fn library_playback_uses_findadd_for_album_and_artist_targets() {
        assert_eq!(
            library_playback_command(
                &MusicPlaybackTarget::Album {
                    artist: Some("Aurora".to_string()),
                    album: "Dawn".to_string(),
                },
                None
            ),
            "findadd artist \"Aurora\" album \"Dawn\""
        );
        assert_eq!(
            library_playback_command(
                &MusicPlaybackTarget::Artist {
                    artist: "Aurora".to_string(),
                },
                None
            ),
            "findadd artist \"Aurora\""
        );
    }

    #[test]
    fn play_sends_clear_add_and_play_in_one_command_list() {
        assert_eq!(
            play_commands(&[MusicPlaybackTarget::Track {
                path: "song.flac".to_string(),
            }]),
            [
                "command_list_begin",
                "clear",
                "add \"song.flac\"",
                "play",
                "command_list_end",
            ]
        );
    }

    #[test]
    fn play_next_inserts_after_the_current_song_when_playback_is_partway_through_the_queue() {
        // With the current song at queue position 2 of a longer queue, `+0`
        // is relative to that song, not absolute queue position zero.
        assert_eq!(
            play_next_commands(&[MusicPlaybackTarget::Track {
                path: "next.flac".to_string(),
            }]),
            ["add \"next.flac\" +0"]
        );
    }

    #[test]
    fn commands_are_sent_as_one_terminated_payload() {
        assert_eq!(command_bytes("status"), b"status\n");
    }

    #[test]
    fn command_connections_disable_nagle() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.write_all(b"OK MPD 0.24.0\n").unwrap();
        });

        let stream = connect(&address.to_string()).unwrap();

        assert!(stream.get_ref().nodelay().unwrap());
        assert_eq!(stream.get_ref().read_timeout().unwrap(), Some(IO_DEADLINE));
        assert_eq!(stream.get_ref().write_timeout().unwrap(), Some(IO_DEADLINE));
        server.join().unwrap();
    }

    /// A server that says `state` and a song, to every connection.
    fn player_server(state: &'static str) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = BufReader::new(stream.unwrap());
                thread::spawn(move || {
                    stream.get_mut().write_all(b"OK MPD 0.24\n").unwrap();
                    while let Ok(line) = read_line(&mut stream) {
                        let reply = match line.as_str() {
                            "status" => format!("state: {state}\nelapsed: 3\nOK\n"),
                            "currentsong" => "file: a.flac\nTitle: Song\nArtist: Band\nOK\n".into(),
                            _ => "OK\n".into(),
                        };
                        if stream.get_mut().write_all(reply.as_bytes()).is_err() {
                            break;
                        }
                    }
                });
            }
        });
        address
    }

    fn now_playing(address: String) -> Option<MusicNowPlaying> {
        let integrator = MpdIntegrator::at(address);
        let response = integrator
            .source(&SourceRequest {
                kind: RequestKind(NOW_PLAYING_REQUEST.to_string()),
                payload: Box::new(MusicNowPlayingRequest),
            })
            .unwrap();
        *response
            .payload
            .downcast::<Option<MusicNowPlaying>>()
            .unwrap()
    }

    /// MPD closes a connection that has been quiet for a minute. The next ask
    /// on it must fail, and the one after must connect again; it must not read
    /// the closed stream as an unending run of empty lines.
    #[test]
    fn a_connection_the_server_closed_fails_and_is_made_again() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = BufReader::new(stream.unwrap());
                thread::spawn(move || {
                    stream.get_mut().write_all(b"OK MPD 0.24\n").unwrap();
                    // One round of answers, then it hangs up.
                    for reply in [
                        &b"state: play\nelapsed: 3\nOK\n"[..],
                        &b"file: a.flac\nTitle: Song\nOK\n"[..],
                    ] {
                        let _ = read_line(&mut stream);
                        stream.get_mut().write_all(reply).unwrap();
                    }
                });
            }
        });
        let (done, result) = mpsc::channel();
        thread::spawn(move || {
            let command = Mutex::new(None);
            let first = command_playback(&address, &command).is_ok();
            // Let the server's side close.
            thread::sleep(Duration::from_millis(200));
            let second = command_playback(&address, &command).is_ok();
            let third = command_playback(&address, &command).is_ok();
            let _ = done.send((first, second, third));
        });
        let answers = result
            .recv_timeout(Duration::from_secs(5))
            .expect("asking a closed connection must end");
        assert_eq!(answers, (true, false, true));
    }

    #[test]
    fn what_is_playing_is_the_song_while_playing_or_paused_and_nothing_when_stopped() {
        let playing = now_playing(player_server("play")).expect("playing");
        assert_eq!(
            (playing.title.as_str(), playing.artist.as_str()),
            ("Song", "Band")
        );
        assert!(playing.playing);
        assert!(!now_playing(player_server("pause")).expect("paused").playing);
        assert_eq!(now_playing(player_server("stop")), None);
    }

    #[test]
    fn a_new_lease_is_told_what_is_playing_without_waiting_for_a_change() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = BufReader::new(stream.unwrap());
                thread::spawn(move || {
                    stream.get_mut().write_all(b"OK MPD 0.24\n").unwrap();
                    while let Ok(line) = read_line(&mut stream) {
                        let reply: &[u8] = match line.as_str() {
                            "status" => b"state: play\nelapsed: 61\nOK\n",
                            "currentsong" => b"file: a.flac\nTitle: Song\nOK\n",
                            // Nothing ever changes.
                            line if line.starts_with("idle") => continue,
                            "" => break,
                            _ => b"ACK [50@0] {} none\n",
                        };
                        let _ = stream.get_mut().write_all(reply);
                    }
                });
            }
        });
        let integrator = MpdIntegrator::at(address);
        let (sender, events) = mpsc::channel();
        integrator.set_event_sender(sender);

        integrator.grant_lease(&Lease {
            element: LeaseElement::ContextPanel,
            subscription: SubscriptionName(PLAYER_SUBSCRIPTION.to_string()),
        });

        let event = events
            .recv_timeout(Duration::from_secs(2))
            .expect("the current track arrives");
        assert!(matches!(
            event,
            IntegratorEvent::BindValue(BindValue { value: Ok(value), .. }) if value == "Song"
        ));
    }

    #[test]
    fn a_picture_is_assembled_from_its_chunks_and_saved_once() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let server = thread::spawn(move || {
            let mut stream = BufReader::new(listener.accept().unwrap().0);
            stream.get_mut().write_all(b"OK MPD 0.24\n").unwrap();
            // No cover file, then an embedded picture in two chunks.
            assert!(read_line(&mut stream).unwrap().starts_with("albumart"));
            stream.get_mut().write_all(b"ACK [50@0] {} none\n").unwrap();
            for (offset, chunk) in [(0, "ab\n"), (3, "cd")] {
                assert_eq!(
                    read_line(&mut stream).unwrap(),
                    format!("readpicture \"a b.flac\" {offset}")
                );
                let answer = format!("size: 5\nbinary: {}\n{chunk}\nOK\n", chunk.len());
                stream.get_mut().write_all(answer.as_bytes()).unwrap();
            }
        });
        let directory = std::env::temp_dir().join(format!("manifold-art-{}", std::process::id()));

        let path = save_picture(&address, "a b.flac", &directory).expect("a picture");
        server.join().unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"ab\ncd");
        // The server has gone, so this can only be the saved file.
        assert_eq!(save_picture(&address, "a b.flac", &directory), Some(path));
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_queue_answered_is_what_plays_next() {
        let queue = || {
            parse_queue(
                ["a", "b", "c", "d"]
                    .map(|name| format!("file: {name}"))
                    .to_vec(),
            )
        };
        let next = |status: &[(&str, &str)]| {
            let status = status
                .iter()
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect();
            upcoming(queue(), &status)
                .into_iter()
                .map(|track| track.title)
                .collect::<Vec<_>>()
        };
        assert_eq!(next(&[("song", "1")]), ["c", "d"]);
        assert_eq!(next(&[("song", "2"), ("repeat", "1")]), ["d", "a", "b"]);
        assert_eq!(
            next(&[("song", "1"), ("random", "1"), ("nextsong", "0")]),
            ["a"]
        );
        assert_eq!(next(&[]), ["a", "b", "c", "d"]);
        assert!(next(&[("state", "stop")]).is_empty());
        assert!(next(&[("state", "stop"), ("song", "1")]).is_empty());
    }

    #[test]
    fn a_held_song_says_so_and_stays_put() {
        let fields = |pairs: &[(&str, &str)]| {
            pairs
                .iter()
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect::<BTreeMap<_, _>>()
        };
        let status = fields(&[
            ("state", "pause"),
            ("duration", "200"),
            ("audio", "44100:24:2"),
        ]);
        let song = fields(&[
            ("file", "a/b.flac"),
            ("Track", "3/12"),
            ("Date", "2019-04-01"),
        ]);
        let mut playback = playback_from_fields(&status, &song, 50.0);
        playback.elapsed.sampled_at -= Duration::from_secs(30);

        assert_eq!(
            position(&playback),
            ("\u{f04c} 0:50 / 3:20".to_string(), "0.2500".to_string())
        );
        let stopped = playback_from_fields(&fields(&[("state", "stop")]), &song, 0.0);
        assert_eq!(position(&stopped), (String::new(), String::new()));
        assert_eq!(playback.details, "Track 3 · 2019 · FLAC · 44.1 kHz");
    }

    #[test]
    fn a_fractional_duration_is_still_a_duration() {
        let lines = ["file: a", "Time: 92", "duration: 92.099"];
        let tracks = parse_queue(lines.map(str::to_string).to_vec());
        assert_eq!(tracks[0].duration_seconds, Some(92));
    }

    #[test]
    fn the_library_directory_is_read_from_configuration() {
        let config = "# music_directory \"/no\"\nmusic_directory  \"~/Music\"\n";
        assert_eq!(
            configured_directory(config, Path::new("/home/a")),
            Some(PathBuf::from("/home/a/Music"))
        );
    }

    #[test]
    fn every_song_a_search_returns_is_placed_on_disk() {
        let track = || parse_queue(vec!["file: a/b.flac".to_string()]);
        let mut integrator = MpdIntegrator::at("127.0.0.1:1".to_string());
        integrator.music_directory = Some(PathBuf::from("/music"));

        let response = integrator.locate(SourceResponse {
            payload: Box::new(MusicLibraryResult::Search {
                artists: Vec::new(),
                albums: track(),
                playlists: Vec::new(),
                tracks: track(),
                artist_descendants: track(),
                album_descendants: track(),
            }),
        });

        let Ok(result) = response.payload.downcast::<MusicLibraryResult>() else {
            panic!("a located search is still a search");
        };
        let MusicLibraryResult::Search {
            albums,
            tracks,
            artist_descendants,
            album_descendants,
            ..
        } = *result
        else {
            panic!("a located search is still a search");
        };
        for found in [albums, tracks, artist_descendants, album_descendants] {
            assert_eq!(found[0].file, Some(PathBuf::from("/music/a/b.flac")));
        }
    }
}
