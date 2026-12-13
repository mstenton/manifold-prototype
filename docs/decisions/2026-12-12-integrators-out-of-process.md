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

## Later the same day: the rest of the gaps

- **Hosts, and DNS.** A worker has no network of its own. Its Landlock ruleset
  allows connecting to one port, its proxy's, and a seccomp filter refuses UDP
  and raw sockets, so it cannot resolve a name or reach a host. The daemon runs
  one proxy for each worker (`proxy.rs`): `CONNECT host:port` only, against an
  exact host-and-port list fixed in that Integrator's crate (no wildcards), and
  it connects only to public addresses, so a listed name that resolves to this
  machine or its network (a rebinding) gets nowhere. TLS stays between the
  worker's program and the site. YouTube may reach `www.youtube.com` and ten
  `*.ytimg.com` image hosts; DuckDuckGo `duckduckgo.com`.
- **seccomp.** A deny list, not an allow list, on purpose: `curl` and `yt-dlp`
  (Python) change their calls with every version, and an allow list would break or
  be loosened until it stopped meaning anything. It refuses what turns a
  compromised worker into more: ptrace and cross-process memory, mount and
  namespaces, kernel modules, `bpf`, `perf_event_open`, keyrings, `io_uring`,
  the clock, reboot. Filesystem and network limits remain the ruleset's.
- **Environment.** A worker starts with a cleared environment: `PATH`, the
  language, the runtime directory and its proxy. Not the session's.
- **A dead worker** is restarted (1 s doubling to 60 s), told the leases that are
  held, and the holders are told to look again; callers waiting on it are failed
  at once, not at their timeout.
- **`invoke` and `probe` cross** (`Codec::invoke`, `Codec::probe`). A worker's
  secret prompts are interned at most 64 times so it cannot make the host leak.
- **DuckDuckGo** goes the same way as YouTube.

Evidence: the proxy refuses an unlisted host, a listed host on another port, a
listed name that resolves to loopback, a non-CONNECT request and an over-long
head, and joins a listed destination both ways (tests in `proxy.rs`); a real
worker cannot make a UDP socket or call `unshare` after confinement, and turning
the filter off fails that test; the real YouTube and DuckDuckGo workers return
results through their proxies, and `yt-dlp` runs to completion confined (the
`--ignored` tests in the worker crates).

## What this still does not do

- The proxy runs in the daemon, unconfined. It is small and holds no secrets, but
  a flaw in it is a flaw in the daemon.
- A worker's own address space is as strong as its code: the filter is a deny list.
- Needs Landlock ABI 9 (Unix socket and scope rights; the kernel here reports 11).
  On an older kernel the workers do not start and the Integrators they host are
  unavailable, by design. Below ABI 9 a confined worker could still connect to the
  session bus, which can start programs.
- One worker for each Core, started with it. *Since changed: each worker is one
  per daemon, shared by its Cores (`SharedWorker`).*
- Hyprland is the third worker (given the session environment, because which
  compositor it talks to is the session's to say). The other fifteen Integrators
  run in the daemon's process; `docs/notes/integrator-classification.md` says,
  for each, whether it can be confined and why not where it cannot.
