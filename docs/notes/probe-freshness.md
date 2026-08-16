# Probe Freshness

An Integrator's internal cache and its declared `probe_freshness` solve
different costs. An internal cache avoids I/O after Core has called `probe`.
A declared freshness policy lets Core reuse the answer and avoid the probe call
itself. Only the latter satisfies §6's cost ordering: an Integrator can be
fast and still put unnecessary premise work in the cursor path.

This distinction has caused two defects: the 988ms cursor regression, and the
playback-state probes caught by the fixture in `bec5f5c`. MPD's internal status
cache limited socket reads, but `Duration::ZERO` still made Core call every
state premise on each cursor render. Its 100ms declared freshness removes those
calls while keeping state short-lived.

`Duration::ZERO` remains the correct default. It fails toward fresh answers,
not silently stale ones. Each Integrator must explicitly declare a freshness
policy for the state it owns when reuse is correct.
