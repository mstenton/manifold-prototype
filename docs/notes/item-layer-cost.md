# What opening an item Layer costs (§1.2)

Measured with `crates/core/tests/item_layer_cost.rs`, release build, on this
machine, warm page cache. Each figure is Tab (or ShowActions) plus the render
that draws the Layer's panel, actions and related cards, then Backspace, 200
times: median and 95th percentile in microseconds. It is the Core and Provider
cost only: no font shaping, no drawing, no compositor.

| item Layer opened on | p50 | p95 |
|---|---|---|
| a small text file | 20 µs | 26 µs |
| a text file at the 1 MiB line-count limit | 77 µs | 96 µs |
| a text file past the limit (lines not counted) | 17 µs | 22 µs |
| a directory of 10 | 20 µs | 26 µs |
| a directory of 2,000 | 141 µs | 152 µs |
| a directory of 10,500 (counted to 10,000) | 680 µs | 703 µs |

`ShowActions` is used for directories, since Tab enters a container.

A game's Layer also asks the library's catalog for genres and collections: the
first read in a process was 8.5 ms, a repeat 38 µs (the Integrator keeps it).
Nothing else on the home screen asks for the catalog, so this is paid once, on
the first game Layer opened.

## What this does and does not say

- The caps (10,000 entries counted, 1 MiB of lines) hold the worst case under
  a millisecond when the data is cached. They were chosen before measuring and
  are not tight; they could be several times larger.
- **Cold cache is not measured.** A first stat or read of a file or directory
  not in the page cache costs a disk access, which this harness cannot show.
  The counts bound the amount of work, not its latency.
- The artwork fetch is separate: `docs/notes/item-layer-picture.md`.
- Opening is a sixth of a millisecond for ordinary items. The thing to watch is
  the draw, which `renderer-measurement.md` covers and this does not.
