# The shell replaces the Rust Wayland frontend

Date: 2026-12-12 · Sections: §9.1, §10, §15 · Reverses: `2026-12-12-pinned-surface.md` (the Rust toast surface)

## Rule

The frontend for everything the daemon serves is Manifold's shell
(`frontends/quickshell`): one resident Quickshell surface, a view of two daemon
sessions. It is a single pill with three states, distinguished only by who has the
keyboard: **ambient** (nothing until a notification, which shows for its timeout; no keyboard), **bar** (after a tap
of Super: waits for a chord, and the arrows move through what is current) and
**prompt** (the typed prompt of a session). It decides nothing about a card; a key
press is a `Resolve` to Core (§9.5); all text is plain (§10.4).

The Rust Wayland frontend's toast surface is removed. `manifold-wayland` remains
for one thing the shell cannot do, content piped to it (§7.2), which belongs to the
invoking process and so cannot be served by a resident surface.

## Reason

The user's vision is one control surface that adapts (a pill that is a glance, a
notification list and a prompt), not a corner of toasts plus a launcher. That is
what a resident surface is for, and Quickshell gives layer-shell, animation and
hot reload without a second renderer to hand-build. Keys, searching and
presentation stay Core's, so nothing about the model changed: the shell is another
client of the session protocol.

## Consequences

- Hyprland binds reach the shell with `quickshell ipc call manifold open <providers>
  <start>`; a tap of Super is a release bind that calls `bar`. The old
  `SUPER + key` binds are kept and are the same modes the chords name.
- The shell is started once per session from the compositor's autostart
  (`scripts/manifold-shell`), as a hardened transient user unit: no network, no new
  privileges, no capabilities, read-only system and home. It runs in the
  compositor's environment, which is what programs the prompt starts run in (§15).
- A session that names no Providers is the default session, which the daemon now
  names (the shell cannot know what the config disables).
- Not built: config-declared standing queries ("home") and a compact glance card
  shape; the bar is the time, the volume and the newest notification (with a count).
- Not verified here: the Super release bind on real key input. Whether a lone-Super
  release also fires after a Super+key combo has to be checked on the keyboard.
