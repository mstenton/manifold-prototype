# Manifold — Foundation

**Status:** normative. This describes the target model. Where the code disagrees, this document is right.

**Purpose:** to fix the vocabulary, the primitives, the role boundaries, and the invariants that follow from them, so that further work is conformance rather than renegotiation. Decisions that are expensive to reverse are stated in the section they govern, with their rationale and the condition that would justify revisiting them.

**Not in scope:** the Lua schema, the plugin API surface, renderer internals, the roadmap.

---

## 1. Identity

Manifold is a Linux-first, render-neutral, contextual item/action/control framework. In engineering, a manifold takes many separate inputs into one body and distributes them to many outputs; that is mechanically what this is.

**The differentiator is not "a launcher with plugins."** Items enter a shared system and become actionable by anything whose declared capability fits their shape, regardless of origin. A URL found by web search is indistinguishable, to action resolution, from a URL found in browser history; the browser, media and clipboard capabilities all bid on it, and none of them knows the others exist.

**The second differentiator is context.** The system knows what is true right now, at every stage, and narrows what it offers accordingly. Actions are not merely listed — they are offered only when their premise holds, and withdrawn or explained when it does not.

### 1.1 Interaction rules

Non-negotiable. Richer presentation must not turn this into a windowed command centre navigated by focus traversal.

- Text interaction happens in the Entry.
- Selection interaction happens in the Selection View.
- **Focus never leaves the Entry or the Selection View.**
- **Every key means one thing everywhere.** Up and down move selection; left and right move the cursor; Enter activates; Escape goes back or exits; Tab completes. A key's meaning never depends on what a Provider declared.
- Panels, previews, notices and hints are passive. Passive is not inert — a passive region may be scrolled by an explicit binding — but scrolling is a gesture, not a transfer of focus.
- A confirmation, an action, a navigation control and a found item all appear in the same selection path.

Richness comes from semantic composition, never from arbitrary widgets.

### 1.2 The latency budget

**First frame is a constraint, not an aspiration.** A launcher is compared against whatever is already bound to the user's chosen key, and that comparison is made in the first hundred milliseconds. Registry validation, facet matching, section assembly and theme resolution all happen before anything appears.

The budget is therefore architectural. Every mechanism in this document must be affordable within it, measured continuously rather than optimised afterwards, and a feature that cannot be made to fit does not ship.

It is met without a resident process (§15). Work that would otherwise be repeated each invocation is pushed to disk rather than held in memory by something long-lived: shaping and font caches, Provider indexes, and any expensive derivation. Anything genuinely costly to establish is the Integrator's problem to make cheap. **Residency is not available as an answer, which is deliberate — it is the answer that would stop the question being asked.**

---

## 2. Vocabulary

| Term | Definition | Owner |
|---|---|---|
| **Layer** | One entry in the navigation stack. Has a source, a Selection View, a surface, and escape semantics. | Core |
| **Scope** | The domain a Layer is showing: its items, context, qualifiers, sections and panel. | Provider |
| **Section** | A grouping within a Selection View. Non-selectable. | Provider declares, Core assembles |
| **Composition** | Which surface regions exist for an invocation. | Core, config-selected |
| **Cursor** | Where the user is. Always exactly one card. | Core |
| **Selection** | What the user has marked. Zero or more cards. | Core |
| **Subject** | What an action targets: the Selection if non-empty, otherwise the Cursor's card. One or more items. | Core |
| **Card** | The single presentation form. Presents an Item, an Action, or a Control. | See §9 |
| **Entry** | The text input region. Nothing else is called an entry. | Core |

"Layer" also describes the architectural tiers in casual speech. Those are called **roles**; Layer is reserved for the navigation stack.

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

---

## 4. Roles

| Role | Owns | In one word |
|---|---|---|
| **Provider** | A user-facing domain. Finds and describes items, composing them from one or more Integrators. Declares its scope: sections, qualifiers, container relationships, presentation hints, completion sources, inspection facts, relations, panel and preview content. | domain |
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

---

## 5. Invariants

Checkable. A violation is a defect, not a preference.

1. **Only Integrators hold connections.** No Provider, Adapter or Core code carries knowledge of a specific named external program — its protocol, its flags, its output format — or spawns its binary. The test: *does this knowledge become wrong when the user swaps tools?* Fuzzy matching does not. One tool's argument syntax does. The operating system and its filesystem are not external programs.
2. **Provider and Adapter never reference each other.** Core is the only role that knows both exist.
3. **Authors declare semantics; Core resolves; Frontends realize.**
4. **Everything a Provider declares has a text-or-glyph form** (§10.4).
5. **Every region has exactly one author.** Whoever authors a Layer authors its panel.
6. **Presentation never determines placement.** Nothing chooses its region by styling itself into one.
7. **Only Integrators originate events.**
8. **Only world context can go stale.** This is why it alone carries a freshness policy, and why premises are checked twice.
9. **An action is never running.** It is declared, offered, pending, or invoked. Work that outlives invocation is a job.
10. **Availability is never silent.** An action that cannot run is shown unavailable with a reason, or is not declared.
11. **Focus never leaves Entry or Selection View, and keys never change meaning.**
12. **Async content never moves the interaction anchor**, and live values never reflow their card.
13. **An action's subject is the thing its Layer says it is.** Actions are never injected onto items they do not act on (§13.3).
14. **The Entry and the Layer stack are one state**, reached two ways and never implemented twice (§12.3).

---

## 6. Context

Four kinds, ordered by cost; each pipeline stage uses the kinds above it plus one.

| Kind | What | Can it lie? |
|---|---|---|
| **Session** | Query, scope, Layer stack, attachment | No — Core owns it |
| **Intrinsic** | Kind, facets, provenance, metadata | No — travels with the item |
| **World** | Live state of external software | **Yes** |
| **Intent** | The chosen action and its premise | No — fixed at selection |

Discovery uses session context. Candidate actions add intrinsic. Offering adds world. Execution adds intent and re-reads world.

The ordering is not cosmetic. Candidate generation runs for every item on every keystroke and must use only free context; the expensive question is asked once, against an already-narrowed set. This is why a git capability bids on the cheap `path` facet and carries its worktree check as a premise.

### 6.1 Two checkpoints

A premise is checked twice: once when deciding whether to **offer** an action, and again immediately before **invoking** it. Failure at the second checkpoint is not a handler error — it means the premise the action was offered under no longer holds, and it is reported as that.

This matters more for pending actions, which may wait while the world moves.

### 6.2 Probes, subscriptions and leases

Both are Integrator-owned; they differ in lifetime.

A **probe** is answered once, cached under a freshness policy, and dropped. A **subscription** holds a connection and pushes events until released.

Integrators are woken on demand. Nothing runs that has not been asked for, so cold start is unaffected by the existence of live state. A subscription is granted as a **lease**, held by the surface element that declared the need — a panel, or a card with a bound value (§10.5). Not by the Layer or the Scope. Release on unmount or when the card leaves the viewport.

**Decision — the pipeline is request–response.** A search has one answer. There is no partial-emission protocol and no callbacks into Providers. This is a statement about semantics, not about threads: Core may execute a Provider on an isolated worker under a time budget, and a Provider that exceeds its budget returns a partial or empty answer **with a reason**, carried by the shared unavailability type (§11.5). Live external state is event-driven and lives behind subscriptions, owned exclusively by Integrators.

*Consequence:* the thread-safety requirement is one event type wide; everything else may remain single-threaded and reference-counted. *Revisit if* the process becomes resident.

---

## 7. How content arrives

There is one pipeline, and nothing bypasses it:

> **content arrives → rank → section → capabilities bid → render**

Only two things vary: what woke the pipeline, and whether the arriving content replaces what is there or adds to it.

| Trigger | Behaviour |
|---|---|
| The query changed | Replace |
| An Integrator event fired | Replace |
| A Layer opened needing a reference (§13.3) | Replace |
| The user asked for more (§11.5) | Extend |

Everything else is a combination of those. Streaming standard input is a query fetch woken by an event. Reference materialisation is a query fetch woken by navigation. Nothing downstream of arrival knows or cares which trigger fired.

**A Provider implements one method: search.** That is the entire default contract. A Provider opts into more only where its domain needs it, and doing so does not change how `search` is written.

Probes and subscriptions (§6.2) are not on this axis. They never produce items; they answer premises and feed bound values.

### 7.1 Live result sets

A Provider may declare that a held query re-runs when an Integrator event fires. The pipeline is identical — fuzzy matching, weighting, sectioning and capability bidding all behave exactly as on a keystroke.

**The section holds the lease** (§6.2). When the section unmounts, the lease releases and ticking stops.

Three rules make this usable:

**Anchor by identity, never by position.** Cursor and Selection bind to item ids (§3.2) across a re-run. If the item under the Cursor is gone, the Cursor takes the nearest survivor by prior position. A Selection shrinks silently as members disappear, which is why validation is per-member at invocation (§4.4).

**Ordering is stable by default.** Weights are not recomputed on an event. New items insert at their rank, existing items do not move, and departures leave the rest in place. Re-ranking happens on query change only. Without this, rows swap under the user's fingers and §5.12 is violated in the most disruptive way available.

A Provider may declare its ordering **volatile** where live re-ranking is the point — a process list sorted by current CPU. Opt-in, and the Provider accepts the consequences for the Cursor.

**Core coalesces.** Events can fire faster than anything useful. Core holds a floor on re-run frequency rather than trusting each Integrator to behave.

### 7.2 Standard input

Reading items from standard input is the model at minimum complexity: stdin is the simplest possible Provider, stdout the simplest possible Adapter, and every line is a glyph and a primary with nothing else — exactly the floor §10.2 requires.

It is also table stakes. Every serious Linux launcher supports it, and a launcher that does not will not replace one that does.

If the pipe stays open and lines continue to arrive, that is a live result set (§7.1) with a different event source. The simplest Provider and the most exotic one land on identical machinery.

---

## 8. Scope

A Scope is a Provider's domain and everything that follows from it: identity and prefix, aliases, qualifiers, sections, container relationships, presentation hints, completion sources, inspection facts, relations, context panel content, preview content.

### 8.1 Qualifiers

Qualifiers refine a Scope without leaving it — a narrowing within the domain, not a new Layer. They are how the user chooses among Integrators serving the same domain: unqualified means all, `steam:` means one. They surface in the Entry leading region and participate in completion (§11).

### 8.2 Containers

A container is an item with children, owned by the Provider that owns the parent item. Drilling in pushes a Layer carrying a container binding. The Provider declares the *navigation relationship*; Core constructs the Back Control from it. Providers do not supply callbacks.

### 8.3 Attachment

Attachment is session context: the user invoked Manifold from inside something. It does two things, both through mechanisms that already exist.

It **biases the root Layer's scope** (§9.1) — invoking from a browser roots the session in the browser scope rather than global.

It is **readable by Providers**, which may use it to section their own results. A browser Provider may place the attached instance's tabs in one section and other instances in another. That is a Provider decision about its own domain, not a framework rule, and a Provider that ignores attachment is not doing anything wrong.

Attachment facts describe a window manager, which is an external program, so they arrive **through its Integrator** like everything else. Core holds no compositor knowledge.

### 8.4 Items from another domain

A Provider may need items it does not own — a browser scope showing its recent downloads, a game showing its install directory. It never calls another Provider. It declares a **reference**, and Core materialises it (§13.3).

This is one mechanism whether the result is a single item or a set: a Section sourced this way is not a Layer change and not a scope change.

---

## 9. Layers, sections and composition

### 9.1 Layers

A Layer has a source, a Selection View, a surface, and escape semantics.

Sources: a scope Layer (optionally with a container binding), an action Layer, a confirmation Layer, an inspection Layer.

**The Layer stack has a root. Escape pops. Popping the root exits.** This is uniform and requires no special case for how the session began.

Two launch shapes follow from it:

- **Root at a scope.** The invocation *is* an emoji picker; Escape exits. No Back Control appears, because there is nothing beneath.
- **Root at global, pushed to a scope.** Reached by typing a prefix; Escape returns to global.

One flag distinguishes them, and it composes with Composition — a dmenu invocation is root-at-a-scope with no global scope available at all.

**Decision — Layer is a closed set.** Core matches on the four kinds rather than driving a trait. A trait would only be required if Layer kinds could arrive from outside the binary, and §13 places Layer kinds firmly outside what config may define. *Revisit if* that changes.

### 9.2 Sections

Sections group cards and carry a heading, query policy, counts, persistence and their own notice. There is one layout — a vertical sequence of cards — so a section is a grouping and policy boundary rather than a geometric one.

### 9.3 Composition and the anchor

Every surface region is optional. Absent means no layout space, no painting, no subscription, no work performed. Regions: system panel, entry, context panel, selection view, auxiliary pane, hint bar. Where a region is available but conditionally useful it carries a visibility policy of Hidden, Auto or Visible.

Compositions — launcher, dmenu, switcher, picker, dashboard — are named defaults, independent of provider selection, entry visibility, result limits and theme.

**The interaction anchor:** if the Entry is present it is pinned to a stable position and panels attach around it without moving it. If the Entry is absent, the Selection View is the anchor. Asynchronous content grows away from the anchor, never through it.

### 9.4 The panels

**System panel** — top, Core-owned, genuinely persistent status. Clock, session context.

**Context panel** — owned by whoever authors the Layer. A scope Layer's panel comes from its Provider; an action Layer's panel comes from Core, built from the subject's Provider-supplied description. This is where "Actions for image.jpg" lives, alongside a thumbnail and whatever metadata is worth showing. It is always contextual and never a status bar.

### 9.5 Suggested bindings

Whoever authors a Layer contributes its suggested bindings, on the same terms as it contributes anything else: a Provider for a scope Layer, an Adapter for an action Layer, Core for confirmation and inspection.

**A suggestion is a semantic pairing — an action id and a preferred key — never a binding.** Core owns the binding table, resolves suggestions against config and against the keys each Frontend reserves for itself, and the suggesting role is never told which key it received. A media capability proposing `p` for play cannot know that a terminal Frontend already uses that chord, and must not have to.

Resolved bindings populate the hint bar, so hints are a projection of the binding table rather than a separate declaration.

---

## 10. Cards

### 10.1 One presentation

There is one presentation form: the Card. Richness is expressed by how many slots a card fills and how prominent they are, not by different card types.

### 10.2 Slots

| Slot | Required | Contents |
|---|---|---|
| **Glyph** | Yes | The identity marker. Always survives. |
| **Primary** | Yes | The main line. |
| **Trailing** | No | One or more accessories: text, glyph, badge, progress. Mixed kinds are fine. |
| **Visual** | No | Enrichment: icon, image, or graph. |
| **Supporting** | No | Zero or more additional lines. |

Glyph and Visual are separate slots, not variants of one. A now-playing card has a music glyph *and* album art; a CPU card has a chip glyph *and* a live graph. The glyph is identity; the visual is enrichment.

**The required floor is exactly one line of text.** Glyph, primary and trailing render on a single line, which means the contract *is* the terminal rendering. Degradation is not a judgement call: drop supporting lines, drop the visual, and what remains is complete because the author was required to supply it.

Core satisfies the floor for the cards it authors rather than exempting them.

### 10.3 Arrangement and prominence

**Arrangement is semantic and flippable.** Which slot leads declares what the subject is: text-leading for a file, visual-leading for an album, glyph-only for an emoji. The theme resolves what leading means.

**Prominence is a named scale, never a fraction.** A visual is an accessory, prominent, or dominant. A Provider declares which; the theme decides whether dominant means two hundred pixels or a full-width sparkline in a terminal. A fraction is geometry, and no Frontend but one could honour it.

**The theme is a Frontend property.** It is what resolves semantics into a medium: which colour a role takes, what prominence means in pixels or cells, padding, ordering within a card. Each Frontend themes independently, which is correct rather than a compromise — a terminal and a compositor surface have no reason to share a padding scale. This does not conflict with Providers and Adapters supplying presentation: they declare meaning, the theme decides how meaning looks (§5.3).

**The set of arrangements is closed and framework-owned**, extensible by the project, never Provider-defined. A Provider that ships a layout makes it unthemeable and undegradable, which is a widget toolkit.

### 10.4 The text-safe rule

**Everything a Provider declares must have a text-or-glyph form.** A visual has its glyph. A progress accessory declares its numeric value alongside its bar. A badge declares its label. Supporting lines are already text.

*Consequence, deliberate:* a purely graphical accessory cannot exist. A colour-only status dot needs a glyph or a word; a sparkline needs its value. This is the discipline of never conveying state by colour alone, applied at declaration time.

*Why it earns its cost:* headless and terminal output are complete by construction, and no downstream path ever reconstructs a display form the Provider already knew.

### 10.5 Live cards

Any slot value may be **static or bound**. A bound value updates from an Integrator subscription. A card with a bound value holds a lease (§6.2) while visible and releases it when scrolled away, so "only visible things subscribe" falls out for free.

A system monitor is an ordinary Provider emitting bound cards. It needs no dashboard concept and no special region.

- A bound value must have a **static fallback** for Frontends that cannot do partial redraw.
- **Updates never reflow.** Width and shape are reserved from the declaration, never from the current value. A percentage moving from 9% to 10%, or a graph spiking, must not resize the card.

---

### 10.6 Ordering

Ordering is split, because the signal and its interpretation belong to different roles.

**A Provider supplies weight.** Match quality is its own business — fuzzy scoring, field priority, whatever suits the domain — and it may add historical weight on top. A Provider may cache whatever it needs to do this; a cache file is not a daemon and does not conflict with short-lived operation.

**Core owns final ordering and placement** — how weights resolve into a sequence, and how sections sit relative to one another.

**Core records invocation; Providers interpret it.** Core routes every action, so it is the only role that observes what was actually used. Providers query that record and decide what it is worth: music may weight recency heavily, files frequency, a commands Provider may ignore it entirely.

This makes the usage record the one thing Core persists between invocations. It is append-only and read lazily, so it never touches cold start.

**A Provider may opt out of the usage record.** Core routes every invocation and writes it, which for a secrets domain would produce a plaintext log of which credentials were accessed and when — written by a role the Integrator cannot reach. Opting out costs the Provider historical weighting, which is the correct trade for it to make.

---

## 11. Actions

Four states: **declared** (an Adapter says this subject affords it), **offered** (the premise holds; presented, or presented unavailable with a reason), **pending** (it requires something it does not yet have, and has not started), **invoked** (premise re-checked, argument complete, request produced — fire and forget).

### 11.1 Relevance, possibility and availability

**An Adapter declares actions whose premise is about the world, and stays silent on those whose premise is about shape.** Editing text is relevant to a text item whether or not an editor exists, so it is declared and may be unavailable. Launching a game is irrelevant to a text item, so it is never declared.

Availability is not a boolean. *Not installed*, *not running*, *disabled by configuration*, *timed out* and *failed on invocation* are distinguishable, and the distinction reaches the user. Silent absence is the worst failure mode a launcher has: there is no feedback loop, and the user cannot tell whether they typed wrong or the system is broken. An action shown unavailable with "MPD is not running" is strictly better than a card that does not appear.

Premises are how expensive discovery stays out of the keystroke path (§6). A git capability bids on `path` and carries *"this is a worktree"* as a premise resolved once the candidate set has narrowed.

### 11.2 Exposure

An action declares whether it belongs only in the action Layer or may be **promoted** directly into a Selection View section. Adapters remain the sole source of actions; promotion does not make them Provider-owned commands and does not bypass validation.

Music's Previous, Pause and Next are promoted actions in a playback section — the correct model for transport controls.

### 11.3 Argument resolution

An action declares what it needs; Core resolves it. The Adapter never names the source.

| Requirement | Resolution |
|---|---|
| Nothing | Invoke |
| Confirmation | Core presents a confirmation Layer |
| Typed text | The entry buffer becomes the argument |
| A selection of some type | Core routes to whichever Provider serves that type |

**An argument declares its type.** Free text, a number, a value from a declared range, or one of an enumerated set. A brightness action declares an integer from 0 to 100; a Frontend may then validate, complete, or present the enumeration as Controls. A declared range is a type, not a widget, so §15 is not engaged.

One mechanism, not four features. **Confirmation is a requirement; the confirmation Layer is how Core presents that requirement.**

A pending action is not suspended, because it never started: Core holds an incomplete value and fills in the blank. No re-entrancy, no running state.

The selection arm is how "download this to a directory" works without the media Adapter learning that a files Provider exists — the decoupling of §4.1 applied to input.

**Decision — interaction ownership.** Asking the user for something is a framework primitive, not an application concern. Every surface that reimplements it produces a different answer; centralising it makes the non-interactive path correct by construction rather than by duplication.

### 11.4 Confirmation

The context panel carries the prompt and the consequence. Cancel is a Control, normally preferred. Confirm is a Control with destructive emphasis. Escape cancels. Core revalidates immediately before execution. There is no Back Control — Cancel already means leaving.

### 11.5 Unavailability is one type

Several things can fail to be there: an action whose premise does not hold, a preview that will not load, a search that exhausted its time budget, a reference that cannot resolve, a plugin that stopped responding. **All of them carry the same type**, with a closed set of reasons: not installed, not running, disabled, timed out, failed, not applicable.

One vocabulary, one rendering path. Written separately, these would acquire separate reason sets, and one underlying condition — MPD not running — would be phrased three different ways in three regions of the same screen.

**Immediate failure is unavailability; later failure is a notification.** A spawn that fails because the binary is not there is knowable before the process exits, and becomes unavailability with a reason. A failure that surfaces after the launcher has gone goes to the desktop notification layer, which is outside the framework.

**Empty is not unavailability.** A search that found nothing succeeded. Collapsing the two would make a working Provider with no matches indistinguishable from a broken one, which is the confusion §5.10 exists to prevent.

### 11.6 Jobs

Work that outlives invocation is a **job**, owned by a separate on-demand manager with its own lifetime. The framework's obligation is the handoff. Nothing in the action model bends to accommodate duration.

---

## 12. Completion

Tab completes. It never changes focus.

Completion draws on registries that already exist — scopes, qualifiers, actions, containers, items — so a new Provider's scope and qualifiers complete automatically without separate registration. Core selects applicable sources from the active Layer, Scope, parsed token, committed context and subject.

Candidates replace a **known text range** rather than appending, which is required for quoted tokens, path segments, qualifiers and action names.

### 12.1 Precedence

Heterogeneous candidates need a stated order, because it determines what Tab does:

1. **Structural** — scope prefixes, qualifiers. Short, unambiguous, and they change what the system is doing.
2. **Subject-derived** — actions available on the current subject.
3. **Content** — paths, item names.

### 12.2 Surfacing

**Ghost text when there is one clear continuation.** Rendered after the cursor, dim, accepted by Tab. It is an affordance, not a selectable thing, so it does not compete with §3.3. It must never reflow the Entry or move the cursor.

**Cards when the user is choosing.** Qualifiers are the clearest case: the user does not know what exists, so listing them is the point. These appear as Apply Completion Controls.

**Core decides which, on candidate count and confidence — never the Provider.** If a Provider could choose, the same keystroke would behave differently in different scopes.

This gives the Entry one addition: a **pending completion** slot carrying the candidate text and the range it would replace. Semantic, passive, non-reflowing.

### 12.3 The Entry is a parse state

**The Entry and the Layer stack are two renderings of one state.** Typing `$files main.rs copy ~/backup/` and navigating scope, then item, then action, then picker reach the same place, because they are the same place.

The buffer parses as an optional scope, an optional subject, an optional action, then argument text. Each committed token corresponds to one level of the stack.

This is not a mode. After an action is committed, further typing means *argument* rather than *filter* — but committed tokens are visibly distinct in the buffer, so the state is readable rather than hidden, the way a shell prompt is. §1.1 holds: nothing about the meaning of a key changed, only what the visible structure says the text is for.

**The grammar is Core-owned and fixed.** Providers do not define syntax. If `$music` and `$files` parsed differently, predictability would be gone.

**Commitment is explicit, never inferred.** Tab commits; typing text that happens to match an item does not. Two items may share a name, so a commit must be an act rather than a coincidence.

A command needs no special handling under this: a commands Provider emits command items, the default action on a command item runs it, and typed text becomes the argument. `shutdown now` is subject, default action, argument — the same shape as everything else.

### 12.4 Semantic subject binding

Text equality is insufficient: two items may share a title. When Tab commits an item, its **identity** is preserved alongside the text range it occupies. Editing inside a committed range invalidates the binding and returns to ordinary search.

**This is the same flow as §11.3** — subject, action, argument — reached from the Entry rather than the action Layer. It must not be implemented twice.

Action discovery may be prefetched once an exact subject is established, but execution still revalidates (§6.1).

---

## 13. Inspection, references and the auxiliary pane

### 13.1 One subject, two treatments

**Inspection** is a Core-owned Layer answering *show me what is known about this thing*. Sectioned and navigable, it applies to any addressable thing — an item, an action, or a reference within another inspection. Inspecting an action may reveal the program that runs it, which is itself an item, so inspection is recursive. Depth is bounded naturally: most fields are terminal text, and Escape pops one level as everywhere else.

Providers declare the presentation of their inspection facts — sections and roles, never geometry. Anything undeclared falls back to a Core default.

**Preview** is the auxiliary pane: a passive, Provider-shaped view of the same subject.

They are not one document. An image preview is the image, not a rendering of facts about it. The discipline is **same source of truth, different treatment** — preview may show less, never something inspection would contradict.

### 13.2 The auxiliary pane

**The pane always shows the current subject — the highlighted card — and nothing else.** Whether that card is an item, an action or an inspection reference, the rule is one sentence: *this shows me more about what I have selected.*

The pane therefore always needs the selection-following lifecycle — debounce, generation IDs so stale work cannot overwrite fresh, cancellation on move, bounded workers.

Constraints: passive, never takes focus, scrollable by explicit binding. Optional — no card may depend on it. Unavailability is explicit and carries a reason (§11.5); empty and failed-to-load are different states.

Excluded: completion candidates (Controls in the Selection View), action output and job status (feedback — notices, entry trailing, or the system panel), and anything navigable. **The moment something in the pane wants arrow keys, it is a Layer, not a pane.**

### 13.3 References

A **reference** is a typed pointer to a related thing: *"install location, a path, here."* The declaring role does not construct the related item — it does not own that domain and does not know how such a thing should look. **Core materialises references by routing to whichever Provider owns that type**, and receives a real item with proper kind, facets, glyph and presentation.

Both Providers and Adapters may declare references, on the same terms as actions. A Provider declares what it already knew — the games Provider got the install path from Steam. An Adapter declares what it discovered — a git capability that resolved a worktree may surface its remote as a URL reference.

**Core materialises; Core never discovers.** It resolves declared references and does not go looking for what might be related.

A reference resolves in as many steps as it needs, and the declaring Provider sees none of them. A browser Provider declares *"my download location, a path."* Core asks the browser Integrator for the configured path, then routes to the files Provider to materialise it. The browser Provider never learns the path, never learns which Provider owns paths, and holds no filesystem knowledge.

**References have cardinality.** A reference resolves either to one item — a game's install directory — or to a scoped query against a materialised container — a browser's recent downloads. Same declaration, same routing, same rules.

Three rules:

- **One hop.** A game declares its install directory. That directory does not then declare its parent and its remote. References are declared, never chased, or opening an action menu walks a graph.
- **Resolve lazily.** Materialisation costs a Provider call and happens when the Layer opens, not during search.
- **Failure is unavailability.** A reference that cannot resolve carries a reason (§11.5). It does not silently vanish.

References appear as Item cards in their own section, so an action Layer may hold an Actions section and a Related section. Selecting one pushes a new action Layer with that item as subject, and it carries every capability its facets earn.

#### Overlay

The declaring Provider authored the *context* the borrowed item appears in, and may supply a **presentation overlay**: glyph, label, arrangement, section placement, and the label of any Control the resulting Layer needs. A download location should carry a download glyph, not a folder glyph.

**An overlay may change how an item looks. It may never change what it is.** Kind, facets and provenance belong to the materialising Provider. Were they overridable, a borrowing Provider would be silently deciding which capabilities apply to another domain's items — the coupling this model exists to prevent.

Core merges overlays at resolution, on the same terms as config overrides (§13).

#### Actions belonging to another subject

An action is never injected onto an item it does not act on. Clearing a browser's download list is an action on the browser, not on the directory the downloads live in — and an action Layer headed *Actions for ~/Downloads* containing something that does not act on `~/Downloads` breaks both the Subject model and the premise checks that depend on it.

The mechanism is already here: the browser is an item, and the directory declares a reference to it. The browser's actions are one selection away, on the subject they actually target.

**Inspection references and related items are one mechanism.** *"Show me the program that runs this action"* and *"show me this game's install directory"* are the same typed pointer surfaced in two places, and must not be built twice.

---

## 14. Extension and configuration

**Decision — extension is declarative.** Third-party extension is by declaration: config describes a Provider that runs a command and shapes its output, and describes actions. No interpreter executes in the keystroke path.

A plugin may do anything it likes *behind* its declared interface, including running its own daemon or holding its own connections. The constraint is on the interface, not the implementation.

**The declaration language is not the implementation language.** A declaration names a command; that command may be written in anything. Extending the framework itself requires Rust, but writing a Provider requires only configuration, and the work behind it belongs to its author.

**A declarative Provider binds live values by expression.** Configuration cannot hold a closure, so a declarative Provider names its live source in the value itself rather than supplying a callback. Without this, bound cards (§10.5) would be a privilege of compiled Providers and the declarative path could never express a live domain.

*Consequence, and it is an obligation:* **a plugin that hangs must not hang the launcher.** Bounded channels, time budgets on probes and searches, and a non-responding plugin degrades to unavailable-with-a-reason (§11.5).

**Decision — config authority.** Config may **define** actions, their matching predicates, and keybindings. It may **select and shape** Providers, Adapters and Integrators but not define them, except through the declarative Provider mechanism above. Layer kinds, facets, roles and arrangements are framework-owned and not config-definable.

A config-defined action carries a predicate over kind, facets and metadata — *text matching this pattern affords Open in Browser, routed to the browser Integrator*. Predicates are what make declarative extension useful rather than cosmetic, and they are also where irrelevant-action accumulation (§11.1) could reappear, so predicates are matched, not merely suggested.

**Decision — identity.** Names are compile-time constants where possible; dynamically registered names are fixed once at config load. Interning is introduced only where a measured need appears. This is correct precisely because the process exits (§15); it is one of two decisions that would have to be reopened if that ever changed, the other being concurrency (§6.2).

These three are one posture: extension is declarative data, loaded once, never executing in the hot path. Reversing any one should force re-examination of the other two.

Config attaches at resolution, never at declaration — it overrides what an author asked for without the author knowing.

---

## 15. Non-goals

- **Cross-platform, for now.** Linux-first is a design input that shapes every Integrator and the Wayland Frontend. It is a scope decision rather than a permanent tenet; nothing in the model is inherently platform-bound.
- **Long-running work inside actions.** Jobs are separate (§11.6).
- **A general prompt system.** Argument resolution serves declared action requirements only.
- **Frontend parity.** Frontends are not required to render everything; they are required to degrade honestly, which §10.4 makes possible.
- **Resident operation. Daemon-free is a constraint, not a preference.** A tool running when nobody is using it has not earned its place, and the model is built so that it never needs to.

  **A lease is held by a visible surface element (§6.2), and nothing is visible when the launcher is closed.** There is therefore never a subscription to maintain while idle. A resident process would have no work to do; it would exist solely to cache connections, which makes this a latency question rather than a capability one. Nothing the system can do depends on it.

  What remains is the cost of reconnecting, and that is met by design rather than by residency: caches belong on disk rather than in a held process — shaping, fontconfig, and whatever Providers keep (§10.6); connections that are expensive to establish are the Integrator's problem to make cheap, by socket activation or otherwise; and the kernel keeps the binary warm between invocations without being asked.

  If a measured budget (§1.2) cannot be met, the answer is to find what is slow and give *that specific thing* an on-demand owner with an idle timeout — a process that exists only while work exists. It is never to make the launcher resident, and never to add a general host process that outlives the need it was spawned for.
- **Arbitrary widgets, and Provider-defined layout.**
- **A focus model.** Entry and Selection View, permanently.
- **Transitive relation discovery.** One hop, declared (§13.3).
- **Session state between invocations.** The usage record (§10.6) is the sole exception.
- **Post-exit failure reporting.** Immediate failure is unavailability; the rest belongs to the desktop (§11.5).

---

## 16. Rejected alternatives

Recorded so they are not rediscovered as good ideas.

**A grid layout.** A grid requires left and right to navigate, but left and right move the text cursor, so a key's meaning would depend on what a Provider declared — unpredictable from anything on screen, and a violation of §5.11. A grid also optimises browsing, which is the rare path; the common path is typing a few characters and pressing Enter. *Accepted cost:* nothing recovers forty-items-at-once for visual scanning. *Gained:* column preservation, whole-row scrolling and ragged-row handling do not exist.

**A universal or catch-all Adapter.** "Universal" names coverage rather than a shape, which is what makes a junk drawer. Its contents belong elsewhere: copy-as-text is the text capability, applying to anything with a textual form, which §10.4 guarantees; inspection is Core, on any addressable thing. Every Adapter is named for a shape, with no exception.

**A hierarchy or taxonomy of item kinds.** A git worktree is a directory *and* a project; a vault is a directory *and* git *and* vault. Single-parent trees cannot express this and multi-parent trees are sets with ceremony. Independent bidding on facets (§4.3) covers the same ground without inheritance.

**Auxiliary pane bindings other than selection.** A pane bound to the Layer's target, or pinned to a Scope as a dashboard, were both more capable and both made one rectangle mean different things at different times. Their cases are served otherwise: an action Layer names its target in the context panel, and a monitoring scope emits bound cards rather than painting a dashboard.

**Injected cross-subject actions.** Placing a browser's actions onto a downloads directory would put an action in a Layer whose stated subject it does not act on, leaving premise checks with nothing coherent to validate against. References reach the same actions on the subject that owns them, one selection away (§13.3).

**Result sets that re-rank on every event.** Live sets are supported (§7.1), but recomputing weights on each tick moves rows under the user's hands. Stable ordering with opt-in volatility keeps the live case usable without making the ordinary case unpredictable.

**Selection headers.** What a Layer is about belongs in the context panel, which can carry a thumbnail and metadata alongside the statement.

**Async throughout.** It would infect every signature to serve a process that lives seconds. Request–response semantics with isolated execution and time budgets gets the same safety (§6.2).

---

## 17. First implementation

The model has never been tested on its own terms; every framework change so far has meant reshaping subsystems built at different times in different styles. The first implementation is deliberately narrow, and comes in two stages because no single domain exercises the whole model.

### Stage one — Files

Files is the domain with the most touch points and the heaviest real use. It exercises containers and drill-in, multi-select with facet intersection, references, attributes, argument resolution through copy-to-a-directory, confirmation on delete, and premises through a git capability.

**Provider:** files. **Capabilities:** file, text, container, git. **Integrator:** git.

The filesystem is the operating system rather than an external program (§5.1), so a files Provider needs no Integrator of its own — which is why the git capability is included. Without it, §4's central boundary would go untested.

**Both Frontends,** plus standard input (§7.2). Render neutrality is only observable with more than one, and stdin proves the §10.2 floor is real rather than aspirational.

### Stage two — Music, and it is not optional

Files leaves the entire live half of the model untouched: leases, subscriptions, bound values, promoted actions, live result sets. That is the novel half and therefore the half most likely to be wrong.

**Provider:** music. **Integrator:** MPD — one protocol, bidirectional, with a native idle mode. **Capabilities:** media, transport, reusing text from stage one.

Stage two is scheduled as part of the first implementation, not deferred behind it.

### Conformance targets

**Stage one**

- Copying four files where one has since vanished, naming the one that vanished — per-member validation (§4.4).
- A Lua file in a git worktree receiving bids from four capabilities, deduplicated by id — §4.3.
- A git action offered only after the worktree premise resolves, having bid on the cheap `path` facet — §6.
- Copy-to-a-directory resolving its argument through the selection arm without the file capability naming a Provider — §11.3.
- Delete requiring confirmation, revalidated immediately before invocation — §11.4.
- The same file reached by typing and by navigating, landing identically — §12.3.
- Every card rendering completely in the terminal on one line, and identically through stdin — §10.2, §10.4, §7.2.
- First frame within budget, measured — §1.2.

**Stage two**

- A context panel that survives a scope change — lease held by the surface element.
- A card with a bound value that updates without reflowing, and releases its lease when scrolled away.
- An action offered and then withdrawn when MPD stops — two checkpoints.
- An unavailable action displaying its reason — §11.1.
- Promoted transport actions in a playback section above a queue section.
- A play action that does not dismiss the launcher — disposition.
- A live queue re-running on an MPD event, with the Cursor anchored by identity and ordering unchanged — §7.1.
- Two tracks selected, with queue offered and transport controls withheld — facet intersection over a Subject set.
- Three facets registered and matched, with no Provider carrying a `path`, since MPD's library has none.
