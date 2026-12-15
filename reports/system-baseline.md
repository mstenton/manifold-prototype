# System baseline · 16 December 2026

Three live page files, excluding backups, contain four Status actions and nine
Manifold actions. One Status graph has no selection. The others use GPU usage
(graph), VRAM percent (amount) on the same PCI device, and memory percent
(amount). Preserve icon, layout, colour, graph and per-reading settings.
A literal search of user config, local bin and shell startup files found only
the Status user unit referencing the bus name. Recheck before retirement.

Monolith release, private bus, benchmark.py --seconds 3, 179 metrics.
Idle and released both measured zero read calls and 0% CPU at this resolution,
5936 and 6200 KiB RSS. Six metrics with one and sixteen clients both took
102 reads. Process monitoring took 2009 and 10770 reads respectively.
Wakeups and individual source costs were not isolated. benchmark_visuals.py
measured 37/197 µs per bar/graph at 72×72 and 95/400 µs at 200×100.

Manifold release discovery found 7 devices and 34 readings, median 2824 µs,
worst 3993 µs, search 29 µs. Run the ignored provider measurement and
`cargo test --release -p manifold-integrator-system tick_cost -- --ignored --nocapture`.
101 passes per set, cycling through registration order, sampling and formatting
only, excluding dispatch and sleep.

| Leases | Unique names | Median µs | p95 µs |
|---|---|---|---|
|1|1|45|56|
|10|10|5148|5987|
|40|35|5064|6010|

All nine Core System tests passed, including late sensor registration.
The host has eleven hwmon chips including two amdgpu chips with distinct
PCI parents. Driver alone would collide. Virtual thermal zones and USB HID
instance numbers need special care before persistence.
