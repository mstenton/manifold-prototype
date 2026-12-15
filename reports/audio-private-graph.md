# Isolated graph trial

The PipeWire Integrator's `private_graph` example is excluded from the
desktop daemon. It previews a bounded JSON template without contacting
a server. Apply runs only in a disposable fixture. To reproduce, build
the example, inspect its preview and run the isolated checks.

```sh
cargo build --offline -p manifold-integrator-pipewire --example private_graph
target/debug/examples/private_graph scripts/audio-graph-fixture.json
scripts/audio-private target/debug/examples/private_graph scripts/audio-graph-fixture.json --apply
scripts/audio-private python3 -B scripts/test_audio_graph.py
scripts/audio-private env CARGO_HOME="$HOME/.cargo" cargo test --offline -p manifold-integrator-pipewire --example private_graph -- --include-ignored
```

The example accepts up to eight mono or stereo virtual sinks. The fixture
connects Music to Mix with passive links and routes synthetic silence to
Music by application and Chat by role. Add `"swap_inputs": ["mix"]` to
swap the stereo link. Only matching channels on owned buses qualify.
Repeated names, conflicting policies, occupied destinations, feedback
loops, retired object serials and changed port identities are rejected.
The supplied file persists the rules. Execution is explicit and temporary.
No resident process watches other applications.

A first trial briefly linked the requested client before policy disconnected
it. The synthetic clients now prohibit fallback, movement and reconnection.
The verifier checks their destinations again after 300 ms. The test observes
all three buses and both playback clients through pw-dump, then compares
the external fixture's serial after normal removal, forced owner loss and
recreation. No external node is removed. The owner holds only non-lingering
proxies. On forced exit the clients may report a lost target.

This does not establish desktop policy safety, persistent routing across
desktop restarts, effect-chain management, configurable graph clocks or
automated ducking. Those remain open.
