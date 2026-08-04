# Text-stack cold-start measurement

This is a throwaway spike for the §1.2 first-frame constraint. The four
independent binaries lived in `~/scratch/text-spike`, outside this repository;
only this note is retained. They performed shaping and glyph coverage checks,
not drawing, rasterization, Wayland setup, or surface creation.

## Representative rows

Both rows use the one-line glyph, primary, trailing floor from §10.2. The
second intentionally exercises Unicode fallback, as required by §10.4.

1. `• report-final.md  14 KiB`
2. `• 📁 資料-最終版.md  14 KiB`

All variants shaped at 14px. A nonzero glyph ID was required for each Unicode
scalar. No `.notdef` glyph or missing scalar was counted as coverage.

## Environment and protocol

- Date: 2026-08-04
- Commit at measurement: `1f5280a`
- CPU: AMD Ryzen 5 7600X 6-Core Processor (6 cores, 12 logical CPUs, SMT on)
- RAM: 30 GiB
- Kernel: `Linux 7.1.5-zen1-2-zen x86_64 GNU/Linux`
- Distribution: Arch Linux (rolling)
- Toolchain: Rust 1.97.1, Cargo 1.97.1
- Build: each standalone binary used `cargo build --release` (Cargo's
  optimized `release` profile).

Each binary was measured in its own project directory with:

```
hyperfine --warmup 10 --min-runs 50 -N --export-json <stack>.json './target/release/<stack>'
```

`--export-json` only retained Hyperfine's raw wall-clock samples so their
median could be calculated; it does not change the command being timed.
Hyperfine ran 50 iterations for A and C, 165 for B, and 267 for D after the
ten warmups. The figures below are medians, not means.

## Results

| Variant | Stack and discovery | Median | Row 1 coverage | Row 2 coverage |
|---|---|---:|---|---|
| A | `cosmic-text 0.19.0`, `FontSystem::new()` system scan | 65.36ms | complete | **fails**: `.notdef` at U+8CC7 `資` |
| B | `cosmic-text 0.19.0`, `FontSystem::new_with_fonts()` explicit faces | 16.40ms | complete | complete |
| C | `parley 0.11.0` + `fontique 0.11.0` Fontconfig discovery | 89.28ms | complete | **fails**: `.notdef` at U+8CC7 `資` |
| D | `harfrust 0.5.2` + `swash 0.2.10`, explicit faces and no discovery | 10.89ms | complete | complete |

The Fontconfig cache was warm on this machine because it is the normal shared
system cache used by other software. That is the realistic ordinary-start case
measured here. Fontconfig rebuilds that cache after a font install, so an
occasional slower start remains outside these figures.

## Explicit faces

B and D named exactly these files rather than discovering fonts:

- Sans: `/usr/share/fonts/noto/NotoSans-Regular.ttf`
- Emoji: `/usr/share/fonts/noto/NotoColorEmoji.ttf`
- CJK: `NotoSansCJKsc-Regular.otf`, downloaded into the scratch directory from
  `https://github.com/notofonts/noto-cjk/raw/main/Sans/OTF/SimplifiedChinese/NotoSansCJKsc-Regular.otf`
  (SHA-256 `2c76254f6fc379fddfce0a7e84fb5385bb135d3e399294f6eeb6680d0365b74b`).

The CJK face was downloaded because this machine's installed `Noto Sans`
does not cover U+8CC7; `fc-match ':charset=8CC7'` also selected that same
non-covering face. This setup is material: A and C failed row 2 because no
installed CJK fallback face was available, while B and D had the downloaded
face explicitly. The failures are reported rather than excluded from timing.

## Measurement notes

- `FontSystem::new()` was much faster than cosmic-text's documented
  worst-case warning of up to a second on this machine, but its system scan
  still cost about four times the explicit-face constructor.
- The Fontconfig variant was the slowest result despite its warm cache and
  still produced tofu for the CJK primary on this installed-font set.
- Parley's public positioned glyph records do not expose source-cluster
  indices. Its binary first shaped each complete row, then separately shaped
  each scalar to verify that every scalar had a nonzero glyph. That extra
  verification work is included in C's timing and makes its coverage check
  less mechanically comparable with cosmic-text, whose layout glyphs carry
  source byte ranges.
- The direct variant has no fallback policy supplied by a discovery layer. The
  throwaway binary selected the first explicit face whose swash charmap covered
  each scalar, shaped contiguous same-face runs with HarfRust, and rejected
  `.notdef`. This is enough for these left-to-right rows, not a claim that it
  handles cross-face shaping or general fallback correctly.
- HarfRust's current direct font API is feature-gated and uses its newer font
  model. The standalone D binary used the 0.5.2 API, which exposes
  `ShaperData` directly and kept the spike small; this version choice is
  another setup difference rather than a result to hide.
