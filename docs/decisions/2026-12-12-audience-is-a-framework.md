# The audience is a framework others build on

- **Date:** 2026-12-12
- **Status:** in force
- **Governs:** §4, §14

## The rule

Manifold is a framework others will build Providers for, as well as the author's own system. The Provider interface is therefore a stable surface, and an out-of-process extension protocol is a goal.

## Consequences taken

The capability split of `Provider` ([provider-capabilities](2026-12-12-provider-capabilities.md)) was a prerequisite and not tidying: a third party cannot be asked to implement 29 methods, nor can a sandbox manifest be derived from them. No new Providers were written until config and the query language landed (they have: `docs/notes/config-and-query-language.md`).

## Revisit if

The author is the only user a year on; then stability costs more than it buys.
