> **Manifold — Foundation, §3.** Normative on boundaries. See [index](00-index.md) for the section map and the authority rule.

---

## 3. Primitives

**Item** — an addressable thing. Has a kind, facets, provenance, metadata. Carries no actions and no styling.

**Action** — something that can be done to a subject. Declares semantics only: id, kind, label, glyph, intent, exposure, argument requirement, validation premise, disposition. Never declares appearance.

**Control** — Core or session behaviour presented as a selectable card: Back, Confirm, Cancel, Retry, Apply Completion, Load More.

**Reference** — a typed pointer to a related thing, materialised on demand. See §13.3.

**Context** — what is true right now. Four kinds; see §6.

### 3.1 An item is not a card

An item is an addressable thing. A **card** is one way an item reaches the Selection View. Items also reach the surface as panels, as promoted actions, as related references, and as inspection subjects.

This is load-bearing. Any design that appears to require "an action with no item" has mis-identified either the item or the exposure. Transport controls are ordinary actions declared as promoted (§11.2).

### 3.2 What an item carries

Six things, and conflating any two of them causes the layering failures this model exists to prevent.

**Identity** — a stable id, unique within its provenance. What subject binding preserves through text (§12.3), and what deduplication and usage records key on.

**Kind** — what the emitting Provider says this thing *is*, in the context it was asked for. Exactly one. Its only mechanical job is supplying the default action (§4.3). A files Provider browsing a tree emits `Directory`; a projects Provider may emit the same path as `Vault`. Both are correct — kind is a statement about salience, not absolute truth.

**Facets** — predicates. *What is true of this that a capability could act on.* A set. Determines which capabilities bid.

**Attributes** — values. The path string, the URL, the track number, the duration. Typed data that actions read to build an invocation and that presentation reads to build a card.

**Provenance** — which Integrator the item came from. Core's routing key for invocation (§4.2).

**Presentation hints** — glyph, primary, trailing, visual, arrangement (§9).

#### Facets are not attributes

A facet is *"this has a path."* An attribute is *"the path is /home/marcus/notes."* Capabilities **match on facets**, then **read attributes**.

Both halves are needed independently. `container` is a pure predicate — it means *you may ask me for children* — and carries no value. `path` is meaningless without one.

**A facet may declare a required attribute and its type.** Declaring `path` obliges the Provider to carry a `path` string, so a capability matching `path` is guaranteed to find one. Declaring `container` obliges nothing. This is what makes matching safe without forcing every facet to carry a payload, and it lets config predicates (§13) be checked at load rather than failing at runtime on an item that never arrives.

#### Facets describe affordance, not taxonomy

The same music, seen through two Providers, has different facets — and should. MPD's library is a database, so an album has `container` and `playable` but no `path`, because there is nothing to `cd` into. The same album browsed through the files Provider does have `path`, and gains rename and copy, because now it is true.

Facets are not a description of what a thing is. They are a description of what can be done with it.

#### The registry

**Core holds the registry. Core owns nothing in it.**

A registry is a symbol table: it knows a name has been registered and can reject an unregistered reference, without knowing what a path *is*. Ownership of meaning stays with whoever registered it. A facet vocabulary owned by Core would be domain knowledge in the one role that must not hold any.

**Whoever needs a facet first registers it** — Provider or Adapter. A capability may register a facet nothing yet produces; it is simply inert. A Provider may register one nothing matches; also inert. First registration defines the name and its attribute contract, and every later reference validates against it.

**A facet must be registered before it is matched.** An Adapter matches facets that already exist; it does not declare a facet's attribute contract and expect Providers to satisfy it. A capability needing an attribute no Provider supplies has identified a Provider that has not caught up, which is a compatibility gap to close deliberately rather than something a capability may assert into being. The Provider owns the contract; the Adapter conforms to it.

The purpose is not scarcity. It is that an Adapter matching `text` against a Provider declaring `text-content` would otherwise produce no error, no warning, and an action that silently never appears. Registration makes that a load-time failure.

This does not breach §5.2. Provider and Adapter both reference the facet, not each other — the same coordination-through-a-shared-name that lets three capabilities bid on one URL.

**Facets are declared, never inferred.** The Provider states what is true. Core inferring "has a path, therefore a file" would be Core reasoning about domains.

**A property requiring discovery is not a facet.** The test: *can the Provider know this from work it was already doing?* Path and container, yes. Git worktree, Obsidian vault, npm project, running process — no, each costs a question. Those are **premises** (§11.1), resolved at offer time by whichever Integrator can answer.

This is what keeps the files Provider from needing to know that git exists.

### 3.3 The three selectable things

Exactly three things are selectable, each presented as a Card. There is no Button role.

| Selectable | Meaning | Declared by |
|---|---|---|
| **Item** | A thing found by a Provider or supplied by input | Provider |
| **Action** | An operation targeting a known subject | Adapter, assembled by Core |
| **Control** | Core or session navigation and lifecycle behaviour | Core, sometimes requested by a Provider |

Action is a real role. It must never be represented as an Item with a special kind; that equivalence is false and produces a double vocabulary.

### 3.4 Non-selectable structure

**Section** — groups cards. Owns its heading, query policy, counts, persistence and its own notice.

**Notice** — view-local or section-local. Loading, Empty, Error, Information.

Navigation skips both. What a Layer is about belongs in the context panel (§9.4), which can express it far more richly than a heading. Separation comes from section styling, spacing from the theme, key guidance from the hint bar.
