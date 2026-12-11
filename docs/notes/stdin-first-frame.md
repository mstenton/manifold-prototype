# Piped input and the first frame (§1.2)

## Before

`core()` read all of standard input before building Core, so the first frame
waited for the whole producer. Measured with `manifold-cli`, whose
`core_construct_us` includes that read:

| producer delay | first output |
|---|---|
| none | 0.16 ms |
| 0.3 s | 300 ms |
| 1 s | 1000 ms |

The budget is the first hundred milliseconds. A `find /` or a slow script
spent all of it on the producer and then some.

## Decision

The Integrator reads on its own thread from the first moment `core()` runs, so
the rest of construction overlaps with the read. The first frame waits at most
`FIRST_FRAME_GRACE` (25 ms) for the input to end. Past that it shows what has
arrived and the rest follows through the whole-listing lease (§7.1).

25 ms because a fast pipe, a file, or `cat` finishes inside it, so the usual
invocation still opens with a whole listing and nothing flashes in afterwards,
and because Wayland's first frame is about 10 ms empty and 56 ms with a query
(`latency-baseline.md`), which leaves room under 100 ms. A slow producer pays
the grace once, not its runtime.

## After

Measured on `manifold-raw` under a pseudo-terminal, release build, median of
15 runs, one-shot to the first frame:

| input | before | after |
|---|---|---|
| 1 line | 0.9 ms | 0.9 ms |
| 1 000 lines | 1.6 ms | 2.0 ms |
| 100 000 lines | 47.0 ms | 52.6 ms |
| 1 000 000 lines | not measured | 55 ms |

A producer that stays open: the first line shown at 27 ms, the next, written a
second later with no key pressed, about 110 ms after it was written (Core's
100 ms re-run floor, §7.1).

The 100 000-line cost is about 6 ms more than before: the read thread and a
copy of each line across the source boundary. Under budget; not optimised.

## Not measured

- The same on `manifold-wayland`. The raw Frontend has no surface, so this is
  Core and the Provider, not paint.
- A listing that keeps growing while being searched on every keystroke. Each
  re-run filters every line and clones the matches before Core cuts them to its
  result budget (`search_limited`); that is O(lines) per re-run and may matter
  past a million lines.
