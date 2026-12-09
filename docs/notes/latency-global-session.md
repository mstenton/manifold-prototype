# Latency: the global session (§1.2)

Supersedes the *scope* of `latency-baseline.md`, which measured one Provider
through the CLI before `wiring` existed. This measures the path the
launcher actually takes: `wiring::core()`, `wiring::begin`, `set_buffer`.
It stops at Core's presentation. **Window creation, font loading and
drawing are not in these numbers** (see `renderer-measurement.md`), so this
is not a claim that the 100 ms first frame is met.

## Harness

`crates/bin/wiring/tests/latency.rs`, `#[ignore]`d, one launch per process
(Files starts a background walk at construction, so many Cores in one
process measure walks competing, which an early version of this harness
did, and it overstated keystroke cost by about 5x). Sampled as separate
processes, median reported:

```
cargo test --release -p manifold-wiring --test latency --no-run
for i in $(seq 15); do <test binary> --ignored --nocapture; done
MANIFOLD_PROVIDER=editor ...   # one Provider
```

Taken 2026-12-09, Ryzen 5 7600X, release build, **load average ~6 from
other work on the machine**, so treat figures as upper bounds. Query text
is generic; nothing found is printed.

## Global session (15 launches, median)

| Interval | Time |
|---|---|
| construct Core + `begin` | 2.2 ms (files' MIME index) |
| first frame, empty query | 19 µs (nothing is offered unprompted) |
| first keystroke, cold | 22 ms (files waits its 20 ms `WALK_WAIT`) |
| later keystroke, text | 3.9 ms |
| modifier-only (`#running`) | 7 µs |

## Per Provider (11 launches, median, warm keystroke)

| Provider | Cost | Note |
|---|---|---|
| apps | 64 µs | first frame 1.7 ms |
| files | 0.35 ms | cold first keystroke 21 ms is the walk wait |
| clipboard | 0.1 ms | **first frame 9.8 ms** |
| editor | **4-8 ms** | **first frame 7.9 ms, construct 5 ms** |
| browser, emoji, system | 0.1-1.5 ms | |
| music, pass, repository, web | <0.3 ms | |

## Findings

1. **Editor was almost the whole warm keystroke cost (4-8 ms), and it was a
   bug, not a policy question.** First diagnosis, that each search spawned
   `emacsclient` for state, was wrong: state was already held per process.
   The agenda read was failing on every call (`#("..." 0 3 (face ...))`:
   a live Org buffer's strings carry text properties, Emacs prints those
   as `#(...)`, and `unprint` rejects it, so the agenda had never loaded from
   real Org files), and a failure was not held, so each keystroke of three
   characters or more spawned the client again to fail again. Fixed in
   the Integrator: fields are plain text from the Lisp side, and a read's
   outcome, failure included, is held for the launch (`invoke` still
   clears it). Measured after: editor warm keystroke 7.9 ms -> 36 µs,
   first frame 7.9 ms -> 0.13 ms; global warm keystroke 3.9 ms -> 0.8 ms.
   Editor construction (5 ms alone) is untouched.
2. **Clipboard's first frame is 9.8 ms**, also unexplained by its warm cost;
   probably a first read of the history on its first call.
3. **The cold keystroke is dominated by a deliberate wait** (`WALK_WAIT`,
   20 ms) and is capped by it. It returns partial results marked partial.
   Working as designed; recorded so a later change to the cap is seen.
4. **The Wayland first frame is measured below** and is inside the budget.

## The Wayland first frame

Process start to the compositor acknowledging a presented frame, with
`MANIFOLD_WAYLAND_ONESHOT=1` and `hyperfine -N --warmup 3 --runs 30` on the
installed release binary (this includes process exit, so it is slightly
generous to the budget). `MANIFOLD_INITIAL_QUERY` prefills a query before the
first frame, as the benchmark hook intends.

| Case | Wall time |
|---|---|
| global, empty query (what appears when the key is pressed) | 10.5 ms (σ 0.6) |
| Alt+Tab (`apps`, `#running`) | 13.5 ms |
| `MANIFOLD_PROVIDER=games`, nothing typed | 47.0 ms |
| global, query `hy` or `a` | 56-58 ms |

The first frame the person sees is the empty one, about a tenth of the
budget. A typed query's frame is about 56 ms of which about 22 ms is the files
walk wait (finding 3), so the remainder, about 25-30 ms, is Core's work plus
drawing results (text shaping, icons). Games is the other outlier at 47 ms
with nothing typed: it lists every game on open, and its cost has not been
broken down. Neither is over budget; both are the places to look first if
the budget tightens.
