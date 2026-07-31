> **Manifold — Foundation, §15.** Normative on boundaries. See [index](00-index.md) for the section map and the authority rule.

---

## 15. Non-goals

- **Cross-platform, for now.** Linux-first is a design input that shapes every Integrator and the Wayland Frontend. It is a scope decision rather than a permanent tenet; nothing in the model is inherently platform-bound.
- **Long-running work inside actions.** Jobs are separate (§11.6).
- **A general prompt system.** Argument resolution serves declared action requirements only.
- **Frontend parity.** Frontends are not required to render everything; they are required to degrade honestly, which §10.4 makes possible.
- **Resident operation. Daemon-free is a constraint, not a preference.** A tool running when nobody is using it has not earned its place, and the model is built so that it never needs to.

  **A lease is held by a visible surface element (§6.2), and nothing is visible when the launcher is closed.** There is therefore never a subscription to maintain while idle. A resident process would have no work to do; it would exist solely to cache connections, which makes this a latency question rather than a capability one. Nothing the system can do depends on it.

  What remains is the cost of reconnecting, and that is met by design rather than by residency: caches belong on disk rather than in a held process — shaping, fontconfig, and whatever Providers keep (§10.6); connections that are expensive to establish are the Integrator's problem to make cheap, by socket activation or otherwise; and the kernel keeps the binary warm between invocations without being asked.

  If a measured budget (§1.2) cannot be met, the answer is to find what is slow and give *that specific thing* an on-demand owner with an idle timeout — a process that exists only while work exists. It is never to make the launcher resident, and never to add a general host process that outlives the need it was spawned for.
- **Arbitrary widgets, and Provider-defined layout.**
- **A focus model.** Entry and Selection View, permanently.
- **Transitive relation discovery.** One hop, declared (§13.3).
- **Session state between invocations.** The usage record (§10.6) is the sole exception.
- **Post-exit failure reporting.** Immediate failure is unavailability; the rest belongs to the desktop (§11.5).
