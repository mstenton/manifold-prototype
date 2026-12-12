# An Integrator may run in a confined worker process

Date: 2026-12-12 · Sections: §4.2, §5.1, §15 · Reverses: none (adds a way to host an Integrator; in-process remains for the rest)

## Rule

An Integrator can be hosted by `Remote`: the daemon starts a worker binary
beside itself, and each `source` call, subscription lease and event crosses a
pipe as JSON. The worker applies its manifest before it answers anything:
`no_new_privs`, not dumpable, and a Landlock ruleset (readable and writable
directories, TCP ports it may connect to). It fails unless the kernel enforces
the whole manifest, and a worker that does not confine says nothing, so it never
starts. There is no unconfined mode, and no in-process fallback for an Integrator
that has a worker: if the worker will not start the Integrator is `Absent`
(serves its kinds, answers `Failed`).

What crosses is a type with a `Codec` in a protocols crate. The erased `dyn Any`
payloads cannot leave the process, and are not changed: a kind crosses only if
its request and answer are `serde` types.

## Reason

Integrators are the role that spawns programs and reaches the network (§5.1), so
they are the role worth confining. The YouTube Integrator goes first: it runs
`yt-dlp` and `curl` on text the user typed and parses what a website sends back.
Its manifest allows reading the system, writing only its picture directory, and
connecting to ports 80 and 443.

## Evidence

`crates/integrators/sandbox/tests/confined.rs` runs a real worker and has it try,
after confinement, to read a file outside its manifest, write outside it, write
inside it, and connect to a port something is listening on: only the write inside
succeeds. Disabling `confine` makes that test fail. A real YouTube search through
the worker returned results under the ruleset, and the installed worker has
`NoNewPrivs: 1`. Constructing the global Core costs about 0.7 ms more with the
worker started.

## What this does not do

- Landlock restricts ports, not hosts, and does not cover UDP, so DNS is open and
  any host on 80/443 is reachable. Hosts need the daemon-owned HTTP service.
- No seccomp filter yet. `no_new_privs` and the filesystem ruleset are the limits.
- Needs Landlock ABI 4 (kernel 6.7). On an older kernel `yt` is unavailable, by
  design.
- One worker for each Core, started with it; a worker that dies stays dead until
  the daemon restarts. Only `source` and subscriptions cross; `invoke` and
  `probe` do not, yet.
- The other seventeen Integrators still run in the daemon's process.
