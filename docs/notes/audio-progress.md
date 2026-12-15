# Audio handoff · 15 December 2026

**Current task** — Phase 4A needs a decision on the
[surface protocol](surface-protocol.md). Phase 4B has no implementation.
Independent work reached private metering, read-only migration preview,
WirePlumber settings and read-only signal inspection. No desktop changes.

**Last implementation and tests** — 705042a verifies microphone privacy.
071b027 covers daemon views and duck level. 98db7dc adds paths, 511ec25
adds policy settings and 35f47c5 adds on-demand meters.

**Verified** — The private daemon and terminal rendered fixture outputs,
players, settings and paths. Native tests exercised control, stream moves,
membership changes, stale handles and worker recovery. Natural seek
notifications overrode a stale property. The tone measured 0.708 RMS and
1.000 peak, then zero after mute. A visible partial microphone search
started no capture. A visible exact match acquired a tap and hiding released
it. WirePlumber saved an override, reset the session value and restored
the saved value after private restart. An obsolete handle failed.
See [media](../../reports/audio-phase-3.md), [policy](../../reports/audio-phase-7.md)
and [parity](audio-parity.md).

**Measurements and limitations** — The synthetic pressure test delivered
695 control acknowledgements during 50,000 updates with median 9.858 µs.
This excludes native processing and rendering. Release output frames took
14.654 ms cold and 0.816 ms warm at median. Warm rose 50 µs from Phase 1.
The clean workspace passed 1,156 tests with 21 ignored, formatting and
strict Clippy. Player discovery still has
a shared 30 ms timeout. History lasts only while leased. Legacy remote
artwork preferences, physical profile and port behaviour, Deck gestures,
meter animation, temporary monitoring and durable balance remain open.

**Next task** — After protocol approval, start with negotiation, bounded
messages and simultaneous isolated connections in crates/session. Exercise
stale revisions, disconnect and slow readers before integrating a private
StreamController client. Keep subject and action validation in Core.
The [balance proposal](../../reports/audio-pressure-and-ownership.md)
needs a separate ownership decision before persistent restoration.
[Preview](../../reports/audio-preview.md) found eight instances on three
pages. None were copied. Retain the originals through hardware acceptance.
Installation, real hardware tests, retirement, topology creation and
automatic routing remain gated. Scenes and automation are outstanding.
Leave unrelated Core, vocabulary, frontend and research edits untouched.
