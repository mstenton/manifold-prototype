# A meter uses a visible card lease

15 December 2026 · §6.2, §10.4, §15

Use a member of the existing audio.meter subscription family per worker
generation and endpoint serial. Only a visible meter card asks for it.
A regular output, input, diagnostic or pin never requests capture. Input
meters require the input qualifier and one exact source key. Untrusted or
stale names fail closed. A generation never survives reconnection.

The worker needs the native client-node, adapter and SPA audioconvert
libraries to consume buffers. Add just those three files to its read grant.
Use only the existing native socket. The worker reduces F32LE chunks to
peak, energy and count, returns each buffer immediately and never transmits
or persists audio. Share one tap among consumers of the same member. Bound
the worker to 32 taps. Drop the final tap on release. Use the existing
latest-value relay for numeric and text slots. No new transport or
background owner is required.

[Pressure measurements](../../reports/audio-pressure-and-ownership.md)
and the [private whole-session test](../../crates/bin/manifold-daemon/tests/audio_baseline.rs)
establish the relevant behaviour. Revisit if real frontend demand cannot
meet §1.2 through these leases or requires a separate transport.

### Output dashboard amendment

The requested live output graphs extend demand to the explicit Audio and
output views (§6.2, §10.4). Each unique output shares the existing meter
lease. Closing the view releases its demand. Surface snapshots use their
own per-binding watches. Microphone measurement still requires opt-in.
