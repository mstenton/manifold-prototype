# MonolithAudio migration checklist

The user accepted working physical dials on 15 December 2026. See [final cutover](../../reports/audio-preview.md). Record preserved, improved or
deliberately changed and accepted only with linked evidence. See the
[Manifold inventory](../../reports/audio-baseline.md) for current launcher contracts.
Paths below are relative to the read-only ~/Projects/MonolithAudio checkout.

## Acceptance by capability

The following private inventory predates the final cutover. Physical dial acceptance does not establish every appearance or timing detail.

| Area | Verified privately | Outstanding |
|---|---|---|
| Outputs | Cycling, separate copies, mute and level | Physical binding identity and page order |
| Inputs | Separate monitor mute and idle return | Parent device identity and migrated capture relationships |
| Media | Transport, local artwork, progress and last playing | Artwork preferences and host presentation |
| Media volume | Declared application controls and explicit virtual bus removal | Installed bus identity and gesture review |
| Balance | Shared bases, overlap rejection and manual restore | Legacy ratio import and review |
| Metering | Shared taps, surface transport, smoothing, peak hold, latch and cleanup | Physical redraw and clipping visibility |
| Appearance | Label rendering, colour and display deduplication | Asset, font and geometry migration |
| Persistence | Synthetic page copies and exact original bytes | Review of each installed record |
| Gestures | Custom mappings and signed steps | Conversion of host assignments |
| Recovery | Reconnection, stale rejection and page disposal | Physical page changes and host loss |
| Performance | Private launcher timing and idle counters | Device redraw and end-to-end latency |

## Later private evidence

[Media checks](../../reports/audio-phase-3.md) cover seek precedence,
transport identity, local art, player volume and declared application
relationships. Saved preferences and artwork still need migration.
The [approved surface protocol](surface-protocol.md) now has a
[private client and host callback tests](../../reports/audio-phase-4.md).
Independent output and input bindings, local cycling, player transport,
last playing, signed gestures, monitoring and reconnection have private
coverage. The [private graph trial](../../reports/audio-private-graph.md)
and [scene checks](../../reports/audio-scenes.md) do not authorize any
desktop changes.
[Meter trials](../../reports/audio-pressure-and-ownership.md) cover shared
tap lifetime and synthetic signal measurements. Durable pair records are shared across
page copies. Restore is deliberately manual, including after restart.
This is the approved ownership model. Physical parity remains open.
The [read-only preview](../../reports/audio-preview.md) classifies eight
instances without resolving physical devices. No records were migrated.
[Policy trials](../../reports/audio-phase-7.md) cover private settings and
restart behaviour. Signal inspection is read-only.

## Phase 2 evidence

[Private mixer checks](../../reports/audio-phase-2.md) cover input mute,
active capture links, grouped writes, stale membership and stream movement.
Physical ports and Stream Deck mappings remain unverified.

## Phase 1 evidence

[Native parity tests](../../reports/audio-phase-1.md) verify launcher output
controls, player discovery, identity rejection and demand release with
private fixtures. The StreamController records below have not been migrated.
Hardware mappings, saved cycling targets and physical acceptance remain open.

## Phase 0 evidence

[Private trials](../../reports/audio-phase-0.md) cover a synthetic mute
control, slow receivers, lease churn, supervisor recovery, delayed player
effects and concurrent sessions. These establish feasibility. They confer
no hardware or migration acceptance. Keep all replacement rows open until
the actual controls and saved records have been tested.

## Saved records observed 15 December 2026

Read-only scan of three Flatpak StreamController data/pages JSON files found
eight org_monolith_Audio action instances. Counts include page copies.
Keep each independent until relationship ownership is verified.

| Action suffix | Instances | State to carry forward |
|---|---:|---|
| endpoint | 2 | Five ordered output_targets each, per-target key, configuration and custom_name, active_output_target |
| audio-input | 2 | action_configuration, custom_name, bar_display |
| media | 2 | action_configuration and approximately 5-point dial_step |
| balance | 2 | action_configuration, custom_name and 5-point dial_step |

Endpoint and media records include Dial Touchscreen Short Press and Dial Down
event assignments. Preserve host mappings and unrelated settings verbatim.
Do not deduplicate by label or copy transient action IDs. No selector values
or page contents belong in this report. Reinventory before migration.

## Acceptance evidence to collect

Fixture and test names below refer to tests/ unless qualified.

- [ ] Outputs (2, 4B). Independent mute and fractional levels, ordered cycling
  without default changes, missing targets and per-target labels. test_output_targets.py.
- [ ] Inputs (2, 5B). Cycle sources, separate monitor stream gain and mute,
  five-second return, no sink fallback or new loopback. integration.py and
  test_frontend.py.
- [ ] Media (3, 4B). Capabilities, artwork preferences, seek, progress and last
  resume, delayed replies, competing owners and bridge players. docs/media.md,
  media_integration.py and fixtures/mpris_player.py.
- [ ] Media volume (3). Test distinct player, stream and shared bus effects,
  retained explicit choices, disconnected streams and ambiguity with working
  transport. media_volume_integration.py and crates/monolith-audio/src/media_volume.rs.
- [ ] Balance (5C). Distinct writable targets, channel ratios and independent
  bases. At position p in [-1,1], multiply left by 1−max(p,0) and right by
  1+min(p,0). Check conflicts, external writes, partial failure, reconnect,
  centre/reset and duplicate pages. docs/balance.md, balance_integration.py,
  test_balance_twins.py.
- [ ] Metering (5A). Share taps, release last lease, RMS/peak hold, clipping,
  gain-relative display, stale frames and smoothing. meter_policy.py,
  meter_pressure_integration.py and test_meter_animation.py.
- [ ] Appearance (4B–6). Names, colours, icon hashes, artwork, fonts, geometry,
  text fallback and cache eviction. assets_integration.py, test_bar_layout.py,
  test_font_and_media_style.py and test_renderer_cache.py.
- [ ] Persistence (6). Keep action-owned records separate from shared TOML.
  Retain missing legacy references, shared balance ownership and host settings.
  Verify fresh per-registration IDs, owner loss and coalesced balance saves.
  docs/configuration.md and action_config_integration.py.
- [ ] Gestures (4B). Replay saved assignments, fractional steps, mode displays
  and page changes. test_frontend.py and test_display_modes.py.
- [ ] Recovery (0E, 4B). Churn registrations and owners, remove devices,
  interrupt commands, kill workers, restart backend and host, verify cleanup
  without repeating uncertain writes. service_lifecycle_integration.py,
  shutdown_integration.py and fixtures/pipewire.conf.
- [ ] Performance (0E, 5A). Measure control latency under slow readers and
  meter pressure, lock contention, idle CPU, memory and redraw suppression.
  meter_pressure_integration.py and test_client_and_render_cache.py.

## Matching regressions

Use docs/media.md for fixed selectors. Require unique declared identity and
desktop metadata when available, exact well-known name only as documented
fallback. Recheck current ownership and capabilities. Never activate a missing
player. Preserve unresolved choices.

For automatic bus selection follow media_volume.rs. Require one player and
one application matching its desktop key (application ID fallback). Traverse
eligible playback streams with cycle detection. Stop each path at its first
sink. Require the same unique virtual bus across streams. Reject hardware,
missing objects, disconnected or divergent paths, and duplicate matches.
Never guess from names, PID or default. Recheck before control and test
that discovery alone leaves gain unchanged.

## Retirement gates

The final deployment supersedes earlier trial status above. Original files remain available.

- [x] Preview read-only, report unsupported, missing and ambiguous records.
- [x] Copy accepted records only, retain originals, document and test rollback.
- [x] Verify migrated fixtures privately with a single controller.
- [x] Obtain permission for installation and a [read-only Deck trial](../../reports/audio-phase-4.md).
- [x] Obtain approval for interactive hardware tests with a single controller.
- [x] Resolve [window-rule collisions and page links](../../reports/audio-preview.md) before another trial.
- [x] Verify Deck behaviour and recovery, then record explicit acceptance.
- [x] Obtain separate permission to disable the old service. Retain rollback
  materials until removal is separately approved.
