# Phase 0B · native worker confinement · 15 December 2026

**Finding.** The existing §15 Landlock ABI 9 and seccomp model supports native
PipeWire discovery, node control and reading a WirePlumber setting on this host.
Use a per-socket grant and recreate the worker when the socket changes. No
production worker, policy change or new authority is needed for the experiment.

## Reproduce

```sh
cargo build --release -p manifold-integrator-audio --example audio_confinement --features confinement-proof
scripts/audio-private --confinement target/release/examples/audio_confinement
```

The [probe](../crates/integrators/audio/examples/audio_confinement.rs) uses
the real Remote, serve, Codec and Manifest in a disposable environment. The
host starts only private PipeWire and WirePlumber processes. The runner provides
a separate session bus, synthetic sink, temporary configuration, empty home
and disabled hardware monitors. The worker starts with XDG_RUNTIME_DIR alone.
Its first native operation follows confinement. The host uses wpctl only for
readiness and independent verification. No pulse server or MPRIS player is
required in this mode. The ordinary baseline runner remains available.

## Access tested

The one ResolveUnix grant names the existing pipewire-0 socket. The worker
cannot list its runtime directory or connect to a listening sibling or
pipewire-0-manager (both returned PermissionDenied). No TCP ports, write paths,
session environment or other sockets are granted. The five read entries on
this Arch layout are:

- /usr/share/pipewire/client.conf
- /usr/lib/pipewire-0.3/libpipewire-module-protocol-native.so
- /usr/lib/pipewire-0.3/libpipewire-module-metadata.so
- /usr/lib/spa-0.2/support/libspa-support.so
- /usr/lib/libm.so.6

Without libm the SPA support module failed to load. Disable the client-node,
client-device, adapter and session-manager factories before creating the
context to avoid the additional modules in the stock config. The denied scan
of /etc/pipewire/client.conf.d and private service realtime warnings were
nonfatal. Dynamic library locations and configuration vary by distribution.
This proves a sufficient set for this build. Metering will require remeasurement.

Registry discovery found exactly one synthetic sink before policy startup.
Only after WirePlumber started did sm-settings supply node.stream.restore-props.
No separate socket, user state, libwireplumber or bus was needed to read that
value. Writing settings, restoring state and installing rules remain untested.
Two native Props writes on the unique fixture were verified as muted and
unmuted from the host. This fixed test selector is unsuitable for production.
The socket itself carries broad graph authority. Landlock cannot constrain
the protocol to a particular node or a read-only operation.

## Lifecycle and cost

A worker started before the socket existed remained unable to connect after
it appeared. Killing both private services and starting replacements at the
same paths also denied the existing worker access. A fresh worker succeeded.
Forced exit during a request failed that request. The existing Remote restored
access through its restart path. Only read-only checks were retried.

Eleven release runs on Linux 7.3.8-zen1-1-zen with PipeWire 1.6.12. Times
are microseconds. The two startup rows share a start time.

| Interval | Median | Range |
|---|---:|---:|
| Spawn through confined hello | 714 | 632–808 |
| Spawn through sink and settings discovery | 1403 | 1254–1552 |
| Set mute through second sync | 452 | 394–513 |
| Clear mute through second sync | 472 | 453–650 |
| Set mute through host observation | 4595 | 4343–4830 |
| Clear mute through host observation | 4634 | 4356–4826 |
| Replace services through policy readiness | 35367 | 34585–35829 |
| Fresh worker through rediscovery after replacement | 1396 | 1367–1496 |
| Forced exit through supervised rediscovery | 1006485 | 1006290–1006807 |

These runs include the 0C relay and 0E bounded writer. During a preliminary
run under concurrent build load a successful sync was followed by an
unexpected unmuted read. The cause was not isolated. The final probe checks
initial state before the run and waits for independent readback after each
write, without issuing another command. All 22 observations matched. The
observation rows include the cost of launching timeout and wpctl.

Service timing includes a pre-policy probe and initial volume check. Readiness and restart polling
use 10 ms sleeps. The supervisor starts with a one-second delay. Each native
request opens a new connection and uses two sync fences. The sync rows exclude UI,
host readback and ongoing subscriptions, so comparisons to 0A action latency
would be misleading. No performance budget changes follow.

For Phase 1, treat disconnect as a generation boundary. Fail uncertain
commands, invalidate stale values and let a new confined process resolve
current state on demand. Retain bounded backoff for repeated failures. Check
the type of the actual opened grant descriptor before applying a rule in
production. The test uses a private trusted directory and a separate pathname
check, which alone cannot prevent a replacement race. Retest distribution
paths and permissions before deployment.
