# Streaming standard input

**Resolved.** The model change below was made (`aeea351`, §7.1 and §6.2
updated), and streaming is built on it. What follows is the finding that led
to it, kept as its evidence. §7.1 says "if the pipe stays open and lines continue to arrive, that
is a live result set with a different event source". Reading the code to build it
found two places where that sentence is not yet true.

## What a live result set is today

A Provider declares `live_result_sets()`: a *section* and an Integrator
*subscription*. Core grants the lease while that section has cards presented
(`presented_card_sections`, `Core::wanted_leases`), the Integrator sends
`IntegratorEvent::Invalidate(lease)`, and Core re-runs the held query (§7.1).
The pieces to stream stdin exist: an Integrator that reads on a thread (stdin
is the process's own descriptor, as stdout is, §5.1), a Provider that fetches
lines through `source` rather than touching it, and stable ordering.

## Finding 1: a live set cannot wake from empty

The lease is held by the section's cards being on screen. With a slow producer
nothing has arrived at the first frame, so no section is presented, no lease is
granted, and so nothing can send `Invalidate`. The window stays empty after the
first line arrives. The same flaw exists for any section that starts empty; the
music queue never meets it because its other section is always shown.

## Finding 2: a live set needs a visible heading

`Section.heading` is a `String`, and `section_presentation` presents every
declared section with `Some(heading)`. Streaming stdin would put a heading above
every piped list, and `manifold-cli`'s one-line floor (§10.2, §17) would print
it, so `identically through stdin` stops being true. Only the implicit default
section is unheaded, and it cannot be live.

## What it took

Option A was taken: a Provider declares `LiveResultSet { section: None }`, and
the Selection View holds the lease (`LeaseElement::SelectionView`). It matches
§6.2's rule that a surface element holds a lease, not a Layer or Scope. The
rest below is the option analysis as it stood. Either was a boundary change: it reverses a decision in §7.1/§6.2/§9.2, so it
goes in the same commit as its evidence and updates the section that owns it.

- **A. The whole result set may be live.** A Provider declares that its
  listing re-runs on a subscription, and the lease is held by the Layer showing
  that listing rather than by a section. No heading, and it can wake from
  empty. Smallest change to the model that makes §7.1's sentence true.
- **B. Allow the implicit default section to be live and to hold a lease while
  empty.** Same effect, but it makes "section" mean something it does not
  elsewhere.

## What it would buy

- A producer that is slow no longer holds the window back until EOF
  (`core()` reads all of stdin before Core is built, so a slow `find /` shows
  nothing until it finishes: a §1.2 cost, not measured yet).
- `tail -f log | manifold`, and anything long-running.

Without A or B, the only option that needs no model change is a bounded wait for
the first lines with no streaming after, which freezes the list and so is worse
than today's honest "wait for EOF".
