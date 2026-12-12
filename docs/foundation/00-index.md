# Manifold — Foundation

**Purpose:** to fix the vocabulary, the primitives, the role boundaries, and the invariants that follow from them, so that further work is conformance rather than renegotiation. Decisions that are expensive to reverse are stated in the section they govern, with their rationale and the condition that would justify revisiting them.

**Not in scope:** the Lua schema, the plugin API surface, renderer internals, the roadmap.

---

## Authority

**This document is authoritative on boundaries. The code is authoritative on cost.**

Where the code disagrees with a stated boundary — a role reaching across a line, a vocabulary drifting into a second vocabulary, an invariant violated — the document is right and the code is a defect.

Where the code demonstrates that a boundary cannot be met inside the latency budget (§1.2) or the conformance targets (§17), **the measurement wins and this document changes.** The budget is a constraint, not an aspiration, and it can only function as one if it is permitted to invalidate what is written here.

The model has never been run on its own terms. Until the §17 conformance targets are green, every section is a hypothesis with a rationale attached, and treating it as settled fact is how a disproved design survives for months without anyone noticing.

**Changing a boundary is a deliberate act.** It goes in the same commit as the evidence, states which decision is being reversed, and updates the section that owns it — not a note appended elsewhere.

**The rule is here; the reasons are in [`docs/decisions/`](../decisions/README.md).** A section states what is so. Why it is so, the evidence, and the condition for revisiting it are in a dated decision file linked from the paragraph it governs. A change to a boundary is a new decision file as well as an edit to the section.

---

## Section map

Load what you are touching. Do not load the whole foundation.

| § | File | Covers |
|---|---|---|
| 1 | [01-identity.md](01-identity.md) | What Manifold is, the two differentiators, interaction rules, the latency budget |
| 2 | [02-vocabulary.md](02-vocabulary.md) | Terms and their owners. Read first if any term is unclear |
| 3 | [03-primitives.md](03-primitives.md) | Item, Action, Control, Modifier, Reference, Context. Facets vs attributes. The registry |
| 4 | [04-roles.md](04-roles.md) | Provider, Integrator, Adapter, Core, Frontend. Invocation path, bidding, the subject set |
| 5 | [05-invariants.md](05-invariants.md) | The fourteen checkable invariants |
| 6 | [06-context.md](06-context.md) | The four context kinds, two checkpoints, probes, subscriptions, leases |
| 7 | [07-content-arrival.md](07-content-arrival.md) | The one pipeline. Live result sets. Standard input |
| 8 | [08-scope.md](08-scope.md) | Scopes, qualifiers, containers, attachment, borrowed items |
| 9 | [09-layers-and-composition.md](09-layers-and-composition.md) | Layers, sections, surface composition, the anchor, panels, bindings |
| 10 | [10-cards.md](10-cards.md) | The single presentation form. Slots, arrangement, text-safe rule, live cards, ordering |
| 11 | [11-actions.md](11-actions.md) | Action states, exposure, argument resolution, confirmation, unavailability, jobs |
| 12 | [12-completion.md](12-completion.md) | Tab. Precedence, surfacing, the Entry as parse state, subject binding |
| 13 | [13-inspection-and-references.md](13-inspection-and-references.md) | Inspection, the auxiliary pane, references and overlays |
| 14 | [14-extension-and-config.md](14-extension-and-config.md) | Declarative extension, config authority |
| 15 | [15-non-goals.md](15-non-goals.md) | What this deliberately is not, and the constraint that replaced daemon-free |
| 16 | [16-rejected-alternatives.md](16-rejected-alternatives.md) | Recorded so they are not rediscovered as good ideas |
| 17 | [17-first-implementation.md](17-first-implementation.md) | Stage one, stage two, and the conformance targets |

### Common pairings

- Adding or changing a **Provider** → §4, §8, §7
- Adding or changing an **Adapter** → §4, §3 (facets), §11
- Adding or changing an **Integrator** → §4, §6
- Anything touching **presentation** → §10, §9
- Anything touching **the Entry** → §12, §1.1
- Anything touching **the surface** → §9, §10, §1.2

Before proposing any change, read §5. Before proposing anything that adds a mechanism, read §16 — it may already be rejected.

---

## Conventions

Cross-references use `§N` and `§N.M` and resolve through the table above. They are stable; file names are the thing that may change, so refer to sections by number in prose and in commit messages.

Every section file carries the same normative status as this index. There is no draft tier — a file in `docs/foundation/` is the model.
