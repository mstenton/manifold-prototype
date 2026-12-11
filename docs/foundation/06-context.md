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

Integrators are woken on demand. Nothing runs that has not been asked for, so cold start is unaffected by the existence of live state. A subscription is granted as a **lease**, held by the surface element that declared the need — a panel, a card with a bound value (§10.5), a section (§7.1), or the Selection View for a Provider whose whole listing is live (§7.1). Not by the Layer or the Scope. Release on unmount, when the card leaves the viewport, or when the listing is no longer the one shown.

**Decision — the pipeline is request–response.** A search has one answer. There is no partial-emission protocol and no callbacks into Providers. This is a statement about semantics, not about threads: Core may execute a Provider on an isolated worker under a time budget, and a Provider that exceeds its budget returns a partial or empty answer **with a reason**, carried by the shared unavailability type (§11.5). Live external state is event-driven and lives behind subscriptions, owned exclusively by Integrators.

**Decision — an open panel may wait on a late value (reverses "a lease is declared by what is bound", for the item Layer's panel only).** A Provider's picture (the `picture` of its `Presents` capability) that answers `Err` (the source was too slow, §11.5) is not final. Core then holds a lease on its `picture_subscription`, for the context panel, for as long as that Layer is the top one and the picture is outstanding. The Integrator that finishes the work sends the existing `Invalidate` for that lease and nothing else: it names no value, Core asks `picture` again and is answered from what the Integrator now has, and the panel's picture changes in place. A Layer left, or a picture settled either way, ends the wait and releases the lease. No second delivery path, no callback into a Provider, no new event. Evidence: music artwork, which cost more than the 20 ms the source waits (`docs/notes/item-layer-picture.md`); before this a song opened without its cover and kept none until reopened. Late *facts* (`docs/notes/capability-facts.md`) would use the same lease; none is built.

**Decision — a subscription name is a family and members, and who serves it is asked when a lease is granted (reverses "Core validates names against what Integrators listed when it loaded").** A name is a *family* (`system.temp`) and, for a family with one live value for each thing the machine has, the *members* that say which (`hwmon3/temp1`); a fixed name is a family with none. The grammar is one type in the vocabulary (§2), and a domain that shares a family between its Provider and its Integrator writes it once in a protocol crate, which depends on no other role. Core asks each Integrator whether it serves a name as the lease changes, so a device plugged in while the program runs is served as soon as it is there. A name no Integrator serves is a card with nothing to bind, and it shows what it declared; it is not a reason to stop. Evidence: the system Provider looks at the machine again after a while and lists a card for a new device, bound to a name its Integrator had not listed at the start, which Core refused by panicking; `crates/core/tests/hotplug_leases.rs`.

*Consequence:* the thread-safety requirement is one event type wide; everything else may remain single-threaded and reference-counted. *Revisit if* the process becomes resident.
