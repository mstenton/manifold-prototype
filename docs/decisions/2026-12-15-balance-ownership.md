# Durable two-target balance with manual restoration

15 December 2026 · §4.1, §5.13, §6.2, §14, §15

The user approved Manifold-owned records and explicit restoration.
This adds stored state without introducing a persistent task. It reverses
no Manifold decision. It deliberately changes the legacy restart behaviour
described in [the ownership study](../../reports/audio-pressure-and-ownership.md).

Each configured name owns one record in the daemon-side audio Integrator.
The worker receives a validated pair command without filesystem grants.
Creation captures current bases. A command locks the state directory,
checks the revision, both selectors, overlap, exact live identities,
capabilities and channel layouts, and commits the next revision by atomic
rename before dispatch. Two page copies refer to the same record. Every
write preflights both channel sets and reads back both targets. A partial
or uncertain outcome leaves desired and observed state separately visible.

Neither startup, reappearance, external changes, watching nor release writes
levels. Restore is explicit. Forget removes a record without changing
sound. Revisit only after a separate policy decision about automatic
restoration. [Private restart and duplicate-binding evidence](../../scripts/test_audio_surface.py)
and [ownership tests](../../crates/integrators/pipewire/src/balance.rs)
cover these constraints.
