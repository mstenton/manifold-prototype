# Audio owns output and player discovery

15 December 2026 · §4.6, §8.1, §8.4 · Reverses 1b37b56 and its System
container refinement fef9057.

Output discovery, volume controls and media transport belong to one Audio
domain. Its Provider composes independent Integrators. Outputs and players
retain distinct subjects and capabilities. System no longer owns an audio
container or reaches into Audio. Future cross-domain navigation uses declared
References. Existing launch forms resolve to canonical Audio queries.

The [private trials](../../reports/audio-phase-0.md) established that native
output controls can be confined independently of the session bus and that
visible consumers can share subscriptions. A single System subsection cannot
describe overlapping output, player and playing views without splitting
ownership of the same domain. Existing action and Item identifiers matter
to saved configuration, so retain them where identity is unambiguous.

Revisit if evidence shows composition requires crossing a role boundary or
cannot meet §1.2 with independent, demand-driven sources.
