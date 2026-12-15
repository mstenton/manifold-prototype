# System handoff · 16 December 2026

[Trial evidence and rollback](../../reports/system-trial.md) ·
[Checklist](system-parity.md) · [Roadmap](system-stack.md) ·
[Decision](../decisions/2026-12-16-system-measurements.md)

**Read-only trial installed. Physical acceptance pending.** The user approved
stable identity, reuse of lease-time lookup and installation with rollback
copies. System is built into the working Manifold plugin. Preserve all Audio
work and existing Quickshell card presentations.

The roadmap predates [subscription families](../decisions/2026-12-12-subscription-families.md).
The original family type remains in protocols. Additional Linux source
descriptors live in system-catalogue. Kernel addresses remain valid local
subscriptions. Persistent selectors use a separate identity.

Build both binaries with
`cargo build -p manifold-daemon -p manifold-system-worker` before running
`python3 -B scripts/test_system_surface.py` and
`python3 -B scripts/system_preview.py`. Both use private sockets. The preview
reads active pages and prints counts only.

Next, verify physical keys and dials. Complete the open parity checks before
cutover. Keep Status and the installed page files intact. Later read-only
expansion and each new control domain remain open under the roadmap gates.
