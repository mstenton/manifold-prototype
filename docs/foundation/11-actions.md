> **Manifold — Foundation, §11.** Normative on boundaries. See [index](00-index.md) for the section map and the authority rule.

---

## 11. Actions

Four states: **declared** (an Adapter says this subject affords it), **offered** (the premise holds; presented, or presented unavailable with a reason), **pending** (it requires something it does not yet have, and has not started), **invoked** (premise re-checked, argument complete, request produced — fire and forget).

### 11.1 Relevance, possibility and availability

**An Adapter declares actions whose premise is about the world, and stays silent on those whose premise is about shape.** Editing text is relevant to a text item whether or not an editor exists, so it is declared and may be unavailable. Launching a game is irrelevant to a text item, so it is never declared.

An action may declare more than one premise. Every premise declares what its failure means: **not relevant here**, in which case Core omits the action, or **relevant but unavailable**, in which case Core offers it unavailable with the reason. Core resolves every premise at both checkpoints. An unavailable failure takes precedence over not relevant: if the world cannot be reached, a relevance question about its state is unanswerable rather than false, so the action remains visible with that reason. The relevance/availability distinction remains correct, but it cannot be expressed as a distinction between bid time and premise time: some relevance questions are too expensive to answer while bidding. The distinction therefore belongs on the premise declaration. Nothing about the pipeline's cost ordering changes.

Availability is not a boolean. *Not installed*, *not running*, *disabled by configuration*, *timed out* and *failed on invocation* are distinguishable, and the distinction reaches the user. Silent absence is the worst failure mode a launcher has: there is no feedback loop, and the user cannot tell whether they typed wrong or the system is broken. An action shown unavailable with "MPD is not running" is strictly better than a card that does not appear.

Premises are how expensive discovery stays out of the keystroke path (§6). A git capability bids on `path` and carries *"this is a worktree"* as a premise resolved once the candidate set has narrowed. It remains a premise; its failure means the action is not relevant here.

**An action declares whether its effect is on Core's own state or outside the process.** Entering a container changes the Layer stack; copying a file does not. The first is Core's own state, and Core carries it out itself. The second reaches outside the process, and only an Integrator can carry it out.

Core acts on this declaration and never on an action's identity. Resolving a default action (§4.3) means reading what the action declares, not recognising that its id happens to be `open` or `enter` — that recognition would be domain knowledge in the one role that must hold none.

This is separate from disposition (§3): disposition says whether an action dismisses the launcher after running. A navigation action never dismisses, but many non-navigating actions do not either, so one property does not follow from the other.

An action producing something navigable — a search result that is itself a place to browse — reports it as an outcome rather than reaching into the Layer stack itself. An Integrator never manipulates navigation; only Core does, and only in response to what an action's outcome says happened.

The same holds for what an action produces. Text meant for the clipboard is reported as the outcome, and Core asks whoever holds the clipboard ([decision](../decisions/2026-12-14-command-output.md)).

### 11.2 Action promotion

An Adapter may declare an action promoted into a Selection View section, in addition to offering it in its action Layer. Promotion surfaces an action that already has an Item subject; it is not a mechanism for subjectless actions, and an action without an Item subject is not promotable (§4.4). A player Item makes transport a proper use: its actions can appear directly in a section while the player remains available to open its action Layer. Music no longer does this. Its transport is bound to keys with the player as standing subject (§9.5), which leaves the listing to things the user came to pick.

Promotion must not move premise resolution into the per-visible-item path. Candidate generation runs for every item on every keystroke and therefore uses only free context (§6). A promoted action's premise resolves once for its own subject, after that subject's action has been selected for promotion, never once for every visible item.

This reverses the removal in `dd55980`/`4e9f1b7`/`c47bc82`. The removed implementation promoted subjectless transport actions, retaining an arbitrary visible Item solely to make activation possible; that put premise resolution in the per-item, per-render path. The player Item fixed that defect, not promotion itself.

### 11.3 Requirement resolution

A card may declare what it needs; Core resolves it. The role that declares the card never names the source.

| Requirement              | Resolution                                         |
| ------------------------ | -------------------------------------------------- |
| Nothing                  | Invoke                                             |
| Confirmation             | Core presents a confirmation Layer                 |
| Typed text               | The entry buffer becomes the argument              |
| A selection of some type | Core routes to whichever Provider serves that type |
| A secret                 | The entry buffer, masked, becomes the argument     |

**A typed-text requirement may declare the text the entry starts with**, so that changing a value does not mean retyping it. The text is a value and not a query: no sigil in it is read, nothing completes it, and nothing is searched.

**A secret is the one requirement discovered rather than declared.** Whether something is locked is a fact about the world that changes with time, so declaring it would ask every time. The action is invoked; the Integrator reports in its outcome that it did nothing and needs a secret; Core asks and invokes the same action again with it. The outcome says what is being unlocked and what to type, because only the Integrator knows; Core lays that out and masks the entry before any Frontend sees it. An action that already took an argument cannot ask.

**The candidates behind a selection requirement are Items**, supplied by whichever Provider serves that type. A fixed choice with no Provider behind it is confirmation, the row above.

One mechanism, not four features. **Confirmation is a requirement; the confirmation Layer is how Core presents that requirement.**

A card with a pending argument is not suspended, because it has not started: Core holds an incomplete value and fills in the blank. No re-entrancy, no running state. An Action, Modifier, or Control requiring an argument resolves through this path.

The selection arm is how "download this to a directory" works without the media Adapter learning that a files Provider exists — the decoupling of §4.1 applied to input.

**Decision — interaction ownership.** Asking the user for something is a framework primitive, not an application concern. Every surface that reimplements it produces a different answer; centralising it makes the non-interactive path correct by construction rather than by duplication.

**An effect that lands in a window already open says so.** The Integrator that did the work reports which applications' windows it is in, and Core asks whoever manages windows to focus one. Neither Integrator knows the other. Failing to focus does not fail the action.

### 11.4 Confirmation

The context panel carries the prompt and the consequence. Cancel is a Control, normally preferred. Confirm is a Control with destructive emphasis. Escape cancels. Core revalidates immediately before execution. There is no Back Control — Cancel already means leaving.

### 11.5 Unavailability is one type

Several things can fail to be there: an action whose premise does not hold, a preview that will not load, a search that exhausted its time budget, a reference that cannot resolve, a plugin that stopped responding. **All of them carry the same type**, with a closed set of reasons: not installed, not running, disabled, timed out, failed, not applicable.

One vocabulary, one rendering path. Written separately, these would acquire separate reason sets, and one underlying condition — MPD not running — would be phrased three different ways in three regions of the same screen.

**Immediate failure is unavailability; later failure is a notification.** A spawn that fails because the binary is not there is knowable before the process exits, and becomes unavailability with a reason. A failure that surfaces after the launcher has gone goes to the desktop notification layer, which is outside the framework.

**Empty is not unavailability.** A search that found nothing succeeded. Collapsing the two would make a working Provider with no matches indistinguishable from a broken one, which is the confusion §5.10 exists to prevent.

### 11.6 Jobs

Work that outlives invocation is a **job**, owned by a separate on-demand manager with its own lifetime. The framework's obligation is the handoff. Nothing in the action model bends to accommodate duration.
