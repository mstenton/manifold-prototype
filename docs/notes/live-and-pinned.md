# Live and pinned items

Status: exploratory, 2026-12-12. Not a decision. Nothing here is built. It becomes
decision files when each phase is chosen, with the measurement that justifies it.

## The idea

An item can be **live**: its state changes under it and it carries controls. A
user can **pin** one: it stays in the bar after the prompt closes, until unpinned.
A running build, a download, a timer, now-playing, a service, a background
command are all the same thing: a live item. A terminal "box" is a live item
whose panel shows output. The Stream Deck is a second frontend over the same set.

This is not a dashboard and not a widget system. A pin is an ordinary card, kept.

## What already exists

- Bound card values and leases that exist only while shown (§10.5, §6.2).
- Items and Actions on any item from any Provider (§4.3); Controls (§3).
- Toasts as a role of the shell (`Toasts` session), for state changes.
- The notification Integrator as the model of a confined, event-originating worker.

## What the foundation says against it, and how this meets each

| Text | Says | Meeting it |
|---|---|---|
| §16 "pinned to a Scope as a dashboard" | A pane that means different things at different times was rejected. | A pin is not a pane. It is a Core-authored list of ordinary cards (one author per region, §5.5), shown where the bar's list already is. The rejected thing was a second meaning for the auxiliary pane. |
| §6.2 leases only for visible things | Only visible things subscribe. | A pinned card is visible whenever the bar is, and holds its lease then. Nothing pinned, nothing runs, so cold start is unaffected. No new rule. |
| §15 "Session state between invocations" | None except the usage record. | A pin is state. Keep identities only, in the daemon's memory for phase 1. Disk (0600, beside the usage record) is a later, separate decision. |
| §11.6 / §15 jobs | Long-running work is a separate on-demand manager. | Right, and there is none yet. Phase 2 builds it. |
| §5.9 "an action is never running" | A running thing is a job. | A live item is a job's item, not an action. Unchanged. |
| §15 "arbitrary widgets" | A non-goal. | Pins use the one card form (§10). No Provider-defined layout. |

A new Core-authored region touches §9 (surface composition). That needs a decision
file in the same commit as the code, naming what it refines.

## Phases

1. **Pins over what exists.** Core holds a set of pinned item identities. A Core
   action Pin/Unpin is offered on an item whose Provider says it can be live (it
   has bound values or a subscription). The bar lists pinned items as one-line
   glances (the form a notification has now); Tab opens the item's Layer; a state
   change (finished, failed) goes to the toast. Proves the model with now-playing,
   notification count and a system gauge, with no new Provider.
   Measure: idle CPU and wake-ups with N pins; first frame with N pins (§1.2).
2. **Jobs.** The manager §11.6 promised, and a Jobs Provider whose items are
   timers first (no process: simplest live item), then background commands. A
   command's item has a panel with its output tail, text only (SGR colours kept,
   everything else stripped, §10.4), bounded size, killed when its item is
   dismissed. Starting a command is only ever the user's typed Enter on text the
   user typed; no Provider, Adapter or item can produce one (checked in the
   dependency graph, like §5.1).
3. **Value controls and the Deck.** An action whose argument is a position on a
   range (volume, brightness) is a dial, not a prompt. A Stream Deck frontend
   shows the pinned set, one key per item, pressing runs the item's default
   action. It is a frontend like any other, with its own capability scope.

## Security

- Pins hold identities, never content. Items are re-resolved from their Provider.
- Items of secret kinds (`pass`, clipboard history) are not pinnable.
- A frontend's view of pins and the actions it may invoke is scoped to its
  session role; the Deck gets what the Deck needs and nothing else.
- Live text from a process is untrusted: stripped to text-safe form before any
  frontend sees it.
- No setting weakens any of this.

## Open questions for the user

1. Pins in the bar only (shown when Super is tapped), or also ambient (always
   visible)? Ambient is a HUD, and conflicts with "the bar is on demand".
2. Should pins survive a daemon restart?
3. Is a toast on state change the right interruption, or should a pinned item
   that changes just update in place?
