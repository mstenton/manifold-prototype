# System read-only trial · 16 December 2026

This historical trial was superseded by the [Status cutover](system-cutover.md). Use the cutover backup for rollback.

## What shipped

The approved trial installed the release daemon and System worker in
`~/.cargo/bin` and updated the existing `org_manifold_Surface` plugin.
The preflight compared every installed Python file with the pre-System
revision. The trial restarted the daemon and StreamController. After the
final build completed the daemon alone restarted again. The installed
binaries and plugin match the final files. The three active page files
matched the backup byte for byte. Quickshell and Monolith Status stayed in
place.

The live connection discovered 127 eligible measurements and seven Audio
outputs. All three configured Status records resolved uniquely. GPU 2 usage,
GPU 2 memory and memory usage returned successful samples with the expected
units. CPU usage, root filesystem usage, uptime, highest RSS process, failed
user units and failed system units also returned successful samples. The
fourth Status action had no selection. No records were written.

## Evidence

- Workspace tests passed with 1172 successes and 22 ignored. Socket tests
  required a run outside the restricted sandbox. Strict Clippy passed on
  the affected components and their dependencies. Workspace formatting still
  reports existing changes in `audio_baseline.rs` and `core/src/tests.rs`.
- All 18 mock host and 20 GTK settings tests passed. Two private socket tests
  exercised exact preview, ambiguity, multiple pages, duplicate watches,
  invocation denial and recovery following loss of the disposable worker.
- Release discovery measured 7 devices and 140 file-backed or process
  readings before manager additions and persistence filtering. Median
  discovery was 5629 µs, worst 6415 µs. A temperature search took 80 µs.
- The [baseline](system-baseline.md) sampling and formatting harness measured
  median 22, 5100 and 5088 µs and p95 27, 5919 and 6520 µs with 1, 10 and 40
  subscriptions. The final set had 40 distinct names. These timings exclude
  IPC, identity validation and rendering.

## Rollback and acceptance

The original daemon, plugin and page snapshots are in
`~/.local/state/manifold/system-trial-11hu6g6k`. The saved restore script
takes that directory as its sole argument. It stops the host, reinstates the
pre-trial binaries and plugin and restarts the services. It leaves pages
alone. Review subsequent changes before restoring. Rollback has not been
exercised on the live machine.

For hardware acceptance, add **System · Metric** on a spare key or dial,
choose a category and measurement, press **Add** and compare the reading
with Status. Switch pages and return. Verify Audio controls still work.
The user has not accepted hardware parity or authorised page migration,
service retirement or machine controls.
