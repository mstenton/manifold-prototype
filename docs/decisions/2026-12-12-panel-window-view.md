# A panel may name a window to show

Date: 2026-12-12 · Sections: §9.4, §10.4, §10.5 · Reverses: none

## Rule

`PanelVisual` has an optional `window`: the window system's own name for a
window of the user's session that the panel's subject *is*. A Provider declares
it through `Presents::window_view` (the Applications Provider does for a window
Item); Core carries it into the panel and never interprets it. A Frontend that
can show a window shows it, live, while that panel is up; one that cannot shows
the glyph and heading, which say the same thing in words (§10.4).

It is a name and never pixels: no Provider, Integrator or Core code handles a
screenshot, and nothing is written to disk.

## Reason

An Alt-Tab list of titles is hard to use when two windows share one. Showing the
window is the usual answer, and where the picture comes from is a Frontend
matter, as with any visual (§10.5). The shell does it with the compositor's
screen-capture protocol: one window, only while its panel is open, in memory.

## Consequences

- The shell finds the window by address through Quickshell's Hyprland module.
  That gives the shell the compositor's IPC socket as well as capture; it is
  confined otherwise (no network, no new privileges, read-only home).
- A window's panel takes the "prominent" visual shape from the moment it opens,
  so it does not change size when the picture arrives (§10.5).
