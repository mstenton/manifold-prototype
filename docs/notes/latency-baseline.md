# Latency baseline

First measurement taken with the §1.2 harness, recorded so later changes
have something to be compared against. These numbers are **a floor for
an incomplete pipeline, not a claim that the §1.2 budget is met** — the
budget is about a complete first frame, and this binary does not yet
draw one.

## What the binary did and did not do

At the commit below, `manifold-cli` reads standard input, runs it
through exactly one Provider (the stdin Provider), converts matching
Items to CardSpecs, and prints them with the CLI Frontend. Specifically
absent:

- No font loading, no shaping, no compositor — the CLI Frontend is
  `println!`, nothing resembling a real render path.
- One Provider only; Core's provider-merge step (noted as a gap in
  `manifold-core`) never runs because there is nothing to merge.
- No Adapter ever bids — zero Adapters are constructed, so §7's
  capability-bidding stage does not execute at all.
- No sectioning, no registry contents (the stdin Provider registers
  nothing), no config load, no theme resolution.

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

- Commit: `00e5797` (`core, cli: latency harness for the §1.2 budget`) —
  the binary measured below was built from the working tree that became
  this commit, before this note existed; adding a markdown file changes
  nothing compiled, so the measured binary is exactly what this commit
  builds.
- Date: 2026-07-31
- Binary: `cargo build --release -p manifold-cli`, i.e. an optimised build
- Command measured: `manifold-cli doc < input.txt`, with `MANIFOLD_TIMING=1`
  set for the runs that captured per-stage numbers, unset for the
  external wall-clock runs. `input.txt` was 50 lines from `ls -la
  /usr/bin | head -50`, a fixed file kept constant across all runs.

## Tooling

[`hyperfine`](https://github.com/sharkdp/hyperfine) is not installed on
this machine. Numbers below come from a 60-iteration shell loop, with
the first 10 discarded as warmup (cold page cache is not the case that
matters for a launcher invoked fifty times a day) and the **median**
taken over the remaining 50. No mean is reported anywhere in this file:
one slow run drags a mean and does not move a median, and a slow run —
a scheduler hiccup, a page fault — is exactly the noise a baseline
should not encode.

## Numbers

Per-stage, from the harness (`MANIFOLD_TIMING=1`), median of 50 runs,
microseconds:

| Interval | Median (µs) | Min | Max |
|---|---|---|---|
| process start → Core constructed (incl. registration) | 19 | 16 | 28 |
| Core constructed → providers searched | 1 | 1 | 25 |
| providers searched → CardSpecs built | 0 | 0 | 0 |
| CardSpecs built → frontend finished | 0 | 0 | 0 |
| **Total (process start → frontend finished)** | **21** | 18 | 44 |

External wall-clock, process launch to exit (`date +%s%N` around the
whole invocation, `MANIFOLD_TIMING` unset), median of 50 runs:

| | Median (µs) |
|---|---|
| Full process (exec → exit) | 1201 |

## Reading these numbers

The harness's four checkpoints cover only what happens **inside `main`,
after it starts running** — they do not cover process creation,
dynamic linker work, or process teardown, all of which happen outside
every checkpoint the harness has. The roughly 1.18ms gap between the
external wall-clock median (1201µs) and the internal total (21µs) is
that outside-all-checkpoints cost — OS process creation and exit, not
this program's logic. §1.2's hundred-millisecond budget is a wall-clock
budget from the user's perspective, so that gap is real cost against it
even though nothing inside this codebase currently measures it.

`Core constructed → providers searched` has by far the widest spread
(1–25µs against a 1µs median) — a single outlier run, almost certainly a
scheduling artifact, not a stage that is inherently variable at this
size of input.
