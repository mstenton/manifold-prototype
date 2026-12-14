# Phase 0A · 15 December 2026

Release build at d5d81f5 with the existing local Core, vocabulary and frontend edits.
Keep those differences in mind when comparing later runs. No production code changed.

## Reproduce

Build from the repository root with
`cargo test --release -p manifold-daemon --test audio_baseline --no-run`.
Pass the printed test executable to
`scripts/audio-private PATH_TO_EXECUTABLE --ignored --nocapture`.
Requires Linux procfs, private Unix sockets, D-Bus, PipeWire (tested on 1.6.12),
pipewire-pulse, pactl, WirePlumber with profile support, Python GI and
`~/Projects/MonolithAudio/tests/fixtures/mpris_player.py` (read with bytecode writes disabled).
`scripts/audio-private wpctl status` checks topology independently.

The wrapper provides a temporary HOME, XDG paths, session bus, native and Pulse
sockets, policy without hardware monitors, one null sink and one MPRIS fixture.
System bus and realtime scheduling warnings are expected. Use only trusted test
commands. This isolates service addresses and configuration, without enforcing
filesystem or socket confinement. The §5.1 worker proof is separate.

## Observed timings

Eleven daemon processes sharing warm private services. Each served three sequential
sessions. Times in microseconds, median and observed range. Every frame had to
contain the expected sink or track. Key time includes inserting `f` and rendering
the next Frame. Toggle time includes sending Activate on the named action through
the session and receiving its acknowledgement. Independent pactl readback outside
that interval confirmed all eleven alternating mute states.

| Session | First Frame | Key |
|---|---:|---:|
| outputs from daemon spawn | 19953 (19532–20918) | 79 (70–105) |
| outputs reconnect | 7158 (7104–7183) | 67 (55–76) |
| first players connection on warm daemon | 2093 (1927–2260) | 382 (351–448) |
| mute toggle acknowledgement | 10445 (10394–10481) | — |

Cold includes socket polling at 100 µs intervals. Warm starts before connect.
These are session timings. The [existing window measurements](../docs/notes/daemon-measurement.md)
are 6.8 ms warm and 26.5 ms cold for the global launcher. No private compositor
was available for a fresh §1.2 window callback. The normal window benchmark
stops the user daemon, outside this task. Keep the 40/100 ms limits and measure
presentation independently before accepting a replacement.

After closing the last session and settling 500 ms, the daemon held 19,452 KiB
RSS at both ends of five seconds. User plus system CPU stayed at two cumulative
ticks. Voluntary context switches summed across daemon threads rose from 188 to
233 (9/s, a scheduling proxy, not exact wakeups). Child resources excluded.
One pactl subscriber was still present. The [watcher](../crates/integrators/audio/src/lib.rs)
starts once per process and release only removes the lease. Test final teardown
and restart explicitly in 0C. There is no native audio worker or meter baseline
yet. Measure worker lifecycle in 0B, command tails under load in 0E and taps in 5A.
Use these ranges for comparison pending repeated pressure runs.

## Compatibility inventory

- [Wiring](../crates/bin/wiring/src/lib.rs) maps the named outputs preset to
  System with `#audio`. A legacy provider launch with `outputs` prepends
  `#audio` to its start text. Preserve both and direct `@system #audio`.
  [Core tests](../crates/core/tests/system.rs) deliberately reject `@outputs`
  completion. System shows one Audio container (`system:audio`), supports
  audio/sound/outputs prefixes and direct device search. Ordinary global search
  excludes outputs. Players participate globally and via `players` and `@players`.
  Both built-in presets have no assigned key. No local Manifold config.toml
  was found. Treat roadmap `v` as a compatibility requirement to test with
  configured presets, respecting name replacements and key reassignment.
- [Outputs](../crates/providers/system/src/audio.rs) use section `audio-outputs`,
  kind AudioOutput, facet `audio-output`, Item `output:<sink name>`,
  attributes `output-id` and `output-state`, invalidation `audio.outputs.changed`.
  The [Adapter](../crates/adapters/output/src/lib.rs) defaults to `output-default`
  (hidden on current default), offers `output-mute` with state-dependent label,
  `output-louder` below full and `output-quieter` above silence. Request kind
  `audio-output-command`. Current pactl reads loudest channel, writes one
  absolute percentage in five-point steps, floors at zero and caps increases
  at 100 without lowering existing amplification. Test unequal channels separately.
- [Players](../crates/providers/players/src/lib.rs) use MediaPlayer, facet
  `media-player`, Item `player:<full well-known MPRIS name>`, `player-id`,
  `player-state`, invalidation `players.changed`. Search by song or player.
  Title falls back to player name, artist and player support the title.
  [Adapter](../crates/adapters/player/src/lib.rs) defaults to `play-pause`,
  labels Play/Pause by state and gates `player-next` and `player-previous`
  independently. Request kind `player-command`. [MPRIS](../crates/integrators/mpris/src/lib.rs)
  excludes playerctld and bounds replies at 750 ms. Neither legacy Item key
  alone proves persistent ownership. Revalidate before applying saved actions.
