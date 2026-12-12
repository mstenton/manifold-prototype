# Config and one query language (design draft, 2026-12-12)

Step 3 of the sequence in `daemon-considerations.md`. A note, not a decision:
nothing here is built. No new Providers until this lands (decision of 2026-12-12).

## The rule that comes first: zero config is complete

**An absent or empty config file is the full, supported default.** Everything
that works today with no file keeps working, and the suite proves it.

- The Providers, key bindings, Adapters and default actions that are compiled in
  today become the *built-in defaults*. The file states only what differs.
- Nothing is all-or-nothing. One line (a single saved search) is a valid config.
  No section is required.
- No setup step. First run does not write a template or ask anything.
- A bad entry never blocks launch. That entry is skipped and the reason is shown
  (as a card, not a stderr line nobody sees). Everything else loads.
- **Conformance test:** launch with no config path and run the existing suite
  unchanged. A second test: a config containing one broken entry still yields a
  working launcher plus one visible diagnostic.

## Why a config at all

Today there is none: only env vars (`MANIFOLD_PROVIDER`, ...) and the compiled
`bindings.rs`. Four things that were parked all need a place to be written down:

1. saved searches (a query with a name),
2. user commands (the `!run` / saved-commands idea),
3. key and Provider choices without recompiling,
4. later, standing queries for the daemon.

## One language, not four

Modifiers have grown into a small typed query language without being designed as
one: a query is free text plus Modifier terms such as `kind:app`, with typed
values in parentheses. The proposal is to make that the *only* expression
language. A saved search, a rule's condition and a standing query are all just
query text. No second DSL, no embedded scripting.

Consequence worth taking: the eight `search_*` / `children_*` variants on the
Provider traits exist to thread "text + active Modifiers + conditions + limit"
through different paths. One request type, parsed once from this language,
should replace them. That is a separate commit after the grammar is written down
(see §4.4 "Revisit if").

## Format

`~/.config/manifold/config.toml` (XDG). TOML because it has comments, no
significant whitespace, and a typed parser exists. Sketch of the *largest*
useful file, not a required one:

```toml
# every table is optional; this whole file may be empty or absent

[[search]]                     # a saved search: a name and ordinary query text
name  = "Rust repos"
query = "kind:repo lang:rust"

[[command]]                    # user action: argv, never a shell string
name = "Open in Zed"
for  = "kind:repo"             # which subjects it appears on (query text)
argv = ["zed", "{path}"]       # {path} is substituted as ONE argument

[providers]
disable = ["games"]            # may only remove from the defaults

[keys]
"ctrl+k" = "back"              # rebinding, by action name
```

### What config can and cannot do (security, by construction)

- It may **add** labelled things, **rename**, **reorder** and **disable**.
- There is **no key** that widens a permission, adds a host, a filesystem root or
  a data class, or turns off a check. Not "off by default": absent.
- `argv` is an array. `{placeholders}` fill one argument each and are never
  re-split or passed to a shell, so a path with spaces or `;` is one argument.
- A `[[command]]` runs through the Integrator that spawns processes (§5.1), not
  from Core, and under the same sandbox as any other Integrator once step 4 lands.
- The file is read as data. It is never executed.

## What it unlocks

- `!run`-style saved commands and the shell-integration threads, without any new
  Provider.
- The daemon's standing queries can be the same `[[search]]` entries, marked live,
  so step 4 needs no new language.

## Decisions taken (2026-12-12)

- **Reload: watched, applied live.** The daemon watches the file. A broken edit
  keeps the last good config and shows a diagnostic card.
- **User commands declare an outcome: `run`, `copy` or `show`.** `run` is a side
  effect; `copy` puts the output on the clipboard; `show` displays it. Output is
  capped and is plain text only: it never becomes cards, actions or controls, so
  a config line cannot author items (that would blur the Provider boundary, §5).
  A command is an action on a subject Manifold already found. It is the reverse of
  dmenu, where a script feeds the picker. List-feeding stays with the stdin
  Provider, whose fixed shape (a line is a plain item) is what makes it safe.
- **Collisions: the user wins, and the card shows its origin.**
- **Per-Provider settings: `[provider.<name>]`, validated by the Provider's own
  declared schema.** Core rejects unknown keys. No schema key can be a security
  setting, so a third-party Provider brings its own tuning without Core knowing it.
