# Audio architecture review · Phase 0 · 15 December 2026

**Recommendation.** Approve a native PipeWire Integrator in a dedicated
confined worker. Retain in-process MPRIS for the session bus. Use a separate
worker with the same narrow grant for WirePlumber metadata when needed.
Require observation after commands, new live identities after reconnect and
explicit failure for uncertain outcomes. Keep the Phase 1 scope decision
and compatibility migration pending review.

## Evidence and limits

- **0A.** [Baseline and compatibility contracts](audio-baseline.md).
  Eight existing Deck actions are inventoried in the [parity checklist](../docs/notes/audio-parity.md).
  No migration, installation or system changes were attempted.
- **0B.** [Native access and recovery](audio-confinement.md). The existing
  manifest worked with five files and one socket. It did not follow a
  replaced socket. Fresh rediscovery took 1.396 ms median. The supervisor's
  retry delay made it 1.006 s. Keep reconnection off the launch path.
  A successful protocol fence alone was insufficient evidence of mute state.
  The private sink disappeared with the server and returned with the same
  name. Independent physical hotplug, persistent identity and ambiguous
  hardware rebinding remain Phase 1–2 work.
- **0C.** [Relay decision](../docs/decisions/2026-12-15-worker-values.md).
  Typed success and failure cross the existing pipe. Generation checks
  reject late values. A later holder gets cached values and the final release
  drops the watch. Pending display data coalesces by lease and field. The
  synthetic trial covers a fixed subscription. Native dynamic subscription
  families need host-side recognition before use (§6.2).
- **0D.** [Session tests](../crates/session/tests/lifetime.rs) kept a Standing
  client's selection, query and listing lease through 25 launcher replacement
  cycles with the same Providers. Final disconnect reached zero leases.
  [Daemon tests](../crates/bin/manifold-daemon/tests/daemon.rs) confirmed a
  stale standing environment did not overwrite the launcher's command
  environment. §15 still shares the latest launcher environment in process.
  Standing models coexistence only. A second client in the same role replaces
  the first. For 4A, propose separate hardware session ownership, per-client
  authorization and explicit environment isolation before enabling actions.
- **0E.** [Confined pressure tests](../crates/integrators/sandbox/tests/confined.rs)
  exercised 100 grant/release cycles, a slow reader, an interrupted invocation
  and restart. One effect marker survived and no replay marker appeared. A
  1 MiB request to a worker stalled for three seconds timed out within the
  two-second test bound. Previously the timeout began after writing. A
  dedicated writer now limits queued messages to 256 and pending calls to 64.
  Queue overflow stops the worker to resynchronise leases. A write already
  in progress when a call times out can still take effect.
- **Delayed players.** The private fixture slept 1.2 s for Next. The caller
  timed out at 750 ms and the command appeared once at 1.206 s, despite 20
  other name acquisitions and releases. This confirms the need to avoid
  automatic retry. Current MPRIS still uses a well-known name and leaves the
  timed-out call running. Require unique-owner validation and bounded
  outstanding work before adopting it for persistent controls.

## Verification

On clean revision 671c179, workspace formatting and strict all-target,
all-feature Clippy passed. Cargo emitted two manifest warnings for the
optional dependencies used only by the confinement example. Keeping them
optional avoids requiring native development headers on ordinary builds.
Private workspace tests with all features passed 1,144 tests, with 20
ignored. Run from a Git checkout because repository tests require one.
The shared tree also contains pre-existing presentation edits including
a rustfmt difference in core/src/tests.rs. They remain outside these commits.

The raw terminal in a private 120×30 PTY presented the fixture track with
artist and player, and the fixture output with its in-use and volume text.
The [panel test](../crates/core/tests/music_related.rs) verified the latest
title through Core's lease check. No window timing claim is made. The
standard cold-window measurement stops the live user daemon. Recheck
40/100 ms on a private compositor or with separate permission.

For the isolated tests, prefix cargo test with
`scripts/audio-private env CARGO_HOME="$HOME/.cargo"` and use cached dependencies
with `--offline`. Add `--delayed-player` immediately after the wrapper for
`cargo test -p manifold-integrator-mpris --lib -- --ignored --nocapture`.
Run the sandbox pressure test with
`cargo test --release -p manifold-integrator-sandbox --test confined -- --nocapture`.

## Performance comparison

Median microseconds across eleven private release runs with the same local
presentation edits as 0A. Compilation was active during the repeat. Treat
these changes as observations, not causal estimates.

| Measurement | 0A | Final |
|---|---:|---:|
| Cold output Frame | 19953 | 20502 |
| Warm output Frame | 7158 | 7174 |
| First players Frame on warm daemon | 2093 | 2169 |
| Cold / warm output key | 79 / 67 | 77 / 71 |
| Players key | 382 | 424 |
| Toggle acknowledgement | 10445 | 10491 |

Idle daemon RSS increased from 19,452 to 19,616 KiB. CPU remained below one
tick over five seconds and voluntary context switches stayed at 9/s. One
legacy pactl subscriber remained after closing all sessions in both runs.
The new worker cleanup tests do not repair this legacy watcher. Require the
replacement to release the final lease before removing that implementation.
Repeat on a quiet machine before setting tighter budgets for player keys.

The private in-process scripts/budget suite passed all configured limits.
In a release run of the confined synthetic producer, 634 echo controls
completed during 50,000 level samples. Median round trip was 9.979 µs and
maximum was 129.414 µs. The stalled holder received one queued notification
with the final sample. This measures relay overhead under replacement
pressure. It excludes real backend calls and frontend redraws.

## Decision requested

Approve the single-socket worker model and generation-based recovery for
Phase 1, retaining the existing one-second retry delay for worker failure.
The Phase 1 implementation should explicitly validate opened grants, keep
pending work bounded and demonstrate live cleanup with the native backend.
The dedicated @audio decision reversing 1b37b56 belongs with that implementation.
