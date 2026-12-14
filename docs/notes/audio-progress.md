# Audio handoff · 15 December 2026

**Current phase and task** — Phase 0, architecture proof. The approved immediate
task 0A covered the baseline, compatibility inventory, private environment and
parity checklist. Phase 0B is next. No replacement has shipped.

**Last completed implementation commit** — 8448e77 adds the private runner,
release test and baseline report. 4de59d6 stores the approved roadmap.

**Verified behaviour** — The private WirePlumber profile supplied policy with
no hardware monitors. wpctl showed one synthetic sink and no hardware devices.
The release daemon returned the expected output and MPRIS track across eleven
cold starts and reconnects. Each mute or unmute was checked against the private
sink. The six relevant Adapter, Provider and Integrator library suites plus
Core's system test passed 35 tests with four ignored. The new ignored release
benchmark passed explicitly. Targeted rustfmt and strict Clippy passed.
Workspace checks and terminal verification remain due at the phase boundary.

**Measurements and regressions** — Median output session Frames took 19.953 ms
cold and 7.158 ms warm. First player Frame took 2.093 ms on a warm daemon.
Median mute acknowledgement took 10.445 ms. One pactl subscriber survived
session closure. Record this as existing behaviour and require last-consumer
cleanup in 0C. See the report for idle counters, key timings and measurement
limits.

**Outstanding blockers** — No private compositor was available for a fresh
window callback measurement. Preserve §1.2 limits. Do not run the live daemon
stop benchmark without permission. The measured working tree included
pre-existing edits to Core, vocabulary and Frontends. No blocker to 0B.

**Decisions and evidence** — No boundary changed. The built-in outputs and
players presets are unkeyed. Preserve configured v launches in compatibility
tests. Eight saved Deck actions were inventoried without copying private
selectors or changing configuration.

**Next task** — Review §5, §6.2, §15 and §16 with the existing worker launcher.
Use the private runner to prove native access through a single socket grant,
denial of unrelated sockets, absent and replaced sockets, restart and worker
recreation. Measure recovery and document WirePlumber requirements separately.

**Relevant files** — [Roadmap](audio-stack.md), [parity](audio-parity.md),
[report](../../reports/audio-baseline.md), [runner](../../scripts/audio-private),
[benchmark](../../crates/bin/manifold-daemon/tests/audio_baseline.rs).

**Required approval gate** — Complete 0B–0E and present findings for review
before Phase 1. Live changes and unresolved foundation conflicts require
separate approval.
