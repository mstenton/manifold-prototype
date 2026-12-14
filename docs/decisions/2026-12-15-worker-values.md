# Coalesce replaceable values within the existing lease

15 December 2026 · §6.2 and §15 · Extends [worker hosting](2026-12-12-integrators-out-of-process.md).
No role or confinement boundary is reversed. This replaces the implementation's
invalidation-only relay.

An Integrator may replace pending display values for the same lease and field.
The producer sends one notification on the ordinary IntegratorEvent channel
until the receiver drains its pending values. Core applies those through its
ordinary lease check. Commands, outcomes and invalidations keep their existing
semantics. A new worker advertises generation support in its hello. Without
that capability the old grant protocol remains in use.

The worker gets one proxy lease per subscription. A fresh generation identifies
each grant and distinguishes late values from a previous grant with the same
name. On the worker side a synthetic section key carries the generation.
The host only delivers fields to actual leases held by that Core. It replays
the latest state to a late subscriber, forgets released fields, and marks
known fields unavailable after disconnect. Recovery grants subscriptions
again. No invocation is replayed.

A plain FIFO would retain every obsolete update for a stalled receiver. In
[the pressure test](../../crates/integrators/sandbox/tests/confined.rs) a
producer publishes 50,000 replacements while controls run. The stalled holder
receives one notification containing the final value. The same tests cover
cancellation, typed errors, restart and interrupted invocation. The worker
must use PendingValues for high-rate sources. An ordinary unbounded sender
cannot constrain a producer that queues individual events upstream.

For this proof the receiver admits 32 fields per active subscription, with
128-byte keys and 4096-byte display values. Excess fields and oversized
updates are discarded. Revisit those limits if an actual bound slot requires
more. Revisit transport if measurements show a high-rate stream can starve
controls. This decision does not authorize meter data or raw samples.
