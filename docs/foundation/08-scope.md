> **Manifold — Foundation, §8.** Normative on boundaries. See [index](00-index.md) for the section map and the authority rule.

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
