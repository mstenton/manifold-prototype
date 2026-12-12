# A subscription name is a family and members

- **Date:** 2026-12-12 (first appeared in the foundation; the log was started 2026-12-12)
- **Status:** in force
- **Governs:** §6, [06-context.md](../foundation/06-context.md)

## The rule

**Decision — a subscription name is a family and members, and who serves it is asked when a lease is granted (reverses "Core validates names against what Integrators listed when it loaded").** A name is a *family* (`system.temp`) and, for a family with one live value for each thing the machine has, the *members* that say which (`hwmon3/temp1`); a fixed name is a family with none. The grammar is one type in the vocabulary (§2), and a domain that shares a family between its Provider and its Integrator writes it once in a protocol crate, which depends on no other role. Core asks each Integrator whether it serves a name as the lease changes, so a device plugged in while the program runs is served as soon as it is there. A name no Integrator serves is a card with nothing to bind, and it shows what it declared; it is not a reason to stop.

## Why, evidence, and when to revisit

Evidence: the system Provider looks at the machine again after a while and lists a card for a new device, bound to a name its Integrator had not listed at the start, which Core refused by panicking; `crates/core/tests/hotplug_leases.rs`.
