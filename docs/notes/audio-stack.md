# Manifold Audio Stack

## 1. Objective

Manifold owns audio discovery, presentation, control and explicitly configured audio policy. It replaces its existing audio implementation and `monolith-audio`, then expands into comprehensive Linux audio management.

Audio becomes a first-class demonstration of Manifold's capabilities across launchers, persistent hardware Frontends, live Cards, typed Actions, graph relationships and confined Integrators.

### Principles

- One system, multiple confined processes.
- One authoritative implementation of audio behaviour.
- Native, event-driven integration wherever possible.
- Stable identity across sessions and reconnections.
- Explicit user intent for changes to audio behaviour.
- Demand-driven resource consumption.
- Ordinary audio remains operational when Manifold fails.
- Every feature works through Manifold's existing model or a documented, evidence-backed extension.

---

## 2. Agent execution and context efficiency

Maintain this roadmap as `docs/notes/audio-stack.md`. Keep the roadmap stable and execution state separate.

### Working documents

| Document | Purpose |
|---|---|
| `audio-stack.md` | Architecture, phases, constraints and acceptance gates |
| `audio-progress.md` | Current phase, completed work, measurements and next task |
| `audio-parity.md` | MonolithAudio migration and acceptance checklist |
| `docs/decisions/` | Permanent architectural decisions |

Create additional technical notes only when a substantial investigation requires one. Link to evidence instead of duplicating it.

### Agent startup

Every new session should:

1. Read `CLAUDE.md` and the foundation index.
2. Read `audio-progress.md`.
3. Read the relevant phase and shared constraints in this roadmap.
4. Load only the foundation sections, source files and MonolithAudio documentation relevant to the current task.
5. Inspect repository status and recent relevant commits.
6. Continue from the recorded next task.

Read §5 before proposing changes and §16 before introducing mechanisms.

### Context management

- Never routinely load the entire foundation, MonolithAudio history or completed phase documentation.
- Search before reading large files.
- Prefer targeted source ranges and individual test cases.
- Treat existing implementation and tests as evidence. Avoid reproducing them in planning documents.
- Keep command output bounded. Report failing assertions and relevant diagnostics.
- Retain detailed measurements in reports and summarise their conclusions in progress.
- Avoid speculative abstractions, unused protocol variants and scaffolding for distant phases.
- Use focused tests during development and the complete applicable suite at phase boundaries.
- Avoid repeated audits of completed work unless dependencies or evidence change.
- Complete independent work within the active phase without requesting routine confirmation.

### Progress format

Keep the active handoff approximately 300–500 words, excluding links and compact measurement tables.

```text
Current phase
Current task
Last completed commit
Verified behaviour
Measurements and regressions
Outstanding blockers
Decisions and evidence
Next task
Relevant files
Required approval gate
```

Replace obsolete handoff information. Preserve historical evidence through commits, decisions and reports.

Each phase must be independently resumable without requiring the previous conversation.

---

## 3. Architecture

### Scope

Introduce `@audio` as a dedicated Scope.

It absorbs System's audio outputs and the Players Provider. System temporarily displays no audio devices.

A future status or System implementation may expose Audio Items through declared References under §8.4. It may never directly call the Audio Provider.

Record the reversal of `1b37b56` in a dated decision file, with evidence and the corresponding foundation update in the same commit.

### Component ownership

| Component | Responsibility |
|---|---|
| `integrators/pipewire` | Native graph, devices, nodes, streams, links, levels, defaults, profiles, ports, clock and meters |
| `integrators/wireplumber` | Supported settings, policy discovery and later rule management |
| `integrators/mpris` | Player discovery, transport, capabilities, metadata and progress |
| `providers/audio` | Compose audio information into Items, relationships, qualifiers and Cards |
| Adapters | Declare reusable Actions according to capabilities |
| `protocols` | Typed, serialisable requests, responses and shared facts |
| Core | Existing resolution, invocation, identity, leases and presentation responsibilities |
| Frontends | Rendering, interaction, gestures and presentation preferences |

PipeWire and WirePlumber operate inside confined workers managed by `manifold-daemon`.

MPRIS remains in-process while it requires session bus access. Reconsider confinement when it can be achieved without broadening permissions.

Only Integrators understand external programs, protocols, backend property names or connections.

### Adapters

Introduce or extend shape-based Adapters as their capabilities become available.

| Adapter | Responsibility |
|---|---|
| `level` | Absolute and relative level adjustment |
| `mute` | Mute, unmute and toggle |
| `default` | Preferred device selection |
| `media` | Transport and playback controls |
| `move` | Explicit destination changes |
| `choose` | Profile, port and other enumerated choices |
| `balance` | Coordinated adjustment of an explicitly declared pair |

Reuse existing capabilities wherever possible. Introduce additional Adapters only when an independent actionable shape exists.

Provider and Adapter crates remain independent under §5.2.

---

## 4. Audio model

### Identity

Separate three concepts from the beginning.

| Identity | Lifetime |
|---|---|
| Persistent selector | Saved user intent across sessions |
| Live object | Current backend object within a connection generation |
| Manifold Item | Discoverable and actionable subject |

Persistent selectors must never depend solely on PipeWire object IDs, process IDs, transient bus owners or display names.

Allow session-only identities when reliable persistence is impossible. Do not offer permanent bindings for objects that cannot be safely rebound.

Retain missing saved relationships.

### Initial protocol vocabulary

Use typed, serde-compatible structures. Refine their exact fields as the implementation proves requirements.

```rust
struct DeviceKey(String);
struct NodeKey(String);
struct StreamKey(String);
struct PlayerKey(String);

enum AudioTarget {
    Device(DeviceKey),
    Node(NodeKey),
    Stream(StreamKey),
}

enum NodeClass {
    Output,
    Input,
    Playback,
    Capture,
}

enum Resolution<T> {
    Resolved(T),
    Missing,
    Ambiguous,
    Unavailable,
}

struct Level {
    milli_percent: u32,
    muted: bool,
}

struct Choice {
    id: String,
    label: String,
    active: bool,
    available: bool,
}
```

Represent 100% as 100,000 milli-percent. Use signed fixed-point values for relative changes.

Keep backend-specific gain conversions inside Integrators.

Model devices, nodes, streams, players and relationships independently. A virtual bus is a capability or facet of an appropriate object.

### Commands

Provide typed commands incrementally.

```rust
enum AudioCommand {
    SetLevel(u32),
    StepLevel(i32),
    SetMute(bool),
    ToggleMute,
    MakeDefault,
    MoveTo(NodeKey),
    SetProfile(String),
    SetPort(String),
}

struct AudioRequest {
    target: AudioTarget,
    command: AudioCommand,
}
```

Add invocation-time identity and freshness validation through the existing request and premise mechanisms.

### Capabilities

Represent independently:

- Readable and writable levels.
- Mute support.
- Default selection.
- Available profiles and ports.
- Playback and capture roles.
- Movability.
- Meter availability.
- Media transport operations.
- Channel configuration.
- Persistent binding eligibility.

Expose unsupported and unavailable operations through §11 availability semantics.

### Graph relationships

Support read-only graph discovery from the beginning.

Distinguish:

- Physical devices and exposed nodes.
- Applications and their streams.
- Direct connections and downstream destinations.
- Requested and observed routing.
- Configured and effective defaults.
- Virtual endpoints and physical hardware.
- Player associations and independently selected volume targets.

Support multiple destinations and intermediate processing nodes.

Backend graph traversal belongs in Integrators. Provider relationships exposed to Manifold remain explicit and respect §13.3 and §15.

### Volume semantics

- Preserve fractional dial adjustments.
- Preserve existing channel proportions during ordinary adjustment.
- Keep mute independent of gain.
- Default to a 100% amplification ceiling.
- Represent externally amplified levels without silently reducing them.
- Preserve existing five-percentage-point Manifold adjustments in Phase 1.
- Make future amplification settings explicit.
- Validate requested values against current capabilities.

---

## 5. Audio Scope and discovery

Introduce qualifiers incrementally as their underlying capabilities land.

| Qualifier | Contents | Phase |
|---|---|---|
| `#outputs` | Physical and virtual playback destinations | 1 |
| `#players` | Available media players | 1 |
| `#playing` | Currently playing media | 1 |
| `#inputs` | Microphones and capture sources | 2 |
| `#streams` | Individual playback and capture streams | 2 |
| `#apps` | Applications grouped across streams | 2 |
| `#devices` | Hardware, profiles and ports | 2 |
| `#recording` | Active capture clients | 2 |
| `#buses` | Existing logical audio buses | 2 |
| `#diagnostics` | Health, identity and connection information | 2 |
| `#balance` | Saved two-target balance controls | 5 |
| `#settings` | Supported preferences and policies | 7 |
| `#routes` | Connections and routing management | 8 |
| `#effects` | Available processing chains | 8 |
| `#scenes` | Saved audio configurations | 9 |

Qualifiers are overlapping views of shared Items.

Support ordinary Manifold queries such as:

```text
@audio
@audio #outputs headphones
@audio #inputs microphone
@audio #apps firefox
@audio #playing
@audio #recording
@audio #buses music
@audio #devices scarlett
```

Use containers for natural child relationships under §8.2, References for distinct related subjects, and typed arguments under §11.3.

All Cards must remain text-safe, preserve their interaction anchor and reserve space for live values.

Reuse existing gauge, status, picture and bound-slot capabilities before proposing new presentation mechanisms.

---

## 6. Resource management and reliability

### Lifetimes

| Lifetime | Examples |
|---|---|
| Request | Inventory, capability lookup, diagnostics |
| Visible lease | Live level, playback progress, activity meter |
| Saved configuration | Binding, preference, appearance |
| Explicit persistent policy | Automatic routing, balance restoration, device preferences |

Preserve §6.2 for discovery and visible subscriptions.

Persistent policies require a separate ownership decision under §6, §15 and §16. Prefer existing backend policy mechanisms where suitable.

A saved preference alone must never create permanent background activity.

### Event transport

| Traffic | Required behaviour |
|---|---|
| Commands and replies | Reliable, correlated and bounded |
| Graph changes | Ordered or recoverable through resynchronisation |
| Volume and mute | Latest observed state |
| Playback progress | Timestamped state with local interpolation |
| Meters | Replaceable, bounded samples |

Requirements:

- Separate control responsiveness from high-rate updates.
- Coalesce obsolete values and suppress unchanged state.
- Never hold shared state locks across transport waits.
- Avoid circular dependencies between event handling and request processing.
- Bound queues, response times and pending work.
- Share underlying subscriptions across interested consumers.
- Release resources when the final consumer disappears.
- Recover from worker failure and backend reconnection.
- Invalidate stale live identities across connection generations.
- Never automatically replay uncertain relative changes or toggles.
- Keep raw audio out of the ordinary Frontend protocol.

### Measurements

Establish Phase 0 baselines and measure every subsequent phase.

- Warm and cold first frame under §1.2.
- Keystroke latency.
- Idle CPU and wake-ups.
- Resident memory.
- Worker startup and recovery.
- Command response latency, including under event pressure.
- Subscription count and cleanup.
- Meter transport and redraw cost when applicable.

Preserve the existing 40 ms warm and 100 ms cold first-frame limits. Establish remaining budgets from Phase 0 measurements.

Document regressions before advancing.

---

## 7. Implementation phases

### Phase 0 — Prove the architecture

**Goal:** Resolve confinement, transport, identity and concurrency risks before replacing working functionality.

#### 0A. Baseline and parity inventory

- Record existing Manifold behaviour and performance.
- Create the MonolithAudio parity checklist.
- Identify reusable matching rules, regression fixtures and failure cases.
- Document existing launch aliases, saved bindings and action identities.
- Establish private PipeWire, WirePlumber and D-Bus test environments.

#### 0B. Worker confinement

Prove native PipeWire access through the narrowest permitted socket grant.

Test:

- Discovery and control.
- Denial of unrelated runtime sockets.
- Missing socket at startup.
- Socket replacement and backend restart.
- Worker termination and recreation.
- Required filesystem and runtime permissions.
- Separate WirePlumber access requirements.

Never grant all of `$XDG_RUNTIME_DIR`.

If reconnection requires worker recreation, measure and document that approach.

#### 0C. Worker live values

Extend the existing invalidation-only worker relay to support typed live values.

Prove bounded delivery, cancellation, subscription sharing, resynchronisation and independent command responsiveness.

Reuse the existing Integrator event and lease model wherever possible.

#### 0D. Concurrent Frontends

Prove that a launcher and persistent hardware Frontend can coexist without interfering with each other's selection, leases, environment or session lifecycle.

Investigate daemon reset and concurrent session behaviour under §15.

#### 0E. Pressure and recovery

Reproduce relevant MonolithAudio failure conditions privately.

- Rapid page switching.
- Repeated registration and release.
- Slow consumers.
- Delayed MPRIS responses.
- Ownership churn.
- Worker failure during invocation.
- Backend restart.
- Device removal and replacement.
- High-rate event pressure.
- Concurrent controls and subscriptions.

#### Acceptance gate

Produce a concise findings report covering feasibility, measurements, required boundary changes and recommended implementation.

**Stop for review before Phase 1.**

---

### Phase 1 — Native audio and Manifold parity

**Goal:** Replace the existing audio implementation without losing functionality.

- Record the decision establishing `@audio`.
- Implement native PipeWire output discovery and controls.
- Introduce the foundational identity, capability and graph types.
- Compose PipeWire and existing MPRIS information through Audio Provider.
- Provide `#outputs`, `#players` and `#playing`.
- Introduce level, mute and default capabilities.
- Preserve existing media transport.
- Support live level and mute updates.
- Preserve failure isolation between audio sources.

Maintain compatibility with:

- The `v` preset.
- Legacy `outputs` and `players` launches.
- Existing `@system #audio` entry points.
- Existing player visibility in global queries.
- Existing exclusion of audio outputs from ordinary global queries.
- Existing saved identifiers and action bindings where safely possible.

Resolve legacy entry points through canonical query handling.

Remove the pactl Integrator, System audio implementation, Players Provider and redundant output-specific code once replacements pass.

**Acceptance:** Existing functionality, compatibility tests, §17 conformance and performance budgets remain green. System contains no direct audio implementation.

---

### Phase 2 — Everyday audio management

**Goal:** Make Manifold a comprehensive everyday mixer and device manager.

#### Devices and streams

- Inputs and outputs.
- Individual playback and capture streams.
- Application grouping with inspectable constituent streams.
- Existing virtual bus discovery and controls.
- Device profiles and ports as children.
- Configured and effective default visibility.
- Explicit stream movement.
- Typed absolute and relative levels.
- Per-application volume and mute.
- Safe coordinated group adjustments.
- Input and output cycling through user-defined lists.
- Pins and stable saved selectors.

Cycling changes the controlled target unless the user explicitly invokes default selection or routing.

#### Recording visibility

Expose active capture applications, selected sources, capture-stream mute and source mute.

Identify internal meters, monitoring clients and known probes separately.

Avoid claiming that capture activity proves recording to storage.

#### Basic diagnostics

Explain:

- Missing or ambiguous identities.
- Unavailable controls.
- Active profiles.
- Stream destinations.
- Shared bus effects.
- Current capture clients.
- Failed binding resolution.
- Backend availability.

**Acceptance:** Hotplug, profile replacement, multi-stream applications, missing bindings and destination changes work without accidental reassignment.

---

### Phase 3 — Media and audio relationships

**Goal:** Present coherent media controls while preserving independent control subjects.

Extend MPRIS with:

- Metadata and transport capability discovery.
- Playback progress.
- Seek notifications.
- Artwork and existing artwork preferences.
- Local progress interpolation.
- Last-started or resumed player selection.

Preserve MonolithAudio's safe matching behaviour.

- Prefer unique declared application and desktop identities.
- Use graph evidence for associated streams and buses.
- Reject ambiguous automatic matches.
- Never infer a target from a display name, incidental process identity or default output.
- Retain explicit saved volume-target selections.
- Revalidate relationships before control.

Distinguish three volume targets.

| Target | Effect |
|---|---|
| Player | Player-native volume |
| Stream | Individual playback stream |
| Bus | All audio using the selected bus |

Expose the affected target clearly.

An ambiguous volume association leaves valid transport controls available.

Use declared References for independent subjects. Document any composite subject mechanism required by §5.13 and §13.3.

Last-playing selection must preserve missing and ambiguous states. Any activity tracking beyond visible leases requires explicit ownership under §6.2.

**Acceptance:** Multiple players, browser streams, bridge players, shared buses, disappearing players, stale progress and ambiguous associations are covered by private regression tests.

---

### Phase 4 — General Stream Deck Frontend

**Goal:** Establish reusable Manifold hardware Frontend support, with Audio as its first substantial consumer.

#### 4A. Protocol proposal

Design a general protocol supporting:

- Persistent Item resolution.
- Card watching.
- Action and Control discovery.
- Invocation by stable identity.
- Typed arguments.
- Availability and failure reasons.
- Explicit lease release.
- Reconnection and binding resolution.
- Concurrent independent Frontends.
- Version negotiation and bounded messages.
- Capability discovery for optional presentation features.

Preserve Core's authentication, session isolation and permission boundaries.

The protocol must also be suitable for future workspace, application, notification and pinned Item controls.

**Stop for protocol approval before implementation.**

#### 4B. Basic Frontend

Implement StreamController integration with:

- Output, input and media controls.
- Ordered input and output cycling.
- Action-owned persistent bindings.
- Custom gesture mappings.
- Independent names, colours and icons.
- Configurable fractional dial steps.
- Progress and artwork.
- Temporary parameter displays.
- Offline and unavailable states.
- Page lifecycle cleanup.
- Automatic reconnection.

The Frontend stores presentation and interaction preferences. Rust retains target resolution, validation and audio behaviour.

The Frontend never interprets backend-specific identifiers or protocols.

**Acceptance:** Page changes, reconnects, duplicate bindings and simultaneous launcher use preserve independent controls and release unused resources.

---

### Phase 5 — Metering, monitoring and balance

#### 5A. Metering

Design and measure the high-rate path before implementation.

Reuse existing gauge capabilities where appropriate. Record a boundary decision if a new transport or presentation mechanism becomes necessary.

Implement:

- On-demand RMS and peak measurement.
- Independent microphone metering.
- Shared taps for identical targets.
- Proportional volume-contained activity display.
- Peak hold and clipping indication.
- Optional clipping latch and reset.
- Frontend-side smoothing and animation.
- Stale-sample handling.
- Redraw suppression for unchanged output.
- Immediate release of unused taps.

Keep signal measurement independent of presentation preferences.

No recording, retained audio samples or automatic monitoring routes.

#### 5B. Input monitoring controls

Port existing monitoring behaviour.

- Explicitly selected existing playback stream.
- Independent microphone and monitoring controls.
- Temporary monitoring mode.
- Five-second idle return by default.
- Correct mute behaviour for the active parameter.
- No fallback to a shared sink.
- No automatic loopback creation.

#### 5C. Two-target balance

Document persistent ownership and restoration semantics before implementation.

Preserve:

- Independent base levels.
- Existing attenuation curve.
- Two distinct writable targets.
- Missing relationship retention.
- Overlap and conflict rejection.
- External adjustment handling.
- Restart and reconnection behaviour.
- Centre and reset actions.
- Duplicate Deck page handling.

Validate both targets before either write. Report partial failures explicitly and reconcile observed state.

Keep two-target balance separate from ordinary stereo channel balance.

**Acceptance:** Meter pressure cannot obstruct controls. No hidden taps remain. Balance survives supported lifecycle transitions without changing unrelated targets.

---

### Phase 6 — Migration and MonolithAudio retirement

**Goal:** Establish accepted replacement parity and a reversible transition.

Maintain a capability-by-capability checklist.

| Area | Required coverage |
|---|---|
| Outputs | Cycling, mute, levels, independent bindings |
| Inputs | Capture and monitoring controls |
| Media | Transport, metadata, artwork, progress and last-playing |
| Media volume | Safe association and explicit bus selection |
| Balance | Independent bases, overlap handling and restoration |
| Metering | RMS, peak, clipping, smoothing and cleanup |
| Appearance | Names, icons, colours, fonts and geometry |
| Persistence | Action-owned records and legacy relationships |
| Gestures | Existing assignments and custom mappings |
| Recovery | Reconnection, page changes, host and service loss |
| Performance | Responsiveness, idle resources and redraw behaviour |

Record each capability as preserved, improved, deliberately changed and accepted, or outstanding.

#### Migration procedure

1. Inventory existing bindings and configuration.
2. Produce a read-only migration preview.
3. Identify unsupported, missing and ambiguous relationships.
4. Copy accepted records into the new ownership model.
5. Preserve original configuration and document rollback.
6. Verify privately with migrated fixtures.
7. Obtain permission for installation and real hardware testing.
8. Validate real Deck behaviour, including recovery and page switching.
9. Obtain explicit user acceptance.
10. Obtain separate permission to disable the old service.
11. Retain rollback materials until removal is approved.

Only one implementation may control audio during testing.

Keep `~/Projects/MonolithAudio` read-only throughout.

**Acceptance:** Real hardware parity is explicitly accepted and rollback remains available. Private test success alone cannot retire the old service.

---

### Phase 7 — Audio settings and preferences

**Goal:** Expose supported audio settings and deliberately configured policies.

Introduce WirePlumber setting discovery and typed controls.

Investigate and expose supported capabilities for:

- Headset profile switching.
- Pause on unplug.
- Auto-mute behaviour.
- Ducking.
- Mono playback.
- Saved defaults.
- Preferred device ordering.
- Bluetooth profiles and codecs.
- Channel linking and independent levels.
- Stereo balance and channel remapping.
- Per-device level limits.
- Explicit amplification preferences.

Distinguish native settings from behaviour requiring policy configuration or signal processing. Defer unsupported mechanisms to their appropriate later phase.

Provide current, configured and default values where available.

Include reset actions and clear explanations of persistence.

Prefer backend-owned settings and policies. Any Manifold-owned persistent activity requires its own documented decision.

**Acceptance:** Unsupported operations remain unavailable with reasons. Reset and persistence behaviour are verified against private instances.

---

### Phase 8 — Advanced graph management

**Goal:** Deliberately expand from controlling existing audio objects into creating and managing audio topology.

Record the decision lifting the earlier restrictions before implementing graph creation or automatic routing.

Deliver incrementally:

1. Read-only signal-path inspection.
2. Virtual bus creation and lifecycle.
3. Virtual bus templates.
4. Explicit graph link management.
5. Application-specific preferred destinations.
6. Role-based routing.
7. Persistent routing rules.
8. Ducking relationships.
9. Effect-chain discovery, selection and bypass.
10. Sample rate, quantum and buffer configuration.
11. Advanced channel mapping and accessibility processing.

Requirements:

- Preview intended graph changes.
- Detect conflicting relationships and feedback risks.
- Clearly identify shared destinations.
- Preserve unrelated user configuration.
- Write only Manifold-owned configuration files.
- Support removal and rollback of Manifold-managed changes.
- Explain disruptive operations before invocation.
- Keep ordinary audio operational after Manifold failure.
- Never silently replace an existing user-created bus or rule.

**Acceptance:** Creation, modification, recovery and removal are verified privately, including coexistence with externally managed topology.

---

### Phase 9 — Scenes, automation and advanced diagnostics

**Goal:** Build optional higher-level workflows on the proven control and policy model.

#### Scenes

Support named configurations such as Gaming, Meeting, Music, Speakers and Streaming.

Scenes may include selected devices, levels, mute states, profiles, balance positions, destinations and supported effects.

Provide:

- Explicit inclusion of individual settings.
- Preview of changes.
- Missing-target reporting.
- Partial application reporting.
- Current-state reconciliation.
- Restoration where safely supported.

Do not promise atomic application across independent backend operations.

#### Temporary controls

- Temporary attenuation.
- Time-limited audio preferences.
- Push-to-talk.
- Push-to-mute.
- Temporary communication modes.
- Restore preferred output.
- Reset selected controls to configured values.

Restoration must respect subsequent external changes.

#### Optional automation

- Device connection policies.
- Application-specific preferences.
- Role-based behaviours.
- Explicitly configured window-context audio controls.
- Optional focus-driven policies, disabled by default.

Any background automation must have an identifiable owner, explicit enablement, bounded resource use and a clear disable path.

#### Advanced diagnostics

- Signal-path inspection.
- Device connection history.
- Audio latency and underrun information.
- Clock and configuration diagnostics.
- Policy conflict explanations.
- Binding-resolution evidence.
- Active resource and subscription diagnostics.

Keep historical collection opt-in and bounded.

**Acceptance:** Automation remains optional, inspectable and reversible. Manual control remains independently usable.

---

## 8. Safety and operating rules

These apply throughout every phase.

### Identity and control

- Never guess a target.
- Reject ambiguous resolution.
- Preserve missing saved relationships.
- Recheck identity, capability and relevant premises before writing.
- Never silently redirect an outstanding command.
- Never automatically replay an uncertain toggle or relative adjustment.
- Explain unavailable operations.
- Distinguish observing a relationship from permission to modify it.

### Routing and configuration

- Existing virtual endpoints may be discovered and controlled immediately.
- Explicit movement of an existing stream is permitted from Phase 2.
- Creation of virtual endpoints, automatic routing, persistent routing rules and arbitrary graph modification remain prohibited until Phase 8.
- Supported backend settings may be exposed in Phase 7 after their individual effects are established.
- Never edit user-owned configuration files.
- Migration copies existing records and preserves originals.

### Environment

- Use isolated PipeWire, WirePlumber, D-Bus, configuration and asset environments for testing.
- Never launch MonolithAudio against the real session during development tests.
- Never change real volume, routing, settings or playback without permission.
- Ask before installation, live service restart, disabling or removal.
- Never run two competing audio controllers during testing.
- Preserve unrelated services, plugins and user settings.

### Architecture

- Only Integrators hold external connections.
- Providers and Adapters never depend on one another.
- Adapters are named by shape.
- Core remains independent of backend-specific knowledge.
- Frontends never implement target matching or audio policy.
- Visible leases end when their consumers disappear.
- Persistent behaviour requires explicit ownership.
- All boundary changes carry a decision file, supporting evidence and the relevant foundation update.

---

## 9. Testing and completion criteria

Every phase ends with the applicable:

- Unit tests.
- Private integration tests.
- Failure and recovery tests.
- Identity and ambiguity regressions.
- Subscription lifecycle tests.
- Performance measurements.
- Terminal Frontend and text-safe verification.
- Relevant §17 conformance tests.
- Formatting, strict Clippy and workspace tests.
- Updated progress and parity records.

Retain regression coverage for historical MonolithAudio failures, particularly lock contention, event backpressure, stale identity, page switching and overlapping registrations.

### Commit discipline

- One logical change per commit.
- Stage files explicitly by name.
- Cite relevant foundation sections.
- Keep refactoring separate from feature changes.
- Commit decisions alongside their evidence.
- Leave completed phases green and committed.
- Record incomplete work and concrete blockers accurately.

### Approval gates

Stop only at the following planned decision points or when a genuine blocker requires user input.

| Gate | Required decision |
|---|---|
| Phase 0 | Architecture feasibility and worker model |
| Phase 4A | General Stream Deck protocol |
| Phase 5 | Any necessary new persistent ownership or high-rate transport boundary |
| Phase 6 | Installation, real hardware acceptance and retirement |
| Phase 8 | Deliberate expansion into graph creation and automatic routing |
| Any phase | Live system changes or unresolved foundation conflicts |

### Definition of success

Manifold provides a coherent audio system across its ordinary Frontends and Stream Deck, safely replaces MonolithAudio, preserves existing user workflows, and supports advanced audio management without compromising the foundation, responsiveness or ordinary operation of the underlying audio system.

The immediate implementation task is **Phase 0A — baseline measurements, compatibility inventory and the MonolithAudio parity checklist**.

