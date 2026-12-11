# Facts contributed by capabilities (§13.1) — not built

§13.1 says any role with something to say about a subject may contribute
inspection facts, matched the way actions are. Providers now do
(`Provider::details`). An Adapter or Integrator contributing — a file's git
status, its repository, a track's tags the files Provider never read — is not
built, because it needs a mechanism rather than a method, and §16 and §5
constrain its shape.

## What it needs

- **Adapter side:** `Adapter::details(subject) -> Vec<…>` can only *name* a
  fact, never fetch it: an Adapter names no program (§5.1). So it would return
  a request in domain terms, as an action's premise does (§6.1).
- **Integrator side:** `probe` answers a bool, and `source` feeds a Provider.
  A fact is neither: it is text for Core to show. A third answer shape on
  `Integrator`, or `probe` widened to return a value.
- **Core:** run them under §6.2's freshness policy and *not on the Layer's
  open path*, so the panel needs to fill in afterwards. That is the same
  problem the picture note leaves open: a late value reaching an open Layer.

## Decision wanted

One mechanism should serve both late facts and late pictures: the panel's
bound values (§6.2) already deliver Integrator-owned values to an open region
under a lease. Extending it from the Layer-wide now-playing panel to a
per-subject panel would cover both. That is a boundary change to §6.2 and
should be made as one, with the evidence of a first fact (the git repository
for a file is the obvious one), not as a second delivery path.
