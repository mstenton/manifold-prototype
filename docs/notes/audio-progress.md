# Audio handoff · 15 December 2026

**Current task** — The approved installation and read-only Deck trial passed.
Manifold restarted and MonolithAudio resumed. Original pages are unchanged.
The host has not loaded the new plugin. No eligible virtual buses appeared.
See [trial evidence](../../reports/audio-phase-4.md).

**Last implementation** — 94f8711 adds independent media bus bindings. Twelve private socket tests passed three times and five host tests passed. 10a6de1 isolates retired player listeners. 7736b24 implements the approved optional meter feed, microphone opt-in and clipping display. a467aa5 and db5026d stage reviewed synthetic page copies with exact rollback and reject incomplete records. 84a8d0e adds a last-player binding and handles
a race when attaching the first signal listener. 6891547 implements the
private graph example. cf153ac adds balance records. 626c124 adds manual
scenes. Earlier work covers stereo channels, policy settings, monitoring,
a hardware client and authenticated surface sessions.

**Verified** — Private tests exercise simultaneous clients, launcher
coexistence, stale actions, missing and ambiguous streams, signed dials,
page disposal, reconnection, monitoring mute and the five-second idle
return. The private worker restored independent 50 and 100 percent bases.
An external 25 percent change survived daemon restart until explicit
Restore. A stale second scene target prevented the first write. Reusing
a confirmation failed. After forcibly terminating the graph owner, all
owned nodes disappeared and the original fixture retained its serial.
A clean checkout at 94f8711 passed formatting, strict Clippy and 1,164
tests with 21 ignored. Separate private tests include delayed command
effects, natural seek notifications and native tap release.

**Measurements** — The release rerun measured 14.400 ms cold and
0.807 ms warm for outputs. Warm rose 41 µs compared with Phase 1.
The player frame took 2.633 ms, up 0.418 ms from 626c124. See [hardware evidence](../../reports/audio-phase-4.md),
[balance](../../reports/audio-pressure-and-ownership.md),
[scenes](../../reports/audio-scenes.md) and
[private graphs](../../reports/audio-private-graph.md).

**Remaining work and gates** — Private trials measured 21 changing frames per second. Physical meter performance remains open. The
[preview](../../reports/audio-preview.md) found eight instances on three
pages. No installed records were copied. Reviewed explicit media bus selectors passed synthetic staging and removal checks. Review the [parity checklist](audio-parity.md)
before migration. Physical Deck behaviour, artwork and preference migration,
effects, advanced policy and reversible temporary controls remain open.
Do not change the desktop graph, activate competing controllers or disable the old service.
Preserve the unrelated Core, vocabulary, frontend and research edits.
