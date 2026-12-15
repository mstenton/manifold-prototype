# Read-only migration preview · 15 December 2026

Run `scripts/audio-preview` to examine only top-level JSON files under
StreamController's Flatpak page directory. An optional directory argument
selects fixtures. Output contains ordinal page numbers and classifications.
No labels, identifiers, selectors or property values are printed.

Three pages contained eight action instances across the inventory. Both
endpoint actions retained an active key present among five ordered targets.
The ten endpoint slots and four balance sides have exact node selector
candidates. Both balance records have distinct sides and consistent saved
channel-array lengths. Both inputs need parent device metadata and compound
monitor stream matching. One media action selects the last player and one
uses fixed identity. Both have explicit bus candidates. Four actions carry
gesture assignments. Preserve every page copy separately.

These counts describe records only. No live object was resolved. In
particular, two identical selector values across pages do not authorize
merging controls. Compound selectors, shared balance ownership, icon assets,
custom appearance and host assignments still require migration validation.

No records were copied. A later accepted migration must preserve an exact
backup of each original page and apply only reviewed records to a separate
fixture first. Compare unrelated settings and event assignments before any
deployment. Rollback requires stopping the new controller before reactivating
the original, then restoring the original pages. Keep the old service,
plugin, configuration and artwork until separate retirement approval.

## Staging and rollback

`scripts/audio-stage PAGE REVIEW STAGING_PARENT` writes a new private
directory containing `original.page` (exact bytes) and `candidate.page`.
It never installs the candidate or replaces a source page. Stage outside
the pages directory. The JSON review must contain the page's SHA-256
digest as `sha256` and an `actions` array in the preview's traversal order.
Every audio instance must have `accepted` set to true, its new `domain`
and reviewed action `settings`. Supply one opaque selector per target from
an actual Bind result. For outputs supply `order` with all original keys.
A changed page, unreviewed action, ambiguous output, duplicate target,
missing gesture conversion or incompatible selector stops staging.

The operator reviews any dial and gesture conversions. A microphone needs
a separate playback selector. An explicit media bus requires a reviewed `bus` selector from
the virtual outputs in the `buses` domain. Missing choices block staging. Never activate a candidate while the previous controller is
running. Discarding an uninstalled candidate leaves the original in place.
The private test staged duplicate output instances, resolved both through
the daemon, rejected a modified page and proved byte-for-byte restoration
of its synthetic original. Installed pages have never been staged.

## Exact migration identities

The approved live inspection found virtual flags in full node information
and application properties on the owning PipeWire client. Both saved media
buses matched one virtual sink each. Both input profiles had unique
parent device matches. The monitoring stream needed its client name and
binary plus media and node name. New surface domains require these complete
tuples or the player's desktop entry and identity. The node worker exports
only an opaque tuple digest. Current serial and generation are still
checked separately. A missing property leaves the relationship unresolved.

Explicit imported pair declarations use `imported-pairs-v1.json` in the
daemon balance state directory. User configuration takes precedence.
A record alone never creates a declaration. Original settings are preserved.

## Installed copies and recovery

Two of the three original pages contained all eight audio instances.
The approved migration produced separate Manifold 1 and Manifold 3 copies.
Each retained four dial positions, the original output order and active
entry, custom names, percentage steps and host gesture assignments.
The two identical stereo pairs use one imported record. No balance
restore ran. Microphone metering remains opt-in. Appearance and artwork
preferences are not fully transferred.

The installed host loaded the eight new actions. Both copies were selected
through StreamController and the first copy reselected. All twenty binding
checks resolved before and after restarting Manifold. The host opened a
new socket after the restart. Hashes of all original pages matched.
StreamController logged a page settings UI error on the original and
migrated pages. Successful page switches do not establish physical
gesture acceptance. The startup default still points to an original page.

The private backup directory under Manifold state contains original bytes,
review files, candidate copies, release hashes and the previous daemon.
Run its `restore-controller --check` to verify original pages and host
reachability. Running `restore-controller` switches to the corresponding
original before enabling the old service. The separate `rollback.sh`
restores the pre-installation daemon after verifying deployed file hashes.
Keep the rollback material. Only the check mode was used during migration.

## Trial stopped after dial failure

The host's foreground-window rule reselected the original page while its
controller was stopped. The original and the copy had the same rule and
the host used the first match. A copied page link also retained an
original audio destination. The cached Manifold page kept its socket
because the host only ticks visible actions. A frontend regression now
simulates hiding a cached page without a final tick. The plugin checks
visibility while it has a binding and releases hidden demand.

The previous service was restored and remains enabled. Both migrated
copies were archived outside the host page directory. After restarting
StreamController, logs confirmed four original actions and the Manifold
socket had no Deck connection. The original page's saved balance position
subsequently differed from the trial backup. Preserve the newer value.
The restore helper intentionally refuses changed originals. Do not reuse
the old pair record or page hashes without reviewing them.

Future trials need a separate page with no inherited window rules and no
links into the old audio controls. Explicitly verify host page routing
and hardware behaviour before retirement. The StreamController integration
is an optional client. Native audio discovery, actions, settings, metering
and balance do not require the plugin.

## Final cutover after the failed trial

This supersedes the earlier trial and its restore instructions.
While StreamController was closed, the installer exchanged each active
audio page with its reviewed copy at the same path using renameat2.
The two original files were verified byte for byte in the private backup.
No competing rule or stale page link remained. The third page and
the user-owned default-page settings were untouched. Both old positions
round to zero at Manifold's thousandth-percent precision. The previous
controller remains available for rollback.

The host started with the migrated default. Switching to the other audio
page and back retained one Manifold connection. The eight migrated dial
actions also passed the installed StreamController event dispatcher with
simulated turns and a mocked command bridge in a private home. The user
then confirmed physical dials worked. MonolithAudio was disabled at login
and verified inactive. Its files were retained.

The installation-specific recovery command is
`~/.local/state/manifold/audio-backup.6ZG5yvyf/deck-switch --restore`.
Use `--check` to inspect the active page set without changing it. The
exchange keeps both sets of pages, including subsequent edits. Check mode
passed after cutover. A second rollback was not performed on the accepted
deployment. The older binary rollback helper predates the launcher upgrade.

The installed workspace passed 1,165 tests with 21 ignored and strict
all-target Clippy. All six simulated frontend tests passed.
