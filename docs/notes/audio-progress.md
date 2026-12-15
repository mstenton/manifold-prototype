# Audio handoff · 15 December 2026

**Current phase and task** — Phase 3 media progress and relationships.
Phase 2 private device and stream checks passed. No live changes.

**Last completed implementation commit** — 5fc4d68 resolves visible pins
and ordered selectors. d2e255a adds device choices, ae6c086 coordinates
application groups and ff1e644 adds native input and stream controls.

**Verified behaviour** — The private daemon renders both subjects under
Audio, each filtered view and both legacy launches. A paused player is
absent from playing. Ordinary global searches find players and omit
outputs. The standalone System alias resolves on a fresh Core. The raw
terminal presents the fixture views. Private native control, external
invalidation, worker restart, stale identity rejection and subscription
release passed. The Phase 2 workspace passed 1149 workspace tests with 20
ignored and strict Clippy passed. Formatting on the committed Phase 1 tree passed. Private tests run separately.

**Measurements and regressions** — Cold and warm output frame medians
improved to 14.743 and 0.766 ms. A first player frame rose slightly to
2.200 ms. The in-process budget passed. Idle daemon voluntary context
switches rose by two per second. Player discovery remains sensitive to
one slow bus participant. Window timing needs an isolated compositor.

**Outstanding blockers** — No installation, hardware acceptance or
retirement was performed. The existing presentation edits include a
formatting difference in Core tests. Leave those changes alone.

**Decisions and evidence** — [Mixer tests](../../reports/audio-phase-2.md), [Scope](../decisions/2026-12-15-audio-scope.md),
[private report](../../reports/audio-phase-1.md), [parity](audio-parity.md).

**Next task and relevant files** — Work in crates/integrators/mpris,
protocols, providers/audio and adapters/player. Verify the fixture's
NaturalTransition signal against its stale position property. Keep native
player volume distinct from graph-backed stream and bus targets. Reject
display-name, PID, default-sink and ambiguous associations. The private
backend can exercise grouped playback, capture and moves. Phase 2's profile
and port tests use synthetic parameters. Capture activity cannot establish
recording to disk. See the [roadmap](audio-stack.md) for reference semantics
and the subsequent general Stream Deck protocol.

**Required approval gate** — The user requested continuous phase work.
Keep live changes, migration and retirement outside private verification.
