# Audio handoff · 15 December 2026

**Current phase and task** — Phase 0A–0E complete for architecture review.
Stop before Phase 1. No new audio scope, installation, hardware changes or
migration have been made.

**Last completed implementation commit** — 671c179 separates native
acknowledgement from observed mute. c0ebfa3 bounds worker writes, 4c03795
covers delayed media effects, 607ad20 tests concurrent clients, d253cfd
relays live values and 76ae005 establishes the confinement experiment.

**Verified behaviour** — Private PipeWire discovery and control and a
WirePlumber settings read succeeded through one native socket. Missing or
replaced sockets required worker recreation. The relay shared one subscription,
coalesced a stalled holder's updates, rejected stale generations, released
demand and recovered without replaying an interrupted action. A Standing
client retained its cursor and lease across 25 launcher replacement cycles.
The raw terminal showed both audio views. On the clean committed checkout,
1,144 workspace tests passed, 20 ignored. Formatting, strict Clippy and
in-process budget checks passed. Cargo warned about two optional dependencies
used only in the experiment.

**Measurements and regressions** — Median output session Frame was 20.502 ms
cold and 7.174 ms warm. Supervised recovery took 1.006 s against 1.396 ms
for immediate fresh-worker rediscovery. The slow receiver got one final value
after 50,000 samples. A delayed player applied Next after the caller timed out.
See the review for regressions, readback timing and recommendations.

**Outstanding blockers** — Fresh window callbacks still need an isolated
compositor or permission for live testing. Existing presentation edits remain
uncommitted and include a rustfmt difference. The standing-role experiment
does not establish per-client environment isolation or a hardware protocol.

**Decisions and evidence** — [Review](../../reports/audio-phase-0.md),
[worker values](../decisions/2026-12-15-worker-values.md),
[confinement](../../reports/audio-confinement.md),
[baseline](../../reports/audio-baseline.md).

**Next task and required approval gate** — Await architecture and worker-model
approval. After approval read the [roadmap](audio-stack.md) and
[parity inventory](audio-parity.md), then record the reversal of 1b37b56
with its foundation update before replacing discovery. Keep MonolithAudio
read-only and use scripts/audio-private throughout.
