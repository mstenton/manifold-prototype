# Optional visible meter samples on hardware surfaces

15 December 2026 · §6.2, §9.1, §15

The approved extension uses the existing authenticated session and a
negotiated meter feature. A dedicated Core view holds one visible meter
card per opted-in binding. The host checks the card identity including
worker generation and serial. The microphone path also requires the exact
source key and an explicit microphone watch. Neither discovery nor binding
starts capture. Missing, changed and released subjects lose their lease.

The native worker reduces each window before publication. A single field
keeps RMS, peak and clipping coherent when intermediate updates collapse.
The existing worker relay shares identical taps, suppresses duplicates and
reports unavailable after 300 ms without a window. No samples of audio,
device identifiers or recording routes pass through the new feed.

At most once every 40 ms per connection, the daemon collects changed
windows. A single replaceable slot and one queued wakeup bound pending
sample work. If the writer queue is full, samples can be dropped. A slower
display can miss a transient clip. The latch applies to received windows.
The frontend retains the latest reading, rejects obsolete revisions and
clears it on loss. Hiding a control releases demand.

[Protocol](../notes/surface-protocol.md) and
[private verification](../../reports/audio-phase-4.md).
