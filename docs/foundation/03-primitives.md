> **Manifold — Foundation, §3.** Normative on boundaries. See [index](00-index.md) for the section map and the authority rule.

---

## 3. Primitives

**Item** — an addressable thing. Has a kind, facets, provenance, metadata. Carries no actions, relations, or styling.

**Action** — something that can be done to a subject. Declares semantics only: id, kind, label, glyph, intent, exposure, argument requirement, validation premise, disposition. Never declares appearance.

**Control** — Core or session behaviour presented as a selectable card: Back, Confirm, Cancel, Retry, Apply Completion, Load More.

**Modifier** — see §10.1.

**Reference** — a typed pointer to a related thing, materialised on demand. See §13.3.

**Context** — what is true right now. Four kinds; see §6.

### 3.0 Vocabulary is shapes and names, never behavior

`manifold-vocab` holds the inert shared data every role must agree on: closed
kinds and the names that participate in the registry discipline below. It does
not hold behavior. The test for a borderline case is direct: *does this thing
execute, or merely describe?* A trait used only as a bound describes what a
value is — comparable, cloneable, orderable — so another role can route or
cache it without inspecting it. `PremiseCacheKeyValue` is private internal
machinery for `PremiseCacheKey` and does no work, so it stays. A contract for a
callable service that performs work or reaches outside the process does not:
`SourceAccess` is this kind of trait and goes outside vocab. Closures likewise
execute; data shapes and names describe.

This rule is being restated rather than allowed to erode by precedent. Two
exceptions were admitted in one session under real pressure, both honestly
flagged at the time, and neither received the promised review afterward. Their
presence is not evidence that another exception is acceptable.

Relations are bid-based: any Provider may offer a named, labelled relation on
an Item another Provider emitted, and Core resolves that Provider's offer when
presenting the Item. An offer is inert data; the Provider's resolver performs
the read. Relations therefore live on the edge between Items, never as behavior
carried by an Item.

An offer may be **volatile**: its answer changes while both ends stay the same
Items, so Core asks each time and keeps none. A panel may picture several
windows by name and place. *Decided 2026-12-14:
[workspaces](../decisions/2026-12-14-workspaces.md).*

### 3.1 An item is not a card

An item is an addressable thing. A **card** is one way an item reaches the Selection View. Items also reach the surface as panels, as promoted actions, as related references, and as inspection subjects.

This is load-bearing. Any design that appears to require "an action with no item" has mis-identified either the item or the exposure. Transport controls are ordinary actions declared as promoted (§11.2).

### 3.2 What an item carries

Six things, and conflating any two of them causes the layering failures this model exists to prevent.

**Identity** — a stable id, unique within its provenance. What subject binding preserves through text (§12.3), and what deduplication and usage records key on.

**Kind** — what the emitting Provider says this thing *is*, in the context it was asked for. Exactly one. Its only mechanical job is supplying the default action (§4.3). A files Provider browsing a tree emits `Directory`; a projects Provider may emit the same path as `Vault`. Both are correct — kind is a statement about salience, not absolute truth.

**Facets** — predicates. *What is true of this that a capability could act on.* A set. Determines which capabilities bid.

**Attributes** — values. The path string, the URL, the track number, the duration. Typed data that actions read to build an invocation and that presentation reads to build a card.

**Provenance** — which Provider emitted the item. Routes follow-up questions back to the source: a container's children, how an item commits into the Entry, anything only the emitter can answer. The Integrator is not carried on the item — Core resolves it at invocation time from the request the Adapter produces (§4.2).

**Presentation hints** — glyph, primary, trailing, visual, arrangement (§9).

#### Facets are not attributes

A facet is *"this has a path."* An attribute is *"the path is /home/marcus/notes."* Capabilities **match on facets**, then **read attributes**.

Both halves are needed independently. `container` is a pure predicate — it means *you may ask me for children* — and carries no value. `path` is meaningless without one.

**A facet may declare a required attribute and its type.** Declaring `path` obliges the Provider to carry a `path` string, so a capability matching `path` is guaranteed to find one. Declaring `container` obliges nothing. This is what makes matching safe without forcing every facet to carry a payload, and it lets config predicates (§13) be checked at load rather than failing at runtime on an item that never arrives.

#### Facets describe affordance, not taxonomy

The same music, seen through two Providers, has different facets — and should. MPD's library is a database, so an album has `container` and `playable` but no `path`, because there is nothing to `cd` into. The same album browsed through the files Provider does have `path`, and gains rename and copy, because now it is true.

Facets are not a description of what a thing is. They are a description of what can be done with it.

#### Attributes are typed

**Attributes are typed.** An attribute holds text or an integer carrying its unit — never a bare string standing in for either. A bare string for every value forces each consumer to parse it back, and consumers disagree: a duration stored as `245` is seconds to one reader and milliseconds to another, with no error raised on either guess. The unit travels with the value, so there is nothing to infer.

*Revisit if* a domain produces a scalar attribute that is neither text nor a unit-carrying integer.

**Fractional values are fixed-point.** A rating of four and a half is `45 Tenths`; a percentage is `4750 BasisPoints`. Floating point is excluded: it cannot represent most decimals exactly, and `NaN` is not equal to itself, which makes ordering unreliable in a system whose central operation is ranking.

**There is no boolean attribute. Predicates are facets.** `container` is already the worked example of a predicate carrying no value — present or absent. A boolean attribute would express the same thing a second way, and `false` and absent would both mean no, which is the double vocabulary this model exists to prevent.

**Lists are not yet a value kind.** No domain in stage one produces one, and a list whose element shape is unspecified cannot satisfy the registry's contract guarantee (below) — a capability matching a list attribute would have no way to know what it is a list *of*. It is added when a real consumer needs it, at which point that consumer determines whether the element shape must be declared.

**The attribute test.** An attribute is what an action reads to build an invocation. If nothing reads a value to construct a call, it is likely presentation (§9) or a reference (§13.3) rather than an attribute.

**Units are undecided.** Whether a unit is a registered name, checked the way a facet or an attribute name is, or a closed set fixed by the framework, is open. A registered unit catches a typo — `Second` against `Seconds` — at load time; a closed set requires editing the framework for every new unit a domain introduces. Neither is chosen.

#### The registry

**Names are open; kinds are closed.** A vocabulary of *names* — a facet, an attribute name — is extensible at runtime by whoever registers first, because no framework author can enumerate in advance what a Provider or Adapter will need to say is true. A vocabulary of *kinds* — the shapes a value may take (above), the set of arrangements (§10.3) — is framework-owned and closed, because these are decisions about how invocation and presentation *work*, not decisions any one domain gets to make for itself. Open names have no compiler checking them; the registry supplies the check a closed kind already gets for free from the type system.

**Core holds the registry. Core owns nothing in it.**

A registry is a symbol table: it knows a name has been registered and can reject an unregistered reference, without knowing what a path *is*. Ownership of meaning stays with whoever registered it. A facet vocabulary owned by Core would be domain knowledge in the one role that must not hold any.

**Whoever needs a facet first registers it** — Provider or Adapter. A capability may register a facet nothing yet produces; it is simply inert. A Provider may register one nothing matches; also inert. First registration defines the name and its attribute contract, and every later reference validates against it.

**A facet must be registered before it is matched.** An Adapter matches facets that already exist; it does not declare a facet's attribute contract and expect Providers to satisfy it. A capability needing an attribute no Provider supplies has identified a Provider that has not caught up, which is a compatibility gap to close deliberately rather than something a capability may assert into being. The Provider owns the contract; the Adapter conforms to it.

The purpose is not scarcity. It is that an Adapter matching `text` against a Provider declaring `text-content` would otherwise produce no error, no warning, and an action that silently never appears. Registration makes that a load-time failure.

This does not breach §5.2. Provider and Adapter both reference the facet, not each other — the same coordination-through-a-shared-name that lets three capabilities bid on one URL.

**Registration is a static declaration, never a query.** What a Provider or Adapter registers is known before it runs and costs nothing to state — it is written once, at startup, not discovered by asking the world a question. A role that discovers what it might register has confused registration with a premise (§11.1), and would put discovery in the load path the latency budget (§1.2) governs.

**Facets are declared, never inferred.** The Provider states what is true. Core inferring "has a path, therefore a file" would be Core reasoning about domains.

**A property requiring discovery is not a facet.** The test: *can the Provider know this from work it was already doing?* Path and container, yes. Git worktree, Obsidian vault, npm project, running process — no, each costs a question. Those are **premises** (§11.1), resolved at offer time by whichever Integrator can answer.

This is what keeps the files Provider from needing to know that git exists.

### 3.3 The four selectable things

Exactly four things are selectable, each presented as a Card. There is no Button role.

| Selectable | Meaning | Declared by |
|---|---|---|
| **Item** | A thing found by a Provider or supplied by input | Provider |
| **Action** | An operation targeting a known subject | Adapter, assembled by Core |
| **Control** | Core or session navigation and lifecycle behaviour | Core, from facts a Provider declares about itself |
| **Modifier** | See §10.1 | Role that implements the transformation |

Action is a real role. It must never be represented as an Item with a special kind; that equivalence is false and produces a double vocabulary.

Item, Action, Control, and Modifier are distinct roles (above), and an Action must never be represented as an Item with a special kind. Sharing one id type across Item and Action would be the same collapse in smaller form: an item's id is unique within its provenance (§3.2), and an Action has no provenance. ItemId and ActionId are separate types over the same representation, and are not interchangeable.

The Cursor points at a card, not at an item. A Layer's kind determines its source (§9.1), not its contents: a scope Layer contains items and the Controls Core authors (§4.2), so a cursor restricted to items could not point at everything in view. The Subject remains items only (§4.4), derived by filtering what is selected.

Anything that stands for a selectable thing is keyed by CardKey, not by ItemId. §3.3 names four selectable roles — Item, Action, Control, Modifier — and a mechanism designed against whichever role happened to be in hand will silently exclude the other three. This governs the Cursor and the Selection, and it governs any later mechanism that refers to something a person selected or committed. Routing follows from the key: an Item routes to the Provider that emitted it by provenance (§4.2), an Action to the Adapter that declared it. Core asks whoever owns the thing and does not interpret the answer.

### 3.4 Non-selectable structure

**Section** — groups cards. Owns its heading, query policy, counts, persistence and its own notice.

**Notice** — view-local or section-local. Loading, Empty, Error, Information.

Navigation skips both. What a Layer is about belongs in the context panel (§9.4), which can express it far more richly than a heading. Separation comes from section styling, spacing from the theme, key guidance from the hint bar.
