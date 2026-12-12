# Manifold is the notification server

- **Date:** 2026-12-12
- **Status:** in force
- **Governs:** §4.2, §8.5, §15

## The rule

The daemon owns `org.freedesktop.Notifications`. A process-wide service in the Integrator (`manifold-integrator-notifications`) takes the name, keeps the history, and is shared by every Core; each Core's Integrator is a handle with its own event channel and leases. The Provider (`notifications`) is addressed only (§8.5): a notification is what someone else chose to tell the user, and a passing search must not show a one-time code.

The name is queued for, not taken. Another server that owns it (dunst) keeps it until it exits, and nothing here stops or replaces it.

## Why the history is sealed

Notification text is class B in `docs/notes/daemon-considerations.md`: held only in a bounded, session-bound, encrypted form, or not at all. The history is the last 50 and nothing older than 7 days, fixed and not a setting. It is sealed on disk with XChaCha20-Poly1305 under a key held only in the kernel's per-user keyring, so a copy of the disk is unreadable, and after the last login ends the old history is unreadable even to this user: it is dropped and a new one begins. A history that cannot be sealed stays in memory and is never written in the clear.

Text from a sender is made safe before it is kept: markup tags removed, control characters removed (§10.4), sizes capped. A sender's action keys are only ever sent back to that sender.

## Not built

Persistent history across logins (it would need a key that survives them, which is the thing this refuses). Do-not-disturb. Images and icons. Toasts: see [pinned-surface](2026-12-12-pinned-surface.md).

## Revisit if

The keyring is not available (a session without a user keyring): the daemon then serves everything else and says why, and history is not kept at all.
