# Programs run in the launcher's environment

- **Date:** 2026-12-12
- **Status:** in force
- **Governs:** §15, §5.1

## The rule

The launcher sends its environment in `Hello`, and every program an Integrator starts for that session is started in it, with the daemon's own variables replaced and not merged. Integrators start programs through `manifold_integrator::environment::command`, never `Command::new`. Variables an Integrator reads at the time of use (`TERMINAL`, `XDG_CURRENT_DESKTOP`, `HYPRLAND_INSTANCE_SIGNATURE`) are read through `environment::var`.

## Why

The daemon runs under the systemd user manager, whose environment lacks `XDG_DATA_DIRS` and whatever the compositor exported; programs launched from it would differ from programs launched by a key binding. Importing the environment into systemd would depend on the user's compositor config and go stale when the compositor restarts: the Hyprland socket's path contains a signature that changes each time.

**Why one process-wide cell and not a field on each Integrator:** one session has the screen at a time (a newer one takes it), and eighteen spawn sites, several of them free functions, would each need it threaded through.

**Security:** the snapshot is the user's own data on a socket only they can reach. It is held in memory, never in a frame, and `Debug` for it prints a count, not values.

## Revisit if

Two sessions run at once (a bar and a launcher, each with a different environment): the cell then has to be per session.
