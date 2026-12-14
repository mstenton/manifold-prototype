# What each Integrator touches, and whether it can be confined (2026-12-12)

Step 2 of `daemon-considerations.md`, written after three workers exist
(`docs/decisions/2026-12-12-integrators-out-of-process.md`). "Confined" means a
worker under Landlock and seccomp with a manifest. A verdict of *stays* is a
reason, not a postponement: confining it would remove what it is for.

| Integrator | Touches | Verdict |
|---|---|---|
| youtube | `curl`, `yt-dlp`, web, picture cache | **Confined** standalone worker; the Web scope now uses Brave |
| brave | libcurl, Brave search and suggestions, result pictures | **Confined** (API and image proxy hosts, private credential file, bounded runtime image cache) |
| hyprland | compositor socket | **Confined** (socket dir only, session env) |
| counter | nothing | Stays: nothing to confine; a test fixture |
| system | `/proc`, `/sys` reads | Could be confined (read-only); little to gain, the data is the machine's own |
| stdin, stdout | the launcher's own standard streams | Stays: they are the launcher process's descriptors (dmenu mode), which cannot be handed to another process without changing what they are |
| command | user-defined commands, run with the user's full authority (§14) | Stays: a confined worker would pass its confinement to every command, and the point of a command is to do what the user can |
| process | `xdg-open`, desktop entries: starts applications | Stays: a program started from a confined worker inherits the confinement (Landlock is inherited), so a browser or editor launched by it would run in a sandbox. Launching must be unconfined |
| filesystem | the user's files, copy and delete on request | Stays for the actions (they need the user's authority over files). The read-only index could be split out; not done |
| pass | `pass`, `gpg`, the password store | Stays for now: a secret typed at the prompt is an argument, and §11.3's secret type is not serialisable by design, which a pipe would require. Needs the secret to cross as a handle, or the whole action to run in the worker |
| qutebrowser | its IPC socket, its history, and it *launches* the browser | Needs a split: IPC and history read can be confined; `browser-launch` cannot (same reason as `process`) |
| clipboard | `cliphist`, `wl-copy`, `wl-paste`, `sh`, and typing into other windows | Could be confined (Wayland socket, the history database, a picture directory). Not done: six kinds, and verifying it needs the real clipboard, which a test must not overwrite |
| git | `git`, repositories anywhere under the home | Confinable to read access; hooks run arbitrary code, so write-capable use would need care. Not done |
| mpd, mpv | a local TCP port or socket; mpv is also launched | mpd could be confined (one port, a cache directory); its request types (music library, queue, playback) are many and not yet `serde`. mpv launches a player: the `process` reason |
| steam | its library directories; launches games | Needs the same split as qutebrowser |
| emacs | `emacsclient`: edits files and runs Lisp | Stays: it is an editor invocation with the user's authority |
| notifications | the session bus name, the sealed history key in the kernel keyring | Stays in the daemon: it owns a bus name and a key, and the seccomp filter that confines workers refuses `keyctl` |

## What blocks the "could be" rows

Each needs its request and answer types to be `serde` (the vocab and protocols
types are not, yet, for music, git and the clipboard), a manifest written from
what it touches, and a live check against the real program. None needs a new
mechanism: `Worker::host`, `Codec` and `Manifest` already carry them.

## Two structural limits worth knowing

- Landlock and seccomp are inherited by everything a worker starts, which is why
  an Integrator whose job is to start the user's applications cannot be confined.
  The honest cut is to split launching (in the daemon) from reading (confined).
- Workers cannot be given secrets as ordinary values (§11.3). Anything that
  handles one stays in the daemon until a secret can cross as a handle.
