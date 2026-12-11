> **Manifold — Foundation, §13.** Normative on boundaries. See [index](00-index.md) for the section map and the authority rule.

---

## 13. Inspection, references and the auxiliary pane

### 13.1 One subject, two treatments

**Inspection** is a Core-owned Layer answering *show me what is known about this thing*. Sectioned and navigable, it applies to any addressable thing — an item, an action, or a reference within another inspection. Inspecting an action may reveal the program that runs it, which is itself an item, so inspection is recursive. Depth is bounded naturally: most fields are terminal text, and Escape pops one level as everywhere else.

Providers declare the presentation of their inspection facts — sections and roles, never geometry. Anything undeclared falls back to a Core default.

Facts are not the emitting Provider's alone to contribute. Inspection facts about a thing may come from somewhere other than the thing's source: a file emitted by the files Provider may carry facts a git capability, a text capability and a lua capability each discovered, none of which the files Provider needs to know exist — a track on disk with facts only a player knows is the same case. If only the emitting Provider could contribute, the files Provider would have to know those domains exist, which is the coupling §5.2 exists to prevent. So any role with something to say about the subject may contribute inspection facts, matched the same way actions are (§4.3): the Provider contributes what it already knew, a capability contributes what it discovered. Contributions are independent and merged by Core, as bids are — Core does not interpret a fact. **A contributed fact adds information about the subject; it may never change what the subject is.** Kind, facets and provenance belong to the emitting Provider — were a capability able to alter them, it would be silently deciding which other capabilities apply, the same overreach §13.3 forbids an overlay.

A Provider states its own as `Provider::details`: labelled, already formatted (a duration is `4:05`; Core does not read units), and free to ask the source for what only an Integrator knows. Every Provider is asked and answers for what the Item *is*, by facet, as an Adapter matches an action (§4.3) and as relations already work, never for what it emitted: an editor's recent file has the `path` facet, so the files Provider states what a file is and the editor states what the editor knows, and Core joins them with the listing Provider's first. The same holds for relations and for actions, which is why a recent file offers its folder and Copy as any file does. The item Layer's panel shows them (§9.4); capability-contributed facts, which need a probe, are not built (`docs/notes/capability-facts.md`). A Provider may also give the subject a picture (`Provider::picture`), asked when the Layer opens and never remembered when the source was too slow to answer, in which case the open panel waits on the Provider's `picture_subscription` and shows the picture when the Integrator says it has landed (§6.2); a song with a cover shows it (`docs/notes/item-layer-picture.md`). A Provider whose subject *is* its glyph — an emoji — says so with `Provider::panel_lead`, a prominence on the §10.3 scale and never a size, and the panel leads with the glyph where a picture would be; a Frontend decides what that means in its medium, and a subject with neither picture nor lead keeps its glyph as an accessory to the heading.

Because inspection resolves on demand rather than during search, a contributed fact is a probe under §6.2, answered under its declared freshness policy — not work done while matching.

**Preview** is the auxiliary pane: a passive, Provider-shaped view of the same subject.

They are not one document. An image preview is the image, not a rendering of facts about it. The discipline is **same source of truth, different treatment** — preview may show less, never something inspection would contradict.

### 13.2 The auxiliary pane

**The pane always shows the current subject — the highlighted card — and nothing else.** Whether that card is an item, an action or an inspection reference, the rule is one sentence: *this shows me more about what I have selected.*

The pane therefore always needs the selection-following lifecycle — debounce, generation IDs so stale work cannot overwrite fresh, cancellation on move, bounded workers.

Constraints: passive, never takes focus, scrollable by explicit binding. Optional — no card may depend on it. Unavailability is explicit and carries a reason (§11.5); empty and failed-to-load are different states.

Excluded: completion candidates (Controls in the Selection View), action output and job status (feedback — notices, entry trailing, or the system panel), and anything navigable. **The moment something in the pane wants arrow keys, it is a Layer, not a pane.**

### 13.3 References

A **reference** is a typed pointer to a related thing: *"install location, a path, here."* The declaring role does not construct the related item — it does not own that domain and does not know how such a thing should look. **Core materialises references by routing to whichever Provider owns that type**, and receives a real item with proper kind, facets, glyph and presentation.

Both Providers and Adapters may declare references, on the same terms as actions. A Provider declares what it already knew — the games Provider got the install path from Steam. An Adapter declares what it discovered — a git capability that resolved a worktree may surface its remote as a URL reference.

**Core materialises; Core never discovers.** It resolves declared references and does not go looking for what might be related.

A reference resolves in as many steps as it needs, and the declaring Provider sees none of them. A browser Provider declares *"my download location, a path."* Core asks the browser Integrator for the configured path, then routes to the files Provider to materialise it. The browser Provider never learns the path, never learns which Provider owns paths, and holds no filesystem knowledge.

**References have cardinality.** A reference resolves either to one item — a game's install directory — or to a scoped query against a materialised container — a browser's recent downloads. Same declaration, same routing, same rules.

Three rules:

- **One hop.** A game declares its install directory. That directory does not then declare its parent and its remote. References are declared, never chased, or opening an action menu walks a graph.
- **Resolve lazily.** Materialisation costs a Provider call and happens when the Layer opens, not during search.
- **Failure is unavailability.** A reference that cannot resolve carries a reason (§11.5). It does not silently vanish.

References appear as Item cards, **one section for each relation, headed by the relation's own label** (*Skin tones*, *Similar*, *Parent*), so an item Layer may hold an Actions section and a section for each relation its Providers offered. Core keeps the label a Provider gave and does not flatten relations under one heading: fifteen cards of two kinds read as a list, and two headings read as a structure. Sections are in the order the relations were offered. **Related cards keep the order their Provider resolved them in** until something is typed in the Layer: that order is the Provider's to give (skin tones in sequence, nearest neighbours first) and Core has nothing better to put in its place. Typing narrows and ranks as it does everywhere. Selecting one pushes a new action Layer with that item as subject, and it carries every capability its facets earn.

#### Overlay

The declaring Provider authored the *context* the borrowed item appears in, and may supply a **presentation overlay**: glyph, label, arrangement, section placement, and the label of any Control the resulting Layer needs. A download location should carry a download glyph, not a folder glyph.

**An overlay may change how an item looks. It may never change what it is.** Kind, facets and provenance belong to the materialising Provider. Were they overridable, a borrowing Provider would be silently deciding which capabilities apply to another domain's items — the coupling this model exists to prevent.

Core merges overlays at resolution, on the same terms as config overrides (§13).

#### Actions belonging to another subject

An action is never injected onto an item it does not act on. Clearing a browser's download list is an action on the browser, not on the directory the downloads live in — and an item Layer for `~/Downloads` containing something that does not act on `~/Downloads` breaks both the Subject model and the premise checks that depend on it.

The mechanism is already here: the browser is an item, and the directory declares a reference to it. The browser's actions are one selection away, on the subject they actually target.

**Inspection references and related items are one mechanism.** *"Show me the program that runs this action"* and *"show me this game's install directory"* are the same typed pointer surfaced in two places, and must not be built twice.
