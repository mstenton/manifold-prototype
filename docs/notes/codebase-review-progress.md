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
| Bar: selection by identity, one return destination | done in part | Selection and targeted actions done (`0b78e28`, `1aeee3d`). Return still counts chips (`checkReturn`). |
| Keyboard ownership, modifier handling | done in part | Meta/Alt dropped, expanded bar times out. `OnDemand` focus needs a person at the screen. |
| Lone Super tap via compositor | needs a person | Changes your `hyprland.lua` and needs real key presses. |
| Summon: first frame without waiting for data | done | `84020bb`. Not measured: needs the compositor benchmark. |
| Presets as data, shared unavailability words | done in part | Words shared (`logic.js`). Presets are todo. |

## P1

| Item | State | Where / note |
|---|---|---|
| Leases released at session end | todo | |
| One config generation per Hello | todo | |
| Slow client cannot delay others | todo | |
| Client timeouts and one gesture queue | todo | |
| Ranking sees new choices | todo | |
| Bounded external calls | todo | |
| Stale browser tabs (found 2026-12-14, not in the review) | todo | |
| Budget script honesty | todo | |
| Sighting join cost and candidate budget | todo | |
| Resident growth bounds | todo | |

## P2, second pass, maintenance

Not yet triaged.

## Waiting on a person

- How the bar now appears and closes is untested by eye: it should show the clock
  at once, with rows arriving beneath.
- A copy onto an existing name says "not applicable": the reason set is closed
  (§11.5). Adding "already exists" would change a boundary.
