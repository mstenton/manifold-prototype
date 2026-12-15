# Opt-in topology changes in a disposable server

15 December 2026 · §4.1, §5.13, §8.1, §15

The user approved graph management in isolated fixtures. This narrows the
earlier [audio scope restriction](2026-12-15-audio-scope.md) only for an
explicit private trial. Desktop graph creation, installation and routing
policy remain outside the grant. No launcher command or daemon worker gains
a topology capability.

[Read-only traversal](../../crates/integrators/pipewire/src/graph.rs)
and [the signal-path checks](../../reports/audio-phase-7.md) showed that
channel links can repeat, return to their source or share a destination.
An isolated trial must preview direction, port identity, occupancy and
feedback before creating anything. Limit node and link lifetimes to owned
proxies. Refuse existing names, ambiguous channels and stale previews.
Dropping the owner must leave external objects alone. No default changes
or user-owned configuration edits. Require a separate decision before
exposing these operations beyond the disposable fixture.
