# Shared Modifiers

Governs §10.1 and §12. This reverses one sentence of §12 ("Two cards may share
a name, so ambiguous text remains a candidate"), for Modifiers only; §12 and
§10.1 are updated in the same commit.

## What was wrong

applications and games both offer `#running`. The rule was that two cards with
one name are ambiguous and stay a candidate for ever, so:

- `#running` could never be typed out and committed;
- Tab committed *one* Provider's identity, so `#running` never meant "everything
  running", and the other Provider silently dropped out;
- every further `#` listed both `#running` cards, and would list one more for
  each Provider that joined.

`entry.rs` pinned the old rule with `#both `; that test now pins the new one.

## The rule

**One name is one request.** A Modifier is the request being asked, so several
Providers offering `#running` are several answerers of one request. Core folds
them into one card (the §13.3 treatment of sightings), and the committed token
carries an identity that names who authored what
(`ModifierId::joint`, self-describing, so a committed token keeps its meaning
however the candidates change after it). A Provider whose meaning differs takes
a different name: the grammar is Core's.

**Core decides who contributes.** Each Provider is handed only the identities it
authored. One that did not offer every active Modifier is *left out* by Core
(`modifiers_for` returns `None`), where before it was handed an identity that
was not its own and trusted to refuse it. That also fixes a latent problem: a
Provider that ignored unknown identities would have contributed unfiltered
results under someone else's Modifier.

**Narrowing falls out of it.** Providers left out also offer nothing further, so
after `#running`, `#size` (files only) is no longer offered; after `#pinned`
(apps only), `#installed` (games only) is not either. It is the narrowing `@`
already does by Core-declared selection, reached through the Modifiers Providers
declare. Measured on the real apps, games and files Providers: `#runn` is one
card, `#running ` is one chip, and the following `#` offers none of files'
`#size`, `#dir` or `#hidden`.

## Not built, and the real questions

- **Pruning by result, not by author.** Everything above is structural: a
  Provider that authored the Modifier stays in even if it would return nothing.
  Offering only Modifiers that would leave *something* needs a search per
  candidate or an index of which facets each Provider can produce. That is a
  cost question (§1.2), not a boundary one, and it is unmeasured.
- **Same name, different meaning.** The rule trusts Providers to name honestly.
  Nothing detects `#recent` meaning "last week" to one and "last used" to
  another, and a collision would show as a result set that makes no sense, not
  as an error. A registry of Modifier names with an owner for each would catch
  it at build time, like facets (§3.2); not warranted by one example.
- **Detail text across a fold.** The folded card keeps the first Provider's
  glyph, title and detail. Where they differ the first wins arbitrarily.
- **A joint card of a Provider and an Adapter** (still open in
  [modifier-open-questions.md](modifier-open-questions.md)).
- **Valued Modifiers fold too** (two Providers offering `#size(…)`), but only
  one Provider takes values today, so that path is untested beyond the single
  author.

## Tests

`core/tests/shared_modifiers.rs`: stand-in Providers shaped like apps, games and
files, which assert they are never handed an identity that is not their own.
Each rule above has a test that fails when it is switched off (checked by
disabling the narrowing and the exclusion in turn).
