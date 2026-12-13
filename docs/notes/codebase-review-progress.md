# Progress on the codebase review

Working ledger for [codebase-review.md](codebase-review.md), started 2026-12-14.
States: **done** (committed, with a test or a stated check), **todo**,
**needs a person** (hardware, eyes or a decision).

## P0

| Item | State | Where / note |
|---|---|---|
| Copy never overwrites | done | `b893482`. Question below about the reason shown. |
| Fresh premise check at invocation | done | `03991b5` |
| Per-member outcomes | done | `1aca96f` |
| Bar: floor on every retreat, no key fall-through | done | `64b9a43`, `1aeee3d` |
| Bar: selection by identity, one return destination | done | `0b78e28`, `1aeee3d`; return no longer depends on having seen a chip. |
| Keyboard ownership, modifier handling | done in part | Meta/Alt dropped, expanded bar times out. `OnDemand` focus needs a person at the screen. |
| Lone Super tap via compositor | needs a person | Changes your `hyprland.lua` and needs real key presses. |
| Summon: first frame without waiting for data | done | `84020bb`. Not measured: needs the compositor benchmark. |
| Presets as data, shared unavailability words | done | `logic.js`; `[[preset]]` and `preset <name>`. |

## P1

| Item | State | Where / note |
|---|---|---|
| Leases released at session end | done | `139c930` |
| One config generation per Hello | done | `87e4a78` |
| Slow client cannot delay others | done | `139c930` |
| Client timeouts and one gesture queue | done | `a5b950a`, `87fd2ce` |
| Ranking sees new choices | done | `a56d80a` |
| Bounded external calls | done | `87fd2ce`; curl already had limits. |
| Stale launch caches: tabs, clipboard, pass, games, apps, file index (found while working) | done | `3168824` |
| Budget script honesty | done | `5cb313d` |
| Quickshell and compositor benchmark | needs a person | Wants an isolated graphical session. |
| Sighting join cost and candidate budget | no change | 50 results at most, so the join is trivial. A recogniser past the 50th cannot lead: left as is. |
| Resident growth bounds | done in part | Duplicate names fixed (`8185903`). No cap: a capped Core could be one a toast or pin session holds. Long-run measurement not done. |

## P2

| Item | State | Where / note |
|---|---|---|
| Config check | done | `manifold config check` |
| `[keys]` overrides | done | Ctrl keys for actions, by name. |
| Attached prompt in Quickshell | todo | |
| Standing query in the bar | todo | |
| `copy` / `show` for config commands | todo | |
| Verb-first discovery | todo | |

## Second pass

| Item | State | Where / note |
|---|---|---|
| Environment per session, not process-wide | todo | |
| Async discovery prototype | todo | |
| Event-driven Hyprland snapshot | todo | |
| Shared, watched file index | todo | Staleness fixed per launch in `3168824`. |
| Child reaping, one supervised job | todo | |
| Caret unit, IME, accessibility, reduced motion | todo | |
| DBusActivatable and desktop actions | todo | |
| Notification saves off the read path, Do Not Disturb | todo | |
| `manifold` command surface | done in part | `config check`, `doctor`. No `open`/`choose`: the shell ipc and `manifold-wayland` do those. |
| Declarative extension Provider | todo | |
| Persisted pins | todo | |
| Integrations: windows, MPRIS, audio, projects | todo | |

## Maintenance

| Item | State | Where / note |
|---|---|---|
| Root and Quickshell README | todo | |
| Installer and unit agree on the binary directory | todo | |
| §17 target → test index | todo | |
| Role graph test uses cargo metadata | todo | |
| CI | todo | |
| Split large modules | todo | |
| Refresh architecture notes | todo | |

## Waiting on a person

- How the bar now appears and closes is untested by eye: it should show the clock
  at once, with rows arriving beneath.
- A copy onto an existing name says "not applicable": the reason set is closed
  (§11.5). Adding "already exists" would change a boundary.
