# Manifold for StreamController

Development source for StreamController 1.5.0-beta.16. No installer runs
from this directory. The plugin needs the current user's Manifold socket
and Pillow. Host and Flatpak access still need hardware acceptance.

Select Output, Input or Player. Choose Find, pick a target and press Add.
Repeat in cycle order. Each action saves its own opaque selectors, active
index and display preferences. The initial dial step is 2.5 percent.
Values down to 0.001 percent are accepted. Touch cycles locally. On a
volume control the key or dial press toggles mute. The player uses play
or pause and previous or next. Reopen configuration after binding to see
the current gesture choices.

The shared worker only restores visible bindings after disconnect. A lost
invocation may already have taken effect. The worker discards outstanding
gestures on disconnect. An unavailable saved target remains selected.

From the repository root, build the private test binaries and run the tests.

```sh
cargo build --offline -p manifold-daemon -p manifold-integrator-pipewire
scripts/audio-private python3 -B scripts/test_audio_surface.py
python3 -B scripts/test_surface_frontend.py
```

The socket tests require disposable PipeWire, WirePlumber, Pulse and D-Bus
services. The frontend test substitutes host callbacks and exercises Pillow.
Neither test installs the plugin or opens a physical device.

## Input monitoring

Select the desired input first. In Existing monitor playback stream, use
Find and Use to associate an existing playback stream with this input.
Only streams with a declared application identity qualify. Touch enters
monitoring mode unless you already assigned that gesture. The Monitor
label identifies the active control. Mute and dial changes now act on the
stream. After five idle seconds, or a second mode gesture, the microphone
is selected again. Missing or ambiguous matches disable the control. No
loopback is created and the shared output is never substituted.

## Balance

Create and capture the pair under `@audio #balance` first. Bind each page
copy to the same named pair. Turn to adjust position, press to centre and
assign Restore to a gesture to reapply the saved position explicitly.
See [the balance controls](../../reports/audio-pressure-and-ownership.md).

The Last playing action follows an unambiguous start or resume during
visible demand. Choose it while one player is active. A paused selection
survives while watched. Hiding the last holder clears history. No paused
player is guessed after a fresh connection.

## Activity meters

Visible output dials meter by default. Change this per target in action
settings. Microphones require explicit opt-in. The
activity bar stays inside the volume range. White marks the peak held for
250 ms on dials and 400 ms on keys. A red edge marks clipping on dials for 650 ms. Enable the latch and assign Reset clipping
to a gesture to keep the indicator until reset. Changing targets or hiding
the control clears it. Missing measurements leave normal controls usable.

## Shared media volume

Select a player, then use Find and Use under Shared volume bus. Assign
Shared bus level to the dial directions or Shared bus mute to a button.
These controls affect every stream on that virtual output. Clear removes
the association. Missing buses leave transport available and bus gestures
unavailable. There is no fallback to the default sink.

For migrated media controls, Switch playback / volume selects the explicit
bus for five seconds after the last gesture. While selected, next and
previous adjust gain and play/pause toggles bus mute. A second mode
gesture returns immediately. The original host assignments determine
which physical gesture enters this mode. Missing buses never redirect
those gestures to player playback.

In Appearance, adjust icon visibility, title size, accent and bar height.
Live meter has a switch for each target, plus peak visibility and clipping
options. Turn off the volume fill for an activity-only display.

Search available targets with Find, then Add. Active target selects a
saved item for Move up or Remove. Appearance includes corner radius,
border, track colour and independent activity and peak controls.

Expand Individual target settings and select a mix to override its name,
dial step, colours or icon. Choose image accepts PNG, JPEG and WebP.
Clear an override to use the action default. Keep the image at its path.
