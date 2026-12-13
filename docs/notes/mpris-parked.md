# MPRIS for music: parked

**Taken up in part, 2026-12-14.** MPRIS players are a listing of their own
(`players`), each with play/pause and skip aimed at it by bus name. The music
panel, queue and library are still MPD's and do not follow them, so the open
question below is still open.

Pulling now-playing and transport from any player over MPRIS, not just MPD.
Judged sensible; parked before any code. Nothing here is built.

## Fit

- D-Bus belongs in an Integrator (§5.1): a new `integrators/mpris`. The
  playback protocol (`Play/Pause/Next/Previous`, availability, state) is
  already backend-neutral, so the media Adapter would not change.
- `PropertiesChanged` signals suit the lease and bound-value model, with no
  polling. Position is the exception: it is not signalled, so extrapolate
  from `Position` and rate.
- Daemon-free (§15) is no obstacle: nothing needs history.
- On the author's machine `mpd-mpris`, a Chromium instance and `playerctld`
  are already on the session bus.

## What it does not give

No library browsing, no search, and the track list is almost never
implemented. It extends the now-playing panel and transport; Queue and
Library stay MPD's.

## The real problem: arbitration

- The panel binds to a subscription named `music.mpd.player`; a second
  source would collide on the same fields.
- Core routes a request to the first Integrator whose `serves()` contains its
  kind, so MPD would always win transport.
- If the panel followed Spotify while the Queue section was MPD's, Next and
  Previous would act on one player and the queue show another.

## Shape if taken up

1. The MPRIS Integrator picks the active player (playing, else most recently
   active, as `playerctld` does) and serves the player subscription and
   transport under neutral names. MPD keeps queue, library and library
   playback, and its own player source as a fallback with no MPRIS bus.
2. A "Player" field on the panel names which player transport acts on.
3. Queue and Library are labelled as MPD's.

## Costs

- First D-Bus dependency. `zbus` (pure Rust, blocking API; many crates and
  compile time) over `dbus` (C `libdbus`) over `playerctl` per action
  (simple, but no follow-mode events).
- Artwork is a URL. `file://` works with the existing previews; `https://`
  would need fetching and caching. Skip at first.
- A paused browser tab is an MPRIS player too. Most-recently-playing handles
  it, with the occasional surprise.
- Later: players as cards, seek, volume.

## Open question

Does the panel follow whichever player is active even when it is not MPD
(more useful, but Music then means "what is playing" and not "my library"),
or stay MPD's with MPRIS only adding other players on request?
