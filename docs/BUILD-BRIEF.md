# SketchLoads build brief (for the coding agent)

You are continuing SketchLoads, an AES desktop app (Rust, egui) that estimates HVAC heating and cooling loads from rooms traced over a PDF floor plan. Owner: Rami Qureshi. Reviewer: Chen Wei. Decisions and purchases: Mohamed.

The goal of this brief is to close the feature gap with ACADS-BSG CAMEL+ (the Australian market leader) while staying original work.

## 1. Read first
- `README.md`: what v0.2 does.
- `crates/canvas/src/lib.rs`: the tracing canvas (camera, background, PDF import, snapping, `Tracer`). It is a copy of SketchFlow's and must keep looking and behaving like SketchFlow.
- `crates/sketchloads/src/loads.rs`: the load engine. No UI code in here, ever.
- `crates/sketchloads/src/main.rs`: the app (state, plan, side panel, design data window, project file).

## 2. Rules that apply to every phase
1. **Original work only.** Do not copy CAMEL+ screens, wording, file formats or data. Do not copy tables from AIRAH DA09, AS 1668.2 or any other copyrighted document. Implement published physics and methods, with data that is open, computed, or entered by the user.
2. **Anything not verified against a source is marked.** Default values carry `[CHECK]` in the UI text or a code comment, and the README lists them.
3. **Engine and UI stay separate.** New calculations go in `crates/sketchloads/src/` engine modules (`loads.rs`, and new files such as `climate.rs`, `solar.rs`, `psychro.rs`, `systems.rs`). They take plain structs and return plain structs.
4. **Every calculation has a unit test with a hand calculation** written out in the comments, as in `hand_calculation_office`. Where a published worked example exists, test against it and cite it.
5. **Old project files keep opening.** Every new field in a saved struct has `#[serde(default)]`. Add a test that loads a v0.2 file.
6. **One phase at a time.** For each phase: branch `phase-N-name`, build, `cargo test --workspace`, push, confirm the GitHub build is green, open a pull request to `main`, then stop and report. Do not start the next phase until told.
7. **Bump the version** in `crates/sketchloads/Cargo.toml` and `installer/sketchloads.iss` each phase (0.3.0, 0.4.0, …).
8. **Do not touch** the `Mustafam9119/SketchFlow-App` repo.
9. **Mohamed's actions only:** spending, installs, sign-ups, deleting anything, and clicking Allow on prompts. If a phase needs a standard or data you do not have, stop and ask.
10. Keep the UI in plain English, SI units, and SketchFlow's look (`canvas::apply_theme`, grey tool bar, red primary buttons).

## 3. Phases, in order

### Phase 1: AHU → zone → room, and a summary screen (v0.3.0)
- Model: `Ahu { id, name, zones }`, `Zone { id, name, room_ids }`. A room belongs to at most one zone. Rooms can sit on any level.
- UI: a "Systems" tree in the side panel to add, rename, delete, and move rooms between zones and AHUs. Colour rooms on the plan by AHU.
- Summary screen (a window or tab): one row per AHU, zone and room, with a tick or cross for "inputs valid" and a reason for each cross (no zone, zero area, unknown space type, no height). Clicking a row selects that item.
- Totals per zone and per AHU. For now these are sums of room peaks; label them "sum of room peaks".
- Done when: a project with 2 AHUs, 3 zones and 6 rooms saves, reopens, and shows correct subtotals in a test.

### Phase 2: Walls, orientation, windows, adjacency (v0.4.0)
- Derive a `Wall` for every room edge piece from `loads::external_pieces`: length, azimuth of the outward normal, and kind: `External`, `Internal` (other conditioned room), or `Partition` (next to an unconditioned room).
- Project setting "North angle" (degrees) with a north arrow on the plan. Azimuth = edge normal rotated by the north angle. Test all four cardinal walls and a 45° wall.
- A room can be marked "unconditioned"; walls next to it become partitions with their own U-value and an adjacent temperature (default: mean of indoor and outdoor, `[CHECK]`).
- Windows are placed on a wall: a Window tool that snaps to an external wall; each window has width, height, sill height, and a glazing type (U, SHGC). Draw them on the plan. Keep the room-level window percentage as a fallback when a wall has no windows.
- Engine: conduction per wall and per window. Solar still uses one peak value until phase 4.
- Done when: the office hand-calc test still passes through the fallback path, and a new test covers a room with two placed windows on different walls.

### Phase 3: Climate data and sun position (v0.5.0)
- `climate.rs`: `Location { name, latitude, longitude, timezone, monthly: [MonthDesign; 12] }` with design dry-bulb, coincident wet-bulb and daily range per month, plus winter design.
- Data: do **not** copy CAMEL+ or DA09 tables. Ship a user-editable location table (stored in the project and exportable as JSON). Seed it only with values derived from open data (for example Bureau of Meteorology climate statistics), with the source and date recorded per location and `[CHECK]` until Mohamed confirms. If no acceptable open source is found, ship it empty with manual entry and report that.
- `solar.rs`: solar altitude and azimuth from latitude, day of year and solar time; direct and diffuse irradiance on a surface of any azimuth and tilt using the ASHRAE clear-sky model (ASHRAE Handbook of Fundamentals, Climatic Design Information chapter). Southern and northern hemisphere. Test against published sun-position values for Brisbane at the solstices and equinox.
- Hourly outdoor temperature profile from the design dry-bulb and daily range.

### Phase 4: Hourly cooling load method (v0.6.0)
- Replace the steady-state cooling path with a 24-hour design-day calculation for each month using the ASHRAE Radiant Time Series method (ASHRAE Handbook of Fundamentals, Nonresidential Cooling and Heating Load Calculations chapter). Keep the steady-state path as "Quick estimate".
- Inputs added: schedules for people, lights and equipment (hourly fractions), radiant/convective splits, construction weight (light, medium, heavy) selecting the RTS and conduction time series.
- Outputs: 12 × 24 load table per room; room peak with its month and hour; zone and AHU **coincident** peaks (sum the hourly profiles, then take the maximum); plant block load.
- Diversity factors (0.25–1.0) for people, lights and equipment applied at plant level.
- Heating stays steady-state at winter design with no gains credited.
- Done when: results reproduce a published ASHRAE worked example within 5 %, and a test shows that the coincident AHU peak is no greater than the sum of room peaks.

### Phase 5: Shading (v0.7.0)
- Per window: overhang (depth, height above head, side extensions), side fins, reveal depth. Compute the sunlit fraction of the glass each hour from sun position; shaded glass receives diffuse only.
- Adjacent buildings: traced as polygons with a height on the plan; they shade walls and windows by ray test from the window centre (then a grid of points).
- A shadow preview for a selected wall by month and hour.
- Tests: overhang geometry cases with hand calculations (fully sunlit, fully shaded, half shaded).

### Phase 6: Constructions library (v0.8.0)
- Materials (conductivity, density, specific heat) and constructions built from layers. Compute U-value (with surface resistances) and surface density from the layers; never store copied catalogue U-values.
- A small starter library of generic Australian wall, roof, floor and glazing types, each `[CHECK]`. Project-level custom constructions. Assign per wall kind, per room override.
- Surface density selects the construction weight used in phase 4.

### Phase 7: Outdoor air and psychrometrics (v0.9.0)
- Outdoor air per room as L/s per person, L/s per m², air changes, or fixed L/s; or per AHU as fixed L/s or % of supply air.
- Multi-room systems to AS 1668.2: implement the multiple-enclosure calculation **only from the standard itself**. AES does not yet hold it, so stop and ask Mohamed for it; until then ship the simple sum and label it.
- `psychro.rs`: moist-air properties from dry-bulb, wet-bulb and pressure (ASHRAE Handbook of Fundamentals, Psychrometrics chapter equations): humidity ratio, enthalpy, dew point, relative humidity, specific volume. Test against published table values.
- Coil per AHU: specify bypass factor, leaving-coil temperature, or a fixed air quantity; calculate supply air quantity per room, zone and AHU, mixed-air state, coil load (sensible, latent, total), apparatus dew point.
- A psychrometric chart per AHU showing outdoor, room, mixed, off-coil and supply states.

### Phase 8: System types (v0.10.0)
- `systems.rs`: constant volume, VAV (with minimum turndown), zone reheat, reverse-cycle heat pump and VRF, direct and indirect evaporative cooling, outdoor-air preconditioner or air-to-air heat exchanger (effectiveness).
- Chillers, boilers and circuits: group AHUs into circuits and report coincident circuit peaks.
- Each system type gets its own test case.

### Phase 9: Reports and export (v0.11.0)
- PDF report: project details and notes, design data, summary tables of loads and air quantities per AHU, zone and room, a load chart per room (every component with its inputs), check figures (W/m², L/s·m², m²/person), and the psychrometric chart. Let the user tick which sections to include and save that choice as a template.
- Graphs of load by hour and by month.
- Excel export of all result tables (`rust_xlsxwriter`).

### Phase 10: Speed of use (v0.12.0)
- Help text on every input (hover).
- A table view of all rooms with fill-down and copy and paste across cells; global changes (for example set every office to a new lighting density).
- Live 3D preview of rooms, walls, windows and shading.
- Dimensions, multi-select with move and copy, and moving a drawing with the mouse, ported from SketchFlow's plan tools.

## 4. Report format after each phase
1. What was built, in five lines or fewer.
2. Test results and the hand calculations or published examples they check against.
3. Every `[CHECK]` value added, with what is needed to verify it.
4. Anything blocked on Mohamed.
5. Link to the pull request and to the test build under Releases.
