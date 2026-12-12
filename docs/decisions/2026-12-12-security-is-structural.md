# Security is structural, never an option

- **Date:** 2026-12-12
- **Status:** in force
- **Governs:** §15 and every future mechanism

## The rule

No setting may trade security for convenience. An option to be less secure is a failure disguised as flexibility: a guarantee a user can switch off is not a guarantee. Security is built in from the start, or the feature is not built.

## What it means in what exists

The socket directory is the user's own and 0700, checked and not assumed; the socket is 0600; every connection is checked against the user with `SO_PEERCRED`, by the daemon and by the client of the daemon; a version mismatch is a refusal; a message has a size limit; a client that stops reading is dropped; the daemon is not dumpable; secrets are masked by Core before any frame is built, and a test reads the daemon's raw bytes for one (`crates/session/tests/secrets.rs`); a reset returns a Core to its start for the next person (`Core::reset_session`). Config commands are argv, never a string a shell parses, and a config file writable by others is not read.

Withdrawn from the first draft because each was an opt-in or a weaker mode: sensitive domains resident only on opt-in, optional modules off until enabled, an incognito session, opt-in recording, an in-process fallback with weaker isolation.

## Revisit if

Never as a setting. A different structure that is stronger is welcome; a switch is not.
