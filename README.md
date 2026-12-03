# SketchLoads

**HVAC heating and cooling loads, room by room, traced straight over the architect's PDF.**

SketchLoads is an AES desktop app for Windows, written in Rust. Drawings are imported and traced on the same canvas SketchFlow uses: the same PDF import, scale calibration, snapping and look. The engineer traces the rooms, and SketchLoads works out each room's loads.

Owner: Rami Qureshi (AES Software Development) · Reviewer: Chen Wei

## What it does (v0.13)
- **Drawings:** imports a PDF page (through Pdfium) or an image at 1:N, or sets the scale from two points a known distance apart.
- **Tracing:** rooms are traced corner by corner, as in SketchFlow, with the same snapping.
- **Walls from the trace.** Each wall is external (red), internal, or a partition next to an unconditioned room (dashed orange), and has a compass bearing from the project's north angle.
- **Windows** are placed on external walls with the Window tool. Each has a size, sill height, glazing type, overhang, side fins and reveal. Walls without placed windows use a window percentage.
- **Neighbouring buildings** are traced with the Building tool and shade the windows.
- **Climate:** a location with monthly design dry-bulb, wet-bulb and daily range, entered by hand or loaded from a file.
- **Hourly method:** a 24-hour design day in each month, sun position by orientation, shading, and thermal storage by building weight. A Quick estimate (one steady-state peak) is still available.
- **Constructions:** U-value and surface density calculated from material layers, with a starter library.
- **Systems:** AHU → zone → room, with coincident peaks for zones, AHUs and the whole building, and plant diversity factors.
- **AHU sizing:** constant volume, VAV, heat pump / VRF and direct evaporative systems; coil by leaving temperature, bypass factor or fixed air quantity; reheat; heat exchanger or indirect evaporative cooler on the outdoor air; chilled and heating water circuits; a psychrometric chart per AHU.
- **Outputs:** project summary with input checks, load profile graphs, a 3D view, a PDF load report with selectable sections, and an Excel export.
- **Editing many rooms:** a rooms table with fill-down, on this level or the whole project.
- **Plan tools:** Shift+click selects several rooms; drag a selected room to move them all, Duplicate (Ctrl+D) copies them. A Dimension tool measures between two points, and Move drawing drags a PDF into place.
- **My constructions:** build your own walls and roofs from material layers.
- **Sun and shade check:** for the selected room, the share of each window in direct sun at any month and hour.
- **Batch use:** `SketchLoads.exe project.sketchloads --report out.pdf --excel out.xlsx` writes the report without opening a window.

## Values that must be checked on every project
SketchLoads ships no copied climate or standards data. These are starting values only:
- **Climate data.** The default location is a placeholder (Brisbane's position, the same design point every month). Enter the project's design data.
- **Clear-sky sun model.** An open model (Meinel direct beam, Liu and Jordan diffuse), not ASHRAE's, which needs per-location data AES doesn't hold.
- **Thermal storage.** The conduction and radiant time series are computed first-order responses, not ASHRAE's published tables. Results have not yet been compared with a published worked example.
- **Outdoor air.** AHU outdoor air is the sum of the rooms by default. A multiple-spaces option (Y = X / (1 + X − Z)) is available, but it has not been compared with the AS 1668.2 procedure, because AES doesn't hold the standard.
- **Materials, glazing, space types, radiant fractions, sol-air factor, daily temperature profile, weight class limits.** All generic.

## Not built yet
- Fan heat, duct gains and humidity control equipment.
- A drawn shadow on the plan (the sun and shade check gives percentages).
- Undo.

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
| `crates/sketchloads` | The app (`main.rs`, `ui2.rs`, `ui3.rs`), glue (`calc.rs`, `report.rs`, `pdfw.rs`) and the engine: `loads.rs`, `walls.rs`, `solar.rs`, `climate.rs`, `hourly.rs`, `constructions.rs`, `psychro.rs`, `coil.rs`, `systems.rs`. The engine files have no drawing or screen code. |
| `docs/` | Notes on how the canvas maps to SketchFlow. |

```
cargo test --workspace          # 47 tests, each calculation checked by hand in its comments
cargo run -p sketchloads        # needs pdfium.dll / libpdfium.so next to the binary for PDFs
```

## Next
All ten phases in `docs/BUILD-BRIEF.md` have a first version. What remains is listed under "Not built yet" and "Values that must be checked" above.
