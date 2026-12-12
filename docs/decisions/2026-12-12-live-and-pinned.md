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
session role `Pinned` is its own, so it neither replaces the toasts nor the
launcher. The shell's bar is two sessions: `Pinned` on `pins`, then the
launcher's on `notifications`. It shows the first four lines of the two together
as one-line glances (the form a notification already has), the line the keys are
on in full and the others quieter, `+N` for the rest. Up and Down go line to line
across both; Tab commits the line, so a pinned reading opens its Layer with Unpin.
Doing Pin or Unpin offers the Layer again at once, so what was done is seen: Pin
is replaced by Unpin.

**Why two sessions and not `pins,notifications`.** In a session of several
Providers an empty query lists nothing (the global prompt is not a landing page),
and naming two addressed-only Providers does not make the session one that is not
global without letting a notification surface to a search that did not ask for
it (§8.5; tested in the daemon). So the bar is two sessions and the shell merges
them by line.

**A pinned Item is the Item.** The `pins` session also carries the Providers whose
Items can be pinned (`LIVE_PROVIDERS` in wiring), searched by none of them: a
pinned reading opens its Layer with the same facts and actions as the reading
found any other way, because Core asks every Provider it has what an Item is
(§13.1) and only the Item's own Provider can say.

**Opening the bar out.** Down from the last line shown opens the bar into the
full list (Pinned, Waiting) in the ordinary card form; Escape closes it back to
the bar. The list does not time out.

## Standing Items

Some live Items should not need pinning: a track that is playing, a download that
is running. A Provider says what is **standing** (`Presents::standing`): Items
that exist while something is happening and are gone when it stops. The pins
Provider declares `lists_standing`, and Core, listing it with nothing typed, asks
every Provider and puts what they say first, at most two. Not an option and not
kept: it appears without being asked for and goes without being cleaned up.
Today: the music Provider's player, while a song is playing or paused (title and
artist bound to the player, so a track that ends is seen to change). It is the
player Item, so pausing and skipping are what the transport Adapter offers it.
Not in a search (only an empty listing of the pins scope), and not pinnable
itself. Cost: one status read of the player each time the bar opens, and none
when it is not there.

**An Item's Layer can be the Item.** A Provider can author the panel of the Layer
that opens on its own Item (`Presents::item_panel`), where Core's default is the
Item's facts and picture. The player does: committing the playing song opens the
music panel (artwork, artist, album, progress) live, with pause and skip beneath.
Whoever authors a Layer authors its panel (§5.5).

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
