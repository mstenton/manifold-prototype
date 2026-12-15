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
