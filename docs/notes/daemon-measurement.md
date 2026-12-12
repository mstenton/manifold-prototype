# Daemon: what it would buy, measured (§1.2, §15)

Taken 2026-12-12, Ryzen 5 7600X, release build, Hyprland, **load average ~0.1**
(a quiet machine, unlike `latency-global-session.md`). Counts and timings only;
nothing found is printed. This does not change §15. It is the evidence for
deciding whether to.

The question: is there a measured latency or resource cost that only a resident
process removes, and what does residency make possible that nothing else can?

## Method

- **End to end.** `hyperfine -N`, `MANIFOLD_WAYLAND_ONESHOT=1`, the installed
  binary, stdin from `/dev/null`.
- **Where the time goes.** Temporary timing marks in the Wayland Frontend and
  `main` (not kept; the patch is not in the repo), 15 runs per scenario,
  medians. "First frame" is `exec` plus the first `wl_surface.frame` callback.
  A process's wall time is *not* the first frame: it also holds teardown, below.
- **In process.** `wiring/tests/latency.rs`, and a scratch probe that types a
  query one key at a time with a chosen gap between keys.
- **Network and tools.** `curl -w`, `hyperfine` on the external programs the
  Integrators call.

## 1. First frame, cold, empty query (exec to the frame callback)

| Scenario | ms | | Scenario | ms |
|---|---:|---|---|---:|
| global | 11.4 | | system | 18.2 |
| web | 7.5 | | emoji | 16.5 |
| counter | 8.5 | | files | 16.1 |
| music | 12.1 | | pass | 15.9 |
| repository | 12.0 | | games | 21.7 |
| apps | 12.8 | | browser | 24.4 |
| | | | clipboard | 25.6 |
| | | | editor | 26.0 |

The global session, which is what the key binding opens, is **11.4 ms**. Every
Provider alone is under 27 ms. The budget is 100 ms.

Where the 11.4 ms goes (global, empty):

| Phase | ms |
|---|---:|
| exec and dynamic linking | 0.9 |
| `wiring::core()` (files' MIME index) | 3.3 |
| Wayland connect, registry, binds, surface, pool | 0.4 |
| fonts (`Fonts::named`) | 0.1 |
| configure round trip | 0.2 |
| first paint | 3.4 |
| compositor frame callback | 3.2 |

Fonts are not the cost. Two phases are not residency's to remove: exec (0.9) and
the compositor's callback (about 3).

**Paint, first against later** (same window, same process):

| Scenario | 1st | 2nd | 3rd to 12th |
|---|---:|---:|---:|
| apps | 3.5 | 1.9 | 2.7 |
| games | 6.7 | 4.2 | 4.8 |
| browser | 7.7 | 4.9 | 4.1 |
| clipboard | 5.9 | 4.1 | 3.4 |
| emoji | 6.4 | 3.4 | 2.8 |
| editor | 7.3 | 5.2 | 4.2 |

Warm caches save about 1 to 3 ms on the first paint. A repaint is 2 to 5 ms
regardless. Not investigated why; the window's open fade is the likely share.

**A resident process could not do better than about 6 to 8 ms** to first frame:
2 to 4 of paint and 3 of compositor are measured; about 0.5 for the request over
a socket is an estimate and was not measured. That is a saving of 3 to 18 ms
from a number already a fraction of the budget.

## 2. Typing: where a person would feel it

Per keystroke, global session, cold process, with a gap between keys:

| Gap | 1st key | 2nd | 3rd | 4th |
|---|---:|---:|---:|---:|
| 120 ms | 28.6 | 2.7 | 4.7 | 1.9 |
| 60 ms | 25.5 | 2.7 | 4.8 | 1.9 |
| none (burst, paste) | 25.6 | 1.7 | **93.8** | 1.7 |

- The first key costs 26 to 29 ms: Files waits its `WALK_WAIT` for the walk.
- At human speed nothing after that is over 5 ms.
- A burst reaches the third key while the walk is still going and stalls
  **94 ms**. A query given at launch (`MANIFOLD_INITIAL_QUERY`, a prefilled
  `dmenu`-style call) pays all of it up front: the Frontend starts at 128 ms and
  the first frame is at **147 ms**. That is over the budget.
- Warm, every keystroke is 2 to 5 ms; `#largest` is 34 ms.

## 3. Resource cost per launch

| | RSS | CPU per launch |
|---|---:|---:|
| global, query typed, walk finished | **85 to 87 MB** | **0.9 to 0.96 s** |
| Files alone | 81 MB | 0.94 s |
| any other Provider alone | 7 to 11 MB | about 0 |

**The files walk is the entire resource cost.** Every launch that reaches a
query rebuilds an 80 MB index with about a CPU-second, across threads. This is
the one measured cost that only residency removes: an on-disk cache still has
to learn what changed, and without a watcher that means walking again.

## 4. Integrations

Local programs the Integrators call (median of 15):

| Call | ms |
|---|---:|
| `cliphist list` (750 entries) | 8.5 |
| `emacsclient -e t` | 3.8 |
| `hyprctl clients -j` (3 windows) | 2.7 |
| `git status --porcelain` (this repo) | 2.7 |
| `pass ls` | 4.9 |
| `ps -eo pid,comm` | 7.8 |
| `mpc status` | 0.8 |

Nothing local is worth a daemon on latency grounds.

The network is different. `curl -w`, new connection each time:

| Request | Connection (DNS+TCP+TLS) | Total | Setup share |
|---|---:|---:|---:|
| YouTube results page | 0.22 s | 0.95 to 1.02 s | 22% |
| one thumbnail | 0.22 s | 0.28 s | **80%** |
| DuckDuckGo suggestions | 0.13 s (TLS) | 0.32 s | 40% |

The page's remaining time is 0.2 s of server and **0.55 s moving 1.9 MB**. A
held HTTP/2 connection to the image host would take a thumbnail from 0.28 s to
roughly 0.06 s. (One `curl` for all eight over h2 in parallel: 0.39 s, no better
than eight processes, so the setup is per host and not per process.)

## 5. Correction: closing is not slow

An earlier version of this note said closing costs up to 30 ms (apps) or 18 ms
(games) for the frontend being dropped. **That was wrong.** One-shot mode sets
`closed` at the first frame callback, and the single `dispatch` call then keeps
running the open-fade chain (draws at about 3 ms each) for ~30 ms before it
returns. Timed from the last loop iteration to the process returning, the
teardown is **0.27 ms** for apps, and skipping it entirely (unmap, flush, and
`mem::forget` the frontend) changed the wall time by nothing (45.5 to 45.0 ms).
The change was reverted. There is no close latency to fix; the figures in
section 1 are first frames and are unaffected, because they stop at the first
`frame_callback`.

The lesson for later measurements: process wall time in one-shot mode includes
whatever the Frontend does after the first frame. Use the frame callback.

## What this says

**On speed alone, no.** Every cold path except the files walk is under 27 ms,
and a daemon's floor is 6 to 8 ms, which no one perceives against 11 to 26. The
only latency a person would feel is the 26 ms first key and the 94 ms burst
stall, and both are the files walk.

**On resources, one thing.** The files index: 80 MB and about a CPU-second per
launch, rebuilt every time.

**On the network, a real win.** Connection setup is 22% to 80% of each request
and a resident process removes it. YouTube's 1.7 s first result would be about
1.0 s.

**Everything else is capability, not speed**, and was not measured because there
is nothing to measure yet: clipboard and notification history without another
daemon, timers, a host for background jobs (§11.6), prediction and prefetch,
many clients sharing one warm core (the shell widget, the terminal Frontend, the
CLI), push integrations, and state across invocations.

## If it is built

- The cold path must stay. The numbers above are what it costs; if it rots, the
  launcher is slower than it is now whenever the daemon is down.
- It must be measured both ways, in CI, or §1.2 is being assumed.
- At rest: zero timers, epoll only, socket-activated, and the files index
  compact enough to be worth holding (80 MB is the number to beat).
- Client and daemon must agree on a version, or every `cargo install` leaves a
  stale daemon behind a key binding.

## After it was built (2026-12-12)

`scripts/budget --window`, same machine, the real launcher against the real
daemon: **warm 6.8 ms** (11.0 before), **cold 26.5 ms** (the daemon stopped, the
socket starts it, it builds its Core). The estimate above, about 0.5 ms for the
request over a socket, held: a Hello is 0.1 ms warm. So residency bought about
4 ms on every press and cost about 15 ms on the first; §15 was revised for the
other reasons given there, not for latency.
