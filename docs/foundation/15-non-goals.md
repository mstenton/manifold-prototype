> **Manifold — Foundation, §15.** Normative on boundaries. See [index](00-index.md) for the section map and the authority rule.

---

## 15. Non-goals

- **Cross-platform, for now.** Linux-first is a design input that shapes every Integrator and the Wayland Frontend. It is a scope decision rather than a permanent tenet; nothing in the model is inherently platform-bound.
- **Long-running work inside actions.** Jobs are separate (§11.6).
- **A general prompt system.** Argument resolution serves declared action requirements only.
- **Frontend parity.** Frontends are not required to render everything; they are required to degrade honestly, which §10.4 makes possible.
- **Resident operation without an owner or a guarantee.** *Revised 2026-12-12; this replaces "Daemon-free is a constraint, not a preference".* The Core is resident, in a daemon started by socket activation on first use (`packaging/systemd/`), and a Frontend that cannot reach it fails; it does not build a Core of its own. There is one code path and one security surface, and a fallback would be a second way for a session to exist that nothing exercises.

  Latency alone did not justify it (3 to 18 ms); live state, live config and held connections do. The first frame is 6.8 ms warm and 26.5 ms cold, both measured by `scripts/budget --window` against limits of 40 and 100 ms (§1.2). *Decided 2026-12-12: [daemon-required](../decisions/2026-12-12-daemon-required.md).*

  **The constraint that remains is the one the old text was protecting: a resident process must not enlarge what a compromised application of the same user can do.** It is met by construction and has no settings: the socket directory is the user's own and 0700 (checked, not assumed), the socket is 0600, every connection is checked against the user with `SO_PEERCRED` in both directions, a version mismatch is a refusal, a message has a size limit, the daemon is not dumpable, secrets are masked by Core before any frame is built (and a test reads the daemon's raw bytes for one), and a reset returns a Core to its start for the next person (`Core::reset_session`). Piped content (§7.2) never goes to the daemon: it belongs to the process it was given to.

  What this still does not do, and why it is recorded and not hidden: the web Integrators and the window one run confined, each in a worker of its own (*[out of process](../decisions/2026-12-12-integrators-out-of-process.md)*); the rest run inside the daemon with its privileges, and see the environment of the launcher that connected last, not one for each session. The data classes and permission manifests that `docs/notes/daemon-considerations.md` lists are not built.

  A worker that authenticates to its endpoint may hold one credential file opened at startup. The worker receives its path explicitly, with no session environment; the credential file does not expand the worker's filesystem rules. *Decided 2026-12-14: [worker-credential](../decisions/2026-12-14-worker-credential.md).*
- **Arbitrary widgets, and Provider-defined layout.**
- **A focus model.** Entry and Selection View, permanently.
- **Transitive relation discovery.** One hop, declared (§13.3).
- **Session state between invocations.** The usage record (§10.6) is the sole exception.
- **Post-exit failure reporting.** Immediate failure is unavailability; the rest belongs to the desktop (§11.5).
