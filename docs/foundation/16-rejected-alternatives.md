> **Manifold — Foundation, §16.** Normative on boundaries. See [index](00-index.md) for the section map and the authority rule.

---

## 16. Rejected alternatives

Recorded so they are not rediscovered as good ideas.

**A grid layout.** A grid requires left and right to navigate, but left and right move the text cursor, so a key's meaning would depend on what a Provider declared — unpredictable from anything on screen, and a violation of §5.11. A grid also optimises browsing, which is the rare path; the common path is typing a few characters and pressing Enter. *Accepted cost:* nothing recovers forty-items-at-once for visual scanning. *Gained:* column preservation, whole-row scrolling and ragged-row handling do not exist.

**A universal or catch-all Adapter.** "Universal" names coverage rather than a shape, which is what makes a junk drawer. Its contents belong elsewhere: copy-as-text is the text capability, applying to anything with a textual form, which §10.4 guarantees; inspection is Core, on any addressable thing. Every Adapter is named for a shape, with no exception.

**A hierarchy or taxonomy of item kinds.** A git worktree is a directory *and* a project; a vault is a directory *and* git *and* vault. Single-parent trees cannot express this and multi-parent trees are sets with ceremony. Independent bidding on facets (§4.3) covers the same ground without inheritance.

**Auxiliary pane bindings other than selection.** A pane bound to the Layer's target, or pinned to a Scope as a dashboard, were both more capable and both made one rectangle mean different things at different times. Their cases are served otherwise: an action Layer names its target in the context panel, and a monitoring scope emits bound cards rather than painting a dashboard.

**Injected cross-subject actions.** Placing a browser's actions onto a downloads directory would put an action in a Layer whose stated subject it does not act on, leaving premise checks with nothing coherent to validate against. References reach the same actions on the subject that owns them, one selection away (§13.3).

**Result sets that re-rank on every event.** Live sets are supported (§7.1), but recomputing weights on each tick moves rows under the user's hands. Stable ordering with opt-in volatility keeps the live case usable without making the ordinary case unpredictable.

**Selection headers.** What a Layer is about belongs in the context panel, which can carry a thumbnail and metadata alongside the statement.

**Async throughout.** It would infect every signature to serve a process that lives seconds. Request–response semantics with isolated execution and time budgets gets the same safety (§6.2).
