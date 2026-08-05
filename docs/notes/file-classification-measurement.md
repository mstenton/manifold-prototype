# File classification measurement

This is a throwaway measurement spike for the §1.2 constraint. Four independent
release-mode Rust binaries lived in `~/scratch/classify-spike`; no scratch source,
crate, dependency, or mechanism is retained in this repository.

It measured evidence, not understanding: a MIME match, magic match, or content
heuristic says what a file is shaped like, not what it does. In particular, this
does not design the files Provider's cache, search, or traversal.

## Setup

- Date: 2026-08-05
- Commit at measurement: `8f345c0`
- Machine: AMD Ryzen 5 7600X (12 logical CPUs), 30 GiB RAM, Arch Linux rolling,
  Linux `7.1.5-zen1-2-zen`
- Toolchain: Rust/Cargo 1.97.1
- Build: `cargo build --release` in each independent scratch project
- Database: the installed `/usr/share/mime/globs2` and shared MIME magic/subclass
  database used by `tree_magic_mini 3.2.2`; `infer 0.22.0` uses its baked magic
  signatures.

A parsed the installed `globs2` file, chose the highest-weight matching basename
glob, and required that the target first be an openable regular file. B used
`tree_magic_mini::from_file`. C ran A, B, then a computed content layer that read
at most **4096 bytes**: NUL meant `binary`; otherwise valid UTF-8 meant `text`;
otherwise `binary`. D used `infer::get` on the readable file bytes. Every binary
checked regular-file status and successful open before classifying, so it returned
`unknown` for an unexaminable target rather than treating lack of bytes as binary.

The direct `globs2` reader deliberately implemented only `*` and `?` patterns,
not the complete globs2 grammar (character classes, escaped literals, and
case-sensitivity flags). That was enough for these fixtures and the reported
sample, but it is a material limitation: A's figures are for this minimal direct
parser, not a claim of full shared-mime-info glob conformance.

## Protocol

Init was measured separately with the protocol from `latency-baseline.md`:

```
hyperfine --warmup 10 --min-runs 50 -N --export-json <output>.json <binary> init
```

The table reports the median of Hyperfine's raw samples. `-N` directly execs the
binary, excluding an extra shell. `init` forced each stack's setup: parsing A's
glob table, a first magic lookup for B, both for C, and D's first `infer` lookup.

The single-file layer measurements used the same command and sample protocol on
the readable `plain.lua` fixture. They are cold process wall-clock costs, so they
include executable loading and teardown; the at-scale table below isolates each
classification interval inside one already-running process.

## Init and single-file costs

| Stack/layer | Init median | `plain.lua` median |
|---|---:|---:|
| A: `globs2` glob | 639.215 us | 648.431 us |
| B: `tree_magic_mini` magic | 407.558 us | 1411.870 us |
| C: glob layer | included in C init | 675.002 us |
| C: magic layer | included in C init | 1404.415 us |
| C: 4096-byte heuristic | no independent init | 400.976 us |
| C: all three observations | 656.938 us | 1627.356 us |
| D: `infer` | 415.493 us | 399.282 us |

`tree_magic_mini` did not show the expected large database/tree construction
cost in this version and installed database: its forced first lookup was a
407.558 us median. That is an observation about this crate/version/machine, not
evidence that its documented data path is never expensive. The isolated init
measurement is retained precisely because first-lookup work could otherwise be
mistaken for per-file work.

## Real corpus

The corpus was 5,000 regular files selected from the actual home directory with:

```
rg --files --hidden --no-ignore --glob '!scratch/**' "$HOME" | sort | perl -ne 'print if $. <= 5000'
```

This is a deterministic, non-curated sample of `$HOME`; it includes cache and
application data and intentionally does not make a decision about traversal or
ignore semantics. Each binary received that same path stream, initialized once,
then timed each per-file classification interval with `Instant`.

| Stack | Total classification time | Mean/file | p99/file |
|---|---:|---:|---:|
| A: glob | 1.122335 s | 224.466 us | 394.934 us |
| B: magic | 270.630 ms | 54.125 us | 243.729 us |
| C: glob + magic + heuristic | 911.366 ms | 182.273 us | 239.010 us |
| D: infer | 221.959 ms | 44.391 us | 137.489 us |

The single-file cold-process figures and in-process corpus means must not be
compared as though they measure the same interval. The former are useful for
first-frame accounting; the latter show the tier costs after initialization.

## Fixture correctness

Expected values below are deliberately modest. `text` means text evidence, not a
semantic interpretation. `unknown` is the expected result when no stack has
enough evidence, and is mandatory for unreadable and non-regular targets. For
the PNG named `.txt`, the extension result is intentionally wrong while magic is
the expected image evidence. UTF-16 is text by encoding, but the specified
UTF-8/NUL heuristic cannot establish that, so its `binary` answer is an expected
limitation rather than a claim that UTF-16 text is binary.

| Fixture | Expected evidence | A glob | B magic | C observations (glob; magic; heuristic) | D infer |
|---|---|---|---|---|---|
| `.lua`, no shebang/magic | Lua-shaped text | `text/x-lua` | `text/plain` (cannot answer Lua) | `text/x-lua`; `text/plain`; `text` | `unknown` (cannot answer Lua) |
| extensionless `#!/bin/sh` | shell-script evidence | `unknown` | `text/plain` | `unknown`; `text/plain`; `text` | `text/x-shellscript` |
| PNG named `.txt` | PNG | `text/plain` (wrong) | `image/png` | `text/plain`; `image/png`; `binary` | `image/png` |
| extensionless plain text | text evidence | `unknown` | `text/plain` | `unknown`; `text/plain`; `text` | `unknown` |
| UTF-16 text | text encoding, subtype unknown | `unknown` | `application/octet-stream` | `unknown`; `application/octet-stream`; `binary` | `unknown` |
| empty file | no type evidence | `unknown` | `text/plain` | `unknown`; `text/plain`; `text` | `unknown` |
| mode `000` file | `unknown` | `unknown` | `unknown` | `unknown`; `unknown`; `unknown` | `unknown` |
| broken symlink | `unknown` | `unknown` | `unknown` | `unknown`; `unknown`; `unknown` | `unknown` |
| FIFO | `unknown`, no blocking/panic | `unknown` | `unknown` | `unknown`; `unknown`; `unknown` | `unknown` |

C intentionally records all three layers rather than inventing a precedence rule;
selecting one would be a design decision outside this spike. This exposes the
lying-extension conflict rather than silently overwriting it. No stack reported
`binary` for an unreadable, broken-link, or FIFO fixture. The heuristic did label
the examinable UTF-16 fixture `binary`; that is a false semantic interpretation
of text, but not a violation of the narrower `bin:` rule because bytes were read
and the defined heuristic observed NUL bytes.

## Corpus disagreement

Comparing A, B, and D on the same 5,000 corpus paths, **4,972 files (99.44%)**
had at least one non-identical MIME/unknown result. C's glob and magic components
are respectively the same mechanisms as A and B; its computed `text`/`binary`
observation is intentionally a different vocabulary, so it was not folded into
that MIME equality count.

Examples:

| Path | A glob | B magic | D infer |
|---|---|---|---|
| `.cache/AdwSteamInstaller/extracted/adwaita/adwaita.css` | `text/css` | `text/plain` | `unknown` |
| `.cache/AdwSteamInstaller/extracted/adwaita/colorthemes/adwaita/adwaita.css` | `text/css` | `text/x-opencl-csrc` | `unknown` |
| `.cache/AdwSteamInstaller/extracted/adwaita/colorthemes/adwaita-gray/adwaita-gray.css` | `text/css` | `text/x-opencl-csrc` | `unknown` |
| `.cache/AdwSteamInstaller/extracted/adwaita/colorthemes/breeze/breeze.css` | `text/css` | `text/plain` | `unknown` |
| `.cache/AdwSteamInstaller/extracted/adwaita/colorthemes/canta/canta.css` | `text/css` | `text/plain` | `unknown` |

The high rate is unsurprising after inspecting the examples: glob assigns
ecosystem filename types, magic sees generic or content-shaped text, and infer's
baked signature table generally has no positive signature for ordinary text.
It is still a reliability finding, not something to hide behind a single stack's
confidence.

## Observations and uncertainty

- The crux fixture behaved as expected: only the system glob layer recognised
  Lua from a no-magic `.lua` file. Magic-only returned generic text and infer
  returned unknown.
- A baked magic-signature table is not the rejected baked extension table: D did
  correctly recognise the content of the lying PNG. Its inability to recognise
  ordinary `.lua` as Lua is the corresponding boundary of magic evidence.
- The right answer for empty files is inherently uncertain. This note treats it
  as `unknown` because there are no bytes or filename evidence in the fixture;
  B's `text/plain` and C's heuristic `text` are reported as positive but weak
  claims, not silently accepted ground truth.
- UTF-16 likewise makes the boundary visible: it is text as an encoding fact,
  while the specified UTF-8/NUL heuristic calls it binary. A broader encoding
  detector would be a new mechanism and was not added.
- The minimal direct glob parser's incomplete globs2 grammar is an awkwardness
  and correctness limitation of A/C in this spike. It should not be read as an
  argument for or against any stack, only as an explicit qualification of these
  measurements.
