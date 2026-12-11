# Declarative Modifiers

Governs §4.2, §10.1 and §12. This **reverses one boundary**: Core used to forward
a Modifier as an opaque identity that only its author could read
(`Provider::search`'s "the Provider alone matches the identities it authored").
A Modifier may now declare what it *means* as data (`vocab::Meaning`), and Core
composes and evaluates those for every Provider. §10.1, §4.2 and §12 are updated
in the same commit. Opaque Modifiers are unchanged and still forwarded.

## Why

Every Provider reimplemented `#size`, `#hidden` and `#dir`; `#dir #file`
returned nothing and said nothing; `#size(>2gb)` lost matches under the time
cap; and each new Provider that wanted `#toned` or `#gpu #temperature` wrote its
own intersection. None of that was domain knowledge. It was the same small
algebra written again each time.

## The shape

- **One algebra** (`vocab::conditions`). An integer test is a set of integers
  kept as sorted disjoint closed intervals. A bound, a range, a set of values
  and a negation are all that type, so `#size(>1MB)`, `#size(10kB..1MB)`,
  `#size(1kB,2kB)` and `#size(!10kB..1MB)` differ only in how the set was built.
  Words are `Only(set)` or `Except(set)`, so negation stays total and finite.
  Facets are present or absent (§3.2: absence is "no", never a flag).
- **A Modifier declares a `Meaning`**: a facet present or absent, an attribute
  within a typed value, or an order by an attribute. Names are open; Core knows
  none of them.
- **Core composes** (`Conditions::compose`) by intersection. Where two cannot
  both hold, the later one replaces what it contradicts. Chosen over refusing the
  second (typed order would stop mattering) and over the empty screen (no reason
  shown).
- **Providers are told, not asked to parse**: `Provider::search_under`,
  `search_within_under`, `children_under`, all defaulting to the old methods. A
  Provider that prunes while it searches reads `Conditions`. Declarative
  identities are *not* forwarded; a stand-in Provider in the conformance test
  asserts it is never handed one.
- **Core holds results to the conditions** (`within_conditions`), removing only
  what is shown to fail. An attribute that is not there is not a failure, because
  reading it would force the stat per name this exists to avoid.
- **The clock is read once**, in Core, to turn an Age (seconds back from now)
  into a moment (`Integers::reflected`). That answers the question
  `typed-values.md` left open for Date: Core owns now, and no Provider or parser
  reads it.
- **`ValueKind::Number`** is a plain whole number, so a Provider whose quantity
  is not a size or an age (`tempo`, in `bpm`) needs no new kind in `vocab`.

## What the claim cost, measured

Real home, release build, warm page cache, `MANIFOLD_PROVIDER=files`, median of
15 keystrokes (`bin/wiring/tests/latency.rs`, now standing):

| request | before | after |
|---|---|---|
| `#size(>2gb)` (19 matches) | 1.37 s unbounded; 58 ms capped, **3 of 19 found** | 2.9–6.9 ms, **19 of 19** |
| `#modified(<1m)` | 211 ms unbounded; 58 ms capped | 4–6.5 ms |
| `#size(10MB..100MB)`, `#size(!<5mb)` | not expressible | 5.7–6.4 ms |
| `#file #largest` (a sort over the tree) | not expressible | 36–43 ms |

The stat moved to the walk, on its own threads. First keystroke of a launch
(`cold_a`, which waits for the walk) was 20.7–21.5 ms before and 20.7–21.1 ms
after, five runs each, so the walk's extra stat is hidden behind the walk.
**Not measured:** a cold page cache, where a stat per entry may cost more than it
does here. Memory: 24 bytes more per entry.

The numbers vary by a factor of two between runs on this machine; read them as
orders of magnitude, not as figures.

## What did not move, and why

- **System `#gpu #temperature` and emoji groups are not migrated.** Stacked names
  of one family there mean *any of* (`#gpu #cpu` shows both), and the rule here is
  intersection, which would reverse a behaviour people rely on. They also need
  readings to carry their device's class, and the kind (device or reading) as a
  facet. Both want a value that can carry a set of words (`#class(gpu,cpu)`), which
  needs a text value kind. Emoji `#toned` migrated, because it is one facet.
- **A superseded Modifier still shows its chip.** The later one wins, but nothing
  on screen says the earlier one stopped applying (§5.10). Core returns which
  subjects were superseded (`conditions_for`) and nothing yet presents it.
- **`#order(size)` with an argument** needs the same text kind. Four valueless
  orders stand in for it.
- **Order over a capped search** is exact only where a Provider orders while it
  searches. Files does (it scans up to `ORDERED_SCAN` matches before choosing the
  best); a Provider that ignores the order is sorted by Core over what it
  returned.
- **Units are compared exactly.** An attribute in another unit than the
  Modifier's is refuted, not converted. §3.2 still leaves units undecided; this
  makes that cost visible instead of solving it.
- **Core reading the clock** is the one nondeterminism added to Core. Tests that
  involve an Age use ranges wide enough not to race it.

## Tests that carry the claim

- `core/tests/declarative_modifiers.rs`: a stand-in Provider with its own
  attribute, facet and Modifiers, which reads none of them. Bounds, ranges, sets,
  negation, stacking into a range, contradiction, facet opposites, order, and a
  value set in one go. Switching off `within_conditions` fails nine of the twelve.
- `bin/wiring/tests/typed_values.rs`: the same over the real files Provider, walk
  and values Provider.
- `vocab::conditions`: the algebra, including that complement is its own inverse
  and that an open end stays open when reflected.
