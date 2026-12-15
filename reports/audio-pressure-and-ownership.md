# Meter delivery and balance ownership · private design

## Measurement before native integration

On 15 December 2026 the confined release relay delivered 50,000 synthetic
updates with 695 interleaved command acknowledgements. Median control time
was 9.858 µs and maximum 39.434 µs. The stalled subscriber received one final
value, 50000. Releasing the first holder left the other connected. Releasing
the second stopped demand. Reproduce with the following private command.

```sh
scripts/audio-private env CARGO_HOME="$HOME/.cargo" cargo test --offline --release -p manifold-integrator-sandbox --test confined a_stalled_holder -- --nocapture
```

This measures queue behaviour only. It excludes native reduction, application
rendering and the time to activate a source. The [Phase 0 baseline](audio-phase-0.md)
measured 634 acknowledgements at 9.979 µs median. Neither trial establishes
a need for a second transport. Keep control responses reliable, independently
replace obsolete measurements through the existing latest-value relay and
use text plus optional gauges. Never put samples in graph revisions.

## Measurement contract

One native tap per uniquely resolved endpoint generation and serial. Share
it across active consumers. Activation of an input is explicit and visible.
An ordinary listing, a preference or a hidden page never opens a microphone.
An output tap is passive. Capture the selected source output or selected
sink monitor. Neither guarantees physical gain. Never create a loopback,
link existing nodes directly or fall back to the default. When the final
holder releases, destroy the tap and invalidate its generation.

Reduce interleaved F32LE buffers on the worker's owned loop. Validate channel
layout, finite values, stride and chunk bounds. Immediately return the
buffer. Keep only per-channel energy, count, maximum and clipping, with a
maximum of 32 channels. Do not store, transmit or log audio. Merge accepted
reductions into 40 ms windows, discard retired or older-than-300 ms data,
and distinguish missing from measured silence. Drop new reductions under
pressure. A 200 ms freshness heartbeat can distinguish a steady value from
disconnection. Frontends own hold, decay, latch/reset, volume containment
and redraw suppression. A changed display preference cannot change a tap.

The current worker relay keys shared leases by subscription name. A static
meter name alone cannot identify two different taps. Any extension must
preserve typed, bounded target registration and only admit declared names.
Test with synthetic playback and sources only.

## Balance ownership proposal

A pair is one durable record with two distinct stable selectors, saved
base levels, channel maps and ratios, signed position and revision. Page
copies refer to that record. The owner serializes changes, checks all
overlaps by selector and current live identity and persists the complete
record before dispatch. Missing records remain visible. A view or meter
never owns restoration. No restoration on a normal volume event, view
close, removal or service exit. A persistent startup or reappearance
restore needs an explicit ownership decision before it can run.

The attenuation curve is linear and centre-neutral. For a signed position
p between −1 and 1, multiply the left base by 1 − max(p, 0) and the right
by 1 + min(p, 0). Restore saved channel ratios even from zero. Reject
boosted initial bases and changed channel maps. Neither side changes mute.
Validate both live targets and encode both changes before either dispatch.
Observe both afterwards. Report partial application with desired and observed
values. Do not retry an uncertain command. Explicit centre returns both
sides to their saved bases. External changes remain observable and never
silently redefine those bases.

## Native trial

In the isolated worker a generated mono tone yielded RMS 0.708 and peak
1.000 with clipping indicated. Muting the fixture produced measured zero.
The native integration test checks the same target with two independent
holders and observes removal through pw-dump after the second release.
The daemon fixture confirms that a microphone meter has no tap before
visibility, receives an RMS marker while visible and loses the tap on hide.
Use `@audio #meters` for passive outputs. Input metering requires
`@audio #meters #inputs` and an exact source key. The meter card is
read-only. The relay suppresses unchanged values. A stale window reports
unavailability rather than fabricating silence. Peak hold, a resettable
clip latch and surface animation are still frontend work.

## Approved manual restoration

Declare each pair once. The following fixture names are examples.

```toml
[audio.balance]
Desk = ["output:manifold_fixture", "output:mf_other"]
```

Use `input:node-name`, `output:node-name`, `playback:application-id/node-name`
or `capture:application-id/node-name`. Open `@audio #balance` and confirm
capture before use. Choose independent signal paths. A stream and its
downstream sink compound attenuation. Sink changes affect every client.
A dial adjusts a signed percentage. Centre resets the position and returns
both bases. Restore reapplies the saved position. Base percentages use
the normal cubic display scale. Attenuation multiplies linear gain.
Forget drops only the saved record. Recreate after changing selectors
or channel layouts. Resolve overlapping declarations before capture.

The file is `$XDG_STATE_HOME/manifold/balance/pairs-v1.json` with the usual
`~/.local/state` fallback. Missing declarations retain records. No observer
writes gains. Private clients shared one Desk record. Setting a 50 percent
left base, moving fully right, then centring restored 50 and 100 percent.
A separate 25 percent change survived daemon restart and only an explicit
Restore returned both levels. No desktop configuration was written.
