# Renderer measurement: discarded spike

This note records an attempted §1.2 renderer measurement on 2026-08-04.
It is deliberately **not a renderer decision input**. The partial numbers are
retained so the failed comparison is visible, but its scene and repaint paths
were not equivalent. Reporting a conclusion from it would be worse than having
no figures.

## Environment

- CPU: AMD Ryzen 5 7600X (6 cores, 12 logical CPUs, SMT enabled)
- RAM: 30 GiB
- GPU: AMD Radeon RX 9060 XT (Navi 44), `amdgpu`
- Kernel: `Linux 7.1.5-zen1-2-zen x86_64`
- Compositor: Hyprland 0.56.1
- Primary display: Samsung Odyssey G50SF, 2560x1440 at 179.952 Hz, scale 1
- Toolchain: Rust/Cargo 1.97.1
- Build profile: Cargo `release`
- Text faces, all explicit through `FontSystem::new_with_fonts`: Noto Sans
  Regular, Noto Color Emoji, and the CJK face recorded in
  `text-stack-measurement.md`.

The scratch projects lived in `~/scratch/render-spike/`, outside this
repository. The CPU binary used SCTK, Calloop, `wl_shm`, tiny-skia,
cosmic-text, and swash. The GPU binary used SCTK, Calloop, wgpu, glyphon, and
cosmic-text. Both used an alpha-capable layer-shell surface.

## Partial cold-start figures

These process medians were calculated from Hyperfine JSON samples. Each command
used `hyperfine --warmup 10 --min-runs 50 -N --export-json ...` and each binary
drew once, waited for `wl_surface.frame`, then exited.

| Variant | Surface | Warm shader cache median |
|---|---:|---:|
| CPU | 900x600 | 22.25 ms |
| CPU | 2560x1440 | 30.15 ms |
| GPU | 900x600 | 61.93 ms |
| GPU | 2560x1440 | 61.71 ms |

No cold shader-cache result is recorded. `vulkaninfo` was unavailable in this
environment, and the expected Mesa cache directories were not present to clear
and verify. Clearing an unverified location would not establish the requested
condition. The hybrid variant was not implemented after the fairness defects
below were found, so it has no figures.

## Partial in-process frame figures

Each run requested 601 compositor-paced frames and timed only the rendering
work inside the process, excluding the wait for the next frame callback.

| Variant | Surface | Mode | Median | p99 | Maximum |
|---|---:|---|---:|---:|---:|
| CPU | 900x600 | full backing-buffer repaint | 736 us | 1.081 ms | 10.381 ms |
| CPU | 900x600 | damage notification only | 726 us | 1.088 ms | 10.388 ms |
| CPU | 2560x1440 | full backing-buffer repaint | 1.895 ms | 2.764 ms | 17.143 ms |
| CPU | 2560x1440 | damage notification only | 1.889 ms | 2.383 ms | 15.521 ms |
| GPU | 900x600 | glyphon text and clear pass | 910 us | 1.345 ms | 6.314 ms |
| GPU | 2560x1440 | glyphon text and clear pass | 933 us | 1.490 ms | 7.119 ms |

The CPU rows labelled "damage notification only" are **not damage-scoped
repaint measurements**: they still regenerated the whole shared-memory backing
buffer and then supplied a restricted Wayland damage rectangle. They are
included to expose the implementation error, not to answer the requested
full-versus-damage question.

## Why this spike is discarded

- The CPU animated scene did redraw a fixed-size sparkline and a thumbnail
  placeholder, and moved the selected row. Its text drawing used cosmic-text
  shaping and swash rasterization. It did not retain a backing buffer for a
  true scoped repaint, so it cannot answer the most decision-relevant CPU
  comparison.
- The GPU path successfully presented on the same live layer-shell
  `wl_surface`. Its required ordering was to request `wl_surface.frame` before
  wgpu's present operation commits the buffer; requesting it after present left
  the static process waiting forever. The GPU scene rendered the explicit-font
  glyphon text floor but only a clear pass behind it. It did not implement the
  equivalent moving selection, decoded thumbnail, or fixed-size sparkline.
- Since glyphon text and the CPU text were not presented over equivalent
  animated content, their frame figures are not comparable.
- Variant C was not built. Consequently, no claim is made about whether Hyprland
  accepts a `wl_shm` first buffer followed by wgpu buffers on a live layer-shell
  surface. The successful GPU-only layer-shell presentation does not test that
  switch.

The only sound observation is operational: wgpu can present an alpha layer-shell
surface under this Hyprland version when the frame callback is requested before
present. It says nothing about the untested source switch or about a renderer
choice. A repeat must implement three independent but scene-equivalent binaries,
preserve CPU backing storage for real damage-scoped rendering, include a decoded
image, and establish a verifiable driver-cache clearing procedure before its
numbers are used.
