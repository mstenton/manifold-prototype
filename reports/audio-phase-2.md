# Everyday controls · private verification

Use `@audio #inputs`, `#streams`, `#recording`, `#buses`, `#apps`, `#devices`
or `#diagnostics`. Capture activity describes a running client. It cannot
establish whether audio was saved. Monitor, DSP and filter roles are
labelled separately. Inspect application groups by opening the container.
Playback and capture are separate groups. An application without a declared
ID gets a single inspectable stream and no inferred group writes.

Absolute and signed level arguments accept up to three decimal places.
`36.125` sets 36.125% and `-0.5` subtracts half a percentage point.
Move stream requires a compatible endpoint. Selecting a target in a list
does not invoke the default or move command. A group command validates
current membership and prepares every change before its first write.
The backend cannot guarantee atomicity if a device fails during dispatch.

## Selectors

Use the exact node keys shown in diagnostics. Example configuration for
a private session follows. No settings were installed.

```toml
[audio]
cycle = ["output:manifold_fixture", "output:other", "input:mic"]
```

Open `@audio #cycle #outputs` or `@audio #cycle #inputs` and use the
ordinary cursor cycle. Missing targets retain their slots. Only unique
endpoints offer Pin. The daemon pin book keeps the original selector,
re-resolving it when shown and removing control bids on ambiguity.
This book lasts for the daemon session. The configured list persists.

## Evidence

The [native integration test](../crates/integrators/pipewire/tests/private.rs)
runs in the private fixture from [Phase 1](audio-phase-1.md). It creates a
virtual source and second sink, starts playback from zeroes and discards
synthetic capture. It checks capture links, source mute, 36.125% stream
level, rejection of an incompatible move and actual downstream links after
a valid move. A second playback stream shares the application ID. Muting
both succeeds. Removing one revokes the old command and leaves the survivor
muted. The test then replaces the server and checks stale target rejection.

The [SPA tests](../crates/integrators/pipewire/src/device.rs) exercise profile
replacement, route validity and permission loss with synthetic properties.
Real profile and port dispatch remain unverified. The [provider tests](../crates/providers/audio/src/nodes.rs)
cover ambiguous pins, missing slots and recovery. The daemon compatibility
suite and all three raw PTY launches passed. Workspace tests passed 1149
with 20 ignored. Strict Clippy passed. Real hardware and window timing
remain outside this private run.

The isolated in-process budget passed with a 46 µs global first frame and
6.950 ms cold single-letter search. This benchmark excludes compositor
startup and is separate from the daemon measurements.
