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

### Web search

- **Search the web for …** at the end of a global listing opens the results in
  your browser when activated. Typing in the global launcher sends no web query.
- In `@web`, press Enter on the typed query or a suggestion to fetch Brave
  result cards. Cards show a site, a two-line excerpt, and available
  thumbnails and favicons. Open or copy the result URLs, select several
  together, or choose **Open results in browser**. Typing in the results
  listing filters it locally.
- Use `#videos` or `#images` to search those Brave endpoints. `#youtube`
  searches Brave Video with a YouTube filter. All modes use the same
  suggestions before Enter. YouTube playback links also offer **Play**
  when found in general web results.
- On a text clipping or another item carrying text, open its actions and choose
  **Search the web** to search for that text. For clippings the action uses the
  original text rather than the preview.

`@web #youtube` replaces `@yt`; Web Search no longer defines `!web` or `!yt`.
An existing `[providers] disable = ["yt"]` still disables YouTube search in
the default session.

## Configure

`~/.config/manifold/config.toml`, read again on the next launch.
`manifold config check` says what is wrong with it; a bad entry is skipped and
the rest applies. A file others can write is not read.

```toml
[providers]
disable = ["games"]

[web]
url = "https://search.brave.com/search?q={query}"  # optional browser results URL
suggestions = false                              # Brave suggestions in @web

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

The default browser results page is Brave Search. To enable inline results and Autosuggest,
save a [Brave API key](https://api-dashboard.search.brave.com/register) in
`~/.config/manifold/brave-search-key` (or `$XDG_CONFIG_HOME/manifold/brave-search-key`)
with mode `0600`, then restart `manifold-daemon.service`. Without a key, the
browser handoff still works. Setting a custom `url` leaves suggestions off
unless you set `suggestions = true`; the suggestion service is always Brave.
If Web Search and Autosuggest are on separate plans, put the Web Search key
on the first line and the Autosuggest key on the second.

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
