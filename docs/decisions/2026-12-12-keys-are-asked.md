# A key is resolved by asking Core, not by a table the Frontend holds

- **Date:** 2026-12-12
- **Status:** in force
- **Governs:** §9.5, §15

## The rule

A Frontend asks the Core what a key means now (`Request::Resolve`). It does not keep a copy of the binding table.

## Why

The plan assumed a static table that a client could hold. Reading `Bindings` showed that suggested bindings are assigned per Layer (§9.5), so the same key means different things on different screens. A copy would be stale on the first Layer change. A round trip costs about 0.1 ms on the local socket.

## Revisit if

The binding table becomes part of every frame (it is small), which would remove the round trip.
