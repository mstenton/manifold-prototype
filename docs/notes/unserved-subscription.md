# A card bound to a name nobody serves (to come back to)

Not a decision. A gap left by [the subscription change](../foundation/06-context.md)
(§6.2, "a subscription name is a family and members"), recorded so it is not
mistaken for finished.

## What happens now

Core asks each Integrator whether it serves a name as a lease is granted. If
none does, no lease is granted and the card keeps what it declared (its
fallback text, no meter, no series). Before this, Core panicked
(`bound slot subscription must be registered`), so it is better, and it is not
the end state.

## Why it is not finished

§5.10: *availability is never silent*. A card that was meant to be live and is
not shows nothing that says so; it looks like a card whose value happens to be
blank. The cases are real ones: a device unplugged between the Provider listing
it and the card being shown, a family whose Integrator is not loaded, a typo in
a Provider's name.

## What to decide

- **Where the reason goes.** A bound slot already has a way to say it cannot be
  read: `BindValue.value` is `Result<String, Unavailable>`, and a panel carries
  `bound_unavailable`. The smallest answer is that Core delivers
  `Err(Unavailable::NotInstalled)` (or a new reason, if "no one serves it" is
  not "not installed") for each bound slot of an unserved lease, through the
  path an Integrator's own failure already takes. Then nothing new is invented
  and the Frontend already knows how to draw it (§11.5).
- **Whether that is Core's to say.** Core knows only that no Integrator
  claimed the name; it does not know why. That may be exactly right (the card
  says "unavailable"), or it may be too little (it does not say *which* of the
  cases above).
- **When.** Once at the grant, or again when the Integrator set changes. There
  is no hotplug of Integrators, so once is probably enough.

## What would show it is done

A test that binds a card to an unserved name and asserts the slot is rendered
unavailable with a reason, and not blank: the case `hotplug_leases.rs` covers
for "does not stop", and does not cover for "says so".
