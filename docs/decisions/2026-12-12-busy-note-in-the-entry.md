# A late result is said in the entry, not the list

- **Date:** 2026-12-12 (first appeared in the foundation; the log was started 2026-12-12)
- **Status:** in force
- **Governs:** §7, [07-content-arrival.md](../foundation/07-content-arrival.md)

## The rule

**Decision — a result that is still coming is said in the entry, not in the list (adds a third state beside "has items" and "empty").** A Provider whose answer takes longer than the latency budget (§1.2) returns what it has at once and says what it is still waiting for, through `Provider::awaiting(query, source)`. Core gathers those into one note, "searching YouTube…", and exposes it as `EntryView.busy`. A Frontend draws it trailing the query, in the bar, and never among the cards. A Provider that fails says so through its reason (§5.10) and is not also awaited; one that found nothing has answered and is not awaited either. The note clears when the live re-run that the answer causes asks again and gets nothing, which is why the re-run path asks `awaiting` itself and does not leave it to a keystroke.

## Why, evidence, and when to revisit

*Evidence:* a search through `yt-dlp` measured 1.6–2.0 s against a 100 ms budget, so the answer cannot be waited for; an empty list during that time reads as "nothing found" (§5.10), and a spinner card among the results moves every card under it when it goes (§5.12). The Core tests in `crates/core/tests/awaiting.rs` and `youtube.rs` hold it, the second with the real Integrator and a first frame measured under 100 ms. *Revisit if* a Provider needs to say how far along it is; this says only that it is not done.
