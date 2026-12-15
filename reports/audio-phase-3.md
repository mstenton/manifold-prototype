# Player state and related volume subjects

Player transport remains available even if desktop metadata, stream routing
or the PipeWire service is missing. Player-native volume actions change
the player's Volume property. Related stream and bus items use volatile
relations (§13.3) and their own controls. No transport action is attached
to a bus. The player owner and desktop association are fresh premises,
and the native worker recomputes automatic targets before dispatch.

The browser fixture checks two playback streams using one shared virtual
bus, divergent destinations, an absent link and a hardware output. An
automatic match requires the declared application key. A single matching
stream may be controlled independently. Bus eligibility requires the same
single virtual first sink on every eligible stream. Duplicate players with
the same desktop key cannot establish a unique match. A saved target that
cannot resolve remains configured and does not select a default.

Example preferences for a private configuration follow. The key is the
declared desktop entry. An exact output key explicitly selects a shared
destination. Other supported values are player, stream and bus.

```toml
[audio]
local_artwork = true

[audio.targets]
"org.example.FixturePlayer" = "output:manifold_fixture"
```

Local artwork is optional. The Integrator accepts bounded local PNG, JPEG
and WebP input and writes thumbnails to its private runtime cache. The
fixture verifies local decoding, size reduction, URL rejection and invalid
input fallback. The default has no remote retrieval. Legacy opt-in remote
downloads and user override migration remain outstanding.

`@audio #last` selects the most recent unambiguous start or resume seen
while leased. A missing owner, tied initial players or no history produces
no match. Last-playing history resets on release. The progress gauge has a
text fallback. A private natural transition emitted a zero seek while the
property still held 30 seconds. The seek won. Reproduce with
`scripts/audio-private env CARGO_HOME="$HOME/.cargo" cargo test --offline -p manifold-integrator-mpris seek_signal -- --ignored`.
A separate delayed fixture covers owner replacement and late transport effects.

At e1f5ea6 the clean checkout passed rustfmt, strict Clippy and 1153 tests
with 21 ignored. The working tree with unrelated presentation edits passed
1154 tests. Private daemon and PTY checks passed. The isolated in-process
budget measured 45 µs first global frame and 6.885 ms cold letter search.
Physical players, hardware presentation and remote artwork were not tested.
