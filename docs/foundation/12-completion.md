> **Manifold — Foundation, §12.** Normative on boundaries. See [index](00-index.md) for the section map and the authority rule.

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
