# Typed values

Governs §11.3 (requirement resolution) and §12 (a Modifier's argument). This is
exploration with a first implementation behind it, not a boundary change.
**§15's "a general prompt system" bullet is untouched**, and stays so until the
cost questions below are measured; narrowing it goes in the same commit as that
evidence (CLAUDE.md, *Authority*).

## The question

Can a card say *what kind of value it needs*, and have that value arrive as a
card in the list, without the card's author knowing who supplies it?

Not a prompt system. Nothing here lets a role open its own question: the need
is declared, Core resolves it, and the answer is a candidate in the same list
the Entry always shows. The line §15 draws is around *undeclared, role-owned,
modal* asking. This stays on the right side of it by construction, because
there is no mechanism for the other kind.

## The shape

- **A kind is shared vocabulary** (`vocab::ValueKind`: `Size`, `Age`). Closed,
  as §3.2's attribute shapes are, because a requirer and a supplier have to
  agree on it. A `Value` is structured and integer-only, for the reasons in
  [attribute-value-kinds.md](attribute-value-kinds.md).
- **The consumer declares the need.** `Modifier::taking(kind)`. The files
  Provider says `#size` takes a Size and `#modified` takes an Age. It names no
  source.
- **A Provider of the kind supplies candidates and meaning.**
  `Provider::value_candidates(kind, partial)`, on a new crate
  `providers/values`. Everything is a pure function of the typed text.
- **Core routes by kind** (`valued_modifier_candidates`), the §11.3 selection
  arm applied to values: the same decoupling as "download to a directory"
  without the media Adapter learning a files Provider exists.
- **The value rides in the Modifier's identity**, NUL-separated
  (`ModifierId::with_value` / `split_value`). Core still forwards one opaque
  identity and no `Provider::search` signature changed (§4.2).
- **Choosing `#size` opens its parenthesis.** Nothing is committed until there
  is a value (§12); a Modifier awaiting its value is never forwarded.

`#size(>10kB)` and `#modified(<2w)` are the first two. An Age is *relative* —
seconds back from now, measured by whoever compares it to a file — which keeps
the clock out of parsing. That is deliberate and it is also why **Date is not
done**: "tomorrow" needs a now, and whether now is free context (§11.2) is the
one question that has not been tested.

## What it cost to build, and what that says

These are findings, not decisions.

1. **Value Providers cannot sit in the Provider list.** Core counts Providers
   (a sole scope, section headings, `addressed_only`). Adding a Provider that
   finds no Items would have changed how `MANIFOLD_PROVIDER=files` looks. They
   are registered apart (`Core::add_value_provider`), in the manner of
   `add_bang`. Whether that is the right home or a sign the role wants a name
   of its own is open.
2. **The files walk keeps no metadata.** `size` and `modified` are lazy
   attributes, read by a stat when a card is shown. A value Modifier is
   therefore exact in a *directory listing* (one directory bounds the stats)
   and is **refused in a tree search**: the Provider answers
   `Unavailable::NotApplicable` with no items, rather than a wrong answer or an
   unexplained empty list (§5.10). **Unverified:** that Core and the Frontends
   surface that reason to the person. The test asserts only that nothing wrong
   is shown. The cost of a stat per admitted name across the tree is
   unmeasured, and it is the real question for making `#size` useful in
   global search.
3. **The lexer is whitespace-split.** `#artist(linkin park)` from §12 cannot
   work until `sigil::tokens` is bracket-aware; it already says so. Size and
   Age have no spaces, so they are unaffected.
4. **Identity encoding is a convention.** NUL is safe because no Modifier name
   contains one, but it is a convention in an opaque byte string. If a second
   kind of structured identity appears, this wants to be a real type.

## Not built

- **Date**, and so the clock question above.
- **A value requirement on an Action** (§11.3's table). Only Modifiers take a
  value so far; the declared-requirement path for Actions is untouched.
- **Ordering** (`#order(size)`). Same attributes, but it needs the rule for
  Providers that cannot honour it and for two order Modifiers
  ([modifier-open-questions.md](modifier-open-questions.md)).
- **Conflict rule** for two Modifiers of one name. `#size(>1MB) #size(<1kB)`
  composes by intersection and yields nothing, the same gap as `#dir #file`.
- **A latency measurement.** The valued path runs only for a token containing
  `(`, and does no I/O, but §1.2 says an unmeasured budget is an assumed one.
  Add the typed case to `bin/wiring/tests/latency.rs` before relying on it.

## Tests that carry the claim

`bin/wiring/tests/typed_values.rs`, on the real files Provider and the real
values Provider through Core:

- a value filters a listing, both sides of a size, an age, and two together;
- a value that means nothing stays text and commits nothing;
- choosing a Modifier that needs a value opens its parenthesis, by Tab and by
  space;
- a half-typed value offers completions that commit when chosen;
- with no Provider of values, the Modifier is offered and cannot be given one.

The decoupling claim is enforced by the build, not a test of its own:
`manifold-cli`'s `role_dependencies` fails if the files crate ever depends on
the values crate (§5.2).
