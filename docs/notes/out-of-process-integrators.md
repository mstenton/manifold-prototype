# Out-of-process Integrators: what stands in the way (2026-12-12)

Step 5 of `daemon-considerations.md`. Not started, on a finding, not a delay.

## Finding

Every request and response that crosses the Integrator boundary is erased:
`InvocationRequest`, `SourceRequest`, `PremiseRequest` and `SourceResponse` carry
`Box<dyn Any + Send + Sync>`. The vocab docs say so themselves: "a dynamically
loaded plugin boundary is a separate, unspecified design question". There are 74
`downcast` sites in the Integrator crates. A sandboxed child process cannot
receive a `dyn Any`; the payloads need a wire form.

So the first piece of work is not a sandbox. It is making payloads serialisable
and named: each `RequestKind` owns a typed, `serde` payload in a protocols crate
(the same pattern `notification.rs` already follows), and Core's erased box
becomes an enum or a registry keyed by kind. That is a boundary change (§4.2,
§5), so it needs a decision file and the evidence in the same commit.

## What is ready

- Landlock is enabled in this kernel (`/sys/kernel/security/lsm`).
- The daemon already refuses to be dumped, checks peers, and fails closed.
- Integrators already spawn through one function
  (`manifold_integrator::environment::command`), which is where a sandbox
  profile would be applied for programs they start.

## What is not there

- No `landlock` or `seccomp` crate is vendored or in `Cargo.lock`; choosing one
  is part of the decision (the `landlock` crate is the maintained one for the
  former).
- Per-Integrator manifests: filesystem roots, programs, hosts. The table that
  classifies each Integrator by what it touches (step 2 of the order) has not
  been written, and the manifest format should come from it.
- The daemon-owned HTTP service, so that network Integrators hold no sockets.

## Suggested order

1. The classification table: every Integrator, what it touches.
2. A typed wire payload for one kind end to end (the notification kinds already
   have one), with Core routing it as it routes an erased one.
3. A child process per Integrator speaking that over a socketpair, started
   under Landlock plus no_new_privs, with the manifest read before the child
   starts; failure to apply it means the Integrator does not start.
4. Convert the rest, riskiest first: those that spawn `curl`, `yt-dlp`, `sh`.

Step 3 should not ship with an unsandboxed path for any Integrator, per
`2026-12-12-security-is-structural.md`.

## Update: first slice built

YouTube went first and its payloads were already typed protocol structs, so the
blocker above did not apply to it: only `serde` derives were needed. See
`docs/decisions/2026-12-12-integrators-out-of-process.md`. The blocker stands for
the other Integrators whose requests are not yet typed protocol values.
