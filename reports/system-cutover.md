# Monolith Status cutover · 16 December 2026

The user confirmed the dial, reported a blank key and authorised migration.
StreamController had saved a null image owner for the CPU action. Its media
API ignores unowned frames. The migrated key owns its image. On insertion,
the plugin also repairs a new sole Metric action on an unowned key with no
custom asset. It uses the host input dimensions and offers a key preview.

| Default key | Result |
|---|---|
| 1x1 | Existing CPU graph, image assignment restored |
| 2x0 | Empty graph with its saved processor icon and appearance |
| 2x1 | GPU usage graph |
| 3x0 | Memory amount |
| 3x1 | GPU memory amount |

The host was closed for the swap. Home Assistant and Steam matched their
backups byte for byte. All dials and other keys were preserved. The host
loaded five Metric actions on Default. Four configured readings returned
valid samples after stopping and disabling monolith-status.service. The
Status plugin was archived outside the active plugin directory. Its binary,
unit and settings were retained. No live page refers to Status.

All 19 callback, 20 GTK and 3 private socket tests passed. Synthetic key
tests cover 72, 80, 96, 120 and 144 pixels. No physical inspection of the
corrected keys has been performed by the assistant.

## Rollback

The backup is `~/.local/state/manifold/status-cutover-dtjldycd`. Its
`switch.py --check` verified the rollback copies and current migrated page.
Running `python3 -B ~/.local/state/manifold/status-cutover-dtjldycd/switch.py --restore`
would stop the host, restore the previous Default page and both plugins,
enable and start Status and restart the host. It refuses if the migrated
page or plugin files have changed. The restore was not run on the live Deck.
