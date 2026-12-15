# Audio handoff · 15 December 2026

**Phase 6 cutover complete.** The user confirmed a physical dial turn works
on the corrected deployment. MonolithAudio is stopped and disabled at login.
Its plugin, executable, unit, pages and rollback material remain available.
The Deck uses the independent Manifold plugin. Native audio continues to
work without StreamController. System work can proceed independently.

**Installed build.** The release uses the dashboard and dial changes plus the existing uncommitted
Core, vocabulary and frontend edits. Preserve those edits and research_notes.
The launcher, Wayland frontend, daemon, PipeWire worker, Brave worker and
Hyprland worker were built together. Installed shell files matched the
workspace. QuickShell had stopped opening the prompt after daemon changes.
Restarting the resident shell restored the launcher. Restart both the daemon
and shell when deploying. The global and audio prompts each produced a
distinct visible frame and closing returned to the same baseline.
`manifold doctor` reported an answering daemon and zero config problems.

**Deck.** The first trial failed because a foreground rule picked the old
page. The final migration exchanged two files with independent copies
under their existing names while the host was closed. This preserves the
default, page links and window rules. All eight original action positions
loaded. The installed event handler passed eight simulated turns and the
host kept one connection across page changes. Both balance pages share
one record with manual restoration. The old position rounded to centre.
No gain restore was issued. An idle last-player binding can remain Missing
until an unambiguous player starts or resumes.

**Recovery.** Use the installed `deck-switch --check` or `deck-switch --restore`
inside the private Manifold state backup directory. The latter closes the
host, exchanges pages, enables the old controller and restarts the host.
Preserve this directory. See [deployment evidence](../../reports/audio-preview.md).

**Further iteration.** The host still logs a page-settings UI error on
page switches. Appearance and artwork preferences need further work.
Graph creation remains private. Effects, advanced automation and temporary
controls remain separate follow-ups. Do not infer permission for new live
changes from this deployment.

[Parity](audio-parity.md) · [Performance](../../reports/audio-phase-4.md) ·
[Ownership](../../reports/audio-pressure-and-ownership.md) ·
[Private graphs](../../reports/audio-private-graph.md)

**Display follow-up.** Both pages loaded after installation. The
[synthetic LCD preview](../../reports/audio-dial-preview.png) shows the
200 × 100 layouts. A private ramp delivered 21 changing frames per second
under a 25 Hz cap. Physical refresh remains unmeasured. The interaction
timer passed a 60-second restart test. Workspace tests passed with 1,165
successful and 21 ignored. Strict Clippy passed.
