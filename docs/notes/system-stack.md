# Manifold System Stack

15 December 2026 · Original roadmap. See [current trial status](system-progress.md) before using the historical gap analysis. Section numbers below are taken from
the existing System and surface notes; re-open each section when its phase
begins (CLAUDE.md: never paraphrase a boundary from memory).

## 1. Objective

Do for System what [audio-stack.md](audio-stack.md) did for Audio:

1. **Parity.** Manifold covers everything `~/Projects/monolithStatus`
   (service 0.5.0, plugin 0.5.4, Deck plugin ID `org_monolith_Status`) does,
   so `monolith-status.service` and its plugin can be retired.
2. **A new Stream Deck plugin.** Keys and dials show System readings through
   the surface protocol, not through a second D-Bus service.
3. **Expansion.** Once parity is accepted, grow System from "readings of the
   machine" to the whole machine: services, processes, storage, network,
   power, hardware, with controls where a control is safe.

The audio precedent is the method: private evidence first, one implementation
controlling at a time, physical acceptance by the user, rollback retained,
retirement a separate approval.

### Principles (inherited from audio, restated because they bind here)

- Observation is not permission to modify. Parity is read-only; every control
  arrives in a named later phase with its own approval.
- Stable identity or no saved selector. Never guess a target (§8 below).
- Demand-driven: nothing is sampled that no visible consumer holds a lease on.
- Only Integrators touch external programs, sockets and D-Bus; Provider and
  Adapter crates never depend on each other (§5.1, §5.2).
- Ordinary system operation never depends on Manifold being up.

## 2. Decisions taken in this plan (flip any of these before Phase 0)

| Decision | Reason | Cost of reversing |
|---|---|---|
| **One Deck plugin, `org_manifold_Surface`, gains a Metric action**; no second plugin | The surface protocol is domain-neutral by decision (2026-12-15-surface-sessions: "nothing in the transport interprets an audio backend identifier"). A second plugin would duplicate the bridge, the single shared connection, recovery and `deck-switch` tooling. "New" means new relative to `org_monolith_Status`. | Low: the action classes are separable; a split is a manifest change |
| **System stays one Scope (`@system`)**; expansion domains that are not "readings of the machine" (services, network, bluetooth) become their own Scopes, as Audio did | Audio precedent (2026-12-15-audio-scope). Decided per domain at its phase, not now | None now |
| **Process rankings stay readings; no process becomes a bindable subject until Phase 9** | A rank is not an identity. Monolith did the same (`process` is an attribute of a ranking reading) | None |
| **Frontend renderer is new work, not a port of the Monolith plugin** | CLAUDE.md, Frontends. Monolith's measured costs (bar/graph 39/274 µs at 72×72, 103/596 µs at 200×100) are the budget to meet, nothing more | n/a |

## 3. Where the two systems stand

### 3.1 Already in Manifold (`providers/system`, `integrators/system`)

Devices (CPU, GPU, memory, disk, interface, battery) and readings (usage,
load, temperature, frequency, fan, power-where-capped, GPU usage, VRAM, disk
throughput, network rate, battery), reading once per tick however many leases
hold it, one sampling thread started by the first lease and ended by the last.
Tested against fixture roots (`SystemIntegrator::at`). See
[system-devices-and-readings.md](system-devices-and-readings.md).

### 3.2 Gap against Monolith Status

| Area | Monolith Status has | Manifold has | Work |
|---|---|---|---|
| Per-core CPU usage and frequency | yes | aggregate only | add |
| Memory/swap amount, capacity, uptime | yes | partial (usage, load) | add amount and capacity so "amount / total" text works |
| Filesystem capacity, used, available | yes (`df` convention, local types only, 10 s floor) | **no** (`statvfs` not in `std`) | add; syscall through a vetted crate, local types only |
| Disk IOPS, busy time, per-device throughput | yes | throughput | add IOPS and busy |
| Network counters, errors, carrier | yes | rates | add |
| hwmon voltage, current, energy, average power | yes | temp, fan, capped power | add |
| Energy-derived power (hwmon, powercap) with wrap handling | yes | no | add |
| GPU GTT, per-GPU separation | yes | VRAM, usage | add GTT |
| Power supply (capacity, energy, power, V, A, online) | yes | battery subset | extend |
| systemd failed-unit counts, user and system, event-driven | yes (D-Bus) | no | new Integrator (§5.1: D-Bus) |
| Process rankings: CPU, RSS, disk read/write, DRM GPU engine | yes (shared 2 s scan, 5 s GPU scan, opened only on demand) | no | new module, lease-gated |
| Display ranges (native limits, custom min/max), units, text modes | yes (frontend + Rust metadata) | partial | Provider supplies native range; frontend owns display options |
| Warming-up status; unavailable not zero | yes | check | assert in tests |
| Hotplug / inventory events | uevent + netlink + 30 s fallback | 60 s rediscovery as cards; subscriptions fixed at construction | fix (see 3.3 item 2) |
| Device naming (libdrm `amdgpu.ids`, udev, `pci.ids`) | yes | `pci.ids` only | extend; names are presentation, never identity |
| Graph and bar display on the Deck | yes | not applicable (launcher cards) | new, Frontend |

Explicitly **not** in Monolith and not in parity: NVIDIA/Intel GPU usage,
thresholds and alerts, templates, shell launchers, package-update probes.

### 3.3 Findings that block parity (raise now, per CLAUDE.md "Authority")

1. **Subscription names are not stable across boots.** Today they are
   `system.temp/hwmon3/temp1`. `hwmonN` is assigned at probe time; a Deck
   selector saved against it will silently bind to a different sensor after a
   reboot. Monolith deliberately keyed on canonical device path, driver name
   and channel. Parity is impossible without this. Phase 1 changes the name
   scheme (keeping the old names served as aliases for one release so open
   launcher sessions are not broken) and adds a decision file.
2. **Per-sensor subscriptions are enumerated once at `Core::new`.** Hotplug (a
   USB-attached AIO, a dock NIC, an external disk) is already noted as unserved
   in the devices note. Surface bindings make this worse, because a saved
   selector for a sensor that appears later must resolve then, not at next
   daemon start. Either Core learns dynamic subscription registration or the
   Integrator serves a family prefix. Measure first; this is a boundary
   question, so it goes through a decision file.
3. **The agreement between Provider and Integrator on names is a convention
   checked by a test**, not a type. Adding eight more families makes that
   test the only thing between the crates. Moving the name grammar into
   `vocab` is a prerequisite refactor (separate commit, §5.2 unchanged).
4. **No numeric reading crosses the surface.** Cards carry text, an optional
   progress field and, for audio, a level in thousandths. A graph, a range and
   "400 GB / 1000 GB" need value, unit, bounds, capacity and status as typed
   data. See Phase 2.
5. **System is not confined.** `integrator-classification.md` records it as
   confinable and "little to gain". That judgement changes: the surface
   session reaches System readings through worker values, and a standing Deck
   reading the whole of `/proc` is exactly the surface Landlock is for.

## 4. Architecture

| Component | Responsibility |
|---|---|
| `integrators/system` | `/proc`, `/sys`, `statvfs`; sampling, counter arithmetic, wrap handling, status (ok, warming up, unavailable). Confined worker from Phase 1 |
| `integrators/systemd` (new) | Unit state, failed counts, later unit control, over D-Bus. Own crate because it holds a bus connection and has different confinement from the file readers |
| `providers/system` | Devices, readings, relations, stable identity, native ranges and units, persistence eligibility |
| `vocab` | Measurement type (value, unit, bounds, capacity, status) and the subscription-name grammar |
| `protocols` / surface session | A negotiated `measure` feature (Phase 2) |
| `frontends/streamcontroller` | Picker, bar and graph rendering, history, display options, icons. No discovery, no sampling, no target matching |
| Adapters | None for parity (read-only). Later phases add by shape, never by program: `unit`, `signal`, `toggle`, `choose` |

Process rankings live in `integrators/system` as their own module with its own
subscription family. They open `/proc/<pid>/io` and `fdinfo` only while a
ranking that needs them is leased. Re-evaluate a separate crate at Phase 4 if
confinement differs.

## 5. Working documents

| Document | Purpose |
|---|---|
| `system-stack.md` | This plan: constraints, phases, gates |
| `system-progress.md` | Current phase, evidence, next task (created in Phase 0A) |
| `system-parity.md` | Monolith Status migration checklist (created in Phase 0A) |
| `docs/decisions/` | One dated file per boundary change |
| `reports/system-*.md` | Measurements; progress links to them rather than copying |

A new session reads CLAUDE.md, the foundation index, `system-progress.md` and
only the phase it is working on. It does not load the Monolith history.

## 6. Phases

Every phase ends with the testing set in §8 and a progress update. Approval
gates are in §9.

### Phase 0: Baseline, inventory and gap proof (no production code)

**0A. Inventory.** Read-only scan of the installed `org_monolith_Status`
actions in the three StreamController data/pages files, counts and kinds only,
no page contents. Record which metric IDs and options are in actual use; the
parity checklist ranks by use, not by the README's feature list. Check for any
other consumer of `org.monolith.Status1` (the user unit is the only hit so far
in `~/.config`; scripts and the shell must be searched too).

**0B. Parity checklist** in `system-parity.md`, one row per capability in §3.2
plus Monolith's behaviours that are easy to lose: warming-up not zero, gaps
not fake zeros in graphs, per-measurement saved options, missing selections
retained with friendly names, hidden-action lease release, no sampling when
unsubscribed.

**0C. Baselines**, release build, this machine, recorded in
`reports/system-baseline.md`: Monolith Status idle CPU, RSS, wakeups and
per-source cost; Manifold System discovery (2.8 ms median recorded) and tick
cost with 1, 10 and 40 leases; Deck-relevant renderer costs.

**0D. Feasibility of the two blockers**: a private test for hotplug under
the current subscription model, and a stable-name proof on this machine's
real hwmon tree (12 of 34 readings currently stand alone as class `other`).

**Gate:** the user decides the §3.3 item 1 and 2 approaches before Phase 1.

### Phase 1: Identity, confinement and the full read catalogue

Everything on the Provider and Integrator side. No surface, no Deck.

1. Move the subscription grammar to `vocab`; prove both roles with one test
   over the type (refactor commit, no behaviour change).
2. Stable identity: canonical device path, driver, channel. Aliases for old
   names. Decision file for the name change and for hotplug (§3.3).
3. Add the missing readings from §3.2 in groups, one commit per source family:
   CPU per-core; memory amounts and uptime; filesystems; disk IOPS and busy;
   network counters; hwmon voltage/current/energy; energy-derived power; GPU
   GTT; power supply. Each carries a native range where the kernel supplies
   one and a status (§3.2 semantics: counter reset and first sample are
   warming up).
4. Systemd failed-unit counts via the new `integrators/systemd`, event-driven
   with no sample timer.
5. Confine `integrators/system` as a worker (Landlock read-only on `/proc`,
   `/sys`, mounts needed for `statvfs`; no network, no exec). New failure to
   test: the worker restarts without the daemon re-leasing wrongly.
6. Names: `amdgpu.ids`, local udev model data, short suffix on duplicates.
   Presentation only; asserted never to feed identity.
7. Discovery stays out of the keystroke path if measurement says so (move to
   `Provider::initialize` as the devices note suggests).

**Acceptance:** every Monolith catalogue ID has a Manifold reading on this
machine or a recorded reason it does not (unsupported driver, permission).
Identity is stable across a simulated hwmon renumbering. §1.2 holds with the
larger catalogue. `core/tests/system.rs` agreement test passes over the type.

### Phase 2: Surface measurements

Extend the approved surface protocol with a negotiated `measure` feature,
following the optional-meter-extension pattern.

- Card gains a typed measurement: value (fixed-point), unit, minimum and
  maximum when native, capacity when meaningful, status, timestamp.
- Discover filters by the Provider's own categories so the Deck picker can
  offer Target → Device → Measurement without the frontend knowing sysfs.
- Selector eligibility for persistence is the stable identity from Phase 1.
  Missing and ambiguous selectors stay unresolved with reasons and are never
  substituted.
- Update rate bounded the way the meter feed is (one slot, coalesced, drop
  allowed on a full writer; a Deck does not need 25 Hz of a temperature).
- History is a frontend concern and is discarded on disconnect, selection
  change, hide and owner loss. The daemon keeps none.

Needs a decision file and the protocol note updated in the same commit.

**Acceptance:** the §9 surface acceptance list from the protocol note passes
for a System subject and an Audio subject through the same code path; a slow
reader cannot delay a control; last release ends the lease (checked by the
no-hidden-sampling test).

**Gate:** protocol extension approved, as 4A was.

### Phase 3: Deck plugin, Metric action

In `frontends/streamcontroller`, inside `org_manifold_Surface`:

- One **Metric** action for keys and dials: Target, Device (hidden when
  unambiguous), Measurement, with the Monolith rule that browsing never
  silently chooses a measurement and missing selections are retained.
- Bar and graph displays, custom range, units (bytes decimal/binary, bits for
  rates, temperature and others), text modes (percentage, amount, amount /
  total), icon with size and offset, one colour override, global bar and
  graph defaults. Options are stored **per saved measurement**.
- Graph: actual samples only, gaps for unavailable, transitions only while
  moving, no loop when settled. Display smoothing never alters text or raw
  values.
- Renderer measured against the §2 budget and compared on equal footing
  (same sizes, same inputs) with Monolith's `benchmark_visuals`.
- Page behaviour reuses the audio work: overlapping registrations, page
  disappearance releases watches, reconnect restores visible selectors and
  does not replay anything.

**Acceptance:** private frontend tests with substituted host callbacks, as
`scripts/test_surface_frontend.py` does; synthetic LCD previews at 72×72 and
200×100 compared to Monolith's; idle counters show no timer while settled.

### Phase 4: Process rankings and systemd on the surface

Parity items that need the heavier sources. Separate from Phase 1 so the
baseline of cheap sources is accepted first.

- Rankings: CPU, RSS, disk read, disk write, GPU engine. One shared scan at
  2 s, GPU 5 s, nothing opened while unleased. Ranking cards report the
  current process as display attributes only.
- Failed units appear as readings and are watchable on the Deck.
- Decide here whether rankings move to their own confined worker.

**Acceptance:** idle daemon with no ranking leased shows no `/proc` scan;
inaccessible processes are pruned, never faked; exited-process counter
baselines are discarded.

### Phase 5: Migration and Monolith Status retirement

Same eleven steps as audio Phase 6, with System-specific points:

1. Inventory (done in 0A, refresh now).
2. Read-only preview mapping each saved `org_monolith_Status` action to a
   Manifold selector through the metric ID → stable identity table. Report
   unsupported, missing and ambiguous. No fuzzy matching.
3. Copy accepted records only; keep per-measurement options and the host's
   gesture and background settings verbatim; originals untouched.
4. Verify privately with migrated fixtures, single controller.
5. Ask permission to install the updated plugin, then for a read-only Deck
   trial. Reuse the installed `deck-switch --check` / `--restore` tooling.
6. Physical acceptance by the user: pages, graphs, dial displays, recovery
   after daemon restart and after host restart.
7. Separate permission to stop and disable `monolith-status.service` and to
   remove the old plugin. Retain the binary, unit and plugin until removal is
   separately approved. Never run both plugins against one page.

**Acceptance:** real-hardware parity explicitly accepted and rollback
verified. Private test success alone cannot retire the old service.

After this phase Monolith Status is redundant. Everything below is expansion.

### Phase 6: Whole-machine readings (read-only)

Close the long tail, still observation only.

- Per-core views, CPU topology, cache, NUMA when present.
- Hotplug fully live, with Related links following (a dock appearing offers
  its NIC, its storage).
- Storage health: SMART attributes and NVMe health log if readable without
  privilege; otherwise reported unavailable with the reason.
- NVIDIA and Intel GPUs. NVIDIA needs NVML or a program, so it is an
  Integrator that loads a library or runs a command and therefore an
  unconfined or specially confined worker. It gets its own decision file and
  is the only item here that may be declined on cost.
- Uptime, boot, kernel, firmware, DMI facts; sensors with no device get
  better names.
- History: a per-reading bounded ring owned by the daemon only if a use
  requires it that frontend history cannot meet. Default is no.

### Phase 7: Services and timers

New Scope (`@services`, name to be decided), new Provider over
`integrators/systemd`. First write domain for System.

- List system and user units, state, failures, timers, last run.
- Actions by shape: start, stop, restart, enable, disable, reload. Every
  action is confirmed (§11), tied to the exact unit and its current state,
  and refused on units outside a documented allowlist until the user widens
  it. User-manager units first; system units need authorisation design.
- Journal excerpts for a unit as an inspection pane, bounded, no secrets
  filtering promise made.

### Phase 8: Processes

Process becomes a subject once identity exists (PID plus start time, as
Monolith's ranking already tracks).

- Inspect: command, owner, CPU, memory, I/O, open files count, cgroup.
- Actions: terminate, kill, signal, renice; each confirmed and rechecked
  against identity at invocation, so a recycled PID is never signalled.
- Related to the unit or application that owns it (cgroup), to Audio streams
  by PipeWire client PID where the Audio Provider declares a Reference.

### Phase 9: Storage, network, power, devices

Each its own decision-gated sub-phase; each may be a separate Scope.

| Area | Read | Control (explicit, confirmed) |
|---|---|---|
| Storage | mounts, filesystems, block topology, removable media | mount, unmount, eject, via udisks as an Integrator |
| Network | interfaces, addresses, Wi-Fi, VPN, DNS, link quality | connect, disconnect, toggle radios, via NetworkManager as an Integrator |
| Bluetooth | adapters, devices, battery | connect, disconnect, power |
| Power | battery, profiles, thresholds, sleep state | power profile, brightness, lock, suspend; existing `monolith-sleep` scripts are inputs to the inventory, not dependencies |
| USB and PCI | device tree, drivers, power state | none initially |
| Thermal and fans | read | fan control is **excluded** until a separate hazard review; wrong writes damage hardware |

### Phase 10: Cross-domain, alerts and automation

- References between domains (Audio device ↔ PCI/USB device ↔ power state).
  Declared References only; never one Provider calling another (§5.2).
- Thresholds and alerts, opt-in, owned by explicit config. Monolith excluded
  them on purpose; they come back only as user-configured policy with their
  own decision file.
- Scenes for System (profile switching) only if Audio scenes prove the model.
- Further Frontends (Quickshell bar glance, notification toast) consume the
  same surface; none gets a private channel.

## 7. Safety and operating rules

Everything in audio-stack.md §8 applies. System-specific additions:

- Parity phases contain no write path to the machine. A control may not appear
  in a read-only phase "because it was easy".
- Never signal, stop or restart anything on the real session during
  development. Use a private user systemd instance, private `/proc` fixtures
  where possible and throwaway processes the test owns.
- Never guess a device from its name, address or position. Names are
  presentation. Unattributed sensors stay standalone, never inferred as
  CPU, GPU or coolant.
- Never run vendor CLIs as a fallback in a read path. A reading unavailable
  to the kernel interface is unavailable.
- Nothing requests elevated privilege. Unreadable means unavailable with a
  reason.
- Never open a path supplied by a client. Surface selectors are opaque and
  resolved only against Core's own inventory.
- Do not touch the installed `org_monolith_Status` plugin, its saved records
  or the running service except at the Phase 5 gates.
- Keep `~/Projects/monolithStatus` and `MonolithStatusOld` read-only.

## 8. Testing and completion criteria

Every phase ends with:

- Unit tests against fixture roots (`SystemIntegrator::at`, `SystemProvider::at`)
  including one fixture with one of everything and one empty machine.
- Agreement test over the shared name type.
- Subscription lifecycle: first lease starts sampling, last release ends it,
  a reading is read once per tick however many leases hold it, no sampling
  while idle (idle counters in a report, not asserted by eye).
- Counter edge cases: first sample, reset, wrap, missing source, rename.
- Failure and recovery: worker killed, daemon restarted, host lost, device
  removed while bound, slow reader, duplicate page registrations.
- Identity and ambiguity regressions: renumbered hwmon, duplicate model names.
- Surface acceptance list from the protocol note, for a System and an Audio
  subject through one code path.
- Latency: §1.2 measured with the enlarged catalogue, not assumed.
- Terminal Frontend text-safe check (§10.2).
- `cargo fmt --check`, strict Clippy, workspace tests, Python frontend tests.
- Progress and parity updated; evidence in `reports/`.

Regression coverage to carry over from Monolith's own history: no fake zero
for a disabled swap, filesystems limited to local types so a hung network
mount cannot stall sampling, counters never averaged across an idle gap,
disk and sysfs reads never on an async executor thread.

### Commit discipline

One logical change per commit; stage files by name; cite sections; refactors
separate from features; a boundary change carries its decision file and the
section edit in the same commit. The working tree currently holds unrelated
uncommitted Core, vocabulary, Quickshell and `frontends/streamcontroller`
edits plus `research_notes/`; preserve them and never stage them as part of
System work unless a phase actually depends on them.

## 9. Approval gates

| Gate | Decision needed |
|---|---|
| Before Phase 1 | Stable-identity scheme and hotplug approach (§3.3) |
| Phase 2 | Surface `measure` extension |
| Phase 3 | Install updated plugin; read-only Deck trial |
| Phase 5 | Real-hardware acceptance; disabling `monolith-status.service`; removing the old plugin (separate) |
| Phase 6 | NVIDIA integration approach |
| Phase 7 onward | Each first write capability, its allowlist and confirmation policy |
| Phase 9 | Each new Scope; fan control stays excluded |
| Any phase | Live system change, service restart, unresolved foundation conflict |

## 10. Definition of success

Monolith Status can be stopped and removed without losing anything the user
actually used; the Stream Deck shows System readings through the same
surface as audio, from one daemon, with no second service; and System grows
into a coherent view and control surface for the machine without any read
path gaining a write, any reading sampling unwatched, or any saved selector
quietly pointing at a different device.

**Next steps** are tracked in [system-progress.md](system-progress.md).
