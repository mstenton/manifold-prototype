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

## Delivery is now built

The late-value mechanism exists (§6.2, "an open panel may wait on a late
value"): a ContextPanel lease on a Provider-named subscription, woken by the
existing `Invalidate`, which makes Core ask again. It carries pictures today.
A late fact would reuse it: the Adapter names the fact, an Integrator probes
it off the open path, and `Invalidate` makes Core ask for the details again.
What is still unbuilt is the fact itself (Adapter side, Integrator answer
shape), with the git repository for a file as the first candidate.
