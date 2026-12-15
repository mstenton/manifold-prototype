# System handoff · 16 December 2026

[Trial evidence and rollback](../../reports/system-trial.md) ·
[Checklist](system-parity.md) · [Roadmap](system-stack.md) ·
[Decision](../decisions/2026-12-16-system-measurements.md)

**Status migration complete on 16 December.** The user accepted the dial
trial and requested full migration including the normal key fix. See
[cutover and rollback](../../reports/system-cutover.md). The active plugin
contains System and Audio. Quickshell card presentations are unchanged.

The roadmap predates [subscription families](../decisions/2026-12-12-subscription-families.md).
The original family type remains in protocols. Additional Linux source
descriptors live in system-catalogue. Kernel addresses remain valid local
subscriptions. Persistent selectors use a separate identity.

Build both binaries with
`cargo build -p manifold-daemon -p manifold-system-worker` before running
`python3 -B scripts/test_system_surface.py` and
`python3 -B scripts/system_preview.py`. Both use private sockets. The preview
reads active pages and prints counts only.

The current page set is migrated. The physical key image still needs
visual confirmation on the Deck. The remaining catalogue and expansion
tasks are independent of the cutover.
