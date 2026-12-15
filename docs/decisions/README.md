# Decisions

Why the foundation says what it says. `docs/foundation/` states the rule; each file here holds one decision: the rule as decided, why, the evidence, what it reversed, and the condition that would justify revisiting it.

**A boundary changes by a new file here**, saying which decision it reverses, in the same commit as the evidence and the update to the section that owns it (CLAUDE.md, "Authority"). A decision recorded only in a commit message has not been recorded. Name files `YYYY-MM-DD-slug.md`; link the decision from the section it governs.

Decisions moved out of the foundation on 2026-12-12 carry the date they first appeared in it, not the date they were moved.

| Date | Decision | Governs |
|---|---|---|
| 2026-12-11 | [An open panel may wait on a late value](2026-12-11-panel-waits-on-late-picture.md) | §6 |
| 2026-12-11 | [A result set may be live as a whole](2026-12-11-whole-listing-lease.md) | §7 |
| 2026-12-12 | [The audience is a framework others build on](2026-12-12-audience-is-a-framework.md) | §4 |
| 2026-12-12 | [A late result is said in the entry, not the list](2026-12-12-busy-note-in-the-entry.md) | §7 |
| 2026-12-12 | [Config, as built](2026-12-12-config-as-built.md) | §14 |
| 2026-12-12 | [The daemon is required](2026-12-12-daemon-required.md) | §15 |
| 2026-12-12 | [A key is resolved by asking Core, not by a table the Frontend holds](2026-12-12-keys-are-asked.md) | §9.5 |
| 2026-12-12 | [A picture may arrive after its card](2026-12-12-picture-after-card.md) | §10 |
| 2026-12-12 | [A Provider is capabilities, not one wide interface](2026-12-12-provider-capabilities.md) | §4 |
| 2026-12-12 | [Residency did not reopen two conditions](2026-12-12-residency-did-not-reopen.md) | §6.2 (thread-safety) |
| 2026-12-12 | [A saved query uses only Modifiers that say what they mean](2026-12-12-saved-queries-say-what-they-mean.md) | §12 |
| 2026-12-12 | [Security is structural, never an option](2026-12-12-security-is-structural.md) | §15 and every future mechanism |
| 2026-12-12 | [The foundation is a spec with a decision log beside it](2026-12-12-spec-and-decision-log.md) | `docs/foundation/`, `docs/decisions/`, CLAUDE.md |
| 2026-12-12 | [A subscription name is a family and members](2026-12-12-subscription-families.md) | §6 |
| 2026-12-12 | [A surface that stays up is the same Frontend with a different composition](2026-12-12-pinned-surface.md) | §9.1, §10 |
| 2026-12-12 | [An Integrator may run in a confined worker process](2026-12-12-integrators-out-of-process.md) | §4.2, §5.1, §15 |
| 2026-12-12 | [The shell replaces the Rust Wayland frontend](2026-12-12-shell-is-the-frontend.md) | §9.1, §10, §15 |
| 2026-12-12 | [A panel may name a window to show](2026-12-12-panel-window-view.md) | §9.4, §10.4, §10.5 |
| 2026-12-12 | [Held cycling wraps, and the shell does it for any list](2026-12-12-cursor-cycle.md) | §1.1, §9.5 |
| 2026-12-12 | [A live Item can be pinned, and the bar shows what is pinned](2026-12-12-live-and-pinned.md) | §9.1, §10.5, §15 |
| 2026-12-14 | [A panel may picture several windows, and a relation may be volatile](2026-12-14-workspaces.md) | §3, §9.4, §13.3 |
| 2026-12-14 | [An action may produce text for the clipboard](2026-12-14-command-output.md) | §11.1, §14 |
| 2026-12-14 | [A worker may hold one credential file](2026-12-14-worker-credential.md) | §15 |
| 2026-12-15 | [Coalesce replaceable worker values within a lease](2026-12-15-worker-values.md) | §6.2, §15 |
| 2026-12-15 | [Audio owns output and player discovery](2026-12-15-audio-scope.md) | §4.6, §8 |
| 2026-12-15 | [A meter uses a visible card lease](2026-12-15-audio-meter-leases.md) | §6.2, §10.4, §15 |
| 2026-12-15 | [Independent hardware sessions](2026-12-15-surface-sessions.md) | §4.2, §6.2, §9.1, §11, §15 |
| 2026-12-15 | [Balance records and manual restoration](2026-12-15-balance-ownership.md) | §5.13, §6.2, §14, §15 |
| 2026-12-15 | [Private topology trial](2026-12-15-private-graph.md) | §5.13, §8.1, §15 |
| 2026-12-16 | [A surface may create and forget a balance pair](2026-12-16-balance-pairs-from-surfaces.md) | §4.1, §6.2, §10.3 |
