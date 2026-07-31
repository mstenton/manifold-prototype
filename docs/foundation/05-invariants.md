> **Manifold — Foundation, §5.** Normative on boundaries. See [index](00-index.md) for the section map and the authority rule.

---

## 5. Invariants

Checkable. A violation is a defect, not a preference.

1. **Only Integrators hold connections.** No Provider, Adapter or Core code carries knowledge of a specific named external program — its protocol, its flags, its output format — or spawns its binary. The test: *does this knowledge become wrong when the user swaps tools?* Fuzzy matching does not. One tool's argument syntax does. The operating system and its filesystem are not external programs.
2. **Provider and Adapter never reference each other.** Core is the only role that knows both exist.
3. **Authors declare semantics; Core resolves; Frontends realize.**
4. **Everything a Provider declares has a text-or-glyph form** (§10.4).
5. **Every region has exactly one author.** Whoever authors a Layer authors its panel.
6. **Presentation never determines placement.** Nothing chooses its region by styling itself into one.
7. **Only Integrators originate events.**
8. **Only world context can go stale.** This is why it alone carries a freshness policy, and why premises are checked twice.
9. **An action is never running.** It is declared, offered, pending, or invoked. Work that outlives invocation is a job.
10. **Availability is never silent.** An action that cannot run is shown unavailable with a reason, or is not declared.
11. **Focus never leaves Entry or Selection View, and keys never change meaning.**
12. **Async content never moves the interaction anchor**, and live values never reflow their card.
13. **An action's subject is the thing its Layer says it is.** Actions are never injected onto items they do not act on (§13.3).
14. **The Entry and the Layer stack are one state**, reached two ways and never implemented twice (§12.3).
