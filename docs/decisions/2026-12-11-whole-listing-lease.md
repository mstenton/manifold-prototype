# A result set may be live as a whole

- **Date:** 2026-12-11 (first appeared in the foundation; the log was started 2026-12-12)
- **Status:** in force
- **Governs:** §7, [07-content-arrival.md](../foundation/07-content-arrival.md)

## The rule

**Decision — a result set may be live as a whole (reverses "the section holds the lease", for a Provider that declares no section).** A Provider may declare that its whole listing re-runs on a subscription, naming no section. The Selection View (§9.3) then holds the lease for as long as that Provider contributes to the listing the top Layer shows, whether or not any card of it is on screen. The rest is unchanged: the Integrator sends `Invalidate`, Core coalesces, the same ordering and anchoring rules apply, and the lease releases when the listing is left.

## Why, evidence, and when to revisit

*Evidence:* a section's lease needs a card in that section on screen, and a section is always shown with a heading (§9.2). Streaming standard input (§7.2) meets both. With nothing yet arrived there is no card to hold a lease, so nothing could ever wake the empty list; and a section declared to hold one would put a heading above every piped list, which the one-line floor (§10.2, §17) cannot carry. `docs/notes/streaming-stdin.md` has the findings; the Core tests `a_whole_listing_is_leased_while_empty_and_wakes_when_something_arrives` and `a_whole_listing_lease_is_released_when_the_listing_is_left` hold them. *Revisit if* a section needs to be empty and live while its Provider is not otherwise listed.
