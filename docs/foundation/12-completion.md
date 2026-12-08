> **Manifold — Foundation, §12.** Normative on boundaries. See [index](00-index.md) for the section map and the authority rule.

---

## 12. Completion

Tab completes. It never changes focus.

The Entry grammar has four sigils, each addressing a different vocabulary:

| Sigil | Vocabulary | Result |
|---|---|---|
| `@` | A scope | Resolves to a scope Layer. |
| `#` | The request | Resolves to a Modifier. |
| `:` | Manifold | Resolves to a Control. |
| `!` | User vocabulary | Expands into canonical Entry syntax. |

A sigil is token-initial, not query-initial. It addresses a vocabulary and does not gate one: a Control may surface without a sigil, including Back in every spatial Layer. A space immediately following a sigil disables sigil parsing for that token, so literal text beginning with a sigil is searchable. Modifiers stack. A Modifier argument is enclosed in parentheses, as in `#before(2026-08-01)` or `#artist(linkin park)`.

A user shortcut contributes no semantic state; its expansion does. It expands into canonical Entry syntax rather than remaining an opaque token.

**Decision — scope shortcuts need no sigil.** The user may bind a single character to a scope. Typed into an empty global Entry, it commits that scope at once, as completing `@name` would; anywhere else it is ordinary text, and Backspace returns to the empty global Entry. This reverses the rule that `!` is the only route for user vocabulary: reaching a scope is frequent enough that a sigil, a name and a space is too much typing. The four sigils cannot be rebound, Providers still define no syntax (§12.3), and Core knows no scope by name. *Cost:* a global query cannot begin with a bound character.

An expression is candidate when incomplete or ambiguous, resolved when it denotes one card, and closed when the cursor has moved beyond it. A resolved expression affects the request whether completed with Tab or typed in full. A space that closes a resolved Modifier expression commits it as a token, as Tab would; Backspace against a committed Modifier removes it.

Completion draws on names roles propose and registries that already exist — scopes, qualifiers, actions, containers, items — so a new Provider's scope and qualifiers complete automatically without separate registration. Core selects applicable sources from the active Layer, Scope, parsed token, interaction state, and subject.

Candidates replace a **known text range** rather than appending, which is required for quoted tokens, path segments, qualifiers and action names.

### 12.1 Precedence

Heterogeneous candidates need a stated order, because it determines what Tab does:

1. **Structural** — scope prefixes, qualifiers. Short, unambiguous, and they change what the system is doing.
2. **Subject-derived** — actions available on the current subject.
3. **Content** — paths, item names.

### 12.2 Surfacing

**Ghost text when the cursor points at a card with one clear continuation.** It is a computed read of that card's primary, rendered after the cursor, dim, and accepted by Tab. It is an affordance, not a selectable thing, so it does not compete with §3.3. It must never reflow the Entry or move the cursor.

**Cards when the user is choosing.** Qualifiers are the clearest case: the user does not know what exists, so listing them is the point. These appear as Apply Completion Controls.

**Core decides which, on candidate count and confidence — never the Provider.** If a Provider could choose, the same keystroke would behave differently in different scopes.

This gives the Entry one addition: a **pending completion** slot carrying the candidate text and the range it would replace. Semantic, passive, non-reflowing.

### 12.3 The Entry is a parse state

**The Entry and the Layer stack are two renderings of one state.** Typing `@files main.rs copy ~/backup/` and navigating scope, then item, then action, then picker reach the same place, because they are the same place.

The buffer parses scope, request, manifold, user-vocabulary, subject, action, and argument expressions. Each closed expression corresponds to interaction state.

This is not a mode. After an action resolves, further typing means *argument* rather than *filter* — but the visible structure makes the state readable rather than hidden, the way a shell prompt is. §1.1 holds: nothing about the meaning of a key changed, only what the visible structure says the text is for.

**The grammar is Core-owned and fixed.** Providers do not define syntax. If `@music` and `@files` parsed differently, predictability would be gone.

**Resolution denotes one card.** Tab assists completion and is not required for a fully typed expression to resolve. Two cards may share a name, so ambiguous text remains a candidate.

A command needs no special handling under this: a commands Provider emits command items, the default action on a command item runs it, and typed text becomes the argument. `shutdown now` is subject, default action, argument — the same shape as everything else.

### 12.4 Semantic subject binding

Text equality is insufficient: two items may share a title. When Tab commits an item, its **identity** is preserved alongside the text range it occupies. Editing inside a committed range invalidates the binding and returns to ordinary search.

**This is the same flow as §11.3** — subject, action, argument — reached from the Entry rather than the action Layer. It must not be implemented twice.

Action discovery may be prefetched once an exact subject is established, but execution still revalidates (§6.1).
