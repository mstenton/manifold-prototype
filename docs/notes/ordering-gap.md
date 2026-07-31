# The ordering gap

No ordering exists yet, anywhere in this codebase. This is not the
foundation being wrong — §10.6 already specifies what ordering should
be, in enough detail to implement it. The code just doesn't implement
that specification yet. Recorded here so the gap is visible rather than
discovered later by someone assuming `flat_map` was a design decision.

## What actually happens today

The files Provider (`manifold-provider-files`) builds its Item list by
iterating `std::fs::read_dir`, in whatever order the filesystem happens
to hand entries back. That order is not alphabetical, not creation
order, not anything a user would recognise as a sort — it's filesystem
order, which on most Linux filesystems is close to directory-entry
insertion order (and can change across runs if entries are added,
removed, or the directory is compacted). Nothing in `FilesProvider`
reorders this. A quick look at a real `$HOME` listing makes this
obvious — `.cargo`, `.local`, `.ssh`, `Downloads`, `Pictures`, `.steam`
is not any ordering a user asked for; it's just the order the kernel
returned entries in.

The stdin Provider is similar in spirit: it preserves the order lines
arrived in, which is at least a defensible default (arrival order), but
it's also not *ranking* — it's an absence of ranking that happens to
look reasonable for one Provider and arbitrary for the other.

## What §10.6 actually specifies

§10.6 splits ordering into two roles, deliberately:

- **A Provider supplies weight.** Match quality, fuzzy scoring, field
  priority, optionally blended with historical usage — domain-specific,
  and the Provider's job because only the Provider knows what "a good
  match" means for its own domain.
- **Core owns final ordering and placement.** How weights resolve into
  a sequence, and how sections sit relative to each other, is explicitly
  Core's responsibility, not any Provider's.

Neither half exists. No Provider in this codebase computes or attaches
a weight to anything it returns — `SearchResult` doesn't even have a
field for one. And Core doesn't do anything resembling ordering either
— see the next section.

## Where this shows up in the code, concretely

`Core::query` (`manifold-core/src/lib.rs`) currently does this:

```rust
let items: Vec<Item> = self
    .providers
    .iter()
    .flat_map(|provider| provider.search(query).items)
    .collect();
```

`flat_map` concatenates: everything Provider 1 returns, then everything
Provider 2 returns, then Provider 3, in provider-list order, each
Provider's own items in whatever order that Provider produced them.
There is no merge step, no interleaving, no comparison between an item
from one Provider and an item from another. This *looks* like it could
be correct — nothing currently visibly breaks — but that's an accident
of the current test harness, not evidence the logic is right: **exactly
one Provider is ever constructed per invocation** right now (`manifold-cli`
picks stdin or files via `MANIFOLD_PROVIDER`, never both). `flat_map`
over a list containing one Provider's output is indistinguishable from
a correctly-ordered result, because there is nothing to get wrong yet.
The moment two Providers run in the same query, `flat_map`'s behaviour
(everything from Provider A, then everything from Provider B, no
interleaving by relevance) is almost certainly not what anyone wants,
and there is no weight for Core to even attempt a merge with if it tried.

## What's missing, concretely, to close this gap

1. A place for a Provider to attach a weight to each item it returns —
   `SearchResult` doesn't carry one today.
2. At least one Provider that actually computes a weight instead of
   returning items in arbitrary or arrival order.
3. A real implementation in `Core::query` that merges multiple
   Providers' weighted results into one ordered sequence, replacing the
   `flat_map` concatenation.
4. Given §10.6's ordering-stability language for live result sets (not
   relevant to this synchronous slice yet, but worth remembering when
   this gap closes): once ordering exists, re-ranking on every event
   is explicitly *not* what's wanted for most Providers — only a
   Provider that opts into "volatile" ordering should re-sort on a
   live update.

None of this is being built now. This note exists so that the day a
second Provider runs in the same query — or a Provider wants its match
quality to actually influence position — whoever picks this up starts
from "here is the gap and where it lives" instead of rediscovering that
`flat_map` was never a decision.
