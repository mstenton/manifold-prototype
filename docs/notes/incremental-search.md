# Incremental search (to come back to)

Not a decision. A proposal that was assessed and set aside until a measurement
says it is needed. It is recorded with the reasoning so it is not rediscovered
as new, and so the evidence that would reopen it is written down.

## The proposal

Search is one synchronous answer per keystroke, and its only escape hatch is
`TimedOut` with partial results. Make it incremental: debounce, generation IDs
so stale work cannot overwrite fresh, cancellation on keystroke (the §13.2
lifecycle already used by the preview pane). Cheap Providers answer first, slow
ones fill in, the anchor does not move (§5.12), and *a cap that costs
correctness becomes a result that arrives late*.

## Why it was set aside

- **The motivating case was solved by cost.** `#size(>2gb)` lost matches under
  the time cap: 3 of 19 within 58 ms. Keeping size and mtime in the files
  snapshot made it 19 of 19 in about 5 ms
  ([declarative-modifiers.md](declarative-modifiers.md)). The problem was what a
  search had to read, not that it had to be waited for.
- **A ranked list is not a preview.** The preview pane has one subject and no
  order, so a late answer replaces it harmlessly. A search result is a position
  in a ranking, and a late result has two places to go, both wrong: appended
  below worse matches (the list is then not the ranking), or inserted above the
  cursor (the anchor moves, §5.12). The §13.2 lifecycle is sound for the thing
  it was written for, and does not carry over by analogy.
- **§16 rejects the general form.** *Async throughout* infects every signature
  to serve a process that lives seconds; request-response with isolated
  execution and time budgets is the chosen answer (§6.2).
- **The slow case has a mechanism.** A Provider that cannot be quick can be a
  section that holds in search (§9.2, `LiveResultSet`), which is allowed to
  arrive late *because it is its own section* and so cannot reorder another's.

## What would reopen it

A measurement, not a preference (§1.2): a Provider whose useful answer cannot be
brought under the budget by making the data it reads cheaper, and for which a
late-arriving section is not an acceptable shape. Then the open questions are:

- Where late results may go without moving the anchor. The likely answer is
  "only into a section of their own, below", which is what holds-in-search
  already is, and so may mean extending that mechanism and not replacing the
  model.
- Whether cancellation can be real for Providers that block on an Integrator
  (§6.2 isolates execution; it does not promise interruption).
- What an empty Entry shows while the first section is still pending, so that
  absence is never taken for "nothing found" (§5.10).

## What it would reverse

Part of §16's *Async throughout*, and §6.2's statement that search is one
request and one answer. Neither should change without the measurement above in
the same commit.
