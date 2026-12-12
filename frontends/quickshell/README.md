# Manifold shell (Quickshell)

One control surface, a view of the daemon. It is not a toast corner plus a bar
plus a launcher: it is a single pill that changes shape with what Manifold has
to show. Today:

- **ambient**: what Core says is current (the notifications still showing, from
  the `@notifications #toast` session). No keyboard; clicks outside the pill pass
  through; clicking a card acts on it.
- **prompt**: the pill takes the keyboard and is the typed prompt (the default
  session), drawn from the same frames the Rust launcher gets.

It decides nothing about what a card is. Keys are not interpreted here: a press
is sent to Core (`Resolve`), and the Intent Core answers with is applied (§9.5).
All text is drawn as plain text, since card words are data and a notification's
are written by whoever sent it (§10.4).

Run: `quickshell -p frontends/quickshell`. Open the prompt:
`quickshell ipc -p frontends/quickshell call manifold open` (also `close`, `toggle`).

The Rust toast service (`manifold-toasts.service`) uses the same session role, so
run one or the other: a newer session of a role replaces the older.

Not built yet: the Super tap, chaining, glance (compact) card shapes, a
standing "home" set, hardening the unit.
