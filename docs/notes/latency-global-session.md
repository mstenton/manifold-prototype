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

1. **Editor is almost the whole warm keystroke cost.** Each `search` asks
   the Emacs Integrator twice (`editor-state`, then `agenda-list` once the
   query is 3+ characters), and each ask spawns `emacsclient`. A process
   spawn per keystroke is 4-8 ms; the other twelve Providers together are
   under 1 ms. Within budget today, but it scales with typing, and it is the
   one Provider whose cost is not bounded by its own work. The fix is a
   policy question (§6.2): how stale may editor state be within one launch?
   A launch is its own process (§15), so a snapshot taken at first use and
   held for that process is the cheapest answer; the cost is not seeing a
   buffer saved while the launcher is open. Not changed here.
2. **Clipboard's first frame is 9.8 ms**, also unexplained by its warm cost;
   probably a first read of the history on its first call.
3. **The cold keystroke is dominated by a deliberate wait** (`WALK_WAIT`,
   20 ms) and is capped by it. It returns partial results marked partial.
   Working as designed; recorded so a later change to the cap is seen.
4. **Not measured:** the Wayland first frame, and whether anything added
   this session (gauges, chips, icon lookups for windows) cost anything on
   the draw side. Core-side, none of it appears above.
