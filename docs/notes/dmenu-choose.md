# Choosing from piped lines: the stdout half of §7.2

Draft. Nothing here is built. It proposes the smallest change that makes a
piped invocation return a choice, and lists what it deliberately leaves out.

## Where things stand

§7.2: "stdin is the simplest possible Provider, stdout the simplest possible
Adapter." Only the Provider exists.

- `StdinProvider` reads every line once at construction and emits `Line` items
  (`providers/stdin`).
- `wiring` selects it when stdin is a pipe or file (`stdin_is_content`), so the
  Wayland and raw binaries already open on piped lines with no flag.
- Nothing claims kind `Line`: no Adapter offers an action, `default_for_kinds`
  names none. Enter on a line does nothing, and Escape exits 0 like a choice.
  `choice=$(printf 'a\nb\n' | manifold-wayland)` cannot work.

## The contract a script relies on

1. Enter writes the chosen line and a newline to stdout, then exits 0.
2. Escape (or any dismissal without a choice) writes nothing and exits 1.
3. Several selected lines are written one per line, in listing order (Core hands an Adapter a selection that way; dmenu's `-m` does the same).

Nothing else is needed to be a dmenu replacement for most scripts. Exit status
is what `if choice=$(…)` tests, so (2) is not optional.

## Proposal

Follows the invocation path (§4.2): Adapter declares, Core routes, Integrator
performs. An Adapter cannot write to a descriptor, so "simplest possible
Adapter" in §7.2 is true of the declaration and the performance still needs an
Integrator.

| Role | New | Does |
|---|---|---|
| Protocols | `ChooseRequest { lines: Vec<String> }` | Domain terms: lines chosen. No descriptor named. |
| Adapter | `adapters/choice` | Kind `Line` → one action `choose`, `Disposition::Dismiss`, claimed as the kind's default. `invoke` returns one `ChooseRequest` carrying every subject line (one operation, one output — the same shape as zipping in `Adapter::invoke`'s doc). |
| Integrator | `integrators/stdout` | Serves `ChooseRequest`; writes the lines, flushes, records that a choice was made. |
| Wiring | construct both; share a flag | After the Frontend returns, exit 0 if a choice was made, else 1. |

`Dismiss`, not `DismissOnSuccess`: there is no unavailable-after-failure path
worth keeping the launcher open for, and a write error to a closed pipe should
end the session rather than leave a window the caller has stopped reading.

### Why the Integrator is not a boundary problem

§5.1 forbids Providers/Adapters/Core from holding connections or knowing a
named external program. The process's own stdout is neither; it is the same
kind of thing as the filesystem, which is "the operating system", not a
program. Placing the write in an Integrator is therefore not required by
"connection" so much as by the fact that only Integrators perform requests.
No Provider-Adapter reference is introduced (§5.2): the Provider says
`Line`, the Adapter says what a `Line` affords, Core joins them.

### Why exit status needs a shared flag

`IntentOutcome::Exited` is the same for Escape and for a dismissing action, and
the Wayland binary ends with an unconditional `process::exit(0)`. Core must not
learn that exit codes exist (§5.3: Frontends realize; Core resolves), and an
Integrator cannot reach Core (§4.2). `wiring` builds both ends, so it hands the
Integrator an `Arc<AtomicBool>` and reads it after `run` returns. This is the
one new piece of mutable shared state and it lives only in wiring.

## Status

Built: the Adapter, the Integrator, the exit status, selection in listing
order, and the three follow-ups below.

- **Raw Frontend.** It drew on stdout, which under `$(…)` is the answer. It now
  draws on `/dev/tty` when stdout is not a terminal; crossterm already read keys
  and set raw mode there. Checked under a pseudo-terminal.
- **Identity.** Two identical lines shared an identity, so Cursor and Selection
  (anchored by identity, §7.1) could not tell them apart. §3.2 requires
  uniqueness within a provenance; the line's position is now part of it.
- **Typed text.** Done in the Provider, not Core: `search` appends one `Line`
  carrying the query, weighing less than any match. Enter still activates the
  card under the Cursor, so no key changes meaning (§1.1). With no match it is
  the only card, so the Cursor lands on it. §16 does not reject it. It is
  skipped when the query is blank or already exactly a line.
  `MANIFOLD_STRICT=1` turns it off, for a script that must be given one of its
  own lines (rofi's `-no-custom`).

## Also built

- **`MANIFOLD_PROMPT`** (`-p`): the stdin scope card's name, with the session
  opened on that scope so the chip is pinned (§8.3, §10.1). No new mechanism.
- **`MANIFOLD_LINES`** (`-l`): a Wayland composition parameter (§9.3). It can
  only shorten the list: the window's height is fixed.
- **`MANIFOLD_FORMAT=index`** (`rofi -format i`): the Provider states each
  line's `answer`; typed text answers -1.
- **`-i`** is already how matching behaves: always case-insensitive.

## Also built, later

- **Streaming.** A Provider may declare its whole listing live; the Selection
  View holds the lease (§7.1, §6.2 updated, `streaming-stdin.md`). Lines now
  arrive while the session is open, and the first frame waits at most 25 ms
  for the input to end (`stdin-first-frame.md`).
- **`MANIFOLD_COLUMNS=2,3`** (tab-separated display columns, from one): the
  first shown field is the primary text, the others supporting text; typing
  matches any shown field; choosing answers the whole line.

## Still not built

- **A delimiter other than tab.** Tab is TSV; nothing asked for another.
- **The Wayland window's `-l`, `-p` and columns by eye.** Tested in layout,
  Core and the raw binary under a pseudo-terminal; not looked at in a live
  Wayland session.
- **Searching a very large streamed listing cheaply** (`stdin-first-frame.md`).
