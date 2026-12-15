> **Manifold — Foundation, §8.** Normative on boundaries. See [index](00-index.md) for the section map and the authority rule.

---

## 8. Scope

A Scope is a Provider's domain and everything that follows from it: identity and prefix, aliases, qualifiers, sections, container relationships, presentation hints, completion sources, inspection facts, relations, context panel content, preview content.

### 8.1 Qualifiers

Qualifiers are the filter subtype of Modifier (§10.1). They narrow eligibility without leaving a Scope, whether by source, structure, type, or language. They include choosing among Integrators serving the same domain: unqualified means all and `steam:` means one. All qualifiers are Modifiers; not all Modifiers are qualifiers. They surface in the Entry leading region and participate in completion (§12).

Audio owns the `@audio` Scope. Its outputs and players are independent subjects in overlapping qualified views. System may expose related Audio subjects through declared References (§8.4) only. [Decision, 2026-12-15](../decisions/2026-12-15-audio-scope.md).

### 8.2 Containers

A container is an item with children, owned by the Provider that owns the parent item. Drilling in pushes a Layer carrying a container binding. The Provider declares the *navigation relationship*; Core constructs the Back Control from it. Providers do not supply callbacks.

### 8.3 Attachment

Attachment is session context: the user invoked Manifold from inside something. It is asked for by the invocation, not assumed: one key can mean "anything" and another "about what is in front of me", and only the second attaches. It does three things, each through mechanisms that already exist.

It **biases the root Layer's scope** (§9.1) — invoking from a browser roots the session in the browser scope rather than global. The Provider that claims the window is the root's scope; Escape exits, as from any root, and an `@` address still reaches elsewhere. A window no Provider claims leaves the root global.

It is **readable by Providers**, which may use it to section their own results. A browser Provider may place the attached instance's tabs in one section and other instances in another. That is a Provider decision about its own domain, not a framework rule, and a Provider that ignores attachment is not doing anything wrong.

It **is readable by the Frontend**, which may place its surface against the window. Where and how large is the Frontend's to decide (§10.3).

Attachment facts describe a window manager, which is an external program, so they arrive **through its Integrator** like everything else. Core holds no compositor knowledge.

### 8.4 Items from another domain

A Provider may need items it does not own — a browser scope showing its recent downloads, a game showing its install directory. It never calls another Provider. It declares a **reference**, and Core materialises it (§13.3).

This is one mechanism whether the result is a single item or a set: a Section sourced this way is not a Layer change and not a scope change.

### 8.5 Domains that must be addressed

A Provider may declare that its domain answers only once addressed by its scope. It then contributes nothing to the global scope — no items and no Modifiers — and behaves as any other when addressed, or when it is the session's only Provider.

The declaration is for content that must not surface while someone is looking for something else: secrets, clipboard history, and sets so large and so loosely named that they would match nearly any query. It is a property of the domain, stated by its owner, not a ranking: a weight low enough to hide a card would still show it whenever nothing else matched.

A disposable PipeWire fixture may exercise explicit topology preview, creation, routing and rollback through the audio Integrator. Only objects created by the isolated owner are eligible for removal. This grants no desktop worker permission. [Decision and evidence](../decisions/2026-12-15-private-graph.md).
