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
one: a query is free text plus sigil tokens (`#hidden`, `#size(>1MB)`,
`@scope`, `:control`), with typed values in parentheses. The proposal is to make that the *only* expression
language. A saved search, a rule's condition and a standing query are all just
query text. No second DSL, no embedded scripting.

Consequence worth taking: the eight `search_*` / `children_*` variants on the
Provider traits exist to thread "text + active Modifiers + conditions + limit"
through different paths. One request type, parsed once from this language,
should replace them. That is a separate commit after the grammar is written down
(see §4.4 "Revisit if").

## The grammar as it is today (read from the code, 2026-12-12)

- Tokens are whitespace-separated (`sigil::tokens`). That is explicitly
  "provisional": a space inside parentheses is not supported yet, so
  `#size(>1 MB)` cannot be typed. A real lexer is needed before saved queries can
  contain such values.
- The sigils are `:` (Core controls), `#` (Modifiers, answered by Providers) and
  `@` (scopes). A sigil followed by a space makes the whole tail literal, which is
  how you search for text that starts with `#`.
- A token only becomes a Modifier once it is resolved *and* the cursor has moved
  past it (`modifier_request`: `range.end < cursor`). A saved query has no cursor,
  so "committed" must be defined for text that is not being typed.
- A Modifier is an id plus label; it may take a typed value (`ValueKind`: size,
  age, number) and may declare a `Meaning`, which is data Core composes and
  evaluates for every Provider (`Conditions`: integer sets, finite word sets,
  facet present/absent; they compose by intersection). Without a `Meaning` it is
  opaque and only its author interprets it. A saved search over an opaque
  Modifier means whatever that Provider says, so it can change under the user.
- There is no way to name an Item's kind in a query. Matching a subject by kind
  is the Adapters' job (§4.2), so a command's `for` is a kind/facet match and not
  query text. Two small matchers, not one language; the note's earlier claim of
  one language for everything was too strong.

**Work this implies, before any config code:** a bracket-aware lexer; a rule for
"committed" outside typing; and either a `Meaning` for every Modifier a saved
search may use or a diagnostic when it uses an opaque one.

### Which Modifiers are opaque today (probed 2026-12-12)

Asked of each Provider directly (a throwaway test, since removed). Of the
Modifiers they offer, those **with** a `Meaning`: browser (4), clipboard (2),
editor (4), emoji categories (10), files `#dir #file #size #modified #newest
#oldest #largest #smallest`, music (4), system (14). Those **without**:

- apps: `#running` (1)
- games: `#friends #installed #recent #running #uninstalled` (5)
- emoji: the skin tones and `#recent` (6)
- files: `#hidden` and **one Modifier per file type**, about 380 of them
  (`#md`, `#rs`, `#tar.gz`, `#image`, `#video`, ...), generated from the system's
  type database.

So "reject opaque" would, as things stand, forbid saving any search by file type,
which is the most natural thing to save. It is not a handful. But the 380 are one
family: "the file's type is X" is exactly `Meaning::Is { attribute, word }`, which
exists. Giving the family a `Meaning` is one change in the files Provider, not
380. The apps, games and emoji ones are a dozen between them and are one line
each, except where they depend on live state (`#running`, `#friends`, `#recent`),
which is *not* a stable meaning and ought to stay unsaveable (a saved "recent"
changes by itself, which is the point of it).

Consequence for the order of work: give files' type Modifiers a `Meaning` first,
then the lexer.

## Format

`~/.config/manifold/config.toml` (XDG). TOML because it has comments, no
significant whitespace, and a typed parser exists. Sketch of the *largest*
useful file, not a required one:

```toml
# every table is optional; this whole file may be empty or absent

[[search]]                     # a saved search: a name and ordinary query text
name  = "Rust repos"
query = "#hidden #size(>1MB) notes"   # illustrative tokens

[[command]]                    # user action: argv, never a shell string
name = "Open in Zed"
for  = { kind = "Repository" }  # which subjects it appears on: a kind/facet match, not query text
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
