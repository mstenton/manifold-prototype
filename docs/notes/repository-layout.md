# Repository layout

## The structure

```
crates/
  vocab/                 manifold-vocab
  core/                  manifold-core
  provider/              manifold-provider       (the trait)
  providers/
    files/               manifold-provider-files
    stdin/               manifold-provider-stdin
  adapter/               manifold-adapter        (the trait)
  adapters/
    file/                manifold-adapter-file
    container/           manifold-adapter-container
  frontend/              manifold-frontend       (the trait)
  frontends/
    cli/                 manifold-frontend-cli
    recording/           manifold-frontend-recording
  bin/
    manifold/            manifold
    manifold-cli/        manifold-cli
```

**Directory names carry the distinguishing part. Crate names carry the full prefix.** `manifold-adapter-file` lives at `crates/adapters/file/` — the folder above already says "adapter", so the directory doesn't repeat it. The crate name is unchanged and still fully qualified, because crate names are global (Cargo, crates.io, `cargo tree` output) and must stay unambiguous on their own; directory names are only ever read in the context of the path leading to them.

This was a pure move: no crate was renamed, no dependency changed, no source edited. Only `path` values in `Cargo.toml` and the workspace `members` list changed to match.

## Trait crate vs. implementation crates

`provider/`, `adapter/`, and `frontend/` each hold one thing: the trait that defines the role (§4). `providers/`, `adapters/`, `frontends/` hold the crates that implement those traits. This split mirrors §4 directly — a Provider is a role, and there can be many of them; conflating the trait crate with any one implementation would make the trait crate look like it belonged to whichever implementation happened to be first.

## The crate-versus-module rule

A crate exists to enforce a boundary that must hold. A module exists to make code findable.

Provider and Adapter implementations are separate crates — not modules inside `manifold-core` — so the `role_dependencies` integration test can read Cargo's metadata, derive their roles from their directories, and reject direct or transitive dependencies across §5.2. A registry, by contrast, is a module: nothing in the model requires that lookups and registration live in a separately-compiled unit, so making it a crate would buy no enforcement, only ceremony.

Before adding a new crate, ask what it would prevent that a module wouldn't. If the answer is "nothing," it's a module.

## Where a new crate goes

- A new Provider → `providers/<name>/`
- A new Adapter → `adapters/<name>/`
- A new Frontend → `frontends/<name>/`
- A new Integrator → `integrators/<name>/`, once the first one exists
- Anything else (a binary that assembles roles into a runnable program) → `bin/<name>/`

## The external-dependency rule

The tree is currently dependency-free apart from the standard library, and that is worth stating as a property, not an accident: `vocab`, `core`, and each trait crate (`provider`, `adapter`, `frontend`) take no external dependencies, ever. A dependency is spent as high up the graph as it can go — a Frontend implementation may reach for `crossterm`; nothing beneath it may. Keeping the bottom of the graph clean means every implementation crate is choosing its own dependencies deliberately, not inheriting them from something it depends on.

## Naming

Adapters are named after shapes, never programs — `file`, `container`, eventually `text`, `url`, `media` (§4.1). An Adapter directory named after a program (`vim`, `steam`) is a mislabelled Integrator; that confusion is exactly what §4.1 exists to rule out, and the directory structure should make the mistake visible rather than hide it under a `manifold-adapter-` prefix that all looks the same.
