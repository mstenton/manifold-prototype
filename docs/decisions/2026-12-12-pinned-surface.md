# A surface that stays up is the same Frontend with a different composition

Date: 2026-12-12 · Sections: §9.1, §10, §15 · Reverses: none · **Superseded** by `2026-12-12-shell-is-the-frontend.md`: the Rust toast surface is gone; the Roles remain (the shell's ambient session is the `Toasts` role).

## Rule

The Wayland Frontend has two surfaces. `Launcher` takes the keyboard and has an
Entry. `Toasts` is a corner of cards: no Entry, no hints, no keyboard, an empty
input region (clicks pass through), no backdrop, and no window at all when there
are no cards. It is the same layout and painting, selected by `Composition`; it
is not a second renderer and not a bar.

A session has a `Role` (`Launcher` or `Toasts`). A Core is keyed by Providers and
role. A newer session replaces an older one of its own role only.

## Reason

The user does not want a bar outside the existing Frontend. Notifications need
somewhere to show that is not the launcher, which is closed most of the time.
Sharing a Core between a surface that is typed into and one that is not would
share an Entry and a Cursor, so each role gets its own.

## Consequences

- The toast session is `@notifications #toast` (§4.2 addressing): what is sticky
  or not yet expired. Visibility is reported as usual, so the leases are held and
  the daemon pushes a frame when a toast arrives or expires.
- `manifold-toasts.service` runs `MANIFOLD_SURFACE=toasts manifold-wayland`. It
  restarts when the daemon goes away.
- The environment programs run in is still one process-wide cell, set only by a
  launcher Hello. If two launchers ever run at once it must become per session.
- Toasts are display only: no key reaches them, so acting on a notification is done
  from the launcher (`@notifications`). A click-to-act is not built.
