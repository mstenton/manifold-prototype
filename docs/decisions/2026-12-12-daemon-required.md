# The daemon is required

- **Date:** 2026-12-12
- **Status:** in force
- **Reverses:** §15 "Daemon-free is a constraint, not a preference", and the sentence in §1.2 that residency "is not available as an answer"
- **Governs:** §15, §1.2

## The rule

The Core is resident, in a daemon started by socket activation on first use. A Frontend that cannot reach it fails; it does not build a Core of its own. Piped content (§7.2) is the one thing not served by it, because it belongs to the process it was given to.

## Why

One code path and one security surface. A fallback would be a second way for a session to exist that nothing exercises.

**What the measurement did and did not show.** `docs/notes/daemon-measurement.md` found residency worth only 3 to 18 ms on first frame, so latency alone did not justify it. What does: live state that outlives a window (a bar, a notification server, §6.2 leases held by something other than the launcher), configuration applied live, and connections that are expensive to establish held once. Built, the first frame is 6.8 ms with a warm daemon (11.0 before) and 26.5 ms with the daemon stopped, the cost of the first press after login or after an install. `scripts/budget --window` measures both, against 40 and 100 ms.

**The constraint that remains** is the one the old text protected: a resident process must not enlarge what a compromised application of the same user can do. See [security-is-structural](2026-12-12-security-is-structural.md).

## Not built, and recorded so it is not forgotten

Integrators run inside the daemon, so they inherit its environment (the user manager's, not a login shell's) and its privileges. The data classes, permission manifests and out-of-process Integrators of `docs/notes/daemon-considerations.md` are not built.

## Revisit if

The cold first frame exceeds the §1.2 budget, or a Frontend needs a Core with no daemon (a rescue console), in which case the answer is a second, tested path, not a fallback.
