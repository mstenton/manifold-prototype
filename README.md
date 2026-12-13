# Manifold

A Linux-first launcher and control surface: things to act on, what can be done
with each, and the state of what is running, from one typed prompt and one bar.
Rust, with a resident daemon and a Quickshell shell.

## Install

Needs a Wayland compositor (developed on Hyprland), systemd user units, a recent
Rust toolchain and Quickshell. The confined workers need Linux with Landlock ABI
9 or later.

```sh
./scripts/install-daemon     # build, install, start the daemon and the shell
manifold doctor              # what is running, and what is missing
```

Run the script again after any change. It installs to `~/.cargo/bin`, where the
units look.

## Use

The shell is bound in the compositor; see
[frontends/quickshell](frontends/quickshell/README.md) for the functions, the
presets (`search`, `clipboard`, `windows` and the rest) and the keys.

A list piped to `manifold-wayland` is shown to choose from and the choice is
written back. It never goes to the daemon.

```sh
printf 'one\ntwo\n' | manifold-wayland
```

`manifold-raw` prints what a session holds in a terminal, building its own Core.
`manifold-cli` is the first terminal Frontend, over files and music only.

## Configure

`~/.config/manifold/config.toml`, read again on the next launch.
`manifold config check` says what is wrong with it; a bad entry is skipped and
the rest applies. A file others can write is not read.

```toml
[providers]
disable = ["games"]

[[search]]                  # a saved query, by name (no @scope in it)
name = "lua folders"
query = "#dir lua"

[[command]]                 # argv, never a shell string
name = "Show status"
for = { kind = "Repository" }
argv = ["git", "-C", "{path}", "status", "--short"]
outcome = "show"            # "run" (default), "copy" or "show"

[[preset]]
name = "folders"
key = "d"
providers = "files"
start = "#dir"
bar = false                 # true: its first lines stand in the bar

[keys]
play = "ctrl+y"
```

## Where things are

- [docs/foundation](docs/foundation/00-index.md): the model and its boundaries.
- [docs/decisions](docs/decisions/README.md): why, and what would change it.
- [docs/notes/conformance.md](docs/notes/conformance.md): which test stands for
  which §17 target.
- [CLAUDE.md](CLAUDE.md): how changes are made here.

```sh
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked
QT_QPA_PLATFORM=offscreen /usr/lib/qt6/bin/qmltestrunner -input frontends/quickshell/tests
scripts/budget               # first-frame cost against §1.2
```
