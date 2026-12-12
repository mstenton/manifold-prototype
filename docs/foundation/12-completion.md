> **Manifold — Foundation, §12.** Normative on boundaries. See [index](00-index.md) for the section map and the authority rule.

---

## 12. Completion

Tab completes. It never changes focus. Committing an Item as the subject (§12.4) is completion that also opens the Item's Layer, as committing a scope already opens its Layer (§9.1); focus stays in the Entry throughout.

The Entry grammar has four sigils, each addressing a different vocabulary:

| Sigil | Vocabulary | Result |
|---|---|---|
| `@` | A scope | Resolves to a scope Layer. |
| `#` | The request | Resolves to a Modifier. |
| `:` | Manifold | Resolves to a Control. |
| `!` | User vocabulary | Expands into canonical Entry syntax. |

A sigil is token-initial, not query-initial. It addresses a vocabulary and does not gate one: a Control may surface without a sigil, including Back in every spatial Layer. A space immediately following a sigil disables sigil parsing for that token, so literal text beginning with a sigil is searchable. Modifiers stack. A Modifier argument is enclosed in parentheses, as in `#before(2026-08-01)` or `#artist(linkin park)`. A quantity says how much of it in one grammar for every Modifier that takes one: `>10MB` and `<10MB` are sides, `10MB..1GB` is a range with both ends included, `1kB,2kB,4kB` is any of them, and a leading `!` is everything but (`#size(!10MB..1GB)`).

A user shortcut contributes no semantic state; its expansion does. It expands into canonical Entry syntax rather than remaining an opaque token.

**A global search may end with offers to ask a scope for the same text.** Core authors them from scopes the session names, places them after every result, and committing one leaves the Entry as typing that scope and the text would (§12.3). They are offered whether or not anything else matched: loose matching rarely finds nothing, and no Provider can know what the others found.

An expression is candidate when incomplete or ambiguous, resolved when it denotes one card, and closed when the cursor has moved beyond it. A resolved expression affects the request whether completed with Tab or typed in full. A space that closes a resolved Modifier expression commits it as a token, as Tab would; Backspace with the tail empty removes the last commitment — a Modifier, a container or an action menu — and returns to the Layer beneath as it was left. It never exits. A held Backspace stops once the tail is empty, so removing a commitment always takes a press of its own; a Frontend that cannot tell a held key from a pressed one need not.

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

**Resolution denotes one card.** Tab assists completion and is not required for a fully typed expression to resolve. Two Items may share a name, so ambiguous text remains a candidate. **Modifiers are the exception:** a name is one request however many Providers can answer it, so the same name from several Providers is one card (§10.1).

A command needs no special handling under this: a commands Provider emits command items, the default action on a command item runs it, and typed text becomes the argument. `shutdown now` is subject, default action, argument — the same shape as everything else.

### 12.4 Semantic subject binding

Text equality is insufficient: two items may share a title. When Tab commits an item, its **identity** is preserved alongside the text range it occupies. Editing inside a committed range invalidates the binding and returns to ordinary search.

**This is the same flow as §11.3** — subject, action, argument — reached from the Entry rather than the action Layer. It must not be implemented twice.

Action discovery may be prefetched once an exact subject is established, but execution still revalidates (§6.1).

**An Item commits as a chip, as a Modifier or a container does.** Tab on an Item stores its identity as a token and pushes its Layer (§9.1's item Layer); what is typed after the chip filters that Layer's actions, then becomes the argument. Backspace on the empty tail removes the chip by the same pop that removes any commitment. Tab chooses *what*, so it never runs a default action — Enter is the shortcut past choosing *how*. A container still enters, because entering it is a commitment with its own chip (§8.2). Several subjects leave one chip that counts them (`3 items`); its key names the first and is for telling chips apart, never for acting. A chip's label is capped by the Frontend, since a title is any length.

This settles `docs/notes/modifier-open-questions.md`'s first question for Items: committed state is a stored token with identity, not text re-resolved on each keystroke. Modifiers already behave that way.

### 12.5 Saved queries

**A query kept as text is read with the grammar that is typed, and refuses what typing forgives.** The one difference is when a token counts as committed: typing commits a token by moving the cursor past it, and text that is already complete has no cursor, so every complete token is committed (`Core::saved_search`). What typing shows the user, a file cannot, so nothing is quietly turned into text: a token nothing offers, one missing its value, a scope or a Control is a problem reported with the reason, and a query with any problem is not applied. *Why:* a `#lua` that silently became the word "#lua" would search for the wrong thing and say nothing, in a place nobody is watching.

**A saved query may use only Modifiers that say what they mean.** One with no `Meaning` (§10.1) is opaque: only its Provider can say what it asks, and a Provider may change that between releases, so the same saved text would mean something else later. Typed live, opaque Modifiers are unchanged. *Revisit if* most Modifiers a user wants to save turn out to be opaque; the answer then is a `Meaning` for them, not an exception here.

**Applying one is a Core effect on an Item that carries query text.** `CoreEffect::ApplyQuery` reads the Item's `query` attribute (`QUERY_ATTRIBUTE`, with the `query` facet so that an Adapter matches the shape and not a Provider), clears what was typed above the session's floor, commits each Modifier as if completed, and leaves the words as editable text. Not pinned: unlike a session opened as a mode (`begin`), the user chose this and may change it. A query that does not resolve changes nothing and reports `Unavailable::NotApplicable`. *Why Core:* Core owns the grammar (§12.3), so reading query text is its business and no Provider's.
