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

In Hyprland, a lone Super tap can toggle the bar. The compositor confirms the
tap on release and sends it to the shell as a separate shortcut. Hyprland
0.57.2's modifier-only release bind also matches `Super+Shift` when Super is
released first, so cancel the candidate on any later key-down:

```lua
local superTap = false
local barTap = hl.dsp.global("manifold:bar-tap")
hl.on("input.keyboard.key", function(_, _, state)
    if state == 1 then superTap = false end
end)
hl.bind("Super_L", function() superTap = true end, { non_consuming = true })
hl.bind("Super_L", function()
    if not superTap then return end
    superTap = false
    hl.dispatch(barTap)
end, { non_consuming = true, release = true })
```

If you use held cycling, keep this separate bind. Its release only finishes an
active cycle.

```lua
hl.bind("Super_L", hl.dsp.global("manifold:super"), { non_consuming = true })
```

For a dedicated bar shortcut instead, use
`hl.bind("SUPER + grave", hl.dsp.global("manifold:bar"))` in place of the tap
setup.

To dismiss the bar or prompt on an outside click, add these non-consuming
bindings. The original click goes to the app under the pointer.

```lua
for button = 272, 279 do
    hl.bind("mouse:" .. button, hl.dsp.global("manifold:pointer-press"),
        { non_consuming = true, ignore_mods = true, transparent = true, submap_universal = true })
end
```

`quiet` is do not disturb: only critical notifications appear unasked, a
crossed bell sits beside the clock, and the bar still lists everything that is
waiting. It lasts until the shell is restarted.

A preset is a way in with a name: the bar's chords (summon the bar, then `p`) and a
compositor binding both choose from the same list. The daemon has `search`,
`clipboard`, `emoji`, `pass`, `browser`, `music`, `players` (every MPRIS player),
`outputs` (opens `@system #audio`), `games`, `windows` and `here` (about the
window in front). `players`, `outputs` and `here` have no default keys.
Config can add presets or replace a built-in by name:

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

`@system` shows one **Audio** row with the default output and output count.
Open it to browse the outputs, or type a device name in System to find it
directly. `@system #audio` goes straight to the list, as do older launch
commands that name the `outputs` Provider.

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
