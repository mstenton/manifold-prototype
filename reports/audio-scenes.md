# Named audio scenes

`@audio #scenes` previews the current and requested values for named input
and output settings. No scene runs on startup or device connection. This
example is illustrative. No changes were made to your configuration.

```toml
[audio.scenes.Meeting]
"output:manifold_fixture" = { level = 42 }
"input:mf_mic" = { muted = true }
```

Specify 1–16 unique endpoint keys per scene. Use integer percentages from
0 to 100 and boolean mute states. Omitted parameters remain untouched.
A malformed setting disables its whole scene. Missing, ambiguous and
unwritable endpoints remain visible without Apply.

Applying requires confirmation. A preview freezes each live target and
the previous values of the included controls. The worker rechecks every
target and prepares every change before writing. Mutes precede levels and
unmutes come last. PipeWire cannot guarantee atomic writes. After dispatch
the worker checks observed values. The view shows how many targets match
and which values differ. Refresh after any interruption before deciding
whether to act again. No retry or automatic rollback occurs.

Private tests verified two endpoints, rejected a stale second target
before changing the first, and restored both through explicit changes.
The socket test changed 100% to 99% outside a pending confirmation. The
old confirmation failed. A fresh preview allowed 42% and its challenge
could not be reused. Only scenes with a complete preview fitting four
short lines are offered through the hardware protocol.

Profiles, routing, effects, timed changes and automatic restoration remain
outside these controls. A matching scene may have been established by
other software. The display describes observed state only.
