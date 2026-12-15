# A surface may create and forget a balance pair

16 December 2026 · §4.1, §6.2, §10.3

A pair used to exist only if the user's configuration (or a migration) declared
it, so a Frontend could list pairs but never make one. The old Monolith plugin
let the person pick two outputs; that is the behaviour people expect, and
editing a configuration file to get it was a regression.

The audio Adapter offers `balance-pair` on any output, with a second output as
its Selection argument. The Integrator validates the two keys exactly as
creation already does (distinct, writable stereo, no overlap, no boosted base),
writes `declared-pairs-v1.json` under the state-directory lock by atomic rename,
then writes the record that captures both current bases. It writes no level to
any device. Forgetting a pair removes its record and, if the user created it,
its declaration; a pair from configuration or a migration stays declared.

A surface sees none of the keys or files: it binds an output in the `pairing`
domain, names the second output as a candidate, and later forgets with the
ordinary confirmation. No new protocol operation was needed.

Rejected: a Frontend writing the declarations file itself. The state is owned
by the audio Integrator (§6.2), and a second writer is the thing that ownership
rule exists to prevent.
