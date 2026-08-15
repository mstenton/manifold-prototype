# Manifold — working agreement

Manifold is a Linux-first, render-neutral, contextual item/action/control framework. Rust.

## The model

`docs/foundation/` holds the normative model, split by section. **Start at `docs/foundation/00-index.md`** — it carries the section map, the authority rule, and which sections pair with which kind of work.

**Load only the sections you are touching.** The full foundation is ~9,000 words and does not belong in context for a change that touches one role. The index exists so you can choose.

Read `05-invariants.md` before proposing any change. Read `16-rejected-alternatives.md` before proposing any new mechanism — it may already have been rejected, with reasons.

Cite sections by number (`§4.3`) in code comments, commit messages and PR descriptions. Never paraphrase a boundary from memory; open the file.

## Authority

The foundation is authoritative on **boundaries**. Measurement is authoritative on **cost**. If a boundary cannot be met inside the latency budget (§1.2), that is a finding — raise it, do not quietly route around it. Changing a boundary is a deliberate act with evidence in the same commit.

If an instruction in this file conflicts with the foundation, the foundation wins and this file is wrong.

## Role boundaries are build-time, not honour-system

§5 says the invariants are checkable. They are enforced by the dependency graph wherever possible:

- Provider crates and Adapter crates **must not** depend on each other (§5.2). Core is the only role that knows both exist.
- Process spawning and socket/connection types (`std::process::Command`, `UnixStream`, `TcpStream`, D-Bus, protocol clients) belong in Integrator crates only (§5.1). The filesystem and the OS are not external programs.
- No Adapter names a program. An Adapter named after a program is a mislabelled Integrator (§4.1).

If a change requires crossing one of these lines, the change is wrong. Say so rather than adding a shim.

## Commits

- **One logical change per commit.** No mixed refactor-and-feature.
- **Stage explicitly.** Never `git add -A`, never `git add .`. Name the files.
- **Commit completed work at the end of every task** unless the task stopped without making changes. Finished changes must not sit unreviewed across sessions.
- **Nothing uncommitted at the end of a session.** If work is incomplete, say what is unstaged rather than leaving it discovered later.
- **Never write drafts, scratch notes or working state into `docs/foundation/`.** It is the model, not a notebook. Exploratory writing goes in `docs/notes/` or the conversation.
- A commit that changes a boundary states which decision it reverses and which section it updates.

## Conformance

The §17 conformance targets are the acceptance suite, not a wish list. They exist as tests. A target is not "done" because the behaviour looks right by hand — it is done when its test is green and un-`ignore`d.

The latency budget (§1.2) is measured continuously, not audited afterwards. If there is no measurement, the budget is not being met — it is being assumed.

## Frontends

Both Frontends are **new work, not ports** (§17). Prior renderer code is evidence about what is expensive and nothing else. *"This is how it worked before"* is not a justification for any mechanism. Terminal Frontend first — it is the §10.2 floor and it catches text-safe violations at the point they are written.

## Style

Explain the reasoning, not just the diff — the point of this project is that the author understands every part of it. Where a Rust idiom is doing non-obvious work, say what it is doing and why that idiom. Push back on requests that violate the model instead of finding a way to satisfy them.

## ls Alias

ls is aliased in this environment and verification commands should use command ls
