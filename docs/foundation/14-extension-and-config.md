> **Manifold — Foundation, §14.** Normative on boundaries. See [index](00-index.md) for the section map and the authority rule.

---

## 14. Extension and configuration

**Decision — extension is declarative.** Third-party extension is by declaration: config describes a Provider that runs a command and shapes its output, and describes actions. No interpreter executes in the keystroke path.

A plugin may do anything it likes *behind* its declared interface, including running its own daemon or holding its own connections. The constraint is on the interface, not the implementation.

**The declaration language is not the implementation language.** A declaration names a command; that command may be written in anything. Extending the framework itself requires Rust, but writing a Provider requires only configuration, and the work behind it belongs to its author.

**A declarative Provider binds live values by expression.** Configuration cannot hold a closure, so a declarative Provider names its live source in the value itself rather than supplying a callback. Without this, bound cards (§10.5) would be a privilege of compiled Providers and the declarative path could never express a live domain.

*Consequence, and it is an obligation:* **a plugin that hangs must not hang the launcher.** Bounded channels, time budgets on probes and searches, and a non-responding plugin degrades to unavailable-with-a-reason (§11.5).

**Decision — config authority.** Config may **define** actions, their matching predicates, and keybindings. It may **select and shape** Providers, Adapters and Integrators but not define them, except through the declarative Provider mechanism above. Layer kinds, facets, roles and arrangements are framework-owned and not config-definable.

A config-defined action carries a predicate over kind, facets and metadata — *text matching this pattern affords Open in Browser, routed to the browser Integrator*. Predicates are what make declarative extension useful rather than cosmetic, and they are also where irrelevant-action accumulation (§11.1) could reappear, so predicates are matched, not merely suggested.

**Decision — identity.** Names are compile-time constants where possible; dynamically registered names are fixed once at config load. Interning is introduced only where a measured need appears. A Core is built once per configuration and dropped when the file changes, so a name never outlives the config that fixed it. *Decided 2026-12-12 that residency does not reopen this: [residency-did-not-reopen](../decisions/2026-12-12-residency-did-not-reopen.md).*

These three are one posture: extension is declarative data, loaded once, never executing in the hot path. Reversing any one should force re-examination of the other two.

Config attaches at resolution, never at declaration — it overrides what an author asked for without the author knowing.
