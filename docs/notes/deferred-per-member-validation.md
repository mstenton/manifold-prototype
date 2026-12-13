# Deferred: per-member validation (§17 stage-one target)

**Built 2026-12-14** (§4.4): Core asks an Adapter once per member when it makes one request each, so every outcome has an owner. What follows is the reasoning while it was deferred.

## What the target asks for

§17's first stage-one conformance target:

> Copying four files where one has since vanished, naming the one that
> vanished — per-member validation (§4.4).

This asks for a batch action (four files copied in one invocation) to
report failure *per member*: three files copy successfully, the fourth
has vanished since selection, and the outcome names which one failed
rather than collapsing the whole batch to a single pass/fail result.

## Status: deferred, not abandoned

This target is not implemented. It is deliberately deferred, not
dropped — it remains in §17 as written and is expected to be met later.
This note exists so the gap is visible and explained rather than
silently unmet.

## Why

§17 was written before any multi-item action existed in the codebase.
Only delete has been built end to end so far, and delete uses an
intentional all-or-nothing fold (`aggregate_outcome` in
`crates/core/src/lib.rs`): the first `Err` in a batch short-circuits the
whole result, and a batch that partially succeeds is reported as failure
with no distinction from one that failed outright.

Designing per-member failure semantics now — before a second multi-item
action exists — would mean deciding the shape of that mechanism from a
single example (delete) rather than from actual variety in how
multi-item actions behave. Copy is the paradigm case the target itself
names, and copy has not been built. Committing to a per-member result
shape today risks shaping it around delete's specifics and having to
redo it once a second action shows what actually varies.

## Where this attaches in code

`aggregate_outcome` (`crates/core/src/lib.rs`, around line 1605) already
carries a doc comment marking this as the attachment point:

> naming which member failed, and popping only what actually vanished,
> is §4.4's per-member validation, the next-but-one task; this is the
> attachment point for it, not an attempt to build it early.

That comment is present and accurate as of this note — confirmed, no
code change made in this task. If it is ever removed or reworded away
from marking this attachment point, this note should be updated to say
so.

## Disposition

§17 itself is not edited by this note. The conformance target stays
exactly as written; this note records that it is currently unmet, and
that the gap is a deliberate sequencing choice rather than an oversight.
