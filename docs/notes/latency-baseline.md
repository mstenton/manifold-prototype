# Latency baseline

Re-measured with the §1.2 harness against the files Provider. **The
previous external figure of ~1201µs is superseded** — it was measured
with a shell-loop wrapper around the whole process, which included
shell startup in the timed interval. This revision uses `hyperfine`
with `--shell=none` (`-N`) instead, which execs the binary directly and
removes that overhead from the measurement. A silently revised baseline
is worse than one that documents its revision, so this file says so
plainly rather than quietly swapping the number.

These numbers are still **a floor for an incomplete pipeline, not a
claim that the §1.2 budget is met** — the budget is about a complete
first frame, and this binary does not yet draw one.

## What the binary did at the time of this measurement

`manifold-cli`, run with `MANIFOLD_PROVIDER=files` and no query
argument, lists `$HOME` (roughly 35 entries on this machine — 36 at
last count) through the files Provider, converts every resulting Item
to a CardSpec, and prints them with the CLI Frontend. Specifically
absent:

- No font loading, no shaping, no compositor — the CLI Frontend is
  `println!`, nothing resembling a real render path.
- No Adapter ever bids — zero Adapters are constructed, so §7's
  capability-bidding stage does not execute at all.
- No sectioning, no config load, no theme resolution.
- Only one Provider runs per invocation (`MANIFOLD_PROVIDER` selects
  exactly one) — Core's provider-merge step (§10.6, noted as a gap in
  `manifold-core` and detailed in `docs/notes/ordering-gap.md`) still
  never runs, because there is still nothing to merge.

Whatever these numbers are, they are the cost of *less* than the real
first frame, and will grow as the missing pieces are added. That is
expected and is the reason this harness exists now rather than after
the pipeline is complete.

## Machine

- CPU: AMD Ryzen 5 7600X 6-Core Processor (12 logical CPUs, SMT on)
- RAM: 30 GiB
- Kernel: `7.1.5-zen1-2-zen` (`Linux monolith 7.1.5-zen1-2-zen #1 ZEN SMP PREEMPT_DYNAMIC`)
- Distribution: Arch Linux (rolling)

## Commit and command

- Commit: `61c5e02` (`vocab: Identity — a byte-safe newtype for
  Item::identity (§3.2, §12.4)`) — HEAD at the time this measurement was
  taken. This note is added on top of it, so the commit that actually
  carries this file has a different hash; nothing compiled changes
  between the two, only this markdown file exists at the later one.
- Date: 2026-07-31
- Binary: `cargo build --release -p manifold-cli`, i.e. an optimised build.
- External command measured, exactly:
  ```
  MANIFOLD_PROVIDER=files hyperfine --warmup 10 --min-runs 50 -N './target/release/manifold-cli'
  ```
- Internal per-stage command, run in a loop (`hyperfine` reports process
  wall-clock, not the harness's internal checkpoints, so the per-stage
  numbers still come from repeated direct invocation):
  ```
  MANIFOLD_TIMING=1 MANIFOLD_PROVIDER=files ./target/release/manifold-cli >/dev/null
  ```
  run 60 times, first 10 discarded as warmup, median taken over the
  remaining 50.

## Why `-N` matters, and what it changed

`hyperfine` without `-N` runs the command through `sh -c`, so every
measured iteration pays for a shell fork/exec in addition to the binary
itself — noise from something this harness is not measuring. Run
side by side on this machine, same binary, same input:

| | mean | σ |
|---|---|---|
| without `-N` (through a shell) | 476.7µs | 121.1µs |
| with `-N` (`--shell=none`, direct exec) | 499.1µs | 60.6µs |

**The standard deviation roughly halved** — from ~121µs down to ~61µs
— once shell overhead was removed from the timed interval. That
tightening is *why* the `-N` figure below is the one this file trusts:
a measurement whose spread comes from a fork/exec it doesn't care about
is measuring the wrong thing precisely, even if its mean looks
plausible.

## Numbers

External, `hyperfine --warmup 10 --min-runs 50 -N`, `MANIFOLD_PROVIDER=files`,
5887 runs:

| | Value |
|---|---|
| Mean | 499.1µs |
| Standard deviation | 60.6µs |
| Range | 421.2µs – 761.4µs |

`hyperfine` reports mean and standard deviation, not a median, so this
section departs from this file's earlier median-only rule for the
external figure specifically — mean ± σ is what the tool gives, and
re-deriving a median from `hyperfine`'s raw per-run data was out of
scope here. The internal per-stage numbers below are still medians, for
the same reason as before: one slow run (a scheduler hiccup, a page
fault) drags a mean and does not move a median.

Internal, from the harness (`MANIFOLD_TIMING=1`), median of 50 runs
(60 run, first 10 discarded), microseconds, **stdout redirected to
`/dev/null`**:

| Interval | Median (µs) | Min | Max |
|---|---|---|---|
| process start → Core constructed (incl. registration) | 41 | 38 | 63 |
| Core constructed → providers searched | 20 | 18 | 29 |
| providers searched → CardSpecs built | 1 | 1 | 1 |
| CardSpecs built → frontend finished | 15 | 15 | 26 |
| **Total (process start → frontend finished)** | **78** | 75 | 119 |

## stdout matters: `/dev/null` vs. a real destination

The internal numbers above were taken with stdout redirected to
`/dev/null`. This is not a neutral choice — writing to a null device is
cheaper than writing anywhere a kernel actually has to move bytes
somewhere, and `frontend_render_us` is the interval that pays for it. A
30-run comparison on this machine, same binary, same input, differing
only in where stdout went:

| stdout destination | `frontend_render_us` median |
|---|---|
| `/dev/null` | 15µs |
| piped to a capturing process (not a null device) | 22µs |

That is roughly a 45% increase in the render interval alone from
writing somewhere real instead of discarding the output — on ~36 short
lines. **The numbers recorded in this file's table use `/dev/null`**,
which means `frontend_render_us` here is a floor for this interval, not
a representative figure for an interactive terminal, which would need
to move those bytes through a pty and a real renderer and should be
expected to cost more, not less.

## Reading these numbers

The harness's four checkpoints still cover only what happens **inside
`main`, after it starts running** — process creation, dynamic linker
work, and process teardown fall outside every checkpoint the harness
has, the same gap noted in the previous version of this file. The
internal total (78µs median) is well under the external mean (499.1µs),
consistent with that gap still existing; this revision did not close it,
it only replaced a noisier way of measuring the outside with a less
noisy one.

Compared to the previous (stdin, superseded) measurement, every internal
interval grew: `core_construct_us` roughly doubled (19µs → 41µs, now
actually reading a directory instead of nothing), `provider_search_us`
grew sharply (1µs → 20µs, now doing real matching over ~36 entries
instead of trivial pass-through), and `frontend_render_us` went from 0
to 15µs (now printing ~36 lines instead of a handful). None of this is
surprising — it is the same trend already noted when the files Provider
was first measured — and the total remains far under the 100ms budget.

## Wayland first frame

The first working Wayland Frontend was measured on 2026-08-04 against the
same files Provider, after `cargo build --release -p manifold-wayland`:

```
MANIFOLD_PROVIDER=files MANIFOLD_WAYLAND_ONESHOT=1 hyperfine --warmup 10 --min-runs 50 -N './target/release/manifold-wayland'
```

`MANIFOLD_WAYLAND_ONESHOT` is a measurement-only exit: it waits for the
compositor's first frame callback after the first `wl_shm` attach, then exits.
It does not change interactive operation. Hyperfine completed 92 runs; the
median of its recorded samples was **31.428ms** (mean 31.7ms, standard
deviation 1.2ms, range 30.3ms to 35.5ms). This includes the explicit
cosmic-text fonts, the maximum-size pre-touched double `wl_shm` pool, layer
surface configuration, Core's files result set, and the first rasterized Entry
and cards. It is a first-frame measurement, not a claim about steady repaint
or input latency.

## MIME classification

2026-08-07, after the files Provider started loading the system MIME index at
construction. The isolated classifier measurements are recorded in
`file-classification-measurement.md`: building the hashed `globs2` and
`subclasses` index took **1.246ms** median, and its warm per-path lookup cost
was **0.339us**. This implementation uses that measured extension map,
basename map, and short fallback rather than revisiting every glob per path.

The end-to-end first-frame protocol above was repeated after the change:

```
MANIFOLD_PROVIDER=files hyperfine --warmup 10 --min-runs 50 -N './target/release/manifold-cli'
```

Hyperfine completed 1,400 runs: **2.5ms ± 0.2ms** (range 2.1ms-3.1ms). This
includes process setup, MIME-index construction, the fresh root listing, and
CLI output. It remains a floor for a complete first frame, as described above,
but the measured classifier costs are within §1.2's 100ms constraint.

### Type Modifier filter correction

2026-08-08 measurement over the completed live `$HOME` walk, using 20 searches
for `a` with `#lua` active. The index was live and varied slightly while the
debug runs were taken: 105,686 paths before and 105,793 after. They measured
**1,601.679ms/search before** and **48.663ms/search after**. The optimized
test binary subsequently measured **12.149ms/search** over 105,807 paths.

The former number was not the 0.339us indexed lookup measured above. The
filter classified every path and then traversed the MIME subclass DAG with a
new visited `HashSet` per path. A first cache-only attempt still spent
1,511.437ms/search because paths without a known extension entered the
allocating fallback glob matcher. The final path loop only probes the resolved
Modifier's extension set; DAG expansion happens once per opaque `ModifierId`
and is cached for the Provider's process lifetime. The cache is keyed by that
id and needs no invalidation because the MIME database is loaded once per
invocation.

## Interaction baseline revision

2026-08-30, release measurements were repeated before the result-path
subtractions. Raw is the primary figure: its one-shot mode exits after the
first `present_and_report` flush, so it includes construction, Provider work,
Core presentation, and terminal writes without Wayland surface setup or font
loading. `MANIFOLD_RAW_ONESHOT=1` is measurement-only and does not alter the
interactive loop. The command was run with `hyperfine --warmup 10 --min-runs
200 -N`; percentile figures below are calculated from its exported samples.

| Flow | p50 | p95 | p99 | max | Budget |
|---|---:|---:|---:|---:|---:|
| Raw, Files first visible frame | 2.519ms | 2.909ms | 3.090ms | 4.288ms | p95 < 5ms, hard 10ms |
| Raw, Files + Repository + Music, query `a` | 125.679ms | 132.812ms | 134.975ms | 145.408ms | p95 < 5ms, hard 10ms |
| Wayland, Files + Repository + Music, query `a` | 254.882ms | 286.420ms | 297.184ms | 308.397ms | p95 < 50ms, hard 100ms |

The earlier multi-Provider Wayland comparison was invalid. An unscoped empty
query with more than one Provider takes `Core::render_scope`'s global-prompt
branch and returns no items, so it measured an empty Selection View rather
than cross-Provider rendering. The corrected command sets
`MANIFOLD_INITIAL_QUERY=a` before the first presentation. This is also
measurement-only: it prepopulates the Entry through Core before the frontend
starts, while process startup and query work remain inside the timed process.

The corrected multi-Provider raw result exceeds the raw budget by more than an
order of magnitude. This baseline observed the existing Files search wait and
Music source timeout in that path. They are Phase 2 work and remain unchanged;
the Phase 1 measurements must distinguish their fixed cost from the list-card
multipliers targeted there.

The requested PTY route was calibrated separately:

```
hyperfine --warmup 10 --min-runs 200 -N 'script -q -e -c true /dev/null'
```

On this host `script` alone has a 20.7ms floor, already four times the raw
first-frame budget. The raw one-shot measurement therefore bypasses terminal
mode setup but retains the real `RawFrontend::present` writes and flush; the
PTY wrapper's fixed latency is reported rather than attributed to Manifold.
