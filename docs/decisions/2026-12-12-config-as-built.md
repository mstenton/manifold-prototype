# Config, as built

- **Date:** 2026-12-12
- **Status:** in force
- **Governs:** §14, §12.5

## The rule

`$XDG_CONFIG_HOME/manifold/config.toml`; absent means the complete default. A bad entry is skipped and reported, never fatal. A file others can write is not read. Config can turn Providers off and add saved searches and commands; it cannot add Providers, roles, facets or Layer kinds (§14). Commands are argv with a closed list of placeholders (`{path}`, `{name}`) and a fixed program; nothing is passed to a shell. The file is read again when it changes, and takes effect on the next launch.

## Decisions inside it

The user wins on a name collision, and the card shows its origin. Per-Provider settings, when built, are validated against a schema the Provider declares. Commands declare an outcome (run, copy, show), all built ([command output](2026-12-14-command-output.md)). `[keys]` moves or removes an action's Ctrl key; `[[preset]]` names a way of opening a session.

Full reasoning, the grammar as it is, and what was probed: `docs/notes/config-and-query-language.md`.

## Revisit if

A setting is wanted that cannot be validated against a declared schema.
