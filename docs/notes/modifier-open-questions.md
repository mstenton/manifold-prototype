# Modifier open questions

- Is Modifier state text-resolved or stored as a committed token?
- ~~May one Modifier card be jointly constituted by several roles?~~ Yes, by several Providers, by name: one name is one request (§10.1). See [shared-modifiers.md](shared-modifiers.md). Still open: a card jointly constituted by a Provider and an Adapter.
- Does facet identity exist separately from display text?
- ~~What composition metadata applies to conflicting or duplicate Modifiers?~~ Intersection over one algebra; a contradiction resolves to the later one ([declarative-modifiers.md](declarative-modifiers.md), §10.1).
- First concrete conflict: `#dir #file` currently yields no files because the
  Files Provider applies both predicates. A person sees an empty result set;
  there is no conflict rejection or replacement rule yet.
- ~~What syntax expresses negation?~~ A leading `!` in a value (`#size(!>1GB)`), §12. Negating a valueless Modifier (`#!dir`) is still open: `#file` is declared as its own opposite.
- How does a relational Modifier derive its anchor?
- What argument types can a Modifier have? Size, Age and Number so far, each taking a bound, a range, a set or a negation. Text (`#artist(linkin park)`) is not built.
- Is the `#` sigil final? (§12 assigns `!` to user-vocabulary aliases, so the two must not be confused.)
