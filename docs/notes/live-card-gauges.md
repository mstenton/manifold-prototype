# Gauges: a bar, a graph and a state on a card

§10.2 lists progress among the trailing accessories and a graph among the
visuals, and §10.5 says live values are bound slots. A card could declare
neither. `Gauges` (vocab) adds them: a **meter**, a **series** and a
**status**.

## The rule that shapes them

Every gauge names a marker, by index, that says the same thing in words
(`text`). That is §10.4 applied at declaration: a Frontend with no bars, no
graphs and no colour still shows everything, because the marker is already in
the Trailing slot. Core drops a gauge whose marker is missing rather than
show half of one. It is why a gauge cannot be "purely graphical" even by
mistake.

## How they are bound

The same way every other live slot is: a `BoundSlot` for `CardSlot::Meter`,
`Series` or `Status`, filled from an Integrator field as a display-ready
string. Core stores it without interpreting beyond the documented form:

| Slot | Form | Example |
|---|---|---|
| Meter | thousandths, a whole number to 1000 | `370` |
| Series | comma-separated thousandths, oldest first | `100,400,370` |
| Status | a level's name | `warning` |

A value not in its form changes nothing, so a card keeps what it last showed
and never shows a guess. Values are thousandths so that `CardSpec` stays
`Eq`; nothing here is a float.

A series' sample count never sets a card's shape; its declared prominence
does (§10.5).

## What uses them

- `system` Provider and Integrator: CPU, memory, load, network, temperature.
  The Provider only declares and names subscriptions; the Integrator owns the
  readings and runs one sampling thread while any card holds a lease (§6.2).
  A machine with no processor sensor reports `NotApplicable` for the
  temperature's fields, which Core shows as the card's muted fallback with the
  reason in words.
- `games`: a running game's status.

## Left alone, and why

- **Repository status.** The description Core gets back has a branch and no
  dirty state. Asking git per repository for each result is a §1.2 problem; it
  wants measuring before it wants a status.
- **Music's playing state** is a panel's, and panels have no status.
- **A graph's history across launches.** The process is short-lived (§15), so a
  graph starts empty and fills as the launcher stays open: 24 samples at half a
  second is twelve seconds. History across launches would need something to
  record it while the launcher is closed, which is the daemon §15 rules out.
  Reading a counter at open and again later gives rates, not a past.
