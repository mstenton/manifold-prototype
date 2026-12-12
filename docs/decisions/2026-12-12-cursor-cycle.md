# Held cycling wraps, and the shell does it for any list

Date: 2026-12-12 · Sections: §1.1, §9.5 · Reverses: none

## Rule

Core has two more Intents, `CursorNext` and `CursorPrevious`. They move the
Cursor like `CursorDown` and `CursorUp` and, from the last card, go to the first
(and the reverse). Plain Up and Down still stop at the ends (§1.1): a person
reading a list wants to know they have reached the end. No key resolves to the
new Intents; a Frontend that cycles sends them.

The shell's `cycle <providers> <start> <forward>` is the gesture: the first call
opens a prompt on those Providers with `start` committed, each later call sends
`CursorNext` (or `CursorPrevious`), and `released` sends `Activate`. Which list,
which keys and which modifier are the compositor's binds, one line each;
Super+Tab on `apps #running` is the first. Where the Cursor begins is Core's
(the Provider declares the running window it is in ineligible as a default, so a
cycle opens on the previous window).

## Reason

Going round a list while holding a modifier is a different gesture from reading
one. Wrapping is what makes counting presses unnecessary. It is Core's Cursor,
so it is Core's Intent, and nothing about windows is in the shell.
