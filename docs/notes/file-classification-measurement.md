# File classification measurement

Second throwaway measurement spike for the §1.2 constraint, 2026-08-05.
The Rust harness existed only in `/tmp/opencode/classification-remeasure` and was
removed after recording these results. It did not write, move, or delete anything
under `$HOME`.

## Setup

- Commit at measurement: `8f345c0`; release build, Rust/Cargo 1.97.1.
- Machine: AMD Ryzen 5 7600X (12 logical CPUs), 30 GiB RAM, Arch Linux rolling,
  Linux `7.1.5-zen1-2-zen`.
- MIME database: `shared-mime-info 2.5.1-2`, installed `globs2` and `subclasses`;
  magic: `tree_magic_mini 3.2.2`.
- `$HOME`: 520G by `du -sh`. It was live: the classification pass saw 842,619
  regular files, while a subsequent walker pass saw 843,346.
- Init used `hyperfine --warmup 10 --min-runs 50 -N`; values are medians from
  Hyperfine's raw samples. Corpus figures are in-process warm measurements.

## Corrected glob result

The previous 224.466us/file glob result was an implementation artifact, not the
cost of basename matching. The old parser linearly visited every one of 1,275
patterns and allocated work for each comparison.

The replacement built once from `globs2`: lower-case extension to highest-weight
MIME, lower-case literal basename to MIME, then a 84-entry leftover list. Of the
database patterns, 1,191 were plain `*.ext` entries. Lookup therefore takes at
most an extension probe, basename probe, and the small fallback scan.

| Measurement | Indexed | Linear, re-measured | Previous linear |
|---|---:|---:|---:|
| Init median | 1.246ms | 14.895ms | 639.215us* |
| 842,618-path warm lookup total | 285.746ms | 107.625s | 1.122s / 5,000 paths* |
| Warm mean/file | **0.339us** | 127.727us | 224.466us* |

`*` The previous spike used a different, incomplete direct parser and a 5,000-file
sample; its figures remain here so the correction is visible, not silently replaced.
The re-measured linear baseline is still intentionally unsuitable, but it confirms
that the hash-indexed lookup is hundreds of times cheaper.

## Glob and magic relationship

`subclasses` was loaded as a directed graph and checked with a visited set. It is
a DAG: this avoids treating multiple parents as an impossible tree. The graph is
used only for subtype ancestry; top-level `image/`, `audio/`, and `video/` families
are not inferred from it.

| Relationship, glob vs magic | Files | Share |
|---|---:|---:|
| Identical | 156,115 | 18.53% |
| Subclass agreement | 88,880 | 10.55% |
| Absence from one or both stacks | 479,263 | 56.88% |
| Conflict: both answer, unrelated branches | 118,361 | 14.05% |

The former 99.44% non-identical figure is superseded. It mixed these four cases;
only 14.05% is an actual MIME-branch conflict. No precedence rule was selected.

There were 226 distinct conflicting MIME pairs. Representative pairs and paths:

| Glob | Magic | Example path |
|---|---|---|
| `text/css` | `text/x-opencl-csrc` | `.config/vesktop/themes/ClearVision-v7-BetterDiscord.theme.css` |
| `text/javascript` | `text/x-crystal` | `.config/opencode/node_modules/isexe/windows.js` |
| `text/x-lua` | `text/x-nim` | `.config/opencode/node_modules/bottleneck/src/redis/done.lua` |
| `image/jpeg` | `image/png` | `.local/share/Steam/appcache/librarycache/219/library_600x900.jpg` |
| `image/png` | `image/gif` | `.local/share/Steam/steamapps/workshop/content/294100/3616506033/About/Preview.png` |
| `application/zip` | `application/gzip` | `Games/Brick Backup/btmgr_20260215_154511.zip` |
| `application/x-sharedlib` | `application/wasm` | `.local/share/npm/lib/node_modules/openclaw/node_modules/quickjs-wasi/extensions/crypto/crypto.so` |
| `application/json` | `application/octet-stream` | `.local/share/Steam/steamapps/compatdata/2767030/pfx/drive_c/users/steamuser/AppData/Local/Marvel/Saved/webcache_4430/LocalCache.json` |
| `text/x-python` | `text/x-elixir` | `.local/share/nvim/lazy/nvim-treesitter/tests/indent/python/aligned_indent.py` |
| `application/xml` | `text/html` | `.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/roxmltree-0.20.0/tests/files/comments_001.xml` |

The complete 226-pair output was generated in scratch during the run but was not
retained. This is an incomplete aspect of the note: the requested complete list
cannot be reconstructed after the throwaway data was deleted, so these ten examples
must not be read as an exhaustive conflict report.

## Full-home walking

All walkers were parallel, did not follow links, and counted regular files. These
are warm wall-clock passes; `sudo -n true` required a password, so root was not
available to drop caches safely and no cold-cache approximation was made.

| Walker | Configuration | Files | Wall-clock |
|---|---|---:|---:|
| `jwalk 0.8.1` | parallel, no ignore semantics | 843,346 | 269.632ms |
| `ignore 0.4.33` | parallel, `.gitignore` honoured | 812,699 | 244.356ms |
| `ignore 0.4.33` | parallel, `.gitignore` disabled | 843,346 | 221.569ms |

Honouring ignore rules omitted 30,647 files (3.63% of the no-ignore result) and
cost 22.787ms against `ignore` without them. This is measurement, not a decision
about what a launcher should search.

### Files Provider walker correction

Follow-up measurement, 2026-08-06. The earlier ad-hoc comparison of `jwalk` at
42.6ms and `ignore` at 74.2ms must not be cited: `ignore` interpreted its explicit
default ignore file relative to the process CWD rather than the walk root, so its
slashed rules did not match.

The replacement harness ran from `/tmp/opencode/home-walk-measurement`, not the
repository, with a temporary `$XDG_CONFIG_HOME` containing the exact shipped default
ignore file. Both walkers were release builds, warm, parallel, did not follow links,
and were run three times over the live `$HOME`. Counts are all entries with successful
metadata, rather than the regular-file counts in the table above.

| Walker | Exclusions | Indexed entries | Mean wall-clock |
|---|---|---:|---:|
| `jwalk 0.8.1` | Old compiled directory list | 252,708 | 40.633ms |
| `ignore 0.4.33` | `.gitignore`, `.ignore`, shipped default, XDG cache and derived trash roots | 151,706 | 53.834ms |

With the explicit file rooted correctly, `ignore` is 1.33x the old `jwalk` baseline,
not the previously reported 1.7x. The two walkers intentionally use different
exclusion mechanisms, so this is the cost of the editable-source tradeoff, not an
apples-to-apples traversal benchmark.

## Tier distribution and costs

For this table, “glob alone” means glob answered and magic did not expose an
unrelated-branch conflict; it includes identical and subclass agreement. This is
the necessary judgement call: a tiered implementation would not call magic after a
glob answer, but magic was called here to discover conflicts. The reported cost is
the prospective tiered cost: glob only for that bucket; glob plus magic otherwise.

| Tier outcome | Files | Share | Mean/file |
|---|---:|---:|---:|
| Glob alone | 244,995 | 29.08% | 0.219us |
| Glob absent, magic answered | 479,262 | 56.88% | 70.883us |
| Both answered, conflict | 118,361 | 14.05% | 100.312us |
| Neither answered | 1 | <0.01% | 3.056us |

The expensive magic tier is not a small remainder on this corpus: glob was absent
for 56.88% of files. The conflict bucket is measured separately because resolving it
would require a policy that this spike deliberately does not supply.

## Magic size test

`tree_magic_mini::from_filepath` opens the file. In version 3.2.2 its path reaches
`from_file_node`, which reads at most 2,048 bytes before dispatch; text detection
first reads 512 bytes. Thus the implementation does use a bounded prefix, not file
size-sized reads. The measured wall time was nevertheless not flat by size bucket:

| File size | Files | Magic mean/file |
|---|---:|---:|
| 0-4KiB | 502,863 | 51.088us |
| 4KiB-64KiB | 261,833 | 119.768us |
| 64KiB-1MiB | 60,565 | 135.690us |
| 1MiB-16MiB | 16,317 | 162.956us |
| 16MiB+ | 1,041 | 253.041us |

The byte read is bounded, but observed per-file wall time scales about 5x across
these buckets. That correlation is a finding, likely reflecting filesystem/layout,
metadata, content-type mix, or cache effects rather than bytes read; this run cannot
separate them, so it does not claim the magic cost is flat.

## What remains and what changes

The first spike's evidence remains: path globs can identify ecosystem types that
magic reports only as generic content, and a lying extension can conflict with
content evidence. It also correctly kept unknown separate from “binary”.

This note supersedes its glob cost and its 99.44% disagreement number. The corrected
picture moves lookup from an apparent bottleneck to 0.339us/file after init, reduces
real MIME conflict to 14.05%, and identifies discovery plus magic-on-glob-miss as the
costs that need subsequent evidence. It does not recommend a stack, walker, ignore
semantics, cache, path set, search mechanism, traversal strategy, or precedence rule.
