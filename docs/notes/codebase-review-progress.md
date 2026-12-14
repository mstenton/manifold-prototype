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
| Unrelated Super chords open the bar | fixed | Hyprland sends a confirmed lone tap on a separate shortcut; raw modifier release only finishes an active switcher cycle. See the [shell bindings](../../frontends/quickshell/README.md). |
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
| Attached prompt in Quickshell | done | `preset here`; bind it in the compositor. |
| Standing query in the bar | done | `bar = true` on a preset. Not seen on screen: no preset here has it. |
| `copy` / `show` for config commands | done | [command output](../decisions/2026-12-14-command-output.md) |
| Verb-first discovery | needs a decision | Below. |

## Second pass

| Item | State | Where / note |
|---|---|---|
| Events from a replaced Core | done | Dropped by generation (`crates/session`). |
| Environment per session | no change | One session of a role has the screen and only a launcher sets it, so a launcher's action runs in its own. A toast's action uses the last launcher's. |
| Async discovery prototype | no change | Web and YouTube already answer later (`awaiting`, leases). §16 rejects async throughout. |
| Event-driven Hyprland snapshot | no change | `j/clients` measured at 0.04 ms median. |
| Shared, watched file index | done in part | Walks shared: a second Core cost 107 MB, now 62 MB, the rest being the content-text index, still per Core. No watcher: changes show at the next launch. |
| Child reaping | done | One reaper for every detached program. |
| One supervised job | needs a decision | Below. |
| Caret unit, reduced motion, accessible names | done | |
| IME preedit, font scaling | needs a person | Cannot be judged without typing at the screen. |
| Desktop actions | done | "New Window" and the like. |
| `DBusActivatable` | not done | One entry here declares it and every entry still has `Exec`; the gain is the activation token, which the shell does not yet hand over. |
| Notification saves off the read path | no change | A full history saves in 29 µs. |
| Do Not Disturb | done | `quiet on\|off` over the shell's IPC; bind it. |
| `manifold` command surface | done in part | `config check`, `doctor`. No `open`/`choose`: the shell ipc and `manifold-wayland` do those. |
| Declarative extension Provider | needs a decision | Below. |
| Persisted pins | needs a decision | Below. |
| Integrations: windows, workspaces | done | Earlier: [workspaces](../decisions/2026-12-14-workspaces.md). |
| Integrations: MPRIS | done | `players`. Listing checked here; no player was told to do anything. |
| Integrations: audio outputs | done | `outputs`. Listing checked here; no command that changes sound was run. Inputs, power and Bluetooth not started. |
| Integrations: projects and tasks | waits | On the declarative Provider. |

## Maintenance

| Item | State | Where / note |
|---|---|---|
| Root and Quickshell README | done | The config example passes `config check`. |
| Installer and unit agree on the binary directory | done | A staged install under an isolated home was not run. |
| §17 target → test index | done | [conformance.md](conformance.md). Three targets still have no test of their own. |
| Role graph test uses cargo metadata | done | |
| CI | done, never run | `.github/workflows/ci.yml`; nothing has been pushed. |
| Split large modules | no change | The review asks for it where a change crosses them; none needed it. The fixed sleep in the ordering test is still there. |
| Refresh architecture notes | done | |

## Waiting on a decision

- **Persisted pins.** Keep references to pinned readings across a restart? §15
  allows only the usage record between invocations.
- **A supervised job** (a long copy with progress and cancel). §11.6 puts jobs
  under a separate manager; which one (a transient systemd unit is the obvious
  one) and how progress shows are not decided. Until then a long copy holds the
  daemon's one thread.
- **A config-declared Provider.** §14 says config may describe one;
  [config as built](../decisions/2026-12-12-config-as-built.md) says config
  cannot add Providers. One of them has to give, and its rows become a format
  others write.
- **Verb-first** ("Copy", then what, then where). §4.5 describes it; where it is
  entered from is a choice about how the launcher reads.

## Waiting on a person

- How the bar now appears and closes is untested by eye: it should show the clock
  at once, with rows arriving beneath.
- A copy onto an existing name says "not applicable": the reason set is closed
  (§11.5). Adding "already exists" would change a boundary.
- The `[[preset]]` additions, `quiet`, `players` (`o`) and `outputs` (`v`) have
  been driven through the daemon or IPC at most, not looked at.
