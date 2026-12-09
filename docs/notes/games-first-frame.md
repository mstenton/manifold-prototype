# Games home: first-frame cost (parked)

Measured with the process exiting at the first frame callback (§1.2).

| Scenario | First frame |
|---|---|
| Empty global home | 8.9 ms |
| Repository | 10.2 ms |
| Games, with art | 20.7 ms |
| Games, without art | 21.9 ms |
| Alt+Tab | 11.9 ms |

## Correction to earlier numbers

`MANIFOLD_WAYLAND_ONESHOT` exits by setting `closed`, which adds about 24 ms
of wait after the first frame. Earlier oneshot figures (games 45 ms, files
20 ms, empty 10.5 ms) include it. They compare fairly with each other only
as a rough ordering, and are not what a person sees. The oneshot exit path
should exit at the frame callback, or the numbers should be read with that
offset in mind.

## Where the ~12 ms over an empty home goes

- Core: about 5 ms (construct 3 ms, first frame 2 ms).
- First paint: about 6 ms from configure to the first commit (nine rows,
  glyph washes, text shaping).
- A second draw, about 4.5 ms, precedes the frame callback. Its trigger is
  not yet known: re-layout at the real width after the first configure, or a
  thumbnail arriving.
- Cover art is not the cost: without it the time was not lower.

## Options, cheapest first

1. Find and skip the redundant second draw. Helps every provider.
2. Cache shaped text per row. Gain unmeasured.
3. Leave it: 21 ms is a fifth of the budget.
