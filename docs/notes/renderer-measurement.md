# Renderer measurement

This note retains the sound process-level cold-start figures from the renderer
spike, and replaces the discarded frame-level comparison with a CPU-only
headroom measurement. It does not recommend a renderer.

## Environment

- Date: 2026-08-04
- CPU: AMD Ryzen 5 7600X (6 cores, 12 logical CPUs, SMT enabled)
- RAM: 30 GiB
- GPU: AMD Radeon RX 9060 XT (Navi 44), `amdgpu`
- Kernel: `Linux 7.1.5-zen1-2-zen x86_64`
- Compositor: Hyprland 0.56.1
- Primary display: Samsung Odyssey G50SF, 2560x1440 at 179.952Hz, scale 1
- Toolchain: Rust/Cargo 1.97.1
- Build profile: Cargo `release`
- Text faces: explicit Noto Sans Regular, Noto Color Emoji, and the CJK face
  recorded in `text-stack-measurement.md`, loaded with
  `FontSystem::new_with_fonts`.

The scratch binaries live outside the repository in `~/scratch/render-spike/`.

## Cold Start

These unchanged process medians came from Hyperfine JSON samples. Each command
used `hyperfine --warmup 10 --min-runs 50 -N --export-json ...`; the binary drew
once, waited for `wl_surface.frame`, and exited.

| Variant | Surface | Warm shader cache median |
|---|---:|---:|
| CPU | 900x600 | 22.25ms |
| CPU | 2560x1440 | 30.15ms |
| GPU | 900x600 | 61.93ms |
| GPU | 2560x1440 | 61.71ms |

No cold shader-cache figure was established. It remains absent rather than
being inferred from the warm-cache run. The hybrid variant has no figure.

## CPU Repaint Headroom

The display interval is 5.56ms at 179.952Hz. The CPU binary ran its animated
scene for 2,001 indexed frames (index 0 through 2,000) at 2560x1440. It records
every `(frame index, render time)` pair internally and wrote the complete
records to `full-1440p.csv` and `damage-1440p.csv` in the scratch directory.
The timer starts before scene composition and ends after the shared-memory
buffer is attached and committed; it excludes the wait for the next compositor
frame callback.

The scene has 20 one-line floor rows using cosmic-text shaping and swash
rasterization, a selection transition every 12 frames, a fixed 360x96 sparkline
whose samples change every frame, and a 96x72 visual-slot thumbnail decoded
from PNM through the `image` crate and composited into the persistent base
image. The thumbnail is decoded once before timing, as a decoded static visual
slot would be in the frontend.

| Mode | Median | p99 | Maximum | Frames over 5.56ms |
|---|---:|---:|---:|---|
| Full repaint | 1.255ms | 1.827ms | 7.393ms | frame 0: 7.393ms |
| Damage-scoped repaint | 676us | 994us | 6.078ms | frame 0: 6.078ms |

Full repaint rebuilds the complete working scene from the retained base image,
then redraws the selection and sparkline. Damage-scoped repaint retains both
the base and working images, restores only the previous and current selection
rectangles plus the fixed graph rectangle, then redraws those regions and sends
the corresponding Wayland damage rectangles. Both modes still copy the full
retained working image into the `wl_shm` buffer before attachment; therefore
the damage result is a conservative measure of scoped composition and raster
work, not an avoided full-surface shared-memory copy.

## Outliers

Every per-frame time was retained. The complete records have one sample over
5.56ms in each mode, and both are frame 0. No frame from index 1 through 2,000
crossed the display budget.

That clustering is consistent with first-touch or allocation work on the first
`wl_shm` buffer and its pages. The static base image, font shaping, glyph
rasterization, and thumbnail decode are all complete before frame 0 is timed,
so they are not candidates for this timed outlier. The binary does not have
per-stage allocation or page-fault instrumentation, so it cannot distinguish
the first shared-memory buffer allocation from its first page touch precisely.
The measurement supports "startup-only, not recurring"; it does not support a
more specific causal claim.

## Discarded Data

The previous CPU frame figures were discarded because their purported
damage-scoped mode regenerated the full backing buffer and merely sent smaller
Wayland damage rectangles. The previous GPU frame figures were also discarded
as a frame-level comparison because its animated scene did strictly less work
than the CPU scene. The cold-start figures remain above because they answer a
separate process-level question and are unchanged by this CPU-only follow-up.
