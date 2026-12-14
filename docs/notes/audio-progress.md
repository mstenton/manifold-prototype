# Audio handoff · 15 December 2026

**Current phase and task** — Phase 0, architecture proof. Phase 0B tested native
access and recovery under the daemon's existing confinement model. Phase 0C
covers live worker values. No replacement has shipped.

**Last completed implementation commit** — 76ae005 adds the opt-in native
probe, private runner mode and measurements. 8448e77 records the 0A baseline.
The approved roadmap remains unchanged.

**Verified behaviour** — Eleven release runs discovered one synthetic sink,
verified native mute and unmute independently, and read WirePlumber settings
metadata only after private policy startup. The worker could neither list the
runtime directory nor reach its manager socket or a separate listening socket.
The missing-socket and replacement cases both required a fresh grant. The
existing supervisor restored access after a forced worker exit. Audio and
sandbox tests passed (13 passed, one ignored). The probe passed targeted
strict Clippy and rustfmt. Workspace and terminal checks remain due before
the Phase 0 gate.

**Measurements and regressions** — Median confined hello took 696 µs.
Discovery including spawn took 1.387 ms. After backend replacement a fresh
worker rediscovered state in 1.386 ms. Supervised recovery took 1.006 s,
including the one-second retry delay. Command intervals exclude UI and
independent readback. Compare session timings separately against 0A.

**Outstanding blockers** — No blocker to the next proof. Window callback
measurements still need a private compositor. Existing edits to Core,
vocabulary and Frontends remain outside this work.

**Decisions and evidence** — No boundary changed. Retain the single socket
grant. In production validate the opened socket descriptor, invalidate stale
identities on disconnect, and avoid replay of uncertain commands. The five
read paths are distribution-specific. Settings discovery required no D-Bus
access. Settings writes and metering require their own later evidence.

**Next task** — In sandbox/src/worker.rs the relay currently drops BindValue.
Review wire.rs and remote.rs alongside §6.2. Prove typed value delivery,
bounded coalescing under a stalled receiver, final release, shared subscriptions,
resynchronisation on restart and command responsiveness with a confined fixture.

**Relevant files** — [Roadmap](audio-stack.md), [parity](audio-parity.md),
[baseline](../../reports/audio-baseline.md), [confinement](../../reports/audio-confinement.md),
[worker relay](../../crates/integrators/sandbox/src/worker.rs).

**Required approval gate** — Present 0A–0E findings for review before Phase 1.
Live changes and unresolved foundation conflicts require separate approval.
