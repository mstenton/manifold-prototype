# Modifier open questions

- Is Modifier state text-resolved or stored as a committed token?
- ~~May one Modifier card be jointly constituted by several roles?~~ Yes, by several Providers, by name: one name is one request (§10.1). See [shared-modifiers.md](shared-modifiers.md). Still open: a card jointly constituted by a Provider and an Adapter.
- Does facet identity exist separately from display text?
- What composition metadata applies to conflicting or duplicate Modifiers?
- First concrete conflict: `#dir #file` currently yields no files because the
  Files Provider applies both predicates. A person sees an empty result set;
  there is no conflict rejection or replacement rule yet.
- What syntax expresses negation?
- How does a relational Modifier derive its anchor?
- What argument types can a Modifier have?
- Is the `#` sigil final? (§12 assigns `!` to user-vocabulary aliases, so the two must not be confused.)
