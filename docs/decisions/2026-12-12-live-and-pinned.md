# A live Item can be pinned, and the bar shows what is pinned

Date: 2026-12-12 · Sections: §9.1, §10.5, §6.2, §15, §16 · Reverses: nothing; refines
"Session state between invocations" (§15) and the bar's one-notification rule.
Exploration and the phases to come: `docs/notes/live-and-pinned.md`.

## Rule

An Item whose card has bound values that keep changing says so with the `live`
facet. The Pin Adapter offers **Pin** and **Unpin** on any live Item; both are
Core effects (`CoreEffect::Pin`, `Unpin`). Core keeps the pinned Items in one
`PinBook` shared by every session of the daemon, so a pin made in a launcher is
shown by the bar, which is another session. Core leaves out the one that does not
apply (a pinned Item is offered Unpin only). At most `MAX_PINS` (6); a full book
refuses, and says so as unavailability, instead of dropping an older pin.

The `pins` Provider lists the book, oldest first, addressed only (§8.5). The
shell's bar is the session on `pins,notifications`: the first four cards as
one-line glances (the form a notification already has), the Cursor's line in
full and the others quieter, `+N` for the rest. Tab commits the Cursor's line as
it does for a notification, so a pinned reading opens its Layer with Unpin.

## Why this does not contradict §16 or §6.2

- **No dashboard.** A pin is an ordinary card in the ordinary card form in the
  bar's list. No region means two things, no Provider lays anything out.
- **Leases stay with what is visible.** A pinned card holds its lease while the
  bar is up and none otherwise. Nothing pinned, nothing runs.
- **State between invocations** is now: a list of Items, in the daemon's memory.
  It is not written anywhere, so a daemon restart clears it. Writing it would
  need the key question that the notification history has (a key that survives a
  login), and is a separate decision.

## Security

A Frontend cannot name an Item to pin: it asks Core to run Pin on the subject
Core is showing it. Only a Provider that declares `live` offers its Items to be
pinned, and what carries a secret or a one-time value (`pass`, the clipboard
history) never does. The book is in the daemon's memory, which is not dumpable.

## Consequences

- Today's live Items are the system Provider's readings (CPU, memory,
  temperatures). The model is in place for timers and jobs (phase 2) and for
  anything else that declares `live`.
- The bar shows up to four lines where it showed one, and still only when asked.
