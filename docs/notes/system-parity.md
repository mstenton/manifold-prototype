# System parity checklist

[Baseline](../../reports/system-baseline.md) · [Roadmap](system-stack.md)

| Priority | Capability | Remaining proof |
|---|---|---|
| Installed | GPU usage graph, VRAM amount, memory amount | Stable PCI match, exact bytes and capacity, graph gaps, saved selection |
| Installed | Unconfigured graph | Keep empty and preserve appearance |
| Installed | Mixed pages | Existing Audio controls and settings survive reload, restart and rollback |
| Catalogue | Per-core CPU usage and clocks, load, uptime | Compare values and first sample |
| Catalogue | Swap and filesystem capacity | Disabled swap, local mounts only, ten-second floor |
| Catalogue | Disk rates, operations and busy | Reset and release |
| Catalogue | Network counters, rates, errors, carrier | Rename and removal |
| Catalogue | Temperature, fan, voltage, current, power and energy | Renumber, wrap, limits, duplicate labels |
| Catalogue | GPU separation and GTT, power supplies | Missing driver and offline devices |
| Catalogue | Failed units and process rankings | Both managers, shared scans, PID reuse |
| Surface | Units, ranges, text, icons, bars and graphs | Per-reading settings, no fabricated zero, unavailable and warming states |
| Lifecycle | Hotplug and naming | Late lease tested, saved selector recovery pending |
| Lifecycle | Hidden pages, slow readers and overlapping registrations | Last release, idle counters, reconnect, no replay |
| Cutover | Migration and rollback | Preview, physical trial, explicit acceptance and separate retirement |

## Historical trial results · 16 December

[Verification](../../reports/system-trial.md) covers all three installed
selectors, mixed discovery, private worker recovery and no page writes.
New sources include per-core usage and clocks, uptime, GTT, disk rates,
IOPS and busy time, network counters and link state, local filesystem
space, additional power and hwmon readings, failed counts and the leading
process for CPU, memory, disk and GPU engine activity. No process is a target.

Further catalogue and performance checks:

- Compare against the entire Status catalogue on the same machine. Unsupported
  persistent identities stay local. Verify removable devices, supply identity,
  powercap and known-range energy wrap, naming and inventory refresh. A
  decreasing energy counter currently restarts the baseline.
- Verify private-bus property changes, live manager recovery, sensor removal,
  graph timing, history gaps, render cost and idle wakeups under realistic load.

## Installed migration

[Cutover](../../reports/system-cutover.md) supersedes the trial gate.
All installed Status records were mapped or kept empty. The conversion
covers the saved graph, amount, colour, bar and icon options used here.
Unsupported selectors stop conversion. The old controller is archived.
