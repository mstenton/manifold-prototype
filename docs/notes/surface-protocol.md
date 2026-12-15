# Persistent surface protocol proposal · Phase 4A

15 December 2026 · §4.1, §5.13, §6.2, §9, §11, §13.3, §14, §15

## Approved for implementation

Add a negotiated surface session on the existing authenticated Unix socket.
Give each connection its own bounded set of bindings. Core resolves the
subject again before it invokes an action. StreamController keeps presentation,
gestures and opaque selectors in action settings. The launcher protocol and
ownership of the user's audio policy remain unchanged.

## Why a separate session mode

The [private coexistence experiment](../../reports/audio-phase-0.md)
preserved the standing view through launcher churn. Two standing sessions
still replace each other. A launcher cursor, the process environment and a
provider list are unsuitable identifiers for independently changing buttons.
A hardware key should keep its own application selection even if another
key changes page or another user interface asks for the same provider.

## Transport and authority

Use the existing private socket directory, socket mode and same-UID peer
credential checks on both ends. The initial SurfaceHello carries supported
versions and presentation capabilities. Welcome selects exactly one common
version and the feature intersection or returns UnsupportedVersion and
closes. Existing Hello remains version 1. Neither side sends an environment,
program, shell argument, scope expression, file path, bus name or backend
handle in surface operations. Untyped requests and unknown operations fail
closed. Surface clients cannot call Integrators. The daemon routes each
operation through Core's provider, action, premise and permission checks.

The server allocates a connection identity and a fresh session epoch.
The daemon isolates that session from launcher and standing ownership,
without changing the process environment. Subscription demand may be shared
by the existing relay. Cursors, pending confirmations, control state and
credits belong to one connection. They are discarded on disconnect.

Use newline-delimited UTF-8 JSON, at most 64 KiB per message including
newline. Enforce limits during reads and before writes. Reject overlong,
malformed or duplicate request IDs. Bound each connection to 64 active
bindings, 16 outstanding requests and a 32-message response queue. At most
eight simultaneous surface connections. A stalled writer loses its own
connection. Never block the Core loop to wait for a reader. Keep one newest
invalidation per binding, separate from reliable command acknowledgements.

## Version 1 operations

Every request has a monotonically increasing request number. Responses echo
it. Post-handshake operations include the epoch. The binding ID belongs only
to its connection. A successful replacement increments its revision and
releases the previous demand. Every event names the revision it describes.

| Operation | Input | Result |
|---|---|---|
| Discover | optional capability, opaque continuation | Up to 32 text-safe Cards, short-lived candidate handles and persistence eligibility |
| Bind | local binding ID and candidate or saved selector | Versioned opaque selector, revision, resolution status and initial Card |
| Watch | binding, revision, requested visible fields | Current snapshot and leases for those fields |
| Read | binding and revision | Latest snapshot plus actions, controls and argument schemas |
| Invoke | binding, revision, advertised identity, typed argument | Outcome or scoped confirmation challenge |
| Confirm | one-use challenge and decision | Freshly validated outcome or cancellation |
| Release | binding and revision | Idempotent release of matching demand and pending work |
| Close | current epoch | Release every binding and end session |

Core issues selectors only for registered subjects with persistent identity.
A selector carries domain, schema version and a bounded opaque payload.
Validate it as untrusted input on every restore. It conveys no authority.
Transient candidates expire after 30 seconds and never become saved
selectors. Missing and ambiguous selectors stay unresolved with reasons.
A newer revision invalidates stale commands, confirmations and events.
A changed target requires another Read before control. Confirmations expire
after 15 seconds and are bound to subject, arguments, action and revision.
A disconnected or timed-out invocation has an unknown outcome. Reconnect
restores visible selectors and obtains fresh snapshots. Never resend an
invocation. Page disappearance releases watches even with duplicate keys.

Each action or control description contains an opaque identity, label, glyph,
availability reason and exactly one argument schema. Initial schemas are
none, bounded text, fixed-point numeric value or delta with unit and limits,
boolean and candidate selection. Credentials and secrets are unsupported.
Every invocation rechecks the current offer, exact resolved subject,
argument bounds, applicable confirmation and all premises. Report missing,
ambiguous, stale, unsupported, denied, offline, busy, timed out and unknown
outcome separately. No automatic target substitution.

A Card always supplies text. Optional features include progress, status,
small raster image handles and transient feedback. Images require a
separately negotiated bounded read by session handle. No path or URL is
exposed. Fall back to text on failure. Measurements require the optional meter extension below.
Display names, icon overrides, colours, dial steps and gesture maps remain
frontend settings. A dial maps signed ticks to a declared typed delta.
Cycling changes a local binding selection only.

## Acceptance before shipping

Exercise two simultaneous surface clients, launcher replacement, copied and
overlapping page registrations, missing and ambiguous selectors, obsolete
revisions, invalid arguments, stale confirmation, owner loss, reconnect
without replay, slow writers and release of the final lease. Assert that no
environment changes reach another session and no unauthorized provider
can be requested. Exercise an audio endpoint and a non-audio fixture through
the same protocol. Workspace, application, notification and pinned subjects
must participate through registered persistence and capability declarations.
Nothing in the transport interprets an audio backend identifier.

## Optional meter extension

Negotiate `meter` in SurfaceHello. Watch adds `meter` for an output or
`mic-meter` for an explicitly selected input. The two fields are mutually
exclusive. A snapshot supplies `level` in thousandths of full volume when
available. Unsolicited `meters` rows contain binding number, revision and
either null for stale signal or an array of RMS, peak and clipping flag.
The first two values map −60 to 0 dB onto 0 to 1000. A connection receives
at most 25 frame updates per second. Identical windows may be omitted.
Clients discard stale revisions and clear readings on disconnect.

## System measurements · 16 December 2026

The Manifold plugin requests `measure` at hello. A negotiated Discover on
`metrics` offers an opaque selector alongside each candidate, category and
optional device labels. Browsing is read-only. Bind still validates the
selector and rejects ambiguity. Labels are for display only.

Watch with fields `["card", "measure"]` grants a visible measurement lease.
Only a host domain declaring measurements permits this field. Repeated
bindings read the same latest value. Release and owner loss drop watches.
The usual pending change set coalesces invalidations by binding and revision.
The client reads the current snapshot and keeps bounded local history.

Snapshot `measure.status` is `warming`, `unavailable` or `ok`. Only the last
carries an integer value, unit and millisecond Unix timestamp, with optional
maximum and process label. Bytes plus a maximum describe an amount and
capacity. Ratios use permille. Missing measurements produce gaps. A device
source that no longer matches the selector cannot supply a value.
