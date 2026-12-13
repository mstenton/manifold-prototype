# An action may produce text for the clipboard

- **Date:** 2026-12-14
- **Status:** in force
- **Governs:** §11.1, §14

## The rule

An invocation's outcome may be text that belongs on the clipboard. Core asks
whoever serves `text-copy` for that, as it asks for a window to be raised. The
Integrator that produced the text never reaches the clipboard (§5.1).

A configured command's `outcome` says what becomes of its standard output:
`run` (discarded, not waited for), `copy`, or `show` (a transient desktop
notification). For the last two the command is waited for within the five
seconds every program asked for an answer is given; a nonzero exit, more than
64 KiB or bytes that are not text is a failure and nothing is copied; printing
nothing is success with nothing done.

## Reason

`copy` and `show` were in the config schema and refused. The text has to cross
from the Integrator that ran the program to the one that holds the clipboard,
and only Core knows both.

## Consequences

- A `copy` or `show` command holds the daemon's Core thread while it runs, up to
  the deadline. A longer job needs supervision that does not exist yet.
- What `show` displays reaches whatever serves notifications. With Manifold's
  own server it is kept in the sealed history, transient or not.

## Revisit

When there are supervised jobs: these two should become one.
