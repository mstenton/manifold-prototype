# Persistent hardware sessions and StreamController

The [protocol decision](../docs/decisions/2026-12-15-surface-sessions.md)
and [client guide](../frontends/streamcontroller/README.md) describe the
ownership split. Build the daemon and native worker before running the
fixture. Use `scripts/audio-private python3 -B scripts/test_audio_surface.py`
and `python3 -B scripts/test_surface_frontend.py`. The latter substitutes
the host API and renders using Pillow. No plugin was installed.

## Private evidence

Two simultaneous clients bound the same output. A signed 2.5 percent change
appeared on the second client. Launching the ordinary counter session and
replacing the first client's binding left the second intact. The same
protocol discovered the non-audio counter. Eight clients were accepted.
The ninth received Busy. A client sending without reading did not prevent
a different client from binding. Old revisions, wrong epochs, duplicate
requests, out-of-range dial arguments, unknown domains, a large message and
an incompatible handshake were rejected.

The client restored only the surviving page copy after daemon loss.
A second stream with identical identifying metadata disabled the monitoring
control. Removing the first stream required Read before controlling its
replacement. Removing both gave Missing. Stream mute never muted the sink.
Simulated host actions verified 0.125 percent steps, gesture assignment,
the five-second idle return, display deduplication, artwork rendering and
page release. The artwork worker only returns fixed-size RGBA from its
bounded decoded cache. No host path crosses the surface socket.

Starting a player exposed a race between discovery and the first signal
registration. One observation may now be retried when invalidated. Commands
are never retried. Pausing while watching kept the last player selected.
Release and fresh binding left the paused player unresolved. Repeated tests
passed after the change. [Manual scenes](audio-scenes.md) exercise stale
and single-use confirmations. [Balance tests](audio-pressure-and-ownership.md)
cover page copies and manual restoration.

## Timing and limits

At 626c124 eleven private release samples gave median output frames of
14.759 ms cold and 0.832 ms warm, a 2.215 ms player frame and a 0.538 ms
mute action. The five-second daemon idle interval held at 20,660 KiB with
zero additional CPU ticks and 55 voluntary switches. The earlier Phase 1
warm median was 0.766 ms. These measurements predate the later balance
and last-player changes and exclude hardware display costs.

A physical Deck, host page lifecycle, real Flatpak socket visibility,
custom font and icon assets, migrated preferences, and performance under a
real hardware workload remain unverified. The plugin only maps gestures to
no-argument actions and declared dial deltas. Use launcher confirmations
for capture and other changes requiring review.

## Repeat after balance and last-player changes

The db5026d workspace build, including the pre-existing local edits,
passed the private budget check and release baseline. Eleven samples
gave median output frames of 14.400 ms cold and 0.807 ms warm, a 2.633 ms
player frame and a 0.535 ms mute action. The player median rose 0.418 ms
from the earlier run. These runs cannot establish the cause. Idle RSS
held at 21,120 KiB for five seconds with zero additional CPU ticks and
55 voluntary switches. A separate clean checkout at db5026d passed
formatting, strict all-target Clippy and 1,163 workspace tests with 21
ignored. Separate runs passed the confined native fixture, private audio
baseline, terminal checks, host callback tests and three consecutive
ten-test surface runs. After a467aa5 tightened legacy validation, all
ten surface tests passed again.

## Visible meter extension

The expanded private socket suite checked that ordinary microphone cards
open no tap and that an output meter request on an input is rejected.
An explicit microphone watch delivered zero RMS, zero peak and no clipping
from a silent virtual source. The half-second check allowed at most 14
frames including a boundary reading. An initial test expected periodic
silence updates and timed out because the relay suppresses duplicate
windows. The revised check waits for changes. The bridge received the
same tuple and released its lease on hide. Independent PipeWire inspection
found one tap for two output watches, one after releasing a copy and zero
after disconnect. The output view needed an explicit first render before
visibility could be reported.

The simulated display verified a half-volume width of 68 pixels on a
136-pixel scale, smoothing, peak hold, clipping reset, stale clearing and
target cycling. Real display timing and sustained hardware load remain open.

A changing synthetic waveform on the private sink produced 21 nonzero
updates in one second on each of three consecutive runs after 10a6de1.
The suite checks that RMS never exceeds peak. Before the listener fix,
one run failed during last-player discovery. A retired listener could
invalidate a later subscription. The regression test now injects an old
seek and checks that it cannot affect the new subscription. Fifteen
consecutive last-player trials and three full surface suites passed.
The private launch budget passed at 7736b24. The clean checkout at
10a6de1 passed formatting, strict Clippy and 1,164 tests with 21 ignored.

## Explicit shared bus

The private player and its selected virtual output use independent
bindings. The fixture excluded an ordinary sink, required a reviewed
bus selector during staging and adjusted the virtual sink from 100 to
97.5 percent. Removal produced Missing and rejected mute while play/pause
remained available. A sink without visible virtual metadata is ineligible.
The host callback fixture also checked separate dispatch and page release.

## Approved read-only installation trial · 15 December 2026

Built the daemon and worker from a clean 94f8711 checkout. Added the
repository URL required by StreamController 1.5.0-beta.16. Its installed
Python environment registered five actions under an isolated home with
the GTK image constructor stubbed. Installed the plugin, worker and daemon
and verified the files against the release hashes. The previous daemon,
page hashes, installed file hashes and a guarded rollback script reside in
the private Manifold state directory. Rollback was syntax checked only.

Temporarily stopped MonolithAudio and restarted the Manifold daemon.
The installed client negotiated the meter feature and discovered seven
outputs, one input, zero eligible virtual buses and two players. A card-only
output watch returned Ready and was released. The running StreamController
reported one connected Deck and the same active page before and after.
Every page checksum matched. Both services were active after restoration.
No page edits, audio commands, microphone watches or playback tests ran.

The running host was not reloaded. No physical key, dial or display was
exercised. The installed pages still belong to the previous controller.
Explicit volume buses remain unresolved. Do not activate a second
controller on those pages. Hardware acceptance and retirement are open.

A later [live migration trial](audio-preview.md) resolved the virtual
outputs, then exposed a host page routing failure. MonolithAudio is back
in service. Hardware acceptance was not obtained.

Repeated private graph trials also exposed transient missing output reads.
The worker no longer binds short-lived client proxies for its own inventory
connections. Twenty isolated migration trials and three consecutive
twelve-test socket runs passed with the original assertions. Host callback
tests include hidden cached pages that receive no further host ticks.

## Output dashboard verification

The private audio baseline exercises changing output history and release.
On the installed system, opening Audio showed six taps. Closing it left
one for the visible Deck output. Silent outputs displayed a flat trace.
