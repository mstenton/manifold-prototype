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

## Things to check before building

- **Raw Frontend paints to stdout.** `frontends/raw` writes its UI with
  `io::stdout()` and reads keys via crossterm. With stdout captured by `$(…)`
  the UI would land in the caller's variable. It needs `/dev/tty` for both. The
  Wayland Frontend is unaffected, so build for Wayland first and state raw as
  not yet supported rather than shipping a variable full of escape codes.
- **Item identity is the line's text** (`ItemId::from_str(&line)`), so duplicate
  lines collide under §3.2 anchoring and selection. Probably wants the line
  number mixed in; a separate change.
- **Flush before exit.** `main` uses `process::exit` without dropping, so the
  Integrator must flush explicitly.
- **`Line` is also used as a kind in tests** (`core/src/interaction.rs`,
  `adapters/repository`). `default_for_kinds` conflicts are load-time errors
  (§3.2), so confirm those tests do not load the new Adapter.

## Explicitly not in this change

- **Returning typed text when nothing matches** (dmenu's behaviour, used by
  many scripts as "create new"). It makes the Entry a source of items, which
  touches §12.3. Check §16 before proposing it; it may be better as an explicit
  `:` Control than as an Enter fallback.
- **`-p` prompt, `-l` lines, `-i`, `-m`.** Multi-select falls out of the Subject
  set for free. The prompt is a presentation question (§10), not a flag.
- **Streaming stdin.** §7.1 describes it; `StdinProvider` reads once on purpose.
- **Other output formats** (index, TSV fields). Would be more requests, not a
  mode on this one.

## Tests this implies (§17)

- Adapter: a `Line` subject offers `choose`; the default for kind `Line` is
  `choose`; two lines yield one request carrying both, in order.
- Integrator: writes `a\nb\n` to a supplied writer and sets the flag; a failed
  write returns `Unavailable::Failed` and leaves the flag clear.
- End to end through `Core` with the recording Frontend: Enter on a piped line
  reaches the Integrator; Escape does not.
- A scripted run of the real binary under a Wayland session is the only check
  of the exit status, and is `#[ignore]`d like the Hyprland one.
