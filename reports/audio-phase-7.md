# Policy controls in a private session

Use `@audio #settings` to inspect the current, default and saved values
published by WirePlumber. Only this view asks the confined worker for
settings metadata. Ordinary output searches skip policy discovery.

The allowlist covers headset switching, pause on removal, ALSA and Bluetooth
mute on removal, mono, default and device restoration, stream restoration,
moving and following defaults, and bounded duck level when advertised.
An unrecognised type, key, range or insufficient access leaves the row
read-only. Missing or ambiguous metadata cannot authorize a write.

Session changes and reset affect the current value. Save copies the
current value to WirePlumber's persistent metadata. Forget removes the
override independently. The private integration test changed pause on
removal, saved false, reset to true and confirmed both values with wpctl.
After replacing the private WirePlumber child, false returned. The retired
handle failed and a fresh handle removed the override. Schema tests cover
unknown keys, type mismatch, invalid numbers and bounds.

Use device choices for advertised profiles and ports. The metadata view
does not infer codec selection or ordering from profile names. Device
priority, independent channel controls, stereo remapping, custom ceilings
and amplification preferences remain unavailable through this view.
No policy files were installed and no desktop settings were changed.

The private worker also rejected duck level above full scale, accepted
50 percent and restored its default. This verifies metadata, without
claiming audible attenuation under an inactive role policy.

## Read-only diagnostics

`@audio #paths` shows adjacent nodes in both directions, including
processors. Each row uses a snapshot generation and serial. Parallel links
between the same nodes count once. A destination with multiple distinct
direct sources is marked shared. Returning to the starting node marks a
cycle, which alone cannot establish audible feedback. Each direction
lists up to 16 neighbours and counts any additional ones. No level or route
controls are attached. Tests cover disconnected nodes, parallel channels,
fan-in and a cycle. The private daemon and a 120-column raw terminal
both rendered the settings and paths views.

## Verification

Eleven isolated release samples measured median cold and warm output
frames of 14.654 and 0.816 ms, a player frame of 2.107 ms and mute
invocation of 0.566 ms. Against Phase 1, warm frames rose 50 µs and mute
rose 37 µs. Cold output and player frames improved slightly. Idle daemon
RSS held at 20,316 KiB over five seconds with zero additional CPU ticks
and 55 voluntary switches. These counters exclude workers.

At 705042a the clean checkout passed formatting, strict all-target Clippy
and 1,156 all-feature workspace tests with 21 ignored. The private native
and daemon tests ran separately. The latter verifies that visible empty
and partial microphone searches create no tap before an exact selection.
