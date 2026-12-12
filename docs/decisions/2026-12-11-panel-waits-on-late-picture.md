# An open panel may wait on a late value

- **Date:** 2026-12-11 (first appeared in the foundation; the log was started 2026-12-12)
- **Status:** in force
- **Governs:** §6, [06-context.md](../foundation/06-context.md)

## The rule

**Decision — an open panel may wait on a late value (reverses "a lease is declared by what is bound", for the item Layer's panel only).** A Provider's picture (the `picture` of its `Presents` capability) that answers `Err` (the source was too slow, §11.5) is not final. Core then holds a lease on its `picture_subscription`, for the context panel, for as long as that Layer is the top one and the picture is outstanding. The Integrator that finishes the work sends the existing `Invalidate` for that lease and nothing else: it names no value, Core asks `picture` again and is answered from what the Integrator now has, and the panel's picture changes in place. A Layer left, or a picture settled either way, ends the wait and releases the lease. No second delivery path, no callback into a Provider, no new event.

## Why, evidence, and when to revisit

Evidence: music artwork, which cost more than the 20 ms the source waits (`docs/notes/item-layer-picture.md`); before this a song opened without its cover and kept none until reopened. Late *facts* (`docs/notes/capability-facts.md`) would use the same lease; none is built.
