# Manifold shell (Quickshell)

One control surface, a view of the daemon. It is not a toast corner plus a bar
plus a launcher: it is a single pill that changes shape with what Manifold has
to show. Today:

- **ambient**: what Core says is current (the notifications still showing, from
  the `@notifications #toast` session). No keyboard; clicks outside the pill pass
  through; clicking a card acts on it.
- **bar**: the clock, then what is pinned and what is waiting, a few lines of
  each. The arrows move through them, Down past the last opens the whole list,
  Enter or Tab commits a line into the prompt, and a preset's key opens it.
- **prompt**: the pill takes the keyboard and is the typed prompt (the default
  session), drawn from the same frames the Rust launcher gets.

It decides nothing about what a card is. Keys are not interpreted here: a press
is sent to Core (`Resolve`), and the Intent Core answers with is applied (§9.5).
All text is drawn as plain text, since card words are data and a notification's
are written by whoever sent it (§10.4).

Install and start: `./scripts/install-daemon` (copies the shell to
`~/.local/share/manifold/shell` and starts it hardened). The compositor reaches it
with `quickshell ipc -p ~/.local/share/manifold/shell call manifold <function>`:
`bar` (toggles), `open <providers> <start>` (empty is the default
session), `preset <name>`, `quiet on|off|toggle`, `close`, `toggle`.

In Hyprland, give the bar its own shortcut. For example, in `hyprland.lua`:

```lua
hl.bind("SUPER + grave", hl.dsp.global("manifold:bar"))
```

Remove the old bare-Super `pressed` and `released` IPC binds. If you use held
cycling, keep the non-consuming modifier bind below: its release only finishes
an active cycle. Otherwise remove it too.

```lua
hl.bind("Super_L", hl.dsp.global("manifold:super"), { non_consuming = true })
```

`quiet` is do not disturb: only critical notifications appear unasked, a
crossed bell sits beside the clock, and the bar still lists everything that is
waiting. It lasts until the shell is restarted.

A preset is a way in with a name: the bar's chords (summon the bar, then `p`) and a
compositor binding both choose from the same list. The daemon has `search`,
`clipboard`, `emoji`, `pass`, `browser`, `music`, `players` (every MPRIS player, `o` from the bar), `outputs` (where sound goes, `v`), `games`, `windows` and `here` (about the window in front,
with no key: bind `preset here` in the compositor); the
config adds to them, and a preset with one of those names replaces it:

```toml
[[preset]]
name = "folders"
key = "d"             # optional: the chord from the bar
providers = "files"   # empty or absent is the default session
start = "#dir"        # committed as it opens
step = false          # true begins one result down, as a switcher does
attach = false        # true is about the window in front (§8.3)
bar = false           # true puts its first three lines in the bar
```

The Ctrl keys the hints show can be moved, or taken away:

```toml
[keys]
play = "ctrl+y"   # the action's name in its Adapter; "" for no key
next = ""
```

`ctrl+a`, `ctrl+space` and the navigation keys mean the same everywhere and are
not given to anything (§1.1).

 See `docs/decisions/2026-12-12-shell-is-the-frontend.md`.

`MANIFOLD_REDUCED_MOTION=1` in the environment `manifold-shell` is started from
turns movement and pulsing off.
