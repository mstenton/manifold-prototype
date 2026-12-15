> **Manifold — Foundation, §9.** Normative on boundaries. See [index](00-index.md) for the section map and the authority rule.

---

## 9. Layers, sections and composition

### 9.1 Layers

A Layer has a source, a Selection View, a surface, and escape semantics.

**Decision — the loop owner sends intents, receives renders, reports visibility, and presents them.** This reverses Core's ownership of the Frontend: a Frontend may hold mutable realization state across frames, while Core owns the session state it renders from. An intent still produces a render, but the loop owner, not `Core::handle_intent`, guarantees the render-present sequence.

Visibility is a third, advisory, fire-and-forget channel from the loop owner to Core: the Card keys currently on screen and whether the context-panel region is present. It is not an Intent, because it carries no semantic meaning and represents no user action. It never produces a render, because a report that did would make a render/report/render loop. Core acts when one arrives and never waits for one.

*Consequence:* a Frontend that never reports visibility is granted no leases, holds no subscriptions, and renders static fallbacks everywhere. Headless and CLI are correct by construction rather than by special case, on the same shape as §10.4's text-safe rule.

**A hardware surface holds independent bindings on the authenticated session socket.** Each connection has its own epoch. Replacing a binding retires its revision. A Watch reports visible demand and a Release ends it. Core resolves registered subjects and current actions afresh before dispatch (§4.2, §11). Session and action state never depend on launcher focus. [Decision and evidence](../decisions/2026-12-15-surface-sessions.md).

Sources: a scope Layer (optionally with a container binding), an item Layer, a confirmation Layer, an inspection Layer.

**The Layer stack has a root. Escape pops. Popping the root exits.** This is uniform and requires no special case for how the session began. The Back Control is presentation, not the mechanism: escape pops regardless of whether a Back Control is shown, so a Layer without one is not a Layer without a way out, and no role can trap a person by suppressing a Control.

Two launch shapes follow from it:

- **Root at a scope.** The invocation *is* an emoji picker; Escape exits. No Back Control appears, because there is nothing beneath.
- **Root at global, pushed to a scope.** Reached by typing the `@` prefix; Escape pops the scope Layer and returns its token to editable Entry text. Clearing that text returns to global.

One flag distinguishes them, and it composes with Composition — a dmenu invocation is root-at-a-scope with no global scope available at all.

**Scope addressing names a Provider's domain, which is Core's own machinery:** Core decides which Providers contribute to a result set. `@` resolves to a Core-declared Modifier over that machinery, sharing `#`'s commit, Layer-push and pop mechanics. It does not name a view, a collection, or a container within a domain. An album is a container reached by drilling in, not a scope; expressing it as scope addressing would duplicate the container mechanism with a second syntax for the same thing.

**A Layer's kind decides whether it gets a Back Control.** A spatial Layer — a scope Layer bound to a container — gets one. A flow Layer — action, confirmation — does not, because there is no place to go back *to* in the spatial sense: the Layer beneath is a step in a sequence, not a location.

**A Back Control's presentation routes to whoever owns the Layer that would be returned to** — the destination, not the container that was entered. A directory reached from a file listing returns to a file listing, and the filesystem's idiom for a parent is `..`. The same directory reached from a browser's downloads list returns to a browser listing, where `..` is meaningless because it is a path and the destination is not a directory. Where a Layer has no single owner — several Providers contributing to one listing — Core's own default applies.

**The item Layer is what committing an Item (§12.4) opens:** the subject as a chip, its actions, its related items (§13.3) and its context panel (§9.4). It was the action Layer, and the code kind is now `LayerKind::Item`; the actions are one section of it, headed *Actions*, above a section for each relation (§13.3).

**Decision — Layer is a closed set.** Core matches on the four kinds rather than driving a trait. A trait would only be required if Layer kinds could arrive from outside the binary, and §13 places Layer kinds firmly outside what config may define. *Revisit if* that changes.

### 9.2 Sections

Sections group cards and carry a heading, query policy, counts, persistence and their own notice. There is one layout — a vertical sequence of cards — so a section is a grouping and policy boundary rather than a geometric one.

**A section arranges what is browsed, not what is searched.** A typed query merges matches into one list ranked by weight (§10.6), so the best match is at the top whichever section it would browse under. A section whose grouping still means something under a query declares that it holds.

A Provider declares its own sections in order, and Core preserves that order among that Provider's sections. A Provider has no authority to place its sections relative to another Provider's, so cross-Provider ordering remains Core's deterministic fallback until a concrete case supplies the signal it needs.

### 9.3 Composition and the anchor

Every surface region is optional. Absent means no layout space, no painting, no subscription, no work performed. Regions: system panel, entry, context panel, selection view, auxiliary pane, hint bar. Where a region is available but conditionally useful it carries a visibility policy of Hidden, Auto or Visible.

Compositions — launcher, dmenu, switcher, picker, dashboard — are named defaults, independent of provider selection, entry visibility, result limits and theme.

**The interaction anchor:** if the Entry is present it is pinned to a stable position and panels attach around it without moving it. If the Entry is absent, the Selection View is the anchor. Asynchronous content grows away from the anchor, never through it.

### 9.4 The panels

**System panel** — top, Core-owned, genuinely persistent status. Clock, session context.

**Context panel** — the one panel that says where you are, and what is there. It is the details panel too: on a scope Layer it describes the place (the player for music, a directory), on an item Layer it describes the subject (§12.4), through one spec, one region and one set of bound values (§6.2), so there is no second details pane to keep in step. Its last bound values outlive its lease: coming back to a panel shows what it last said, replaced when a fresher value arrives, and never its declared fallback in between. A Frontend may fade a panel that became a different panel in; it does not do so for a value changing inside the same one. Owned by whoever authors the Layer. A scope Layer's panel comes from its Provider only where that Provider is the sole author of the Layer. Where several Providers contribute to one listing, there is no single owner and Core's default applies; today that means no panel, because Core authors panels only for action and confirmation Layers. This is the same ownership rule already used for Back routing (§9.1), applied to a region that predates multi-Provider Layers. Drilling into a container bound to one Provider restores that Provider's panel because the Layer has an owner again. An action Layer's panel comes from Core, built from the subject's Provider-supplied description: its name, its picture where it has one (or its glyph at size, where its Provider says the subject is its glyph, §13.1), and the labelled details its Provider states (§13.1), falling back to its supporting lines when it states none. It is the compact view of the same facts inspection holds (§13.1) and may never contradict them. Its heading is the subject's name, which is why no card heading repeats it: *image.jpg*, a thumbnail and whatever facts are worth showing, with the actions as a section beneath. It is always contextual and never a status bar.

### 9.5 Suggested bindings

Whoever authors a Layer contributes its suggested bindings, on the same terms as it contributes anything else: a Provider for a scope Layer, an Adapter for an action Layer, Core for confirmation and inspection.

**A suggestion is a semantic pairing — an action id and a preferred key — never a binding.** Core owns the binding table, resolves suggestions against config and against the keys each Frontend reserves for itself, and the suggesting role is never told which key it received. A media capability proposing `p` for play cannot know that a terminal Frontend already uses that chord, and must not have to.

Resolved bindings populate the hint bar, so hints are a projection of the binding table rather than a separate declaration.

**On a scope Layer the contribution has two halves.** The Provider names the **standing subject** — the Item the Layer's bindings act on, listed or not — and each Adapter says, on its action, which key it would like. A Provider cannot name an Adapter's action (§5.2), and an Adapter cannot know which Layer is showing. Core joins them: it offers the standing subject's actions on the same premises as any other offer (§11.1), assigns free keys in the order offered, and leaves a suggestion unbound where its key is fixed, reserved or taken. Premises resolve once for the one subject, never per visible item (§11.2). Which Provider is asked follows the panel's ownership rule (§9.4).

### Optional surface measurements

A negotiated visible watch may receive reduced, latest-only measurements
for its binding revision. Microphone demand requires a separate explicit
opt-in. Release ends demand. [Decision and evidence](../decisions/2026-12-15-surface-meter.md).

The explicit Audio and output views request the output signal for their
meter bars through the existing [meter leases](../decisions/2026-12-15-audio-meter-leases.md).
