> **Manifold — Foundation, §4.** Normative on boundaries. See [index](00-index.md) for the section map and the authority rule.

---

## 4. Roles

| Role | Owns | In one word |
|---|---|---|
| **Provider** | A user-facing domain. Finds and describes items, composing them from one or more Integrators. Declares its scope: sections, qualifiers, container relationships, presentation hints, completion sources, inspection facts, panel and preview content. | domain |
| **Integrator** | Everything about talking to one specific external program: its protocol, its live state, its invocation. The only role permitted to originate events. | connections |
| **Adapter** | What a shape affords. Declares which actions a subject supports, what each requires, and what premise each depends on. | capability |
| **Core** | Layers, session and query lifecycle, selection, routing, section assembly, Controls, action presentation, argument resolution, reference materialisation, inspection, completion, hints, leases, surface composition. | orchestration |
| **Frontend** | Measures, arranges, truncates, scrolls, paints, and converts input into typed intent. | realization |

Data flows inward through Integrator to Provider to Core.

### 4.1 Why Adapter and Integrator are both necessary

"What can be done" and "how it is done" are different questions, and only the first depends on shape.

If a Steam Integrator declared the actions on Steam games, then only Steam could act on Steam games — the architecture this project exists to replace. Capability must be declared by something reasoning about shape, so that clipboard capability works on a Steam game for free, having never heard of Steam.

**An Adapter declares that a launchable game affords Launch. Core resolves which Integrator performs it**, using the item's provenance and config bindings.

*Consequence:* Adapters are named after shapes, never after programs — `text`, `file`, `url`, `media`, `game`, `container`. **An Adapter named after a program is an Integrator that has been mislabelled.**

This is what makes editor choice configurable: a text Adapter declares *editable text affords Edit*; which program performs Edit is a config binding, not a capability.

### 4.2 The invocation path

Invocation is not a call chain through the Adapter. The Adapter is **consulted**, and produces an invocation request in domain terms. Core then resolves the Integrator:

> Core → Adapter (produces request) → Core (resolves Integrator) → Integrator

An Adapter that selects a concrete Integrator holds program knowledge inside a shape-based role, which violates §5.1 in spirit even where no program is named. It would also make `$EDITOR` an Adapter concern rather than a config one.

**Core authors Controls, on the same consulted-not-commanding shape.** A Provider declares properties of itself; it does not request a Control. A Provider stating that re-running it produces different results is a fact about the Provider, and Core decides that a Refresh Control follows — the Provider asking Core to create one directly would blur §3.3's separation of Control from Action, which is the role capabilities contribute, not Providers.

**A Control is presented as a Card, with the same slots as any other card (§10.1).** Being Core-authored restricts nothing about how a Control is shown.

Whoever implements a transformation declares its Modifier. Core declares Modifiers for matching, ordering, and result cardinality in its own machinery. A Provider declares domain eligibility, and where that eligibility is a test on a facet or an attribute it declares it as data for Core to evaluate rather than interpreting an identity itself (§10.1). An Adapter declares capability facts it can bid on, such as openable or playable. A role declares that it can answer a set of names; Core authors the cards. Names are proposed in response to a partial token rather than registered exhaustively.

**A Provider's parts are capabilities, not one wide interface.** Every Provider lists things; what else it does is separate. What a Provider presents of an Item and of a place it owns, in the panel of a Layer (§9.4, §13.1), is the `Presents` capability: its facts, its picture, how its glyph leads, and the panel of a container. A Provider that has none returns nothing from `presents()` and states none of it. A capability is carved out where its parts are asked together, for the same Layer, and few Providers implement them; more may follow as groups do, not before. The capabilities are Core's to ask and no Provider's to call (§5.2).

### 4.3 Independent bidding

Adapters do not form a hierarchy and do not know about each other. Every Adapter whose match succeeds bids; Core merges.

A `.lua` file inside a git worktree receives bids from the file capability (path facet), the text capability (text-content facet), a lua capability if one exists, and the git capability (path plus a worktree premise). Four independent matches.

- **The default action comes from kind.** All matching capabilities contribute; only the one matching the item's kind supplies the default. The Provider already decided what the thing primarily is, and that decision carries.
- **Actions deduplicate by id.** Two capabilities may both offer copy; one card appears.

### 4.4 The subject is a set

The Subject is one or more items, uniformly. Nothing in the model branches on its size.

**Cursor and Selection are different things.** The Cursor is where the user is: exactly one card, always. The Selection is what has been marked: zero or more. When the Selection is empty the Subject is the Cursor's card; otherwise the Subject is the Selection.

This is what keeps §13.2 intact — the auxiliary pane follows the **Cursor**, never the Selection — so *this shows me more about what I am on* remains true with four files marked.

**Capability matching over a set is facet intersection.** An Adapter bids only if it matches every member. A Lua file and a music file share `path`, so copy and move resolve; only one is `playable`, so play does not. No rule is needed for this; it is set intersection.

**A default action requires a uniform kind.** Mixed kinds have no common kind, so there is no default, and Enter opens the action Layer instead of activating. This is also the answer for a single card whose kind supplies no default.

**Validation is all-or-nothing to offer, per-member at invocation.** An action is offered only if its premise holds for every member. At invocation each member is checked, and failures are reported per member through the unavailability type (§11.5) — copying four files where one has since vanished names the one that vanished.

Toggling selection is a Core binding (§9.5), and selected is a Core-owned card emphasis. There is no selection mode and no focus change; §1.1 holds unchanged.

### 4.5 The facet relation is bidirectional

Facets sit between items and capabilities, and the relation is traversable both ways.

Read one way it gives the ordinary flow: an item's facets determine which capabilities bid. Read the other it answers *which items could this action apply to*, since a capability's required facets are a filter over items.

Three properties follow, and they are stated here because the natural implementation would foreclose them:

- **An action is an addressable thing** (§13.1 already relies on this for inspection), so actions may themselves be emitted as items.
- **The capability registry is enumerable**, not only queryable by item. Core can ask what capabilities exist and what each requires, not only who bids on this.
- **Facet matching is an index, not a lookup.** It must not be implemented as a one-way map keyed on items.

A verb-first flow — name an action, then choose what it applies to — therefore requires no new mechanism: an actions Provider emitting action items, whose default action carries a Selection requirement (§11.3). This is a consequence the model supports, deliberately preserved. It is not specified here and is not part of the first slice.

### 4.6 Composition within a domain

One domain may draw on several Integrators — games from Steam and Heroic. One Integrator may serve several domains — a browser supplies tabs, history and downloads. Providers compose; Integrators do not know what domain they serve.

Where the user needs to choose a source, that is a **qualifier** (§8.1), not a separate scope.
