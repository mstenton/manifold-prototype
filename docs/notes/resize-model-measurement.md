# Resize model measurement

This is the third throwaway Frontend measurement spike. The binary, its Cargo
project, raw frame CSVs, explicit CJK face, and recording are outside the
repository at `~/scratch/resize-spike/`; this note is the only retained
project artifact.

## Scope and method

The standalone release binary used SCTK and Calloop with a top-anchored,
alpha `wl_shm` layer-shell surface. It used tiny-skia for the surface and
cosmic-text plus swash for card text, with exactly these explicit faces:

- `/usr/share/fonts/noto/NotoSans-Regular.ttf`
- `/usr/share/fonts/noto/NotoColorEmoji.ttf`
- `~/scratch/resize-spike/NotoSansCJKsc-Regular.otf` (SHA-256
  `2c76254f6fc379fddfce0a7e84fb5385bb135d3e399294f6eeb6680d0365b74b`)

The cards include the §10.2 one-line floor, one and two supporting lines, and
prominent 96x96 visual slots. Their heights come from cosmic-text line layout
plus padding and the active visual-slot extent; they are 48px, 68px, 88px, or
132px rather than a fixed row height. The representative rows were
`• report-final.md  14 KiB` and `• 📁 資料-最終版.md  14 KiB`.

The content sequence has 2,001 indexed frames. It repeatedly grows from one
visible card to the cap and shrinks to one again. Each card-count geometry has
a second steady frame, so resize and steady work are separately measured.
Cards are alternated above and below the Entry as the count changes. The cap
admits eight cards; cumulatively adding the ninth would require 908px, beyond
the 880px cap. The timer starts before pool/buffer selection and rendering and
ends after the `wl_buffer` is attached and committed. It excludes waiting for
the compositor's frame callback.

For every geometry change, the binary issued `set_size` and `set_margin`
before one `wl_surface.commit`. It did not attach a buffer until SCTK had
acknowledged the corresponding configure. The buffer dimensions were asserted
equal to that configure. This exercises the §9.3 anchor and §10.5
non-reflow boundaries while retaining §10.2's variable card shape.

## Environment

- Date: 2026-08-04
- CPU: AMD Ryzen 5 7600X, 6 cores / 12 logical CPUs
- RAM: 30 GiB
- GPU: AMD Radeon RX 9060 XT (Navi 44), `amdgpu`
- Kernel: Linux `7.1.5-zen1-2-zen` x86_64
- Distribution: Arch Linux (rolling)
- Compositor: Hyprland `0.56.1` (`5c9377c15f85c50648f35ca5a213754f95b93ca0`)
- Display: Samsung Odyssey G50SF, 2560x1440 at 179.952Hz, scale 1, VRR off
- Toolchain: Rust `1.97.1`, Cargo `1.97.1`
- Build: `cargo build --release`

The display interval is 5.56ms.

## Assertions

| Invariant | Pooled run | Fresh-pool run |
|---|---:|---:|
| Frames where `margin + entry_y` varied | **0** | **0** |
| Buffer attachments before `ack_configure` | **0** | **0** |
| Buffer attachments mismatched to acknowledged configure | **0** | **0** |
| Frames 1-2,000 at or over 5.56ms | 0 | 0 |

`margin + entry_y` was exactly 264 on every committed geometry. There was no
two-step commit to report. On each resize, the pool-side assertion also
confirmed the buffer's 980px width and requested height against the
acknowledged configure before attachment.

## Frame timings

Frame 0 is reported but excluded from the budget judgement. There were 935
resize frames and 1,066 steady frames in each run. Percentiles are
nearest-rank p99 from the complete per-frame CSV for that run.

| Strategy / class | Median | p99 | Maximum |
|---|---:|---:|---:|
| Pooled, resize | 1.270ms | 2.617ms | 3.518ms |
| Pooled, steady | 1.094ms | 2.642ms | 3.068ms |
| Fresh pool per resize, resize | 2.049ms | 3.864ms | 4.482ms |
| Fresh pool per resize, steady | 1.595ms | 3.598ms | 4.418ms |

| Strategy | Frame 0 |
|---|---:|
| Pooled | 1.124ms |
| Fresh pool per resize | 1.130ms |

The one maximum-height pool, allocated as two maximum-size slots and touched
at startup, lowered resize median time by 0.779ms (38%) compared with making a
fresh pool. It also lowered steady median time by 0.501ms (31%). The fresh
strategy allocates a new two-slot pool at every resize and retains that pool
for its following steady frame; the pooled strategy only creates protocol
buffer objects from shared memory allocated during startup. Both strategies
remained below 5.56ms for every nonzero frame in this run.

## Video

`~/scratch/resize-spike/resize-sequence-60fps.mkv` is a 2560x1440, 60fps,
9.0-second recording of a pooled fast grow/shrink run. No native continuous
Wayland recorder was installed (`wf-recorder` and GPU Screen Recorder were
absent), and this FFmpeg build has no PipeWire input. The recording therefore
uses a rapid `grim -t ppm` image stream encoded by FFmpeg, so 60fps is the
container cadence rather than a verified 179.952Hz capture rate. The final
interrupted screenshot packet produced one FFmpeg decoder warning while the
15-second capture timeout ended; the resulting video decodes and was
inspected.

The inspected recording showed the Entry remaining in place while cards
appeared above and below it, with no visible blank-region masking, tearing, or
movement not reflected by the assertions. The capture cannot rule out a
transient shorter than its image-stream cadence; that is a limitation of this
available capture path, not a frame-time result.

## Verification

The scratch binary was built and checked with:

```text
cargo build --release
cargo test --release
cargo clippy --release -- -D warnings
./target/release/resize-spike pooled
./target/release/resize-spike fresh
```
