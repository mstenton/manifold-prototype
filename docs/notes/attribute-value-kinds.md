# Attribute value kinds

Governs §3.2 ("Attributes are typed"). This is the reasoning behind that decision, not the decision itself — the foundation states the rule and its rationale; this records the alternatives and why they lost.

## Why not floating point

Two independent problems, either one sufficient on its own.

**Representation.** Most decimals a domain actually produces — a rating out of five, a percentage, a playback position as a fraction of duration — are not exactly representable in binary floating point. `0.1 + 0.2 != 0.3` is the canned example, but the real cost is quieter: two Providers computing what should be the same value by different arithmetic paths can disagree in the last bit, and nothing surfaces that as an error.

**Ordering.** `NaN` is not equal to itself, and is neither less than nor greater than any other float. Ranking is the central operation of the whole model — search results are ranked, sections are ordered, weights determine position. A value type that can silently break the ordering contract is disqualified for that reason alone, independent of the precision problem.

Fixed-point (`Integer { value, unit }`, e.g. `45 Tenths`) sidesteps both: integers compare totally, and the scale is explicit rather than implicit in however many bits happened to survive a division.

*Would bring it back:* a domain that needs true continuous values — physical simulation, audio-sample-accurate timing — where fixed-point's scale has to be chosen small enough to matter and the value genuinely does not decompose into an integer count of some unit. Nothing in the framework needs this yet.

## Why not boolean

A boolean attribute and a facet say the same thing twice, in two vocabularies that disagree about how to say "no."

A facet's absence *is* "no" — there is no `playable: false`, there is either `playable` in the set or there isn't. If attributes could also hold booleans, a Provider could set `playable: false` on an item that also lacks the `playable` facet, and now there are two ways to ask "can I play this," and they can drift out of sync. The failure mode is exactly the one facets vs. attributes already exists to prevent (§3.2, "Facets are not attributes"): the same fact expressed in two places, with no mechanism keeping them consistent.

Every candidate use case that looked like it needed a boolean attribute turned out, on inspection, to be a predicate a capability could match on — which makes it a facet by definition.

*Would bring it back:* a genuine counterexample — a fact that is a value read to build an invocation (the attribute test) but is also binary — has not appeared. If one does, it likely means the fact is graded (more than two states are coming) and should have been an enum-shaped attribute instead, not that boolean needs to exist.

## Why List was deferred, not specified

This one is not "excluded," it's "not yet." The difference matters: floating point and boolean are ruled out on their merits. `List` was left out because specifying it correctly requires information nothing in stage one has.

The registry's whole value is that a capability matching an attribute name is guaranteed the shape it expects (§3.2, "A facet may declare a required attribute and its type"). For a scalar attribute, "shape" is just `Text` or `Integer` — cheap to state, cheap to check. For a list, the useful question isn't "is this a list," it's "a list of what" — a list of strings and a list of durations are not interchangeable to a consumer, and a registry entry that only says `List` doesn't protect against that mismatch. It would be *less* safe than not having lists at all, because it would look like a checked contract while actually being a wildcard.

Nobody has hit this yet. No Provider in stage one emits a naturally list-shaped value — file tags, playlist membership, and similar multi-valued facts either haven't come up or have been modeled another way (e.g. as multiple facets, or deferred to a reference). Speculating about the element-shape mechanism ahead of a real consumer risks designing it around the wrong example.

*Would bring it back:* the first domain that actually needs a multi-valued attribute. At that point the consumer's actual use — does it need to match on element shape, or just read the whole list opaquely — determines whether `List` needs a declared element shape or can stay untyped inside. Building that mechanism speculatively now would be guessing at a shape no real code has asked for.
