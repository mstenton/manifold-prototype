# Ranked candidates in the Entry — a future direction

Not scoped. Not §12.2, and not built by the pending-completion-slot task
that landed ghost text. Recorded here because it bears directly on
§12.1's precedence and source-ranking work — whoever picks that up
should treat this as a deliberate input, not discover the tension after
the fact by trying to bolt cycling onto ghost text and finding it
doesn't fit.

## The idea

§12.2's ghost text shows one candidate — the single clear continuation,
chosen by Core on count and confidence (`surfacing_for` in
`manifold-core/src/lib.rs`). The direction worth considering later is
richer: once a candidate is surfacing, Down cycles to the next-ranked
one, still rendered inline as ghost text, still committed with Tab.

The appeal is real, not just economical. It supports working from the
Entry alone — eyes on one line, not scanning a list below it — which
could make the Entry a genuine minimal control surface in its own right,
rather than only a filter on top of a Selection View. That's a product
direction, not a nice-to-have.

## Why it is not ghost text as specified

§12.2 draws a firm line: ghost text is *"an affordance, not a selectable
thing,"* specifically so it does not compete with §3.3's three
selectable roles.

The moment a key moves between candidates, there is a current one among
several — which is selection in every sense that matters, just rendered
inline instead of as a row. That is cards mode wearing ghost text's
presentation. §12.2 separates the two deliberately, precisely so a
keystroke does not behave inconsistently depending on how many
candidates happen to exist — the same reasoning that keeps the
surfacing decision in Core rather than a Provider (§12.2: "if a Provider
could choose, the same keystroke would behave differently in different
scopes").

So this is a **third mode**, not an extension of ghost text: an inline,
single-line cursor over ranked candidates. It needs its own name, its
own rule for what counts as selectable inline versus in a Selection
View, and its own account of how it relates to §3.3 — an inline
selection is still a selection, and probably still wants `CardKey`
semantics rather than being structurally excluded the way plain ghost
text is (`interaction::PendingCompletion` deliberately carries none).

## Why it matters for §12.1 now

If Down is meant to cycle ranked candidates, the **order** §12.1 assigns
to structural, subject-derived and content candidates stops being just a
tie-breaker for which one wins — it becomes the order a person cycles
through. That's a materially stronger requirement than "pick the best
one." A confusing rank order is invisible when only the top result ever
surfaces; it is immediately felt the moment cycling exposes it.

Worth deciding, before or during the precedence task, whether source
ranking is being designed for "best guess" alone or for "best guess, and
a coherent sequence behind it." The two are not automatically the same
thing, and retrofitting the second onto a ranking built only for the
first is exactly the kind of rework this note exists to avoid.

## Not decided

- What this mode is called, and where it sits relative to §3.3.
- Whether Down here conflicts with Down's existing meaning (move the
  Cursor) — likely resolved by scope: this only activates once a
  candidate is already surfacing, and needs its own binding story worked
  out regardless.
- Whether it replaces cards mode, sits alongside it, or is what cards
  mode becomes when the results are the Entry itself rather than a
  Selection View.

None of this is being built now. This note exists so the day someone
wants Down to cycle candidates, they start from "here is the tension
with §12.2 and the open questions" instead of rediscovering that ghost
text was never designed to hold a selection.
