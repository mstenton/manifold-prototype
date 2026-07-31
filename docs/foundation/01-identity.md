> **Manifold — Foundation, §1.** Normative on boundaries. See [index](00-index.md) for the section map and the authority rule.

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
