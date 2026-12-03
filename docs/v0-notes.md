> Notes written while SketchLoads lived inside the SketchFlow repo (3 Dec 2026). The canvas crate was called `sketchflow-canvas` there; here it is `crates/canvas` (`sketchloads-canvas`). Build with `cargo build --release -p sketchloads`.

# SketchLoads, v0

**Owner:** Rami Qureshi · **Reviewer:** Chen Wei · **Started:** 3 Dec 2026

SketchLoads is an HVAC heating and cooling load tool in the style of Carrier HAP. It is original work and copies none of HAP's screens, names or data.

**Mohamed's direction (3 Dec):** the tool has to trace drawings the way SketchFlow does. That means the same tracing engine, the same PDF import and the same background.

## How it matches SketchFlow
There's no second copy of SketchFlow's plan code. The shared parts now live in a new crate, `crates/canvas` (`sketchflow-canvas`), and SketchLoads is built on it.

| SketchFlow source (v1.2.4) | In `sketchflow-canvas` |
|---|---|
| `io.rs`: Pdfium binding, `pdf_pages`, `pdf_thumbs`, `render_pdf_page`, `read_image`, `underlay_image` (tone) | `import::*`, the same Pdfium release (chromium/7881) |
| `plan.rs`: `w2s` / `s2w`, zoom around the pointer, middle/right-drag pan, `fit_view` | `Camera` |
| `plan.rs`: canvas fill `#F7F8FA`, white page, 0.1 m grid `#ECEFF3`, origin cross, grid label, x/y readout | `paint_background`, `paint_origin`, `paint_pointer` |
| `plan.rs`: underlay texture cache and painting | `Underlays` |
| `plan.rs`: `snap_pick` / `draw_snap` (point 9 px, mid / edge 7 px, tracking, Ortho/Shift, grid) | `snap_pick`, `draw_snap` (nodes → corners, pipes → walls) |
| `plan.rs`: Irregular-grid main tracing (click corners; Enter / double-click / right-click; Backspace; Esc) | `Tracer` |
| `plan.rs`: `calibrate_dialog` and `banner`; `app.rs`: theme, grey tool bar, red buttons | `banner`, `apply_theme`, `tool_bar_frame`, `red_button` |
| `core::drawing::Bg` | used as it is, so drawings, `calibrate` and `set_ratio` are SketchFlow's own |

**SketchFlow itself is unchanged.** To move SketchFlow onto the shared crate, `plan.rs` and `io.rs` need to call `sketchflow-canvas` instead of their own copies. That's Chen's code, so it's a follow-up for him to review. Once it's done, a fix in one app reaches both.

## What v0 does
- Imports a PDF page or an image, with page thumbnails, a 1:N scale and opacity. Colour, grey and halftone are available.
- Sets the drawing scale from two points a known distance apart.
- Traces rooms corner by corner. Corners and walls snap, and adjoining rooms share walls.
- Shows each room's area, perimeter and volume. You can edit the name, space type and height.
- Supports levels and saves projects as `.sketchloads` JSON. Drawings are stored in the same fields SketchFlow uses.
- Opens a drawing passed on the command line: `SketchLoads.exe plan.pdf`.

**Checked on a test A3 1:100 plan.** The 24 m dimension measured **24.000 m** right after import. Traced Reception came to **80.0 m²** (10 × 8) and Meeting to **42.0 m²** (7 × 6). There are 5 unit tests: camera, polygon maths, snapping and calibration, plus a project-file round trip.

## Loads (v0.2, `src/loads.rs`)
Each room gets a preliminary, steady-state peak load:
- **External walls are found from the trace.** Any wall shared with another room counts as inside. External walls are drawn in red.
- **Heating:** conduction U·A·ΔT (walls, glass, roof, exposed floor) plus outdoor air at 1.2 × L/s × ΔT.
- **Cooling, sensible:** conduction, solar through glass, people, lighting, equipment and outdoor air.
- **Cooling, latent:** people, plus outdoor air at 3.0 × L/s × Δw.
- **Inputs:** a Design data window (climate, U-values, window share, solar, infiltration, margins and a space-type table). Each room can override its window share and its people count, and set whether its roof and floor are exposed.
- **Results:** per room, per level, and in W/m².

**The defaults are only starting values (Brisbane-like) and must be checked on every project.** The hand calculation of a 10 × 8 m office is a unit test: heating 4.20 kW, cooling 7.14 kW sensible plus 3.28 kW latent. The live run on the test plan matched it.

## Not done yet
- The hourly Radiant Time Series method (ASHRAE), solar by orientation, climate files and a constructions library.
- A load report (PDF), using SketchFlow's report code.
- SketchFlow's other plan tools: dimensions, multiple selection with move/copy, and moving a drawing with the mouse.
- A Windows build. Building `SketchLoads.exe` needs the Windows toolchain on the PC, with `pdfium.dll` placed next to it.

## Build
```
cargo build --release --manifest-path crates/sketchloads/Cargo.toml
```
Copy `pdfium.dll` from the SketchFlow install so it sits next to `SketchLoads.exe`.
