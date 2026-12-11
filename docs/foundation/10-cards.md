> **Manifold — Foundation, §10.** Normative on boundaries. See [index](00-index.md) for the section map and the authority rule.

---

## 10. Cards

### 10.1 One presentation

There is one presentation form: the Card. Richness is expressed by how many slots a card fills and how prominent they are, not by different card types.

The card kinds are:

| Kind | Meaning |
|---|---|
| **Item** | Something that is. |
| **Action** | Something that can be done to an Item. |
| **Control** | Something that can be done to Manifold or one of its roles. |
| **Modifier** | Something that changes the request Manifold is answering. |

A Modifier is a declarative card whose commitment transforms the request represented by the Entry and Layer stack. A Modifier may constrain, expand, relate, order, group, project, or alter the interpretation of subsequent answering. Its effect remains represented for as long as it is active and is removed through ordinary Entry or Layer navigation.

A Modifier changes the semantic answer requested from Manifold, not merely the strategy used to obtain or render that answer. It is subjectless, performs no worldly effect, is represented in interaction state for as long as it is active, is never ambient, and is removable through ordinary editing or navigation. Modifiers compose with other Modifiers where meaningful. Modifier subtypes are open and descriptive, including filter, match, order, group, relation, and projection. When a Modifier is active, a Provider that cannot honour it does not contribute to the result set.

**One name is one request.** Several Providers may offer the same Modifier (`#running` from applications and from games). Core folds them into one card, as sightings of one thing are one card (§13.3); committing it is one token, and each Provider is handed only the identity it declared. A Provider that means something different by the name must take a different name — the grammar is Core's (§12), and a name means one thing. **Core decides who contributes:** a Provider that did not offer every active Modifier is left out of the result, and offers nothing further, so what is offered next is exactly what the Providers still answering could do. This is the same narrowing `@` performs by Core-declared selection, reached by the Modifiers Providers declare.

**A Modifier may say what it means as data, and Core then evaluates it.** A Modifier that narrows or orders is a predicate over a facet or an attribute (`#file` is the absence of `container`; `#size(>10kB)` is a set of integers on `size`; `#largest` orders by it). A Provider *declares* that meaning with the Modifier and nothing more. Core composes every declarative Modifier in the request into one set of conditions and hands the Provider that result as data, so no Provider parses, combines or contradicts a Modifier of its own. Composition is intersection over one algebra: a bound, a range, a set of values and a negation are all a set of integers (or of words), so adding one touches no Provider. Two that cannot both hold (`#dir #file`, `#size(>1MB) #size(<1kB)`) resolve to the later one asked, so a contradiction is not an empty screen with no reason. A Provider prunes by the conditions while it searches where it can, because a search that stops at its limit before filtering comes back thin; what it returns anyway, Core holds to them, removing only what is shown to fail and never forcing a lazy attribute to find out. Names stay open and kinds stay closed (§3.2): Core knows no facet or attribute name, so a new Provider's `#tempo` needs no change to Core. A Modifier that is domain logic (`#running`, `#inside`, a join across Items) declares no meaning and stays opaque, forwarded to its author as before. **A family of names over one attribute (`#gpu #cpu`, `#tabs #history`, `#smileys #food`) declares each name as *is*, and several of them join instead of intersecting:** a thing has one class or one folder, so two names can only mean either, and intersecting would be empty by construction. An attribute that is eager and absent from an item is simply not true of it; one registered lazy is left for the Provider to resolve (§3.2).

**Scope addressing is a Core-declared Modifier over Provider selection.** `@` names a Provider's domain and Core narrows the contributing Providers directly; it does not ask Providers to interpret the scope Modifier. Its commitment reuses the ordinary Modifier token, Layer push and pop mechanics.

### 10.2 Slots

| Slot | Required | Contents |
|---|---|---|
| **Glyph** | Yes | The identity marker. Always survives. |
| **Primary** | Yes | The main line. |
| **Trailing** | No | One or more accessories: text, glyph, badge, progress. Mixed kinds are fine. |
| **Visual** | No | Enrichment: icon, image, or graph. |
| **Supporting** | No | Zero or more additional lines. |

Glyph and Visual are separate slots, not variants of one. A now-playing card has a music glyph *and* album art; a CPU card has a chip glyph *and* a live graph. The glyph is identity; the visual is enrichment.

**The required floor is exactly one line of text.** Glyph, primary and trailing render on a single line, which means the contract *is* the terminal rendering. Degradation is not a judgement call: drop supporting lines, drop the visual, and what remains is complete because the author was required to supply it.

Core satisfies the floor for the cards it authors rather than exempting them.

### 10.3 Arrangement and prominence

**Arrangement is semantic and flippable.** Which slot leads declares what the subject is: text-leading for a file, visual-leading for an album, glyph-only for an emoji. The theme resolves what leading means.

**Prominence is a named scale, never a fraction.** A visual is an accessory, prominent, or dominant. A Provider declares which; the theme decides whether dominant means two hundred pixels or a full-width sparkline in a terminal. A fraction is geometry, and no Frontend but one could honour it.

**The theme is a Frontend property.** It is what resolves semantics into a medium: which colour a role takes, what prominence means in pixels or cells, padding, ordering within a card. Each Frontend themes independently, which is correct rather than a compromise — a terminal and a compositor surface have no reason to share a padding scale. This does not conflict with Providers and Adapters supplying presentation: they declare meaning, the theme decides how meaning looks (§5.3).

**The set of arrangements is closed and framework-owned**, extensible by the project, never Provider-defined. A Provider that ships a layout makes it unthemeable and undegradable, which is a widget toolkit.

### 10.4 The text-safe rule

**Everything a Provider declares must have a text-or-glyph form.** A visual has its glyph. A progress accessory declares its numeric value alongside its bar. A badge declares its label. Supporting lines are already text.

*Consequence, deliberate:* a purely graphical accessory cannot exist. A colour-only status dot needs a glyph or a word; a sparkline needs its value. This is the discipline of never conveying state by colour alone, applied at declaration time.

*Why it earns its cost:* headless and terminal output are complete by construction, and no downstream path ever reconstructs a display form the Provider already knew.

**A path's text form is its lossy conversion.** A path is arbitrary bytes, not guaranteed valid text, so its text-safe form is whatever a lossy conversion produces — declared once here rather than reinvented per consumer. This governs presentation only; a path held for invocation keeps its exact bytes (§3.2).

### 10.5 Live cards

Any slot value may be **static or bound**. A bound value updates from an Integrator subscription. A card with a bound value holds a lease (§6.2) while visible and releases it when scrolled away, so "only visible things subscribe" falls out for free.

A system monitor is an ordinary Provider emitting bound cards. It needs no dashboard concept and no special region.

- A bound value must have a **static fallback** for Frontends that cannot do partial redraw.
- **Updates never reflow.** Width and shape are reserved from the declaration, never from the current value. A percentage moving from 9% to 10%, or a graph spiking, must not resize the card.

**Decision — a picture may arrive after its card, into a place the card already has (refines "width and shape are reserved from the declaration" for an image that is still being fetched).** A card that declares a Visual declares where the image file will be, not only where it is. The file may not exist yet: the card is shown at once, in its final shape, with an empty well, and the Frontend looks for the file each time the card is painted, so it fills the well when it lands. A file that is there and cannot be read stays a glyph, as before; the two are told apart by the file existing. The Provider that declared the path is told by its Integrator when the file lands, through the lease the listing already holds (§6.2, §7.1), and the re-run it causes returns the same cards: nothing about a card's shape changes, only what is drawn in its well. *Evidence:* a video search measured ~0.9 s for the results and ~0.4 s more for eight pictures; holding the cards for the pictures was a quarter of the wait, for the part of the card that is least needed to choose by. The Frontend already decoded on its own thread and drew an empty well; what it could not do was find a file that was not there at the first paint, because it remembered that as a failure. The tests `a_picture_that_is_not_there_yet_is_asked_for_when_it_is` (wayland) and `cards_are_shown_before_their_pictures_and_keep_their_shape_when_they_land` (core) hold it. *Revisit if* a Frontend cannot keep a well empty, or a picture's size is not known before it arrives.

---

### 10.6 Ordering

Ordering is split, because the signal and its interpretation belong to different roles.

**A Provider supplies weight.** Match quality is its own business — fuzzy scoring, field priority, whatever suits the domain — and it may add historical weight on top. A Provider may cache whatever it needs to do this; a cache file is not a daemon and does not conflict with short-lived operation.

**Weights share one scale**, or Core would be comparing numbers that mean different things. How well the typed text names a thing comes in steps; what kind of thing it is, how it has been used, how recent it is and how near the top of a tree are each capped, and the caps sum to less than a step. So those order equally good matches and never lift one over a better match. The scale is offered to Providers; what each of their things is worth on it is theirs to say, and Core holds no table of kinds. With nothing typed only the kind counts, leaving a Provider's listing in its own order.

**A thing found in several places is worth more than its best.** A Provider says how many places it found something in, and Core folds sightings of one thing into one card (§13.3); the card takes the best weight any of them had, and a few points more for each further place, capped like the rest. Core counts and never needs to know what the thing is. Typing inside a container searches everything beneath it, at any depth, where its Provider can (the files Provider does), and ranks the matches the same way, nearness counted from the container; with nothing typed, a listing shows its direct children in its own order.

**Core owns final ordering and placement** — how weights resolve into a sequence, and how sections sit relative to one another. A Provider's section declaration order is a placement signal only within that Provider's own sections (§9.2); Core preserves it there and chooses the deterministic cross-Provider fallback.

**Placement and survival are separate properties.** Placement is where a card sits, already Core's to decide from Provider-supplied weight. Survival is whether a card remains when the query narrows. They usually travel together — a Back Control is placed first and survives all filtering — but they are not the same property, and a card may want one without the other.

**Core records invocation; Providers interpret it.** Core routes every action, so it is the only role that observes what was actually used. Providers query that record and decide what it is worth: music may weight recency heavily, files frequency, a commands Provider may ignore it entirely.

This makes the usage record the one thing Core persists between invocations. It is append-only and read lazily, so it never touches cold start.

**The record holds what was typed** along with what was chosen, because "these letters mean that" is the most useful thing it can say. It is kept on the machine, readable by its owner alone. A choice is an action that succeeded, or a container entered, on something a result list offered. A Provider names what each of its things is known by across sessions, since an identity that is a window or a place in a queue means nothing later.

**A Provider may opt out of the usage record.** Core routes every invocation and writes it, which for a secrets domain would produce a plaintext log of which credentials were accessed and when — written by a role the Integrator cannot reach. Opting out costs the Provider historical weighting, which is the correct trade for it to make.
