# Audio handoff · 15 December 2026

**Current phase and task** — Phase 1 complete. Continue Phase 2 device
and stream management, starting with typed subjects for inputs, playback
and capture. Keep the private fixtures isolated from hardware.

**Last completed implementation commit** — b7c9834 checks graph cycles and
release of the final PipeWire connection. 3db62a2 moves output and player
discovery to Audio. 85a67f3 registers exact aliases in Core. 1a0a743 bounds
media discovery and invalidates cached player state on signals.

**Verified behaviour** — The private daemon renders both subjects under
Audio, each filtered view and both legacy launches. A paused player is
absent from playing. Ordinary global searches find players and omit
outputs. The standalone System alias resolves on a fresh Core. The raw
terminal presents the fixture views. Private native control, external
invalidation, worker restart, stale identity rejection and subscription
release passed. The clean checkout passed 1145 workspace tests with 20
ignored, formatting and strict Clippy. Private tests run separately.

**Measurements and regressions** — Cold and warm output frame medians
improved to 14.743 and 0.766 ms. A first player frame rose slightly to
2.200 ms. The in-process budget passed. Idle daemon voluntary context
switches rose by two per second. Player discovery remains sensitive to
one slow bus participant. Window timing needs an isolated compositor.

**Outstanding blockers** — No installation, hardware acceptance or
retirement was performed. The existing presentation edits include a
formatting difference in Core tests. Leave those changes alone.

**Decisions and evidence** — [Scope](../decisions/2026-12-15-audio-scope.md),
[private report](../../reports/audio-phase-1.md), [parity](audio-parity.md).

**Next task and relevant files** — Extend the private fixture and
crates/integrators/pipewire, protocols, providers/audio and adapters/level.
Use serial and generation for transient streams and reject ambiguous saved
selectors. Read the [roadmap](audio-stack.md) for the remaining acceptance
cases and hardware boundaries.

**Required approval gate** — The user requested continuous phase work.
Keep live changes, migration and retirement outside private verification.
