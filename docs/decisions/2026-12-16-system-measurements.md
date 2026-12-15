# System readings on persistent surfaces · 16 December 2026

The accepted identity scheme separates a session's lease address from its
persistent selector (§6.2). Keep subscription families and late lookup from
[the existing decision](2026-12-12-subscription-families.md). The Provider
uses kernel device ancestry, driver and channel for sensors, PCI ancestry for
graphics, WWID for disks and logical names for host readings. Paths known to
contain volatile instance numbers are excluded. Identity denotes a device
location for PCI and a logical mount point for filesystems. It makes no
claim about a physical part replaced in the same slot.

The file sampler runs in a shared worker confined to reading /proc and /sys
without execution rights (§5.1, §15). It checks identity around sampling.
The surface rejects a mismatched source and strips internal fields. A rank
selects the reading. Process names are display text only. The bus Integrator
separately observes failed counts while watched.

The existing Manifold plugin automatically negotiates measure. Discovery uses
the same session and explicit host domains as Audio. The dedicated metrics
view permits 2048 results and paginates by 32. The ordinary 50-result budget
hid later groups during the private preview. Launcher presentation and limits
are unchanged. The host grants no bids on this domain. A stored selection
must resolve uniquely again at bind time.

See [protocol](../notes/surface-protocol.md), [baseline](../../reports/system-baseline.md)
and [progress](../notes/system-progress.md).
