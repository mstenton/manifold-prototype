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
