# A Provider is capabilities, not one wide interface

- **Date:** 2026-12-12 (first appeared in the foundation; the log was started 2026-12-12)
- **Status:** in force
- **Governs:** §4, [04-roles.md](../foundation/04-roles.md)

## The rule

**A Provider's parts are capabilities, not one wide interface.** Every Provider lists things (`search` is the only required method); what else it does is separate, and each part is asked only of a Provider that has it. The capabilities are `Presents` (what it says of an Item and of a place it owns, in a Layer's panel, §9.4, §13.1), `Ranks` (how its items are weighed, recorded and counted, §10.6), `Completes` (the Modifiers and values it offers while a request is typed, §12), `Relates` (what its items are sightings of, the relations they offer and the lazy facts they resolve, §3.2, §13.3), `Arranges` (its sections and which result sets stay live, §9.2, §7.1) and `Browses` (its containers: their children, the search beneath them, how a card commits, §8, §9.3). A Provider reaches each through an accessor (`presents()`, `ranks()`, ...) that returns itself or nothing, so it states only the parts it has. Core's questions are methods on `dyn Provider` that answer as a Provider without the capability would, so that an absent capability is decided once, in the Provider crate, and not at each call site.

## Why, evidence, and when to revisit

*Why:* a Provider was one interface of 29 methods, each added when a feature needed it, all optional but one; a third party cannot be asked to read that, and a permission manifest cannot be derived from it. Carved out where a group is asked together and few Providers have it; the capabilities are Core's to ask and no Provider's to call (§5.2). *Revisit if* a capability turns out to be asked one method at a time, or the eight search and children variants (`search_limited`, `search_under`, `children_under`, ...) are replaced by one request type, which the query language is likely to do.
