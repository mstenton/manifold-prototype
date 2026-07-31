# Registry placement

§3.2 says Core holds the registry and owns nothing in it. That's a statement about the *model*: who is responsible for the instance, and who is forbidden from knowing what's in it. It says nothing about which crate the registry's *types* — the contract types, the error type, the lookup structure — should be defined in, because the foundation doesn't talk about crates at all. This note is the implementation reasoning that fills that gap; it doesn't belong in the foundation because it would change if the crate layout changed without the model changing at all.

## The problem

A Provider registers a facet's contract. An Adapter looks one up before matching. Both need to *name* the registration types — `FacetContract`, `RegistryError`, whatever the contract type turns out to be called — in their own function signatures, because registering or looking up a contract requires referring to its type.

If those types were defined in `manifold-core` (the crate that matches where §3.2 says the *instance* lives), then `manifold-provider` and `manifold-adapter` would each need `manifold-core` as a dependency just to spell the type of the thing they're registering. But `manifold-core` already depends on both `manifold-provider` and `manifold-adapter` — it has to, since Core is the only role permitted to know both exist (§4, §5.2). Provider or Adapter depending back on Core would be a dependency cycle, which Cargo does not allow and which would also be a straightforward violation of the role boundary in spirit: Core is supposed to be the thing that knows about everyone else, not the other way round.

## The resolution

Split the type from the instance. The registration *types* — what a contract looks like, what a lookup error looks like — live in `manifold-vocab`, the crate everything already depends on (it has zero dependencies of its own and sits at the bottom of the graph). The registry *instance* — an actual populated `Registry` value, holding whatever's been registered by whichever Providers and Adapters ran — lives in Core, as a field on the `Core` struct.

This makes "Core holds the registry, Core owns nothing in it" true in a very literal, compiler-checked sense: Core's source code never needs to write a `match` over `FacetContract`'s variants or otherwise interpret what's inside a registered contract. It just owns a `Registry` value and calls its `register_*`/`lookup_*` methods, which is exactly the "symbol table" relationship §3.2 describes — Core can tell you a name is registered and reject a conflicting second registration, without ever being the thing that decides what `path` or `container` *mean*.

## Why this stays out of the foundation

The foundation is authoritative on boundaries, not on crate topology (see `CLAUDE.md`, "Authority"). If the workspace were reorganized tomorrow — crates merged, split differently, renamed — this reasoning would need to be redone, but §3.2's actual rule ("Core holds the registry, Core owns nothing in it") wouldn't change at all. That's the test for what goes in `docs/foundation/` versus `docs/notes/`: does the reasoning survive a refactor that doesn't touch the model? This doesn't, so it's here instead.
