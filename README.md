# SketchLoads

**HVAC heating and cooling loads, room by room, traced straight over the architect's PDF.**

SketchLoads is an AES desktop app for Windows, written in Rust. Drawings are imported and traced on the same canvas SketchFlow uses: the same PDF import, scale calibration, snapping and look. The engineer traces the rooms, and SketchLoads works out each room's loads.

Owner: Rami Qureshi (AES Software Development) · Reviewer: Chen Wei

## What it does (v0.3)
- **Drawings:** imports a PDF page (through Pdfium) or an image at 1:N, or sets the scale from two points a known distance apart. A drawing can be shown in colour, grey or halftone, with its own opacity.
- **Tracing:** rooms are traced corner by corner, as in SketchFlow. Click each corner. Enter, double-click, right-click or clicking the first corner finishes the room; Backspace removes the last corner and Esc cancels. Corners and walls snap, and Shift or Ortho squares the line.
- **External walls are found from the trace.** A wall shared with another room is an inside wall. External walls are drawn in red.
- **Loads per room:** preliminary steady-state peak values.
  - **Heating:** conduction U·A·ΔT plus outdoor air at 1.2 × L/s × ΔT.
  - **Cooling, sensible:** conduction, solar through glass, people, lighting, equipment and outdoor air.
  - **Cooling, latent:** people, plus outdoor air at 3.0 × L/s × Δw.
- **Design data:** climate, U-values, window share, solar, infiltration, margins and a table of space types. Each room can override its window share and people count, and set whether its roof and floor are exposed.
- **Results:** per room, per level and in W/m², with a breakdown for each room.
- **Systems:** AHU → zone → room. Each room goes in one zone, rooms are coloured by AHU on the plan, and zones and AHUs show their totals. These totals are sums of room peaks until the hourly method arrives.
- **Project summary:** every AHU, zone and room on one screen, with "OK" or the reason it needs attention (not in a zone, zero area, no height, unknown space type). Click a room to go to it.
- **Projects:** levels, `.sketchloads` project files, and `SketchLoads.exe plan.pdf` opens a drawing straight from the command line.

**The defaults are starting values (Brisbane-like) only. Check them on every project** against the climate data, NCC Section J and the brief.

## Download
Downloads are on the repo's **Releases** page, not under Actions. Every push builds the app on Windows and runs the tests:
- **"SketchLoads … test build (main)"** is the latest build of each branch;
- **version tags (`v*`)** get a proper release.

Each build has two downloads:
- **`SketchLoads-Setup-<version>.exe`, the installer.** It adds Start-menu and desktop shortcuts and opens `.sketchloads` files with a double-click. It installs for your user only, so no admin rights are needed.
- **`SketchLoads-<version>-portable.zip`.** Unzip it and run `SketchLoads.exe`, keeping `pdfium.dll` next to it.

Nothing is signed yet, so SmartScreen may ask: click "More info", then "Run anyway".

## Code
| Folder | What |
|---|---|
| `crates/canvas` | The tracing canvas: camera, grid background and theme, PDF and image import, underlays, snapping, corner tracing, calibration and polygon geometry. It's taken from SketchFlow v1.2.4 (`plan.rs`, `io.rs`, `core::drawing`) and kept in step with it by hand. |
| `crates/sketchloads` | The app (`main.rs`), the load engine (`loads.rs`) and systems (`systems.rs`). The engine files have no drawing or screen code. |
| `docs/` | Notes on how the canvas maps to SketchFlow. |

```
cargo test --workspace          # 16 tests, including a hand-checked office load
cargo run -p sketchloads        # needs pdfium.dll / libpdfium.so next to the binary for PDFs
```

## Next
The phases are in `docs/BUILD-BRIEF.md`. Phase 1 (systems and summary) is done. Phase 2 is walls with orientation, windows placed on walls, and walls next to unconditioned rooms.
