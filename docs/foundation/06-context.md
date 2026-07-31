> **Manifold — Foundation, §6.** Normative on boundaries. See [index](00-index.md) for the section map and the authority rule.

---

## 6. Context

Four kinds, ordered by cost; each pipeline stage uses the kinds above it plus one.

| Kind | What | Can it lie? |
|---|---|---|
| **Session** | Query, scope, Layer stack, attachment | No — Core owns it |
| **Intrinsic** | Kind, facets, provenance, metadata | No — travels with the item |
| **World** | Live state of external software | **Yes** |
| **Intent** | The chosen action and its premise | No — fixed at selection |

Discovery uses session context. Candidate actions add intrinsic. Offering adds world. Execution adds intent and re-reads world.

The ordering is not cosmetic. Candidate generation runs for every item on every keystroke and must use only free context; the expensive question is asked once, against an already-narrowed set. This is why a git capability bids on the cheap `path` facet and carries its worktree check as a premise.

### 6.1 Two checkpoints

A premise is checked twice: once when deciding whether to **offer** an action, and again immediately before **invoking** it. Failure at the second checkpoint is not a handler error — it means the premise the action was offered under no longer holds, and it is reported as that.

This matters more for pending actions, which may wait while the world moves.

### 6.2 Probes, subscriptions and leases

Both are Integrator-owned; they differ in lifetime.

A **probe** is answered once, cached under a freshness policy, and dropped. A **subscription** holds a connection and pushes events until released.

Integrators are woken on demand. Nothing runs that has not been asked for, so cold start is unaffected by the existence of live state. A subscription is granted as a **lease**, held by the surface element that declared the need — a panel, or a card with a bound value (§10.5). Not by the Layer or the Scope. Release on unmount or when the card leaves the viewport.

**Decision — the pipeline is request–response.** A search has one answer. There is no partial-emission protocol and no callbacks into Providers. This is a statement about semantics, not about threads: Core may execute a Provider on an isolated worker under a time budget, and a Provider that exceeds its budget returns a partial or empty answer **with a reason**, carried by the shared unavailability type (§11.5). Live external state is event-driven and lives behind subscriptions, owned exclusively by Integrators.

*Consequence:* the thread-safety requirement is one event type wide; everything else may remain single-threaded and reference-counted. *Revisit if* the process becomes resident.
