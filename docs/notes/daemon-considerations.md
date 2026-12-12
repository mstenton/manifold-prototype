# Daemon considerations (to come back to)

Not a decision, and nothing here is built. This keeps the reasoning from the
discussion of 2026-12-12 so it is not rebuilt from memory. The measurements are
in `daemon-measurement.md`; this is what to do with them. §15 ("Resident
operation") stands until a commit reverses it with evidence.

## Why this is open at all

Speed alone does not justify it: cold first frame is 11.4 ms globally and under
27 ms for every Provider; a resident process could not do better than about
6 to 8 ms. What does justify looking:

- the files index is the whole resource cost (80 MB and ~0.95 CPU-seconds per
  launch) and the only latency a person feels (26 ms first key, 94 ms burst
  stall);
- connection setup is 22% to 80% of each network request (a thumbnail: 0.22 of
  0.28 s);
- capabilities that cannot exist in a process that exits.

## What a daemon would make possible

Ranked by how much it changes what Manifold is, not by how much it speeds up.

1. **Many Frontends on one live Core.** A bar, widget panel, terminal, launcher
   and shell widget are views of the same items. Presentation is data (§10) and
   Core is already a library, so a Frontend over a socket is cheap. This is what
   makes the launcher one Frontend among several. Live cards (§10.5) already
   describe a monitor as ordinary bound cards.
2. **A persistent world model.** "This person, this repo, this song across
   domains" (the parked Things item) cannot be done per invocation: sightings
   join only what one search returned. Resolving entities over time needs a
   process that lives over time.
3. **Standing queries and jobs.** §11.6 already puts work that outlives an
   invocation in a separate on-demand manager, and says later failure is a
   notification. "When X changes, do Y"; a job as an item with progress, logs and
   a cancel Control. Conflicts with §6.2 (a lease is held by a visible element):
   needs a new, explicit kind of lease and a budget.
4. **Being the desktop's protocols.** A notification is an item with actions and
   a dismiss Control. So are tray entries, global hotkeys, the clipboard
   manager, a polkit prompt. One process could replace several, and each becomes
   searchable and actionable.
5. **Content and context indexes.** File contents, browser history, notes, PDFs;
   the active window and time feeding ranking before anything is opened (§8.3,
   observed continuously).
6. **A machine interface.** Actions are declared with subject kinds, premises and
   arguments, and invocation is validated (§5.13): nearly a tool schema already,
   for scripts, other programs and assistants. Speculative.

Not needing a daemon, so not an argument for one: jobs through `systemd-run`,
and much of what a notification does.

**The prerequisite for 1, 4 and 6 is the Frontend-to-Core protocol**: how
presentation and intents cross a socket. Design that first and the rest stays
open.

## The security rule

**No setting may trade security for convenience.** A guarantee a user can switch
off is not a guarantee, and a "secure by default" option moves the failure to
whoever turns it off. Security is structural, or the feature is not built.

Withdrawn from the first draft of this discussion, because each was an opt-in or
a weaker mode: sensitive domains resident only on opt-in; optional modules off
until enabled; an incognito session; opt-in recording; an in-process fallback
with weaker isolation.

### What the foundation already gives

- **§5.1, all I/O in Integrators.** Providers cannot spawn or open sockets, and
  the dependency graph enforces it. Providers are close to pure functions, so
  they are easy to sandbox; only Integrators need real permissions.
- **§8.5, addressed-only domains.** Checked against the code on 2026-12-12:
  clipboard, pass, web, yt and emoji declare `addressed_only`. Text leaves the
  machine only for a domain that was addressed.
- **The usage-record opt-out** (§10.6): a domain's owner states it, not the user.
- **The secret prompt** (§11.3): a secret is discovered at invocation, masked in
  the entry, and used as an argument; it is not declared up front.

All of it assumes the process exits. A daemon removes that assumption.

### What a daemon changes

The question is what a same-user attacker can do that they cannot do now. Mostly
aggregation, not new access: a live cross-domain index of activity, a typed API
that drives actions, and clipboard or tab history held in memory. The goal is
therefore **not to enlarge the blast radius of a compromised application**. It
is not a promise to defend against full same-user compromise, which Linux
desktops without sandboxing cannot make.

### Guarantees by construction (no knobs)

- **Secrets are unrepresentable as retained state.** The secret type cannot be
  cloned, logged, serialised or sent to a client, and zeroes itself on drop.
- **The data class is a property of the domain**, declared by the Provider's
  author and enforced by the daemon. Three classes:
  - A, secrets: never resident; fetched on demand; never in the usage record or
    any cache.
  - B, sensitive content (clipboard, history, tabs, a content index): held only
    in the bounded, encrypted, session-bound form described below, or not at
    all.
  - C, names and metadata (apps, files, emoji): resident and persisted freely.
- **The permission manifest is mandatory.** A Provider or Integrator without one
  does not load. There is no unsandboxed mode.
- **Integrators run out of process under Landlock and seccomp**, starting with
  those that spawn programs (`curl`, `yt-dlp`, `xdg-open`, `sh`) or reach the
  network.
- **Network goes through one daemon-owned HTTP service with a host allowlist
  fixed in each Integrator's manifest.** Network Integrators then hold no
  sockets. It is also the connection pool that removes the setup cost, so the
  security design and the speed win are the same piece of work.
- **Text leaves the machine only to a domain the user addressed.** Enforced, not
  habitual; this rules out prefetching partial typing.
- **Anything on disk is encrypted for everyone**, with a key bound to the session
  and a retention period fixed in the design; otherwise it is not stored.
- **Authenticated clients with roles.** Socket in `$XDG_RUNTIME_DIR`, mode 0600,
  `SO_PEERCRED`. A Frontend renders and sends intents; an observer only reads; a
  CLI client has its own role. Classes A and B never reach an observer.
- **Process hardening**: `PR_SET_DUMPABLE=0`, no core dumps, zeroed buffers,
  `mlock` for secrets, no logging of buffers.
- **Fail closed.** If the sandbox or the daemon cannot start, nothing runs.
- **A version handshake on connect.** A stale daemon is an unpatched daemon, and
  every `cargo install` would leave one behind a key binding.

Features that do not exist until a secure form does: a plaintext persistent
clipboard history; an activity timeline that records without limit. Each is built
in its encrypted, bounded form for everyone, or it waits.

### Where pressure will come from

User-defined actions that run commands (§14) need the user's full authority, so
the rule has to be structural there too: arguments are separate argv entries and
never a string a shell parses, and one domain's data can never become another's
command.

## Decisions taken (2026-12-12)

- **The cold path: (b), the daemon is required.** It starts on first use by
  socket activation and the client fails closed if it cannot reach it. One code
  path, one security surface. This reverses §15's "daemon-free is a constraint";
  that edit lands with its evidence (`daemon-measurement.md`) in the commit that
  introduces the daemon, not before. The measured cold start stays the number to
  beat, and `scripts/budget` measures it.
- **Audience: a framework others will build Providers for**, as well as the
  author's own system. This raises the stable Provider interface and an
  out-of-process extension protocol, and it makes the capability split of the
  `Provider` trait (29 methods) a prerequisite and not tidying: a third party
  cannot be asked to implement 29 methods, nor can a sandbox manifest be derived
  from them.
- **No new Providers until config and the query language land** (step 3 of the
  system review). Depth, not breadth, is the limit.
- **The foundation becomes a short normative spec plus a dated decision log**
  (`docs/decisions/`), rewritten once the pivots settle.

Rejected on the way: the in-process fallback with weaker isolation (a second path
is where a weaker mode hides), and every opt-in that trades security for
convenience.

## Order, when this is taken up

1. ~~Decide (a) or (b).~~ Decided: (b).
2. A threat-model note with a table classifying every Provider that exists today
   by what it touches (data class, filesystem roots, hosts, programs spawned).
3. The Frontend-to-Core protocol.
4. The files index and the HTTP service, the two things with measured gains.
5. Out-of-process Integrators under Landlock, riskiest first.
6. Only then the capabilities (world model, standing queries, protocols).
