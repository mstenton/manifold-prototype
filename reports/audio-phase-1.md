# Native audio parity · 15 December 2026

The [scope decision](../docs/decisions/2026-12-15-audio-scope.md) puts both
subjects under Audio. System owns no audio search or control. The legacy
System container has gone. A single exact alias rewrites its former
qualifier after the System scope has been committed. The same Core
registration path supplies the canonical modifier meaning on a fresh Core
and a reused one. Legacy provider launches pin the appropriate Audio view.
The built-in output preset uses v. The earlier inventory found no built-in
key. A user override can still change it.

## Contract checks

- [Daemon fixture](../crates/bin/manifold-daemon/tests/audio_baseline.rs)
  checks outputs, players, both subjects together, each qualifier, exclusion
  of a paused player from playing, both old scopes, a standalone System
  launch with its old qualifier, and an unscoped search across two domains.
  The unscoped search includes the player and excludes the sink. The old
  player implementation used addressed-only search despite the inventory's
  global visibility claim. The new behaviour follows the approved roadmap.
- [Provider](../crates/providers/audio/src/outputs.rs) and
  [control tests](../crates/adapters/level/src/lib.rs) cover duplicate
  names, missing services, read-only capabilities, fractional amplified
  volume, display whitespace and command identity. Unique names retain
  output and player ID prefixes and existing action bindings. Duplicate
  outputs have session identities and no control bids.
- [Native test](../crates/integrators/pipewire/tests/private.rs) starts with
  no server, discovers the private sink, steps down five points, toggles
  mute, unmutes without changing level, reads configured default metadata,
  observes an external level update and rejects the pre-restart target.
  A private pw-dump sees the worker while leased and sees it disappear
  after release. The worker process can remain available for reuse.
  Graph tests cover feedback, parallel links and node removal.
- [MPRIS tests](../crates/integrators/mpris/src/lib.rs) include late effects
  and owner churn. Discovery has a 30 ms response budget and commands 750 ms.
  An unresponsive player can still delay the entire player list. A timeout
  cannot revoke a call already dispatched. No automatic command retry.
- A 120×30 private PTY displayed the fixture sink under outputs and the
  fixture track under players and audio. No compositor or real device used.

## Reproduction

Build the worker beside the daemon before testing. The daemon fixture
hard-links only the disposable server socket into each private runtime.
It uses pactl for independent verification. Product code has no pactl
dependency. The confined native test runs without PulseAudio.

```sh
cargo build --offline --release -p manifold-integrator-pipewire --bin manifold-pipewire-worker
scripts/audio-private env CARGO_HOME="$HOME/.cargo" cargo test --offline --release -p manifold-daemon --test audio_baseline -- --ignored --nocapture
scripts/audio-private --confinement env CARGO_HOME="$HOME/.cargo" cargo test --offline -p manifold-integrator-pipewire -- --include-ignored
scripts/audio-private --delayed-player env CARGO_HOME="$HOME/.cargo" cargo test --offline -p manifold-integrator-mpris --lib -- --include-ignored
scripts/audio-private env CARGO_HOME="$HOME/.cargo" CARGO_NET_OFFLINE=true scripts/budget
```

The worker uses the default pipewire-0 socket and the library paths verified
in this environment. PipeWire logs a denied optional client.conf.d scan.
The private controls work with that directory inaccessible. Other layouts
and non-default sockets remain unverified.

## Measurements

Eleven private release samples, medians in microseconds. See the
[legacy measurements](audio-baseline.md) for the comparison method.

| Session | First frame | Insert and render |
|---|---:|---:|
| Cold outputs | 14743 | 498 |
| Warm outputs | 766 | 522 |
| First players on warm daemon | 2200 | 446 |

Median mute invocation took 529 µs. Every sample passed independent mute
readback. Warm outputs improved from 7174 µs. Player launch rose from
2093 µs. Over five idle seconds the daemon stayed at 19744 KiB with no
additional CPU ticks and 55 voluntary switches, up from 45. These counters
exclude worker processes. The in-process budget passed. The clean checkout
passed formatting, strict Clippy and 1145 workspace tests with 20 ignored.
Ignored private tests ran separately as described above. Window timing
remains unmeasured because the window benchmark stops the live daemon.
