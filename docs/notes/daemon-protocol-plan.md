# Daemon: the Frontend–Core protocol, and how to get there (2026-12-12)

Step 4 of the sequence in `daemon-considerations.md`. The decision to have a
daemon (required, socket-activated, fail closed) is taken; this is the plan for
the first part, drawn from reading what a Frontend actually uses today. Nothing
here is built.

## What the Wayland Frontend uses of Core

Counted in `crates/frontends/wayland` and `crates/bin/wiring`:

- **Send:** `handle_intent` (5 sites), `set_buffer`, `report_visibility`.
- **Read after each step:** `render` (the `Presentation`), `entry`,
  `committed_tokens`, `cursor`, `resolve_key`.
- **Pull on a timer, which a daemon inverts:** `next_live_rerun` (the loop's
  sleep deadline), `run_due_live_reruns`, `take_event_receiver` and
  `handle_event` (Integrator events: a player sending values, a picture landing).
- **Setup, which the daemon owns instead:** `begin`, `attach`, `add_bang`,
  `add_fallback`, `add_value_provider`, `record_usage_in`, `sole_scope`.

That is small, which is the good news. The bad news is the middle two groups.

## The two things that are not a mechanical refactor

1. **Push, not pull.** Today the loop asks Core when the next live re-run is due
   and sleeps until then. Remote, the daemon runs the re-runs and Integrator
   events and *sends a frame when something changed*; the client sleeps until a
   frame or a key arrives. `next_live_rerun`, `run_due_live_reruns`,
   `take_event_receiver` and `handle_event` leave the client entirely.
2. **No local Core state.** The key-repeat logic reads `core.entry().buffer()`,
   `committed_tokens()` and `cursor()` between frames
   (`stops_at_commitment`, `handle_click`). Remote, those come from the last frame
   received, so the frame must carry them (most already are in `EntryView`).
   `resolve_key` (the binding table, §9.5) is the same: either the key goes to the
   daemon as a key, or the client holds a copy of the table. Sending the key is
   simpler and keeps §9.5 in one place; it costs a round trip per key, which
   `daemon-measurement.md` puts at about 0.5 ms (an estimate, to be measured).

## Proposed shape

- **Messages in:** `Intent` (it already exists and is neutral), `Key`,
  `VisibilityReport`, `Hello { version, role }`.
- **Messages out:** `Frame` (the `Presentation`, owned, plus `exited`), pushed
  whenever it changes, and `Refused { reason }`.
- **Wire format:** serde with JSON lines first. `serde_json` is already a
  dependency of four Integrators, so no new crate; a frame is tens of kB, which
  parses in well under a millisecond. Replace it only if `scripts/budget` says
  to, not before. This needs `Serialize`/`Deserialize` on the `vocab` types a
  Presentation holds (about 40 of the 78) and on Core's `Presented*` types.
- **A `Session` trait** in Core with the client-facing methods, implemented by
  `Core` (in process, as today and for every test) and by a `RemoteSession`.
  The Wayland loop becomes generic over it, so the existing ~930 tests keep
  running against the same code.

## Security, by construction, not by option

From `daemon-considerations.md`, applied to this protocol:

- the socket is in `$XDG_RUNTIME_DIR/manifold/`, directory 0700, socket 0600;
- every connection is checked with `SO_PEERCRED` and refused unless it is the
  same uid, with no setting to relax it;
- a version handshake first; a mismatch is a refusal that says so, never a
  guess;
- the client **fails closed**: no daemon means no launcher and a message, never
  a silent in-process fallback (that was decided, and is what makes the daemon
  something to rely on instead of an optimisation);
- frames carry presentation data only. Secrets are not in a `Presentation`
  (§5.x), and that is checked by a test that fails the build if a frame type
  gains a field of a secret type.

## Order of work

1. `Session` trait, `Core` implements it, the Wayland loop generic over it. No
   behaviour change; the full suite is the check. Safe to ship.
2. `Serialize`/`Deserialize` on the presentation types and round-trip tests over
   real `Presentation`s from the existing Core tests.
3. The server (a Core on a thread, a socket, `SO_PEERCRED`, handshake, push) and
   `RemoteSession`, tested in one process over a real socket.
4. **The switch**: the installed launcher connects to the daemon. This is the
   change that reverses §15's daemon-free rule, with `daemon-measurement.md` as
   the evidence in the same commit, per CLAUDE.md.
5. `scripts/budget` covering the cold daemon start and the warm path.

Steps 1 to 3 change nothing a user can see and can be built and reviewed on
their own. Step 4 changes what the key binding runs and needs a unit file
outside this repository (`~/.config/systemd/user/`), so it needs a go-ahead.

## What was decided without asking, and can be reversed

- JSON lines before a binary format (measure first).
- Sending keys, not copying the binding table to the client.
- A trait in Core, rather than a second copy of the loop for remote.
