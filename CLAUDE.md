# SketchLoads

Follow `docs/BUILD-BRIEF.md`. It holds the rules for this repo and the feature phases, in order. Work on one phase at a time, and stop and report after each.

Quick reference:
- Test: `cargo test --workspace`
- Run: `cargo run -p sketchloads` (PDF import needs `pdfium.dll` / `libpdfium.so` next to the binary)
- Engine code has no UI in it; every calculation has a hand-calculated unit test.
- Never copy data or tables from CAMEL+, AIRAH DA09 or Australian Standards.
- Spending, installs, sign-ups and deletions are Mohamed's own actions: ask.
