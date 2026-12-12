# Residency did not reopen two conditions

- **Date:** 2026-12-12
- **Status:** in force
- **Governs:** §6.2 (thread-safety), §14 (identity)

## What the foundation said

§6.2: "the thread-safety requirement is one event type wide ... *Revisit if* the process becomes resident." §14: names are fixed at config load, which "is correct precisely because the process exits ... one of two decisions that would have to be reopened if that ever changed."

## What was checked when the daemon was built

- **Concurrency.** Core is owned by one thread in the daemon. Reader threads only turn bytes into requests and send them over a channel; Integrator events are forwarded over another. The requirement is still one event type wide, plus the request type. Nothing else is shared.
- **Identity.** Names are still fixed when a Core is built, and a Core is dropped and rebuilt when the config file changes, so no name outlives the config that fixed it. Dynamically registered names (hot-plugged sensors, §6.2) are bounded by the machine. No measured need for interning appeared.

Both held. Recorded because the conditions were written down as tripwires and they did fire.

## Revisit if

A resident Core grows without bound over days (measure `VmRSS` of the daemon), or a session needs two Cores at once.
