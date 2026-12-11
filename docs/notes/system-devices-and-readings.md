# System: devices, and the readings of them

Governs §4 (Provider and Integrator), §6.2 (leases), §10.5 (live cards) and
§13.3 (relations). No boundary changed; nothing here reverses a decision.

## The shape

The System Provider used to list five fixed cards, all live. It now lists two
kinds of thing:

- **Devices**: the processor, each GPU, memory, each disk, each network
  interface, each battery. Static cards (a name and one line). **These are the
  default listing**, so opening `@system` says what the machine *is*.
- **Readings**: what can be watched of a device. Live cards, as before. They
  join the list when something is typed (`temp` is every temperature the
  machine has, `gpu fan` is one card) or when a Modifier asks for them.

A device offers its readings as **Related** (§13.3), and a reading offers its
device back, so each is one selection from the other. Opening the CPU shows
CPU usage, load, temperature (each sensor), frequency, live.

### Modifiers

`#cpu #gpu #memory #storage #network #battery` name a part and everything
watched of it. `#usage #temperature #frequency #power #fan #traffic` name a
quantity and leave the devices out. `#device` and `#reading` pick a side.
Classes are alternatives, quantities are alternatives, and the two groups
intersect (`#gpu #temperature` is the GPU's temperatures).

Asking for anything, or typing anything, shows readings. Asking for nothing
and typing nothing shows devices alone.

## How the two roles agree

Core only grants a lease for a subscription the Integrator registered at
construction (`Core::new`), so per-sensor subscriptions have to be enumerated
up front. The Integrator looks once (`SystemIntegrator::at`) and serves
`system.<kind>/<which>`: `system.temp/hwmon3/temp1`, `system.net/wlp9s0`.

The Provider discovers the same machine for its own reasons (names, facts,
which sensor belongs to which device) and writes the same names. Neither crate
knows the other (§5.2), so **the agreement is a convention checked by a test**
(`core/tests/system.rs`, `the_roles_agree_on_every_name…`): on this machine and
on a fixture with one of everything, every card's subscription is served and
every per-thing subscription served has a card. That is the whole coupling and
it is not enforced by the build. If a second Integrator ever serves these
names, this wants to be a type in `vocab`.

## What was measured

Release build, this machine (7 devices, 34 readings):

| | cost |
|---|---|
| discovering the machine (`Inventory::discover`) | 2.8 ms median, 3.9 ms worst |
| one search against what was discovered | 26 µs |

Discovery runs on the first search and again at most every 60 s, so a keystroke
never pays it twice in a session of seconds. 2.8 ms inside one keystroke is
within §1.2; it is not free, and the `pci.ids` scan (a 1.7 MB file, read to name
two GPUs) is most of it. If it matters, discover in `Provider::initialize` on
the Provider's own thread.

The integrator reads each subscription **once per tick however many leases hold
it**. Before, each lease read it, which for a history-keeping reading would have
drawn a graph twice as fast with two cards on it.

## Things that are true and not obvious

- A hwmon chip is attached to a device by what it hangs off: the CPU by its
  chip name, a GPU by sharing the PCI device with its DRM card (a canonical
  path comparison), an NVMe disk by controller name, a SATA disk by the block
  device inside it. Anything else (ACPI zones, a motherboard's WMI sensors, an
  AIO cooler on USB) stands alone as class `other` and is found by searching,
  not through a device. On this machine that is 12 of 34 readings.
- Power is only a reading where a limit exists to be a fraction of
  (`power*_cap`, `_cap_max`, `_max`). The integrated GPU reports power with no
  limit, so it has no power card.
- Interfaces are hardware only (a `device` link behind them), so bridges, veth
  and tunnels are not listed. A VPN tunnel is therefore not a device either.
- Related cards now keep the order their Provider resolved them in until
  something is typed (§13.3): without that the readings would have been sorted
  by name length, so "CPU load" before "CPU usage".

## Not built

- **NVIDIA.** The proprietary driver exposes nothing under `sysfs` that is a
  load or a memory figure. Reading it means a program (`nvidia-smi`) or NVML,
  which is an Integrator's, and it was not written without a machine to test it
  on. An NVIDIA card is listed as a device with its name from `pci.ids`, and has
  no usage reading.
- **Disk fill.** Used and free space needs `statvfs`, which `std` does not have.
- **Per-core usage and per-core frequency**; only the aggregate.
- **Hotplug.** A battery or network card that appears is noticed within 60 s as
  a *card*, but the Integrator enumerated its subscriptions at construction, so
  a reading of it would not be served until the next start.
- **Names for the stray sensors.** `iwlwifi 1 temp1` and `r8169 0 800:00 temp1`
  are the chip names with punctuation taken out. They are findable and ugly.

## Not looked at

The cards were asserted by tests and listed in text, but **not looked at in the
real launcher**: how a device card's single line sits, whether the Related
section of fifteen live cards reads well, and what `GPU 2 temperature · edge`
looks like in a row. Add to `visuals-to-revisit.md` once seen.
