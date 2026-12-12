# The foundation is a spec with a decision log beside it

- **Date:** 2026-12-12
- **Status:** in force
- **Governs:** `docs/foundation/`, `docs/decisions/`, CLAUDE.md

## The rule

`docs/foundation/` states what is so: the boundaries, the vocabulary, the invariants. Why it is so, what it replaced, the evidence, and when to revisit it live in `docs/decisions/`, one file per decision, named by date. Section numbers did not change, because code and commit messages cite them (`§4.4`). A decision paragraph in a section keeps its rule and links to its file.

## Why

The foundation grew rationale and measurements in the middle of normative text, which made it long to load and hard to see what was a rule. A boundary changes by a new decision that says what it reverses, and the section it owns is updated in the same commit.

## What was not done

The sections were not rewritten to be short. Evidence and revisit conditions were moved out; prose that states a rule was left as it was. Shortening that prose is a section-by-section job that should be reviewed as it is done.

## Revisit if

The log is not being written to. A decision made in a commit message only has not been recorded.
