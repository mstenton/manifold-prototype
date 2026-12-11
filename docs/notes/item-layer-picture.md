# The item Layer's picture (§9.4, §1.2)

`Provider::picture` is asked once when an item Layer opens, through the same
`SourceAccess` a search uses. For a library song the mpd Integrator fetches the
cover (`albumart`, else `readpicture`) on its worker and caches the file by
song, under `$XDG_RUNTIME_DIR/manifold/artwork/`. Core waits the Integrator's
existing `SOURCE_WAIT` (20 ms) and no longer.

## Measured

Five library songs on this machine, against the running server, cold and
warm, fetching only (no decode, no draw):

| | first fetch | repeat |
|---|---|---|
| embedded picture (`readpicture`, ~137 KB) | 31.5 ms | 1.8–2.2 ms |
| cover file (`albumart`, ~207 KB) | 0.5 ms | 0.5 ms |

So a cold embedded picture can overrun the 20 ms wait. When it does the Layer
opens with the glyph; the worker finishes anyway, and `Err(TimedOut)` is not
remembered, so reopening the Layer finds the file. This is the accepted cost
rather than blocking the Layer for the slowest case. If it proves noticeable the
remedy is to push the finished picture to the open Layer as a bound value
(§6.2), which this does not do.

Not measured: decoding and drawing the picture, which the Frontend already does
for the now-playing panel.

## Not covered

A song in the queue is named by the player's own id, which the library cannot
look a picture up by, so a queue entry shows its glyph.
