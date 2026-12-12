> **Manifold — Foundation, §7.** Normative on boundaries. See [index](00-index.md) for the section map and the authority rule.

---

## 7. How content arrives

There is one pipeline, and nothing bypasses it:

> **content arrives → rank → section → capabilities bid → render**

Only two things vary: what woke the pipeline, and whether the arriving content replaces what is there or adds to it.

| Trigger | Behaviour |
|---|---|
| The query changed | Replace |
| An Integrator event fired | Replace |
| A Layer opened needing a reference (§13.3) | Replace |
| The user asked for more (§11.5) | Extend |

Everything else is a combination of those. Streaming standard input is a query fetch woken by an event. Reference materialisation is a query fetch woken by navigation. Nothing downstream of arrival knows or cares which trigger fired.

**A Provider implements one method: search.** That is the entire default contract. A Provider opts into more only where its domain needs it, and doing so does not change how `search` is written.

Probes and subscriptions (§6.2) are not on this axis. They never produce items; they answer premises and feed bound values.

### 7.1 Live result sets

**A Layer's cursor defaults to the first card that is not a Control.** Controls are always available and are never what was being looked for, so a cursor defaulting to Back would make the default gesture a null one.

A Provider may declare that a held query re-runs when an Integrator event fires. The pipeline is identical — fuzzy matching, weighting, sectioning and capability bidding all behave exactly as on a keystroke.

**The section holds the lease** (§6.2). When the section unmounts, the lease releases and ticking stops.

**Decision — a result set may be live as a whole (reverses "the section holds the lease", for a Provider that declares no section).** A Provider may declare that its whole listing re-runs on a subscription, naming no section. The Selection View (§9.3) then holds the lease for as long as that Provider contributes to the listing the top Layer shows, whether or not any card of it is on screen. The rest is unchanged: the Integrator sends `Invalidate`, Core coalesces, the same ordering and anchoring rules apply, and the lease releases when the listing is left. *Decided 2026-12-11: [whole-listing-lease](../decisions/2026-12-11-whole-listing-lease.md).*

Three rules make this usable, and they govern a re-run the user did not cause — an event firing underneath them, nothing asked for. Typing is a different situation: it resets the cursor to the top match, because a person typing is actively re-specifying what they want, and the cursor's previous position belonged to a query they have already abandoned.

**Anchor by identity, never by position.** Cursor and Selection bind to item ids (§3.2) across a re-run. If the item under the Cursor is gone, the Cursor takes the nearest survivor by prior position. A Selection shrinks silently as members disappear, which is why validation is per-member at invocation (§4.4).

**Ordering is stable by default.** Weights are not recomputed on an event. New items insert at their rank, existing items do not move, and departures leave the rest in place. Re-ranking happens on query change only. Without this, rows swap under the user's fingers and §5.12 is violated in the most disruptive way available.

A Provider may declare its ordering **volatile** where live re-ranking is the point — a process list sorted by current CPU. Opt-in, and the Provider accepts the consequences for the Cursor.

**Core coalesces.** Events can fire faster than anything useful. Core holds a floor on re-run frequency rather than trusting each Integrator to behave.

**Decision — a result that is still coming is said in the entry, not in the list (adds a third state beside "has items" and "empty").** A Provider whose answer takes longer than the latency budget (§1.2) returns what it has at once and says what it is still waiting for, through `Provider::awaiting(query, source)`. Core gathers those into one note, "searching YouTube…", and exposes it as `EntryView.busy`. A Frontend draws it trailing the query, in the bar, and never among the cards. A Provider that fails says so through its reason (§5.10) and is not also awaited; one that found nothing has answered and is not awaited either. The note clears when the live re-run that the answer causes asks again and gets nothing, which is why the re-run path asks `awaiting` itself and does not leave it to a keystroke. *Decided 2026-12-12: [busy-note-in-the-entry](../decisions/2026-12-12-busy-note-in-the-entry.md).*

### 7.2 Standard input

Reading items from standard input is the model at minimum complexity: stdin is the simplest possible Provider, stdout the simplest possible Adapter, and every line is a glyph and a primary with nothing else — exactly the floor §10.2 requires.

It is also table stakes. Every serious Linux launcher supports it, and a launcher that does not will not replace one that does.

If the pipe stays open and lines continue to arrive, that is a live result set (§7.1) with a different event source. The simplest Provider and the most exotic one land on identical machinery.
