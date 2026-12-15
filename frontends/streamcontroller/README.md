# Manifold for StreamController

Development source for StreamController 1.5.0-beta.16. No installer runs
from this directory. The plugin needs the current user's Manifold socket
and Pillow. Host and Flatpak access still need hardware acceptance.

Copy this directory to `org_manifold_Surface` in StreamController's plugins
folder and restart StreamController.

## What it offers

Each kind of control is one row of `domains.py`: what the daemon calls it,
what it is called on the deck, the family it belongs to, and the gestures it
understands. Audio provides Output, Input, Player, Last playing and Balance.
System adds Metric on keys and dials. Choose a category, optionally narrow by
device, then choose a measurement and press Add. Browsing leaves the saved
selection alone. Use Customise to change one saved reading. Touch cycles
through the saved list on a dial. Press a key to cycle its readings.
Tiles use the host input dimensions and have a settings preview. If an
existing tile stays blank, check the host image assignment and any custom
media on that key. The plugin requests the daemon's measure feature
automatically. A working System worker must be installed beside the daemon.

The graph keeps 60 samples while visible and leaves gaps for unavailable
values. Range overrides use native units (thousandths for ratios, millidegrees
Celsius, bytes, bytes per second, kHz, microwatts). The default maximum of
zero selects automatic scaling. Disconnected actions discard history.

Files, in the order a change usually touches them:

| File | Owns |
|---|---|
| `domains.py` | The controls and their operations |
| `prefs.py` | Where a look setting comes from, and its limits |
| `config.py`, `ui.py` | The settings pages and their widgets |
| `main.py` | Binding while visible, metering, running operations |
| `dial.py` | Drawing the dial LCD |
| `bridge.py`, `client.py` | The one shared connection to the daemon |
| `migrate.py` | Moving pages saved with the old gestures |

## Using it

Open the plugin's own settings page for defaults every action starts from:
the name font (StreamController's font chooser), bar size and shape, meter
options, the default dial step and the colours. It also shows whether the
daemon is connected.

Every action's settings have the same sections in the same order:

- **Target** lists what it controls in cycle order. Available targets are found
  as the page opens and listed under Add; Refresh looks again. Move up, Move
  down and Remove act on the Active target. Up to 16.
- **Customise** chooses what the sections below edit: the whole action, or one
  saved target. Each row shows the value that applies there. Reset removes
  only that level's override, so the value falls back to the level above.
- **Name and icon.** The icon comes from StreamController's own asset manager,
  which keeps its own copy, so the picture stays when the original moves.
- **Controls.** The dial step, from 0.001 to 100 percent.
- **Display** and **Colours.**

A look setting is resolved from the built-in default, then the plugin page,
then the action, then the target, with the most specific winning.

## Gestures

Each operation is a StreamController event assigner, so the host's input
editor is the only place a gesture is mapped. Open an action's input editor and
choose what each physical event does. Operations without a default event, such
as Shared bus mute and Reset clipping indicator, are there to be assigned.

Pages saved with the older five gestures (key, press, left, right, touch) are
converted when the action loads: what each event ran is kept, and the old
gesture settings are removed from the action.

On a volume control the key or dial press toggles mute. The player uses play
or pause and previous or next. Touch cycles targets.

The shared worker only restores visible bindings after disconnect. A lost
invocation may already have taken effect. The worker discards outstanding
gestures on disconnect. An unavailable saved target remains selected.

## Input monitoring

Select the desired input first. In Monitor stream, choose a stream and press
Use to associate an existing playback stream with this input. Only streams
with a declared application identity qualify. Assign Toggle monitoring to a
gesture (it defaults to a long touch). The Monitor label identifies the
active control. Mute and dial changes act on the stream. After five idle
seconds, or a second toggle, the microphone is selected again. Missing or
ambiguous matches disable the control. No loopback is created and the shared
output is never substituted.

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

Visible output dials meter by default. Turn Live meter on or off in Display,
for the whole action or one target. Microphones require explicit opt-in. The
activity bar stays inside the volume range. White marks the peak held for
250 ms on dials and 400 ms on keys. A red edge marks clipping on dials for
650 ms. Turn on the latch and assign Reset clipping indicator to a gesture to
keep the indicator until reset. Changing targets or hiding the control clears
it. Missing measurements leave normal controls usable.

## Shared media volume

Select a player, then use Shared volume bus to choose a virtual output and
press Use. Assign Shared bus volume up and down to the dial directions, and
Shared bus mute to a button. These controls affect every stream on that
virtual output. Clear removes the association. Missing buses leave transport
available and bus gestures unavailable. There is no fallback to the default
sink.

Switch playback / volume (a long touch by default) selects the explicit bus
for five seconds after the last gesture. While selected, next and previous
adjust gain and play/pause toggles bus mute. A second press returns
immediately. Missing buses never redirect those gestures to player playback.

## Tests

From the repository root, build the private test binaries and run the tests.

```sh
cargo build --offline -p manifold-daemon -p manifold-integrator-pipewire
scripts/audio-private python3 -B scripts/test_audio_surface.py
python3 -B scripts/test_surface_frontend.py
python3 -B scripts/test_surface_settings.py
```

The socket tests require disposable PipeWire, WirePlumber, Pulse and D-Bus
services. The frontend test substitutes host callbacks and exercises Pillow.
The settings test builds the real pages with GTK 4 and Adwaita and a
stand-in host. None of them installs the plugin or opens a physical device.
