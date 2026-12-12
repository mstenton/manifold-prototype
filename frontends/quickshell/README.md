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

Install and start: `./scripts/install-daemon` (copies the shell to
`~/.local/share/manifold/shell` and starts it hardened). The compositor reaches it
with `quickshell ipc -p ~/.local/share/manifold/shell call manifold <function>`:
`bar` (the Super tap, toggles), `open <providers> <start>` (empty is the default
session), `close`, `toggle`. See `docs/decisions/2026-12-12-shell-is-the-frontend.md`.
