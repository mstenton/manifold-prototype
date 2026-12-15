# Audio handoff · 15 December 2026

**Current state** — MonolithAudio restored and enabled. A foreground
window rule selected the original page during the trial, leaving its dials
without their controller. Both trial pages are archived. The Deck loaded
the four original actions. No hardware acceptance or retirement.
See [migration and rollback](../../reports/audio-preview.md).

**Last implementation** — A visibility timer releases hidden cached actions.
393ba18 adds exact input, monitor and player identities. dbecdd5 adds
timed bus mode. The optional StreamController client remains separate
from the native audio backend. All twenty live binding checks resolved.
The original balance position changed after restoration. Preserve it.

**Verified** — Private tests exercise simultaneous clients, launcher
coexistence, stale actions, missing and ambiguous streams, signed dials,
page disposal, reconnection, monitoring mute and the five-second idle
return. The private worker restored independent 50 and 100 percent bases.
An external 25 percent change survived daemon restart until explicit
Restore. A stale second scene target prevented the first write. Reusing
a confirmation failed. After forcibly terminating the graph owner, all
owned nodes disappeared and the original fixture retained its serial.
A clean checkout at 393ba18 passed formatting, strict Clippy and 1,164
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
pages. Two page copies were staged and archived. Reviewed explicit media bus selectors passed synthetic staging and removal checks. Review the [parity checklist](audio-parity.md)
before migration. Physical Deck behaviour, artwork and preference migration,
effects, advanced policy and reversible temporary controls remain open.
Do not change the desktop graph, activate competing controllers or disable the old service.
Preserve the unrelated Core, vocabulary, frontend and research edits.
