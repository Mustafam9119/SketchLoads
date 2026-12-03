//! SketchLoads: HVAC heating and cooling loads, room by room.
//!
//! v0 (3 Dec 2026, Rami Qureshi): the drawing side. It uses SketchFlow's canvas
//! (`sketchflow-canvas`): the same PDF / image import through Pdfium, the same scale calibration,
//! the same snapping and corner-by-corner tracing, and the same background (canvas fill, white page,
//! 0.1 m grid, origin cross, grey tool bar, red primary buttons). Rooms are traced as polygons;
//! areas, perimeters and volumes are shown. The load calculation comes next and stays separate
//! from the drawing code.
// parts of the engine API are used only by tests or kept for later screens
#![allow(dead_code)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use serde::{Deserialize, Serialize};
use sketchloads_canvas::{self as canvas, import, Bg, Camera, Snap, SnapCfg, SnapEdge, SnapPoint, TraceEvent, Tracer, Underlays};
use std::path::PathBuf;

mod calc;
mod climate;
mod coil;
mod constructions;
mod hourly;
mod loads;
mod pdfw;
mod psychro;
mod report;
mod solar;
mod systems;
mod ui2;
mod ui3;
mod walls;
use climate::Location;
use loads::{Design, Loads, OaSpec};
use solar::{Obstruction, Shade};
use std::cell::RefCell;
use std::rc::Rc;
use std::collections::HashMap;
use systems::{Ahu, Zone};

/// Plan colours per AHU (rooms not on a system keep the default blue-grey).
const AHU_COLOURS: [(u8, u8, u8); 8] = [(0x17, 0x69, 0xA8), (0x2E, 0x8B, 0x57), (0x8E, 0x44, 0xAD), (0x00, 0x8B, 0x8B), (0xB5, 0x65, 0x1D), (0xC2, 0x18, 0x5B), (0x55, 0x6B, 0x2F), (0x45, 0x5A, 0x64)];
fn ahu_colour(i: usize) -> Color32 {
    let (r, g, b) = AHU_COLOURS[i % AHU_COLOURS.len()];
    Color32::from_rgb(r, g, b)
}

const ROOM_FILL: Color32 = Color32::from_rgba_premultiplied(3, 12, 18, 28);
const WINDOW_BLUE: Color32 = Color32::from_rgb(0x29, 0xB6, 0xF6);
const PARTITION: Color32 = Color32::from_rgb(0xE6, 0x7E, 0x22);
const ROOM_SEL_FILL: Color32 = Color32::from_rgba_premultiplied(37, 22, 0, 40);

// ---------------------------------------------------------------- model
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Room {
    id: u32,
    name: String,
    /// corners (m, y up), anticlockwise or clockwise
    pts: Vec<(f64, f64)>,
    /// floor-to-ceiling height (m)
    height: f64,
    space_type: String,
    /// window share of this room's external wall; None = project value
    #[serde(default)]
    window_ratio: Option<f64>,
    /// roof above is outside (top floor or single storey)
    #[serde(default = "yes")]
    roof_exposed: bool,
    /// floor below is outside or unconditioned
    #[serde(default)]
    floor_exposed: bool,
    /// people set by hand; None = from the space type
    #[serde(default)]
    people: Option<f64>,
    /// not air conditioned: no loads, and walls next to it are partitions
    #[serde(default)]
    unconditioned: bool,
    /// windows placed on this room's walls
    #[serde(default)]
    windows: Vec<WindowDef>,
    /// outdoor air set for this room; None = from the space type
    #[serde(default)]
    oa: Option<OaSpec>,
}
/// A window placed on a room edge.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct WindowDef {
    /// room edge (corner `edge` to the next corner)
    edge: usize,
    /// distance of the window's centre from the edge's first corner (m)
    pos: f64,
    width: f64,
    height: f64,
    sill: f64,
    glazing: String,
    #[serde(default)]
    shade: Shade,
}
fn yes() -> bool {
    true
}
impl Room {
    fn area(&self) -> f64 {
        canvas::poly_area(&self.pts)
    }
}

struct Level {
    id: String,
    name: String,
    bgs: Vec<Bg>,
    rooms: Vec<Room>,
    /// neighbouring buildings that shade this level
    buildings: Vec<Obstruction>,
    /// dimension lines drawn on the plan
    dims: Vec<[(f64, f64); 2]>,
}

/// A drawing as saved: the same fields SketchFlow saves for `floor.bg`.
#[derive(Serialize, Deserialize)]
struct BgFile {
    src: Option<String>,
    x: f64,
    y: f64,
    scale: f64,
    opacity: f64,
    tone: String,
    hidden: bool,
    name: String,
    ratio: Option<f64>,
    pt: Option<f64>,
    dpi: Option<f64>,
    page: Option<f64>,
}
impl From<&Bg> for BgFile {
    fn from(b: &Bg) -> Self {
        BgFile { src: b.src.clone(), x: b.x, y: b.y, scale: b.scale, opacity: b.opacity, tone: b.tone.clone(), hidden: b.hidden, name: b.name.clone(), ratio: b.ratio, pt: b.pt, dpi: b.dpi, page: b.page }
    }
}
impl From<BgFile> for Bg {
    fn from(b: BgFile) -> Self {
        Bg { src: b.src, x: b.x, y: b.y, scale: b.scale, opacity: b.opacity, tone: b.tone, hidden: b.hidden, name: b.name, ratio: b.ratio, pt: b.pt, dpi: b.dpi, page: b.page }
    }
}
#[derive(Serialize, Deserialize)]
struct LevelFile {
    id: String,
    name: String,
    bgs: Vec<BgFile>,
    rooms: Vec<Room>,
    #[serde(default)]
    buildings: Vec<Obstruction>,
    #[serde(default)]
    dims: Vec<[(f64, f64); 2]>,
}
#[derive(Serialize, Deserialize)]
struct ProjectFile {
    app: String,
    version: u32,
    next_id: u32,
    #[serde(default)]
    design: Design,
    /// systems (added in v0.3; older files have none)
    #[serde(default)]
    ahus: Vec<Ahu>,
    /// climate (added in v0.5)
    #[serde(default)]
    location: Location,
    /// project details and the report template (added in v0.11)
    #[serde(default)]
    info: report::ProjectInfo,
    #[serde(default)]
    report: report::ReportOptions,
    levels: Vec<LevelFile>,
}

// ---------------------------------------------------------------- app state
#[derive(Clone, Copy, PartialEq)]
enum Tool {
    Select,
    Room,
    Window,
    Building,
    Dimension,
    MoveDrawing,
    Calibrate,
}

struct ImportState {
    bytes: Vec<u8>,
    pdf: bool,
    name: String,
    thumbs: Vec<Option<egui::TextureHandle>>,
    page: usize,
    ratio: f64,
    dpi: f64,
    opacity: f64,
    error: Option<String>,
}

struct App {
    design: Design,
    show_design: bool,
    ahus: Vec<Ahu>,
    show_summary: bool,
    location: Location,
    show_method: bool,
    info: report::ProjectInfo,
    report: report::ReportOptions,
    /// AHU whose details window is open
    ahu_win: Option<u32>,
    show_report: bool,
    show_profile: bool,
    profile_month: Option<usize>,
    profile_room: bool,
    show_table: bool,
    table_all_levels: bool,
    show_3d: bool,
    /// 3D view: turn and tilt (radians)
    view3d: (f32, f32),
    /// results of the last calculation, with the fingerprint of the inputs they belong to
    cache: RefCell<Option<(u64, Rc<calc::Results>)>>,
    levels: Vec<Level>,
    cur: usize,
    cam: Camera,
    need_fit: bool,
    tool: Tool,
    tracer: Tracer,
    cal_pts: Vec<(f64, f64)>,
    cal_ask: Option<((f64, f64), (f64, f64), f64)>,
    import: Option<ImportState>,
    under: Underlays,
    snap: SnapCfg,
    sel: Option<usize>,
    /// more selected rooms (Shift+click), besides `sel`
    multi: Vec<usize>,
    /// rooms being dragged: where the drag started and each room's corners at that moment
    drag: Option<((f64, f64), Vec<(usize, Vec<(f64, f64)>)>)>,
    /// first point of a dimension being drawn
    dim_first: Option<(f64, f64)>,
    show_layers: bool,
    /// month (0-11) and hour for the sun and shade check
    shade_at: (usize, usize),
    bg_sel: usize,
    next_id: u32,
    toast: Option<(String, f64)>,
    path: Option<PathBuf>,
    pointer: Option<(f64, f64)>,
    /// a drawing given on the command line, opened in the import window on the first frame
    pending: Option<PathBuf>,
}

impl App {
    fn new() -> Self {
        App {
            levels: vec![Level { id: "L1".into(), name: "Ground".into(), bgs: vec![], rooms: vec![], buildings: vec![], dims: vec![] }],
            cur: 0,
            cam: Camera::default(),
            need_fit: true,
            tool: Tool::Select,
            tracer: Tracer::new(3, true),
            cal_pts: vec![],
            cal_ask: None,
            import: None,
            under: Underlays::default(),
            snap: SnapCfg::default(),
            sel: None,
            multi: vec![],
            drag: None,
            dim_first: None,
            show_layers: false,
            shade_at: (11, 15),
            bg_sel: 0,
            next_id: 1,
            toast: None,
            design: Design::default(),
            show_design: false,
            ahus: vec![],
            show_summary: false,
            location: Location::default(),
            show_method: false,
            info: report::ProjectInfo::default(),
            report: report::ReportOptions::default(),
            ahu_win: None,
            show_report: false,
            show_profile: false,
            profile_month: None,
            profile_room: false,
            show_table: false,
            table_all_levels: false,
            show_3d: false,
            view3d: (0.6, 0.9),
            cache: RefCell::new(None),
            path: None,
            pointer: None,
            pending: None,
        }
    }
    fn level(&self) -> &Level {
        &self.levels[self.cur]
    }
    fn level_mut(&mut self) -> &mut Level {
        &mut self.levels[self.cur]
    }
    fn toast(&mut self, ctx: &egui::Context, msg: impl Into<String>) {
        self.toast = Some((msg.into(), ctx.input(|i| i.time) + 3.5));
    }
    fn set_tool(&mut self, t: Tool) {
        self.tool = t;
        self.tracer.pts.clear();
        self.cal_pts.clear();
        self.dim_first = None;
        self.drag = None;
    }

    /// Indices of every selected room on this level.
    fn selected_rooms(&self) -> Vec<usize> {
        let n = self.level().rooms.len();
        let mut v: Vec<usize> = self.sel.into_iter().chain(self.multi.iter().copied()).filter(|i| *i < n).collect();
        v.sort();
        v.dedup();
        v
    }
    fn delete_selected(&mut self) {
        for i in self.selected_rooms().into_iter().rev() {
            self.level_mut().rooms.remove(i);
        }
        self.sel = None;
        self.multi.clear();
    }
    /// Copy the selected rooms 1 m to the right and down, with their windows; the copies become the selection.
    fn duplicate_selected(&mut self) {
        let picked = self.selected_rooms();
        if picked.is_empty() {
            return;
        }
        let mut new = vec![];
        for i in picked {
            let mut r = self.level().rooms[i].clone();
            r.id = self.new_id();
            r.name = format!("{} copy", r.name);
            r.pts = r.pts.iter().map(|p| (p.0 + 1.0, p.1 - 1.0)).collect();
            self.level_mut().rooms.push(r);
            new.push(self.level().rooms.len() - 1);
        }
        self.sel = new.first().copied();
        self.multi = new.into_iter().skip(1).collect();
    }

    /// Corners and walls of the rooms on this level (and the trace in progress) to snap to.
    fn snap_targets(&self) -> (Vec<SnapPoint>, Vec<SnapEdge>) {
        let mut pts = vec![];
        let mut edges = vec![];
        for r in &self.level().rooms {
            let n = r.pts.len();
            for (k, &(x, y)) in r.pts.iter().enumerate() {
                pts.push(SnapPoint { x, y, label: format!("{} · {}", r.name, k + 1) });
                edges.push(SnapEdge { a: (x, y), b: r.pts[(k + 1) % n], label: format!("wall of {}", r.name) });
            }
        }
        for (k, &(x, y)) in self.tracer.pts.iter().enumerate() {
            pts.push(SnapPoint { x, y, label: if k == 0 { "start (closes the room)".into() } else { format!("{}", k + 1) } });
        }
        (pts, edges)
    }

    fn fit(&mut self, ctx: &egui::Context, rect: Rect) {
        let lid = self.level().id.clone();
        let bgs = self.level().bgs.clone();
        let mut pts: Vec<(f64, f64)> = self.level().rooms.iter().flat_map(|r| r.pts.iter().copied()).collect();
        if pts.is_empty() {
            pts = self.under.extents(ctx, &lid, &bgs);
        }
        self.cam.fit(rect, &pts);
    }

    // ------------------------------------------------------------ files
    fn to_file(&self) -> ProjectFile {
        ProjectFile {
            app: "SketchLoads".into(),
            version: 1,
            next_id: self.next_id,
            design: self.design.clone(),
            ahus: self.ahus.clone(),
            location: self.location.clone(),
            info: self.info.clone(),
            report: self.report,
            levels: self
                .levels
                .iter()
                .map(|l| LevelFile { id: l.id.clone(), name: l.name.clone(), bgs: l.bgs.iter().map(BgFile::from).collect(), rooms: l.rooms.clone(), buildings: l.buildings.clone(), dims: l.dims.clone() })
                .collect(),
        }
    }
    fn save(&mut self, ctx: &egui::Context, ask: bool) {
        let path = if ask || self.path.is_none() {
            rfd::FileDialog::new().add_filter("SketchLoads project", &["sketchloads"]).set_file_name("Project.sketchloads").save_file()
        } else {
            self.path.clone()
        };
        let Some(path) = path else { return };
        match serde_json::to_vec(&self.to_file()).map_err(|e| e.to_string()).and_then(|b| std::fs::write(&path, b).map_err(|e| e.to_string())) {
            Ok(()) => {
                self.path = Some(path);
                self.toast(ctx, "Saved.");
            }
            Err(e) => self.toast(ctx, format!("Could not save: {e}")),
        }
    }
    fn open(&mut self, ctx: &egui::Context) {
        let Some(path) = rfd::FileDialog::new().add_filter("SketchLoads project", &["sketchloads"]).pick_file() else { return };
        self.open_path(ctx, path);
    }
    /// Replace the project with the contents of a project file (which must have a level).
    fn apply_file(&mut self, f: ProjectFile) {
        *self = App::new();
        self.next_id = f.next_id;
        self.design = f.design;
        self.ahus = f.ahus;
        self.location = f.location;
        self.info = f.info;
        self.report = f.report;
        self.levels = f.levels.into_iter().map(|l| Level { id: l.id, name: l.name, bgs: l.bgs.into_iter().map(Bg::from).collect(), rooms: l.rooms, buildings: l.buildings, dims: l.dims }).collect();
        self.prune_systems();
    }
    /// Take deleted rooms off their zones.
    fn prune_systems(&mut self) {
        let ids: Vec<u32> = self.levels.iter().flat_map(|l| l.rooms.iter().map(|r| r.id)).collect();
        systems::prune(&mut self.ahus, &|id| ids.contains(&id));
    }
    /// A new id that no room, AHU or zone is using (also safe for files whose counter is behind).
    fn new_id(&mut self) -> u32 {
        loop {
            let id = self.next_id;
            self.next_id += 1;
            let used = self.levels.iter().any(|l| l.rooms.iter().any(|r| r.id == id)) || self.ahus.iter().any(|a| a.id == id || a.zones.iter().any(|z| z.id == id));
            if !used {
                return id;
            }
        }
    }

    /// Open a project file (from File > Open, or a .sketchloads file double-clicked in Windows).
    fn open_path(&mut self, ctx: &egui::Context, path: PathBuf) {
        let res: Result<ProjectFile, String> = std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| serde_json::from_slice(&b).map_err(|e| e.to_string()));
        match res {
            Ok(f) if !f.levels.is_empty() => {
                self.apply_file(f);
                self.path = Some(path);
            }
            Ok(_) => self.toast(ctx, "That project has no levels."),
            Err(e) => self.toast(ctx, format!("Could not open the file: {e}")),
        }
    }

    // ------------------------------------------------------------ import (as SketchFlow)
    fn start_import(&mut self, ctx: &egui::Context) {
        let Some(f) = rfd::FileDialog::new()
            .add_filter("PDF or image", &["pdf", "PDF", "png", "jpg", "jpeg", "PNG", "JPG", "JPEG", "bmp", "gif", "tif", "tiff"])
            .pick_file()
        else {
            return;
        };
        self.import_path(ctx, f);
    }
    /// Open the import window for a file (also used for a drawing given on the command line).
    fn import_path(&mut self, ctx: &egui::Context, f: PathBuf) {
        let Ok(bytes) = std::fs::read(&f) else { return };
        let pdf = import::is_pdf(&bytes);
        let thumbs = if pdf {
            match import::pdf_pages(&bytes) {
                Ok(p) => import::pdf_thumbs(&bytes, p.len()),
                Err(e) => {
                    self.toast(ctx, e);
                    return;
                }
            }
        } else {
            match import::image_thumb(&bytes) {
                Some(t) => vec![Some(t)],
                None => {
                    self.toast(ctx, "Could not open the file.");
                    return;
                }
            }
        };
        let thumbs = thumbs
            .into_iter()
            .enumerate()
            .map(|(i, im)| im.map(|im| ctx.load_texture(format!("impthumb{i}"), im, egui::TextureOptions::LINEAR)))
            .collect();
        let name = f.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        self.import = Some(ImportState { bytes, pdf, name, thumbs, page: 0, ratio: 100.0, dpi: 150.0, opacity: 0.55, error: None });
    }

    fn import_window(&mut self, ctx: &egui::Context) {
        let Some(st) = self.import.as_mut() else { return };
        let mut open = true;
        let mut go = false;
        egui::Window::new("Import a drawing").open(&mut open).collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.label(if st.pdf { "Pick the page to trace over." } else { "Image" });
            egui::ScrollArea::horizontal().max_height(200.0).show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (i, th) in st.thumbs.iter().enumerate() {
                        ui.vertical(|ui| {
                            let on = st.page == i;
                            let r = if let Some(t) = th {
                                ui.add(egui::ImageButton::new(egui::load::SizedTexture::new(t.id(), t.size_vec2())).selected(on))
                            } else {
                                ui.add(egui::Button::new(format!("Page {}", i + 1)).selected(on).min_size(Vec2::new(110.0, 150.0)))
                            };
                            if r.clicked() {
                                st.page = i;
                            }
                            ui.label(format!("Page {}", i + 1));
                        });
                    }
                });
            });
            ui.separator();
            egui::Grid::new("imp").num_columns(2).show(ui, |ui| {
                ui.label("Name");
                ui.text_edit_singleline(&mut st.name);
                ui.end_row();
                ui.label("Drawing scale");
                egui::ComboBox::from_id_salt("ratio").selected_text(format!("1:{}", st.ratio)).show_ui(ui, |ui| {
                    for r in import::SCALE_PRESETS {
                        ui.selectable_value(&mut st.ratio, r, format!("1:{r}"));
                    }
                });
                ui.end_row();
                if !st.pdf {
                    ui.label("Image DPI");
                    ui.add(egui::DragValue::new(&mut st.dpi).range(10.0..=2400.0));
                    ui.end_row();
                }
                ui.label("Opacity");
                ui.add(egui::Slider::new(&mut st.opacity, 0.1..=1.0));
                ui.end_row();
            });
            ui.label(egui::RichText::new("You can set the exact scale afterwards with Scale drawing (two points a known distance apart).").small().color(Color32::GRAY));
            if let Some(e) = &st.error {
                ui.colored_label(canvas::RED, e);
            }
            ui.horizontal(|ui| {
                if canvas::red_button(ui, "Import").clicked() {
                    go = true;
                }
            });
        });
        if go {
            let page = st.page;
            match import::make_bg(&st.bytes, page, st.ratio, st.dpi, st.opacity, &st.name) {
                Ok(bg) => {
                    let lvl = self.level_mut();
                    lvl.bgs.push(bg);
                    self.bg_sel = self.level().bgs.len() - 1;
                    self.import = None;
                    self.need_fit = true;
                    self.toast(ctx, "Drawing imported. Use Scale drawing to check its scale.");
                }
                Err(e) => st.error = Some(e),
            }
        } else if !open {
            self.import = None;
        }
    }

    fn calibrate_dialog(&mut self, ctx: &egui::Context) {
        let Some((p1, p2, mut real)) = self.cal_ask else { return };
        let mut open = true;
        let (mut apply, mut cancel) = (false, false);
        egui::Window::new("Scale the drawing").open(&mut open).collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            let cur = ((p2.0 - p1.0).powi(2) + (p2.1 - p1.1).powi(2)).sqrt();
            ui.label(format!("Distance on the drawing now: {:.3} m", cur));
            ui.horizontal(|ui| {
                ui.label("Real distance");
                ui.add(egui::DragValue::new(&mut real).speed(0.05).range(0.001..=100000.0).suffix(" m"));
            });
            ui.horizontal(|ui| {
                if canvas::red_button(ui, "Apply").clicked() {
                    apply = true;
                }
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
            });
        });
        if apply {
            let i = self.bg_sel;
            let ok = self.level_mut().bgs.get_mut(i).map(|bg| {
                let ok = bg.calibrate(p1, p2, real);
                if ok {
                    bg.ratio = None;
                }
                ok
            });
            if ok == Some(true) {
                self.toast(ctx, "Drawing scaled.");
            }
            self.cal_ask = None;
            self.set_tool(Tool::Select);
        } else if cancel || !open {
            self.cal_ask = None;
            self.set_tool(Tool::Select);
        } else {
            self.cal_ask = Some((p1, p2, real));
        }
    }

    // ------------------------------------------------------------ the tool bar above the plan
    fn tool_bar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        canvas::tool_bar_frame().show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(&self.level().name).strong().color(canvas::INK));
                ui.separator();
                if canvas::red_button(ui, "Import PDF").on_hover_text("Import a drawing (PDF or image) onto this level").clicked() {
                    self.start_import(ctx);
                }
                let has_bg = !self.level().bgs.is_empty();
                for (t, label, tip, enabled) in [
                    (Tool::Select, "Select", "Select and edit rooms", true),
                    (Tool::Room, "Room", "Trace a room: click each corner", true),
                    (Tool::Window, "Window", "Click an external wall (red) to place a window", true),
                    (Tool::Building, "Building", "Trace a neighbouring building that shades this one", true),
                    (Tool::Dimension, "Dimension", "Click two points to draw a dimension", true),
                    (Tool::Calibrate, "Scale drawing", "Click two points a known distance apart", has_bg),
                    (Tool::MoveDrawing, "Move drawing", "Drag the selected drawing to line it up", has_bg),
                ] {
                    let on = self.tool == t;
                    let r = ui.add_enabled(enabled, egui::Button::new(label).fill(if on { Color32::from_rgb(0xF2, 0xF4, 0xF6) } else { Color32::WHITE }).stroke(if on { Stroke::new(1.0_f32, canvas::WATER) } else { Stroke::NONE }));
                    if r.on_hover_text(tip).clicked() {
                        self.set_tool(t);
                    }
                }
                ui.separator();
                ui.checkbox(&mut self.snap.snap, "Snap");
                ui.checkbox(&mut self.snap.ortho, "Ortho");
                ui.separator();
                if ui.button("Fit view").clicked() {
                    self.need_fit = true;
                }
            });
        });
    }

    // ------------------------------------------------------------ the plan
    fn plan(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default().frame(egui::Frame::none().fill(canvas::CANVAS_FILL)).show(ctx, |ui| {
            self.tool_bar(ui, ctx);
            let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
            if self.need_fit {
                self.need_fit = false;
                self.fit(ctx, rect);
            }
            let painter = ui.painter_at(rect);
            self.cam.zoom_input(ctx, &resp, rect);
            self.cam.pan_input(&resp);
            canvas::paint_background(&painter, &self.cam, rect, self.snap.step, "Grid 0.10 m");
            let (lid, bgs) = (self.level().id.clone(), self.level().bgs.clone());
            self.under.retain_level(&lid, &bgs);
            self.under.paint(ctx, &painter, &self.cam, rect, &lid, &bgs, Some(self.bg_sel));
            canvas::paint_origin(&painter, &self.cam, rect);
            self.paint_rooms(&painter, rect);

            let shift = ctx.input(|i| i.modifiers.shift);
            let (pts, edges) = self.snap_targets();
            let anchor = match self.tool {
                Tool::Room | Tool::Building => self.tracer.pts.last().copied(),
                Tool::Window | Tool::MoveDrawing => None,
                Tool::Dimension => self.dim_first,
                Tool::Calibrate => self.cal_pts.last().copied(),
                Tool::Select => None,
            };
            let snap: Option<Snap> = resp.hover_pos().map(|hp| canvas::snap_pick(&self.cam, rect, hp, anchor, shift, &self.snap, &pts, &edges));
            self.pointer = resp.hover_pos().map(|hp| self.cam.s2w(rect, hp));

            if self.cal_ask.is_none() && self.import.is_none() {
                match self.tool {
                    Tool::Window => {
                        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                            self.set_tool(Tool::Select);
                        }
                        if resp.hovered() {
                            ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
                        }
                        if let Some(hp) = resp.hover_pos() {
                            let w = self.cam.s2w(rect, hp);
                            let res = self.results();
                            let hit = calc::nearest_external_wall(&self.level().rooms, &res.walls, w).filter(|h| h.3 * self.cam.scale < 12.0);
                            if let Some((ri, edge, pos, _)) = hit {
                                let r = &self.level().rooms[ri];
                                let n = r.pts.len();
                                let (a, b) = (r.pts[edge], r.pts[(edge + 1) % n]);
                                let len = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
                                let width = 1.8f64.min((len - 0.2).max(0.3));
                                let pos = pos.clamp(width / 2.0, (len - width / 2.0).max(width / 2.0));
                                let u = ((b.0 - a.0) / len, (b.1 - a.1) / len);
                                let (p0, p1) = ((a.0 + u.0 * (pos - width / 2.0), a.1 + u.1 * (pos - width / 2.0)), (a.0 + u.0 * (pos + width / 2.0), a.1 + u.1 * (pos + width / 2.0)));
                                painter.line_segment([self.cam.w2s(rect, p0.0, p0.1), self.cam.w2s(rect, p1.0, p1.1)], Stroke::new(7.0_f32, WINDOW_BLUE));
                                if resp.clicked() {
                                    let glazing = self.design.glazings.first().map(|g| g.name.clone()).unwrap_or_default();
                                    self.level_mut().rooms[ri].windows.push(WindowDef { edge, pos, width, height: 1.2, sill: 0.9, glazing, shade: Shade::default() });
                                    self.sel = Some(ri);
                                }
                            }
                        }
                        canvas::banner(&painter, rect, "Window — click an external wall (red) to place a window. Set its size, glazing and shading under Selected room. Esc finishes.", canvas::WATER);
                    }
                    Tool::Room | Tool::Building => {
                        let fmt = |m: f64| format!("{:.2} m", m);
                        let ev = self.tracer.input(ctx, &painter, &self.cam, rect, &resp, snap.as_ref(), canvas::WATER, &fmt);
                        match ev {
                            TraceEvent::Done(p) => {
                                if self.tool == Tool::Building {
                                    if p.len() >= 3 && canvas::poly_area(&p) > 1e-4 {
                                        let n = self.level().buildings.len() + 1;
                                        self.level_mut().buildings.push(Obstruction { name: format!("Building {n}"), pts: p, height: 10.0 });
                                    }
                                } else if p.len() >= 3 && canvas::poly_area(&p) > 1e-4 {
                                    let id = self.new_id();
                                    self.level_mut().rooms.push(Room { id, name: format!("Room {id}"), pts: p, height: 2.7, space_type: "Office".into(), window_ratio: None, roof_exposed: true, floor_exposed: false, people: None, unconditioned: false, windows: vec![], oa: None });
                                    self.sel = Some(self.level().rooms.len() - 1);
                                }
                            }
                            TraceEvent::Cancelled => self.set_tool(Tool::Select),
                            TraceEvent::None => {}
                        }
                        if self.tool == Tool::Building {
                            canvas::banner(&painter, rect, "Neighbouring building — click each corner; Enter or click the first corner to finish. Set its height under Neighbouring buildings. Esc cancels.", Color32::from_rgb(0x45, 0x5A, 0x64));
                        } else {
                        canvas::banner(&painter, rect, "Room — click each corner (corners and walls snap). Enter, double-click or right-click finishes · click the first corner to close · Backspace removes the last corner · Esc cancels.", canvas::WATER);
                        }
                    }
                    Tool::Calibrate => {
                        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                            self.set_tool(Tool::Select);
                        }
                        if resp.clicked() {
                            if let Some(s) = &snap {
                                self.cal_pts.push((s.x, s.y));
                            }
                        }
                        if let (Some(a), Some(s)) = (self.cal_pts.first(), &snap) {
                            let pa = self.cam.w2s(rect, a.0, a.1);
                            painter.line_segment([pa, self.cam.w2s(rect, s.x, s.y)], Stroke::new(2.0_f32, canvas::RED));
                            painter.circle_filled(pa, 4.0, canvas::RED);
                        }
                        if self.cal_pts.len() >= 2 {
                            let (a, b) = (self.cal_pts[0], self.cal_pts[1]);
                            let d = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
                            self.cal_ask = Some((a, b, (d * 1000.0).round() / 1000.0));
                            self.cal_pts.clear();
                        }
                        if resp.hovered() {
                            ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
                        }
                        canvas::banner(&painter, rect, "Scale the drawing — click two points a known distance apart. Esc cancels.", canvas::RED);
                    }
                    Tool::Dimension => {
                        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                            self.set_tool(Tool::Select);
                        }
                        if resp.hovered() {
                            ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
                        }
                        if let (Some(a), Some(sn)) = (self.dim_first, &snap) {
                            paint_dim(&painter, &self.cam, rect, a, (sn.x, sn.y));
                        }
                        if resp.clicked() {
                            if let Some(sn) = &snap {
                                match self.dim_first.take() {
                                    Some(a) if (a.0 - sn.x).abs() + (a.1 - sn.y).abs() > 1e-6 => self.level_mut().dims.push([a, (sn.x, sn.y)]),
                                    _ => self.dim_first = Some((sn.x, sn.y)),
                                }
                            }
                        }
                        canvas::banner(&painter, rect, "Dimension — click the two points to measure between (they snap). Remove dimensions under Drawings. Esc finishes.", canvas::INK);
                    }
                    Tool::MoveDrawing => {
                        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                            self.set_tool(Tool::Select);
                        }
                        if resp.hovered() {
                            ctx.set_cursor_icon(egui::CursorIcon::Move);
                        }
                        if resp.dragged_by(egui::PointerButton::Primary) {
                            let d = resp.drag_delta();
                            let (k, scale) = (self.bg_sel, self.cam.scale);
                            if let Some(bg) = self.level_mut().bgs.get_mut(k) {
                                bg.x += d.x as f64 / scale;
                                bg.y -= d.y as f64 / scale;
                            }
                        }
                        canvas::banner(&painter, rect, "Move drawing — drag the selected drawing (pick it under Drawings). Esc finishes.", canvas::INK);
                    }
                    Tool::Select => {
                        let shift_held = ctx.input(|i| i.modifiers.shift);
                        let hit = |app: &App, hp: Pos2| {
                            let w = app.cam.s2w(rect, hp);
                            app.level().rooms.iter().rposition(|r| canvas::point_in_poly(w, &r.pts))
                        };
                        if resp.clicked() {
                            if let Some(hp) = resp.interact_pointer_pos() {
                                let h = hit(self, hp);
                                if shift_held {
                                    // Shift+click adds a room to the selection or takes it out
                                    if let Some(i) = h {
                                        if self.sel == Some(i) {
                                            self.sel = self.multi.pop();
                                        } else if let Some(k) = self.multi.iter().position(|x| *x == i) {
                                            self.multi.remove(k);
                                        } else if self.sel.is_none() {
                                            self.sel = Some(i);
                                        } else {
                                            self.multi.push(i);
                                        }
                                    }
                                } else {
                                    self.sel = h;
                                    self.multi.clear();
                                }
                            }
                        }
                        // drag a selected room to move every selected room (the move snaps to the grid)
                        if resp.drag_started_by(egui::PointerButton::Primary) {
                            if let Some(hp) = resp.interact_pointer_pos() {
                                let selected = self.selected_rooms();
                                if hit(self, hp).map(|i| selected.contains(&i)).unwrap_or(false) {
                                    let start = self.cam.s2w(rect, hp);
                                    self.drag = Some((start, selected.iter().map(|i| (*i, self.level().rooms[*i].pts.clone())).collect()));
                                }
                            }
                        }
                        if let (Some((start, orig)), Some(hp)) = (self.drag.clone(), resp.interact_pointer_pos()) {
                            if resp.dragged_by(egui::PointerButton::Primary) {
                                let now = self.cam.s2w(rect, hp);
                                let (dx, dy) = self.snap.grid(now.0 - start.0, now.1 - start.1);
                                for (i, pts) in orig {
                                    if let Some(r) = self.level_mut().rooms.get_mut(i) {
                                        r.pts = pts.iter().map(|p| (p.0 + dx, p.1 + dy)).collect();
                                    }
                                }
                                ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                            }
                        }
                        if resp.drag_stopped() {
                            self.drag = None;
                        }
                        let (del, dup) = ctx.input(|i| (i.key_pressed(egui::Key::Delete), i.modifiers.command && i.key_pressed(egui::Key::D)));
                        if del && !ctx.wants_keyboard_input() {
                            self.delete_selected();
                        }
                        if dup && !ctx.wants_keyboard_input() {
                            self.duplicate_selected();
                        }
                    }
                }
                if self.tool != Tool::Select {
                    if let Some(s) = &snap {
                        canvas::draw_snap(&painter, &self.cam, rect, s, &pts, &edges);
                    }
                }
            }
            if let Some((x, y)) = self.pointer {
                canvas::paint_pointer(&painter, rect, x, y);
            }
            if self.level().bgs.is_empty() && self.level().rooms.is_empty() && self.tool == Tool::Select {
                painter.text(rect.center(), Align2::CENTER_CENTER, "No drawing. Import a PDF or an image of the floor plan to trace over it.", FontId::proportional(14.0), Color32::GRAY);
            }
            if let Some((msg, until)) = self.toast.clone() {
                if ctx.input(|i| i.time) < until {
                    let g = painter.layout_no_wrap(msg, FontId::proportional(12.5), Color32::WHITE);
                    let pos = Pos2::new(rect.center().x - g.size().x / 2.0, rect.bottom() - 40.0);
                    painter.rect_filled(Rect::from_min_size(pos, g.size()).expand2(Vec2::new(10.0, 6.0)), 5.0, canvas::INK);
                    painter.galley(pos, g, Color32::WHITE);
                    ctx.request_repaint();
                } else {
                    self.toast = None;
                }
            }
        });
    }

    /// The loads of every room on the current level (walls shared with another room are inside walls).
    /// Results for the whole project. Recalculated only when an input has changed.
    fn results(&self) -> Rc<calc::Results> {
        use std::hash::{Hash, Hasher};
        let rooms: Vec<(&Vec<Room>, &Vec<Obstruction>)> = self.levels.iter().map(|l| (&l.rooms, &l.buildings)).collect();
        let mut h = std::collections::hash_map::DefaultHasher::new();
        serde_json::to_string(&(&self.design, &self.location, &rooms)).unwrap_or_default().hash(&mut h);
        let key = h.finish();
        if let Some((k, r)) = self.cache.borrow().as_ref() {
            if *k == key {
                return r.clone();
            }
        }
        let r = Rc::new(calc::compute(&self.design, &self.location, &self.levels));
        *self.cache.borrow_mut() = Some((key, r.clone()));
        r
    }
    fn level_loads(&self) -> Vec<Loads> {
        self.loads_on(self.cur)
    }
    /// Loads of every room in the project, by room id.
    fn all_room_loads(&self) -> HashMap<u32, Loads> {
        self.results().loads.clone()
    }
    fn loads_on(&self, li: usize) -> Vec<Loads> {
        let res = self.results();
        self.levels[li].rooms.iter().map(|r| res.loads.get(&r.id).cloned().unwrap_or_default()).collect()
    }

    fn paint_rooms(&self, painter: &egui::Painter, rect: Rect) {
        let rooms = &self.level().rooms;
        let ld = self.level_loads();
        for (i, r) in rooms.iter().enumerate() {
            let sel = self.sel == Some(i) || self.multi.contains(&i);
            let sp: Vec<Pos2> = r.pts.iter().map(|(x, y)| self.cam.w2s(rect, *x, *y)).collect();
            let fill = match systems::ahu_index_of(&self.ahus, r.id) {
                _ if sel => ROOM_SEL_FILL,
                _ if r.unconditioned => Color32::from_rgba_unmultiplied(0x60, 0x60, 0x60, 30),
                Some(ai) => {
                    let c = ahu_colour(ai);
                    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 46)
                }
                None => ROOM_FILL,
            };
            fill_polygon(painter, &sp, fill);
            let col = if sel { canvas::SELECT } else { canvas::WATER };
            painter.add(egui::Shape::closed_line(sp.clone(), Stroke::new(if sel { 2.5_f32 } else { 1.5_f32 }, col)));
        }
        // neighbouring buildings
        for b in &self.level().buildings {
            let sp: Vec<Pos2> = b.pts.iter().map(|(x, y)| self.cam.w2s(rect, *x, *y)).collect();
            fill_polygon(painter, &sp, Color32::from_rgba_unmultiplied(0x45, 0x5A, 0x64, 70));
            painter.add(egui::Shape::closed_line(sp, Stroke::new(1.5_f32, Color32::from_rgb(0x45, 0x5A, 0x64))));
            let (cx, cy) = canvas::poly_centroid(&b.pts);
            painter.text(self.cam.w2s(rect, cx, cy), Align2::CENTER_CENTER, format!("{} · {:.0} m high", b.name, b.height), FontId::proportional(11.0), canvas::INK);
        }
        // walls: external heavier in red, next to unconditioned rooms dashed orange; then the windows
        let res = self.results();
        for r in rooms.iter().filter(|r| !r.unconditioned) {
            for w in res.walls.get(&r.id).into_iter().flatten() {
                let seg = [self.cam.w2s(rect, w.a.0, w.a.1), self.cam.w2s(rect, w.b.0, w.b.1)];
                match w.kind {
                    walls::WallKind::External => {
                        painter.line_segment(seg, Stroke::new(3.5_f32, canvas::RED.gamma_multiply(0.8)));
                    }
                    walls::WallKind::Partition => {
                        painter.add(egui::Shape::dashed_line(&seg, Stroke::new(3.0_f32, PARTITION), 8.0, 5.0));
                    }
                    walls::WallKind::Internal => {}
                }
            }
            let n = r.pts.len();
            for x in &r.windows {
                let (a, b) = (r.pts[x.edge % n], r.pts[(x.edge + 1) % n]);
                let len = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt().max(1e-9);
                let u = ((b.0 - a.0) / len, (b.1 - a.1) / len);
                let (p0, p1) = ((a.0 + u.0 * (x.pos - x.width / 2.0), a.1 + u.1 * (x.pos - x.width / 2.0)), (a.0 + u.0 * (x.pos + x.width / 2.0), a.1 + u.1 * (x.pos + x.width / 2.0)));
                let seg = [self.cam.w2s(rect, p0.0, p0.1), self.cam.w2s(rect, p1.0, p1.1)];
                painter.line_segment(seg, Stroke::new(7.0_f32, Color32::WHITE));
                painter.line_segment(seg, Stroke::new(4.0_f32, WINDOW_BLUE));
            }
        }
        for d in &self.level().dims {
            paint_dim(painter, &self.cam, rect, d[0], d[1]);
        }
        // north arrow
        let c = rect.right_top() + Vec2::new(-34.0, 40.0);
        let (dx, dy) = walls::plan_dir(0.0, self.design.north_deg);
        let d = Vec2::new(dx as f32, -dy as f32);
        let side = Vec2::new(-d.y, d.x);
        painter.circle(c, 20.0, Color32::from_white_alpha(220), Stroke::new(1.0_f32, canvas::BAR_LINE));
        painter.add(egui::Shape::convex_polygon(vec![c + d * 15.0, c - d * 9.0 + side * 7.0, c - d * 4.0, c - d * 9.0 - side * 7.0], canvas::INK, Stroke::NONE));
        painter.text(c + d * 26.0, Align2::CENTER_CENTER, "N", FontId::proportional(11.0), canvas::INK);
        for (i, r) in rooms.iter().enumerate() {
            let (cx, cy) = canvas::poly_centroid(&r.pts);
            let c = self.cam.w2s(rect, cx, cy);
            let l = &ld[i];
            if r.unconditioned {
                painter.text(c, Align2::CENTER_BOTTOM, &r.name, FontId::proportional(12.0), canvas::INK);
                painter.text(c, Align2::CENTER_TOP, "unconditioned", FontId::proportional(11.0), Color32::DARK_GRAY);
                continue;
            }
            painter.text(c + Vec2::new(0.0, -8.0), Align2::CENTER_BOTTOM, &r.name, FontId::proportional(12.0), canvas::INK);
            painter.text(c + Vec2::new(0.0, -8.0), Align2::CENTER_TOP, format!("{:.1} m²", r.area()), FontId::proportional(11.0), Color32::DARK_GRAY);
            painter.text(c + Vec2::new(0.0, 7.0), Align2::CENTER_TOP, format!("H {:.1} kW · C {:.1} kW", l.heating / 1000.0, l.cool_total() / 1000.0), FontId::proportional(11.0), canvas::RED);
        }
    }

    // ------------------------------------------------------------ the panel on the right
    fn side_panel(&mut self, ctx: &egui::Context) {
        egui::SidePanel::right("side").default_width(330.0).show(ctx, |ui| {
          egui::ScrollArea::vertical().show(ui, |ui| {
            ui.add_space(6.0);
            ui.heading("Levels");
            ui.horizontal(|ui| {
                let names: Vec<String> = self.levels.iter().map(|l| l.name.clone()).collect();
                let mut cur = self.cur;
                egui::ComboBox::from_id_salt("lvl").selected_text(names[cur].clone()).show_ui(ui, |ui| {
                    for (i, n) in names.iter().enumerate() {
                        ui.selectable_value(&mut cur, i, n);
                    }
                });
                if cur != self.cur {
                    self.cur = cur;
                    self.sel = None;
                    self.bg_sel = 0;
                    self.set_tool(Tool::Select);
                    self.need_fit = true;
                }
                if ui.button("+ Level").clicked() {
                    let n = self.levels.len() + 1;
                    self.levels.push(Level { id: format!("L{n}"), name: format!("Level {}", n - 1), bgs: vec![], rooms: vec![], buildings: vec![], dims: vec![] });
                    self.cur = self.levels.len() - 1;
                    self.sel = None;
                    self.need_fit = true;
                }
            });
            ui.horizontal(|ui| {
                ui.label("Name");
                ui.text_edit_singleline(&mut self.level_mut().name);
            });

            ui.separator();
            ui.heading("Drawings");
            if self.level().bgs.is_empty() {
                ui.label(egui::RichText::new("None on this level.").color(Color32::GRAY));
            }
            let mut remove = None;
            let bg_sel = self.bg_sel;
            let mut new_sel = bg_sel;
            for (i, bg) in self.level_mut().bgs.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    if ui.selectable_label(i == bg_sel, if bg.name.is_empty() { format!("Drawing {}", i + 1) } else { bg.name.clone() }).clicked() {
                        new_sel = i;
                    }
                    let mut shown = !bg.hidden;
                    if ui.checkbox(&mut shown, "").on_hover_text("Show").changed() {
                        bg.hidden = !shown;
                    }
                    if ui.small_button("Remove").on_hover_text("Remove this drawing").clicked() {
                        remove = Some(i);
                    }
                });
                if i == bg_sel {
                    ui.horizontal(|ui| {
                        ui.label("Opacity");
                        ui.add(egui::Slider::new(&mut bg.opacity, 0.1..=1.0));
                    });
                    ui.horizontal(|ui| {
                        ui.label("Colour");
                        for t in ["colour", "grey", "halftone"] {
                            ui.selectable_value(&mut bg.tone, t.to_string(), t);
                        }
                    });
                    let r = bg.current_ratio().map(|r| format!("1:{r}")).unwrap_or_else(|| "set by two points".into());
                    ui.label(egui::RichText::new(format!("Scale {r}")).small().color(Color32::GRAY));
                }
            }
            self.bg_sel = new_sel;
            if let Some(i) = remove {
                self.level_mut().bgs.remove(i);
                self.bg_sel = 0;
            }

            if !self.level().dims.is_empty() {
                let n = self.level().dims.len();
                if ui.button(format!("Remove dimensions ({n})")).clicked() {
                    self.level_mut().dims.clear();
                }
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.heading("Rooms and loads");
                if ui.button("Design data…").clicked() {
                    self.show_design = true;
                }
            });
            let ld = self.level_loads();
            let mut tot = Loads::default();
            for l in &ld {
                tot.add(l);
            }
            let rooms = &self.levels[self.cur].rooms;
            let area: f64 = rooms.iter().map(|r| r.area()).sum::<f64>() + 0.0;
            ui.label(format!("{} rooms · {:.1} m²", rooms.len(), area));
            ui.label(egui::RichText::new(format!("Heating {:.1} kW   ·   Cooling {:.1} kW ({:.1} sensible + {:.1} latent)", tot.heating / 1000.0, tot.cool_total() / 1000.0, tot.cool_sensible / 1000.0, tot.cool_latent / 1000.0)).strong().color(canvas::INK));
            if area > 0.0 {
                ui.label(egui::RichText::new(format!("{:.0} W/m² heating · {:.0} W/m² cooling", tot.heating / area, tot.cool_total() / area)).small().color(Color32::GRAY));
            }
            let mut pick = None;
            egui::ScrollArea::vertical().id_salt("roomlist").max_height(240.0).show(ui, |ui| {
                egui::Grid::new("rooms").striped(true).num_columns(4).show(ui, |ui| {
                    ui.strong("Room");
                    ui.strong("Area m²");
                    ui.strong("Heat kW");
                    ui.strong("Cool kW");
                    ui.end_row();
                    for (i, r) in rooms.iter().enumerate() {
                        if ui.selectable_label(self.sel == Some(i), &r.name).clicked() {
                            pick = Some(i);
                        }
                        ui.label(format!("{:.1}", r.area()));
                        ui.label(format!("{:.2}", ld[i].heating / 1000.0));
                        ui.label(format!("{:.2}", ld[i].cool_total() / 1000.0));
                        ui.end_row();
                    }
                });
            });
            if pick.is_some() {
                self.sel = pick;
            }
            let n_sel = self.selected_rooms().len();
            if n_sel > 0 {
                ui.horizontal(|ui| {
                    if n_sel > 1 {
                        ui.label(format!("{n_sel} rooms selected"));
                    }
                    if ui.button("Duplicate").on_hover_text("Copy the selected rooms (Ctrl+D). Drag a selected room on the plan to move them; Shift+click selects more.").clicked() {
                        self.duplicate_selected();
                    }
                    if n_sel > 1 && ui.button("Delete selected").clicked() {
                        self.delete_selected();
                    }
                });
            }
            if let Some(i) = self.sel.filter(|i| *i < self.level().rooms.len()) {
                ui.separator();
                let mut delete = false;
                let types: Vec<String> = self.design.types.iter().map(|t| t.name.clone()).collect();
                let wr_default = self.design.window_ratio;
                let zone_opts = systems::zone_options(&self.ahus);
                let room_id = self.levels[self.cur].rooms[i].id;
                let cur_zone = systems::zone_of(&self.ahus, room_id);
                let mut new_zone: Option<Option<(u32, u32)>> = None;
                let glz: Vec<String> = self.design.glazings.iter().map(|g| g.name.clone()).collect();
                let res = self.results();
                let edge_az: HashMap<usize, f64> = res.walls.get(&room_id).into_iter().flatten().map(|w| (w.edge, w.azimuth)).collect();
                let room_volume = self.levels[self.cur].rooms[i].area() * self.levels[self.cur].rooms[i].height;
                // sun and shade check: share of each window in direct sun at the chosen month and hour
                let (sm, sh) = self.shade_at;
                let sun = solar::sun(self.location.latitude, self.location.longitude, self.location.tz_hours, solar::design_day(sm), sh as f64);
                let lit: Vec<f64> = {
                    let r = &self.levels[self.cur].rooms[i];
                    let g = calc::room_geom(&self.design, r, res.walls.get(&room_id).map(|w| w.as_slice()).unwrap_or(&[]));
                    let (north, obs) = (self.design.north_deg, &self.levels[self.cur].buildings);
                    let mut by_pos: Vec<(f64, f64)> = vec![];
                    for w in &g.walls {
                        for x in &w.windows {
                            by_pos.push((x.centre.0 + x.centre.1 * 1e3, hourly::sunlit_share(&sun, north, w.azimuth, x, obs)));
                        }
                    }
                    let n = r.pts.len();
                    r.windows
                        .iter()
                        .map(|x| {
                            let (a, b) = (r.pts[x.edge % n], r.pts[(x.edge + 1) % n]);
                            let len = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt().max(1e-9);
                            let c = (a.0 + (b.0 - a.0) / len * x.pos, a.1 + (b.1 - a.1) / len * x.pos);
                            by_pos.iter().find(|p| (p.0 - (c.0 + c.1 * 1e3)).abs() < 1e-6).map(|p| p.1).unwrap_or(0.0)
                        })
                        .collect()
                };
                let mut shade_at = self.shade_at;
                let l = ld[i].clone();
                let r = &mut self.levels[self.cur].rooms[i];
                ui.strong("Selected room");
                egui::Grid::new("room").num_columns(2).show(ui, |ui| {
                    ui.label("Name");
                    ui.text_edit_singleline(&mut r.name);
                    ui.end_row();
                    ui.label("Space type");
                    egui::ComboBox::from_id_salt("stype").selected_text(r.space_type.clone()).show_ui(ui, |ui| {
                        for t in &types {
                            ui.selectable_value(&mut r.space_type, t.clone(), t);
                        }
                    });
                    ui.end_row();
                    ui.label("Height");
                    ui.add(egui::DragValue::new(&mut r.height).speed(0.05).range(1.0..=30.0).suffix(" m"));
                    ui.end_row();
                    ui.label("Area · volume");
                    ui.label(format!("{:.2} m² · {:.1} m³", r.area(), r.area() * r.height));
                    ui.end_row();
                    ui.label("Zone");
                    let cur_name = cur_zone.and_then(|c| zone_opts.iter().find(|o| (o.0, o.1) == c)).map(|o| o.2.clone()).unwrap_or_else(|| "Not on a system".into());
                    egui::ComboBox::from_id_salt("rzone").selected_text(cur_name).show_ui(ui, |ui| {
                        if ui.selectable_label(cur_zone.is_none(), "Not on a system").clicked() {
                            new_zone = Some(None);
                        }
                        for (aid, zid, name) in &zone_opts {
                            if ui.selectable_label(cur_zone == Some((*aid, *zid)), name).clicked() {
                                new_zone = Some(Some((*aid, *zid)));
                            }
                        }
                        if zone_opts.is_empty() {
                            ui.label(egui::RichText::new("Add an AHU under Systems first.").small().color(Color32::GRAY));
                        }
                    });
                    ui.end_row();
                    ui.label("Windows");
                    ui.horizontal(|ui| {
                        let mut own = r.window_ratio.is_some();
                        if ui.checkbox(&mut own, "own %").changed() {
                            r.window_ratio = if own { Some(wr_default) } else { None };
                        }
                        if let Some(w) = r.window_ratio.as_mut() {
                            let mut pc = *w * 100.0;
                            if ui.add(egui::DragValue::new(&mut pc).range(0.0..=100.0).suffix(" %")).changed() {
                                *w = pc / 100.0;
                            }
                        } else {
                            ui.label(format!("{:.0} % (project)", wr_default * 100.0));
                        }
                    });
                    ui.end_row();
                    ui.label("People");
                    ui.horizontal(|ui| {
                        let mut own = r.people.is_some();
                        if ui.checkbox(&mut own, "set").changed() {
                            r.people = if own { Some(l.people.round()) } else { None };
                        }
                        if let Some(p) = r.people.as_mut() {
                            ui.add(egui::DragValue::new(p).range(0.0..=10000.0));
                        } else {
                            ui.label(format!("{:.1} (space type)", l.people));
                        }
                    });
                    ui.end_row();
                    ui.label("Exposed");
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut r.roof_exposed, "roof");
                        ui.checkbox(&mut r.floor_exposed, "floor");
                    });
                    ui.end_row();
                    ui.label("Outdoor air").on_hover_text("Ventilation for this room. By default it comes from the space type (L/s per person and per m²).");
                    ui.horizontal(|ui| {
                        let cur = match r.oa {
                            None => "Space type",
                            Some(OaSpec::Ach(_)) => "Air changes",
                            Some(OaSpec::Fixed(_)) => "Fixed L/s",
                        };
                        egui::ComboBox::from_id_salt("roa").selected_text(cur).width(90.0).show_ui(ui, |ui| {
                            if ui.selectable_label(r.oa.is_none(), "Space type").clicked() {
                                r.oa = None;
                            }
                            if ui.selectable_label(matches!(r.oa, Some(OaSpec::Ach(_))), "Air changes").clicked() {
                                r.oa = Some(OaSpec::Ach(2.0));
                            }
                            if ui.selectable_label(matches!(r.oa, Some(OaSpec::Fixed(_))), "Fixed L/s").clicked() {
                                r.oa = Some(OaSpec::Fixed((l.vent_l_s).round()));
                            }
                        });
                        match r.oa.as_mut() {
                            Some(OaSpec::Ach(v)) => {
                                ui.add(egui::DragValue::new(v).speed(0.1).range(0.0..=100.0).suffix(" ACH"));
                                ui.label(egui::RichText::new(format!("{:.0} L/s", *v * room_volume / 3.6)).small().color(Color32::GRAY));
                            }
                            Some(OaSpec::Fixed(v)) => {
                                ui.add(egui::DragValue::new(v).speed(1.0).range(0.0..=100000.0).suffix(" L/s"));
                            }
                            None => {
                                ui.label(format!("{:.0} L/s", l.vent_l_s));
                            }
                        }
                    });
                    ui.end_row();
                    ui.label("Conditioned");
                    let mut cond = !r.unconditioned;
                    if ui.checkbox(&mut cond, "air conditioned").on_hover_text("Untick for a room with no air conditioning. It gets no loads, and walls between it and conditioned rooms count as partitions.").changed() {
                        r.unconditioned = !cond;
                    }
                    ui.end_row();
                });
                if !r.windows.is_empty() {
                    ui.add_space(4.0);
                    ui.strong(format!("Windows ({})", r.windows.len()));
                    let mut remove = None;
                    for (wi, w) in r.windows.iter_mut().enumerate() {
                        ui.push_id(("win", wi), |ui| {
                            ui.horizontal(|ui| {
                                ui.label(format!("{}. {}", wi + 1, edge_az.get(&w.edge).map(|a| compass(*a)).unwrap_or("?")));
                                ui.add(egui::DragValue::new(&mut w.width).speed(0.05).range(0.1..=100.0).prefix("W ").suffix(" m")).on_hover_text("Width");
                                ui.add(egui::DragValue::new(&mut w.height).speed(0.05).range(0.1..=30.0).prefix("H ").suffix(" m")).on_hover_text("Height");
                                ui.add(egui::DragValue::new(&mut w.sill).speed(0.05).range(0.0..=30.0).prefix("sill ").suffix(" m")).on_hover_text("Sill height above the floor");
                                if ui.small_button("Remove").clicked() {
                                    remove = Some(wi);
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.add_space(16.0);
                                egui::ComboBox::from_id_salt("glz").selected_text(w.glazing.clone()).width(110.0).show_ui(ui, |ui| {
                                    for g in &glz {
                                        ui.selectable_value(&mut w.glazing, g.clone(), g);
                                    }
                                });
                                ui.add(egui::DragValue::new(&mut w.shade.overhang_depth).speed(0.05).range(0.0..=10.0).prefix("overhang ").suffix(" m")).on_hover_text("How far the overhang projects from the wall");
                            });
                            ui.horizontal(|ui| {
                                ui.add_space(16.0);
                                ui.add(egui::DragValue::new(&mut w.shade.overhang_gap).speed(0.05).range(0.0..=10.0).prefix("above head ").suffix(" m")).on_hover_text("Height of the overhang above the window head");
                                ui.add(egui::DragValue::new(&mut w.shade.fin_depth).speed(0.05).range(0.0..=10.0).prefix("fins ").suffix(" m")).on_hover_text("How far the side fins project");
                                ui.add(egui::DragValue::new(&mut w.shade.reveal).speed(0.01).range(0.0..=2.0).prefix("reveal ").suffix(" m")).on_hover_text("How far the glass is set back from the wall face");
                            });
                        });
                    }
                    if let Some(wi) = remove {
                        r.windows.remove(wi);
                    }
                    egui::CollapsingHeader::new("Sun and shade check").show(ui, |ui| {
                        ui.horizontal(|ui| {
                            egui::ComboBox::from_id_salt("shm").selected_text(climate::MONTHS[shade_at.0]).width(60.0).show_ui(ui, |ui| {
                                for m in 0..12 {
                                    ui.selectable_value(&mut shade_at.0, m, climate::MONTHS[m]);
                                }
                            });
                            ui.add(egui::Slider::new(&mut shade_at.1, 5..=19).suffix(":00"));
                        });
                        if sun.altitude <= 0.0 {
                            ui.label("The sun is below the horizon.");
                        } else {
                            ui.label(format!("Sun {:.0}° above the horizon, towards {} ({:.0}°)", sun.altitude, compass(sun.azimuth), sun.azimuth));
                            for (wi, f) in lit.iter().enumerate() {
                                ui.label(format!("Window {}: {:.0} % in direct sun", wi + 1, f * 100.0));
                            }
                        }
                        ui.label(egui::RichText::new("Counts the overhang, fins, reveal and neighbouring buildings on the 21st of the month.").small().color(Color32::GRAY));
                    });
                }
                ui.add_space(4.0);
                if l.peak_month > 0 {
                    ui.label(egui::RichText::new(format!("Cooling peak: {}", calc::when(l.peak_month as usize - 1, l.peak_hour as usize))).color(canvas::INK));
                }
                egui::CollapsingHeader::new(format!("Loads: heating {:.2} kW · cooling {:.2} kW", l.heating / 1000.0, l.cool_total() / 1000.0)).default_open(true).show(ui, |ui| {
                    egui::Grid::new("brk").striped(true).num_columns(2).show(ui, |ui| {
                        let mut row = |a: &str, w: f64| {
                            ui.label(a);
                            ui.label(format!("{:.0} W", w));
                            ui.end_row();
                        };
                        row("Heating: walls, glass, roof, floor", l.heat_conduction);
                        row("Heating: outdoor air", l.heat_air);
                        row("Cooling: conduction", l.cool_conduction);
                        row("Cooling: solar through glass", l.cool_solar);
                        row("Cooling: people (sensible)", l.cool_people);
                        row("Cooling: lighting", l.cool_lights);
                        row("Cooling: equipment", l.cool_equipment);
                        row("Cooling: outdoor air (sensible)", l.cool_air);
                        row("Cooling: latent", l.cool_latent);
                    });
                    ui.label(egui::RichText::new(format!("External wall {:.1} m² + glass {:.1} m² · outdoor air {:.0} L/s · margins included", l.wall_area, l.window_area, l.oa_l_s)).small().color(Color32::GRAY));
                });
                if let Some(z) = new_zone {
                    systems::assign(&mut self.ahus, room_id, z);
                }
                self.shade_at = shade_at;
                if ui.button("Delete room").clicked() {
                    delete = true;
                }
                if delete {
                    self.levels[self.cur].rooms.remove(i);
                    self.sel = None;
                }
            }
            self.systems_section(ui);
            self.buildings_section(ui);
            ui.separator();
            ui.label(egui::RichText::new(if self.design.method == loads::Method::Hourly { "Hourly method: a design day in each month, with thermal storage. Check the climate and design data for each project." } else { "Quick estimate: one steady-state peak. Check the design data for each project." }).small().color(Color32::GRAY));
          });
        });
    }

    // ------------------------------------------------------------ systems (AHU > zone > room)
    fn systems_section(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        let mut add_ahu = false;
        ui.horizontal(|ui| {
            ui.heading("Systems");
            add_ahu = ui.button("+ AHU").clicked();
            if ui.button("Summary…").clicked() {
                self.show_summary = true;
            }
        });
        if add_ahu {
            let (aid, zid) = (self.new_id(), self.new_id());
            let n = self.ahus.len() + 1;
            self.ahus.push(Ahu { id: aid, name: format!("AHU-{n}"), zones: vec![Zone { id: zid, name: "Zone 1".into(), room_ids: vec![] }], ..Default::default() });
        }
        if self.ahus.is_empty() {
            ui.label(egui::RichText::new("No systems yet. Add an AHU, then put each room in a zone.").color(Color32::GRAY));
            return;
        }
        let res = self.results();
        let totals = systems::subtotals(&self.ahus, &res.loads);
        let co = calc::coincident(&self.design, &self.ahus, &res.profiles);
        let kw = |l: &Loads, peak: Option<calc::Peak>| match peak {
            Some((w, m, h)) if l.cool_total() > 0.0 => format!("H {:.1} · C {:.1} kW ({})", l.heating / 1000.0, w / 1000.0, calc::when(m, h)),
            _ => format!("H {:.1} · C {:.1} kW", l.heating / 1000.0, l.cool_total() / 1000.0),
        };
        let (mut add_zone, mut del_ahu, mut del_zone) = (None, None, None);
        let mut open_ahu = None;
        for (ai, a) in self.ahus.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                ui.painter().rect_filled(r, 2.0, ahu_colour(ai));
                ui.add(egui::TextEdit::singleline(&mut a.name).desired_width(90.0));
                ui.label(egui::RichText::new(kw(&totals[ai].total, co.as_ref().map(|c| c.ahus[ai].0))).strong());
                if ui.small_button("Details").on_hover_text("System type, coil, air quantities and the psychrometric chart").clicked() {
                    open_ahu = Some(a.id);
                }
            });
            for (zi, z) in a.zones.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.add_space(20.0);
                    ui.add(egui::TextEdit::singleline(&mut z.name).desired_width(82.0));
                    ui.label(format!("{} rooms · {}", z.room_ids.len(), kw(&totals[ai].zones[zi], co.as_ref().map(|c| c.ahus[ai].1[zi]))));
                    if ui.small_button("Remove").on_hover_text("Remove this zone. Its rooms come off the system.").clicked() {
                        del_zone = Some((ai, zi));
                    }
                });
            }
            ui.horizontal(|ui| {
                ui.add_space(20.0);
                if ui.small_button("+ Zone").clicked() {
                    add_zone = Some(ai);
                }
                if ui.small_button("Remove AHU").on_hover_text("Remove this AHU and its zones. Its rooms come off the system.").clicked() {
                    del_ahu = Some(ai);
                }
            });
        }
        if open_ahu.is_some() {
            self.ahu_win = open_ahu;
        }
        for (name, cool, heat) in calc::circuits(&self.design, &self.location, &self.ahus, &res) {
            ui.label(format!("Circuit {name}: cooling {:.1} kW · heating {:.1} kW", cool / 1000.0, heat / 1000.0));
        }
        if let Some(ai) = add_zone {
            let id = self.new_id();
            let n = self.ahus[ai].zones.len() + 1;
            self.ahus[ai].zones.push(Zone { id, name: format!("Zone {n}"), room_ids: vec![] });
        }
        if let Some((ai, zi)) = del_zone {
            self.ahus[ai].zones.remove(zi);
        }
        if let Some(ai) = del_ahu {
            self.ahus.remove(ai);
        }
        if let Some(c) = &co {
            ui.label(egui::RichText::new(format!("Whole building: {:.1} kW at {}", c.plant.0 / 1000.0, calc::when(c.plant.1, c.plant.2))).strong().color(canvas::INK));
            if (c.plant_diversified.0 - c.plant.0).abs() > 0.5 {
                ui.label(format!("With plant diversity: {:.1} kW", c.plant_diversified.0 / 1000.0));
            }
            ui.label(egui::RichText::new("Cooling for AHUs and zones is the coincident peak (all their rooms at the same hour). Put a room in a zone from Selected room > Zone.").small().color(Color32::GRAY));
        } else {
            ui.label(egui::RichText::new("AHU and zone figures are sums of room peaks. Put a room in a zone from Selected room > Zone.").small().color(Color32::GRAY));
        }
    }

    /// Select a room anywhere in the project (switches level if needed).
    fn select_room(&mut self, room_id: u32) {
        for (li, l) in self.levels.iter().enumerate() {
            if let Some(ri) = l.rooms.iter().position(|r| r.id == room_id) {
                if li != self.cur {
                    self.cur = li;
                    self.bg_sel = 0;
                    self.need_fit = true;
                }
                self.set_tool(Tool::Select);
                self.sel = Some(ri);
                return;
            }
        }
    }

    // ------------------------------------------------------------ project summary
    fn summary_window(&mut self, ctx: &egui::Context) {
        if !self.show_summary {
            return;
        }
        let all = self.all_room_loads();
        let totals = systems::subtotals(&self.ahus, &all);
        let co = calc::coincident(&self.design, &self.ahus, &self.results().profiles);
        // per room: (name, level, area, problems)
        let mut info: HashMap<u32, (String, String, f64, Vec<&'static str>)> = HashMap::new();
        let mut order: Vec<u32> = vec![];
        for l in &self.levels {
            for r in &l.rooms {
                let p = if r.unconditioned { vec![] } else { systems::room_problems(r.area(), r.height, self.design.space_type(&r.space_type).is_some(), systems::zone_of(&self.ahus, r.id).is_some()) };
                info.insert(r.id, (r.name.clone(), l.name.clone(), r.area(), p));
                order.push(r.id);
            }
        }
        let ok = Color32::from_rgb(0x2E, 0x7D, 0x32);
        let mut pick = None;
        let mut pick_ahu = None;
        let mut pick_zone = None;
        let mut open = true;
        egui::Window::new("Project summary").open(&mut open).default_width(640.0).default_height(520.0).show(ctx, |ui| {
            let n_bad = info.values().filter(|i| !i.3.is_empty()).count();
            if order.is_empty() {
                ui.label("No rooms yet. Trace rooms on the plan first.");
            } else if n_bad == 0 {
                ui.colored_label(ok, "All rooms are valid. The calculation is ready.");
            } else {
                ui.colored_label(canvas::RED, format!("{n_bad} of {} rooms need attention. Click a room to go to it.", order.len()));
            }
            ui.label(egui::RichText::new(if co.is_some() { "AHU and zone cooling is the coincident peak; heating is the sum of rooms." } else { "AHU and zone loads are sums of room peaks." }).small().color(Color32::GRAY));
            egui::ScrollArea::vertical().show(ui, |ui| {
                egui::Grid::new("summary").striped(true).num_columns(6).spacing([14.0, 5.0]).show(ui, |ui| {
                    for h in ["Item", "Level", "Area m²", "Heat kW", "Cool kW", "Inputs"] {
                        ui.strong(h);
                    }
                    ui.end_row();
                    let status = |ui: &mut egui::Ui, p: &[&str]| {
                        if p.is_empty() {
                            ui.colored_label(ok, "OK");
                        } else {
                            ui.colored_label(canvas::RED, format!("Check: {}", p.join(", ")));
                        }
                    };
                    let mut room_row = |ui: &mut egui::Ui, id: u32, indent: &str| {
                        let Some((name, level, area, p)) = info.get(&id) else { return };
                        if ui.selectable_label(false, format!("{indent}{name}")).on_hover_text("Go to this room").clicked() {
                            pick = Some(id);
                        }
                        ui.label(level);
                        ui.label(format!("{:.1}", area));
                        let l = all.get(&id).cloned().unwrap_or_default();
                        ui.label(format!("{:.2}", l.heating / 1000.0));
                        ui.label(format!("{:.2}", l.cool_total() / 1000.0));
                        status(ui, p);
                        ui.end_row();
                    };
                    for (ai, a) in self.ahus.iter().enumerate() {
                        let t = &totals[ai];
                        let rooms_bad = a.zones.iter().flat_map(|z| &z.room_ids).any(|id| info.get(id).map(|i| !i.3.is_empty()).unwrap_or(false));
                        let mut p = vec![];
                        if a.zones.is_empty() {
                            p.push("no zones");
                        } else if a.zones.iter().all(|z| z.room_ids.is_empty()) {
                            p.push("no rooms");
                        }
                        if rooms_bad {
                            p.push("a room needs attention");
                        }
                        if ui.selectable_label(false, egui::RichText::new(&a.name).strong().color(ahu_colour(ai))).on_hover_text("Open this AHU's system and coil details").clicked() {
                            pick_ahu = Some(a.id);
                        }
                        ui.label("");
                        let area: f64 = a.zones.iter().flat_map(|z| &z.room_ids).filter_map(|id| info.get(id)).map(|i| i.2).sum::<f64>() + 0.0;
                        ui.strong(format!("{:.1}", area));
                        ui.strong(format!("{:.2}", t.total.heating / 1000.0));
                        ui.strong(format!("{:.2}", co.as_ref().map(|c| c.ahus[ai].0 .0).unwrap_or(t.total.cool_total()) / 1000.0));
                        status(ui, &p);
                        ui.end_row();
                        for (zi, z) in a.zones.iter().enumerate() {
                            if ui.selectable_label(false, format!("    {}", z.name)).on_hover_text("Go to this zone's first room").clicked() {
                                pick_zone = z.room_ids.first().copied();
                            }
                            ui.label("");
                            let area: f64 = z.room_ids.iter().filter_map(|id| info.get(id)).map(|i| i.2).sum::<f64>() + 0.0;
                            ui.label(format!("{:.1}", area));
                            ui.label(format!("{:.2}", t.zones[zi].heating / 1000.0));
                            ui.label(format!("{:.2}", co.as_ref().map(|c| c.ahus[ai].1[zi].0).unwrap_or(t.zones[zi].cool_total()) / 1000.0));
                            status(ui, if z.room_ids.is_empty() { &["no rooms"] } else { &[] });
                            ui.end_row();
                            for id in &z.room_ids {
                                room_row(ui, *id, "        ");
                            }
                        }
                    }
                    let loose: Vec<u32> = order.iter().copied().filter(|id| systems::zone_of(&self.ahus, *id).is_none()).collect();
                    if !loose.is_empty() {
                        ui.label(egui::RichText::new("Not on a system").strong());
                        for _ in 0..5 {
                            ui.label("");
                        }
                        ui.end_row();
                        for id in loose {
                            room_row(ui, id, "    ");
                        }
                    }
                });
            });
        });
        self.show_summary = open;
        if let Some(id) = pick.or(pick_zone) {
            self.select_room(id);
        }
        if pick_ahu.is_some() {
            self.ahu_win = pick_ahu;
        }
    }

    // ------------------------------------------------------------ design data
    fn design_window(&mut self, ctx: &egui::Context) {
        if !self.show_design {
            return;
        }
        let mut open = true;
        let d = &mut self.design;
        egui::Window::new("Design data").open(&mut open).default_width(640.0).show(ctx, |ui| {
            ui.label(egui::RichText::new("Starting values only. Check each one against the project's climate data, NCC Section J and the brief.").small().color(Color32::GRAY));
            egui::Grid::new("dd").num_columns(4).spacing([14.0, 6.0]).show(ui, |ui| {
                let num = |ui: &mut egui::Ui, v: &mut f64, suf: &str, sp: f64| {
                    ui.add(egui::DragValue::new(v).speed(sp).suffix(suf));
                };
                ui.label("Location");
                ui.text_edit_singleline(&mut d.location);
                ui.end_row();
                ui.label("Winter outdoor");
                num(ui, &mut d.winter_out_c, " °C", 0.1);
                ui.label("Heating set point");
                num(ui, &mut d.heat_in_c, " °C", 0.1);
                ui.end_row();
                ui.label("Summer outdoor");
                num(ui, &mut d.summer_out_c, " °C", 0.1);
                ui.label("Cooling set point");
                num(ui, &mut d.cool_in_c, " °C", 0.1);
                ui.end_row();
                ui.label("Summer outdoor moisture");
                num(ui, &mut d.summer_out_w, " g/kg", 0.1);
                ui.label("Indoor moisture");
                num(ui, &mut d.cool_in_w, " g/kg", 0.1);
                ui.end_row();
                ui.label("U wall");
                num(ui, &mut d.u_wall, " W/m²K", 0.01);
                ui.label("U window");
                num(ui, &mut d.u_window, " W/m²K", 0.01);
                ui.end_row();
                ui.label("U roof");
                num(ui, &mut d.u_roof, " W/m²K", 0.01);
                ui.label("U exposed floor");
                num(ui, &mut d.u_floor, " W/m²K", 0.01);
                ui.end_row();
                ui.label("Window share of wall");
                let mut pc = d.window_ratio * 100.0;
                if ui.add(egui::DragValue::new(&mut pc).range(0.0..=100.0).suffix(" %")).changed() {
                    d.window_ratio = pc / 100.0;
                }
                ui.label("Peak solar on glass");
                num(ui, &mut d.peak_solar, " W/m²", 1.0);
                ui.end_row();
                ui.label("Glass shading coefficient");
                num(ui, &mut d.shading_coeff, "", 0.01);
                ui.label("Infiltration");
                num(ui, &mut d.infiltration_ach, " ACH", 0.05);
                ui.end_row();
                ui.label("Heating margin");
                let mut hm = d.heat_margin * 100.0;
                if ui.add(egui::DragValue::new(&mut hm).range(0.0..=100.0).suffix(" %")).changed() {
                    d.heat_margin = hm / 100.0;
                }
                ui.label("Cooling margin");
                let mut cm = d.cool_margin * 100.0;
                if ui.add(egui::DragValue::new(&mut cm).range(0.0..=100.0).suffix(" %")).changed() {
                    d.cool_margin = cm / 100.0;
                }
                ui.end_row();
            });
            ui.separator();
            ui.strong("Space types");
            egui::Grid::new("types").striped(true).num_columns(10).show(ui, |ui| {
                for h in ["Type", "m²/person", "Light W/m²", "Equip W/m²", "OA L/s·p", "OA L/s·m²", "Sens W/p", "Lat W/p", "From h", "To h"] {
                    ui.strong(h);
                }
                ui.end_row();
                for t in d.types.iter_mut() {
                    ui.label(&t.name);
                    for v in [&mut t.m2_per_person, &mut t.lighting_w_m2, &mut t.equipment_w_m2, &mut t.oa_l_s_person, &mut t.oa_l_s_m2, &mut t.sensible_w_person, &mut t.latent_w_person] {
                        ui.add(egui::DragValue::new(v).speed(0.1).range(0.0..=10000.0));
                    }
                    ui.add(egui::DragValue::new(&mut t.occ_start).speed(0.25).range(0.0..=24.0)).on_hover_text("Occupied from this hour: people, lighting, equipment and ventilation run from here (hourly method)");
                    ui.add(egui::DragValue::new(&mut t.occ_end).speed(0.25).range(0.0..=24.0)).on_hover_text("Occupied until this hour");
                    ui.end_row();
                }
            });
        });
        self.show_design = open;
    }
}

/// A dimension line between two plan points, with end ticks and its length.
fn paint_dim(painter: &egui::Painter, cam: &Camera, rect: Rect, a: (f64, f64), b: (f64, f64)) {
    let (pa, pb) = (cam.w2s(rect, a.0, a.1), cam.w2s(rect, b.0, b.1));
    let col = canvas::INK;
    painter.line_segment([pa, pb], Stroke::new(1.2_f32, col));
    let d = pb - pa;
    if d.length() > 1.0 {
        let n = Vec2::new(-d.y, d.x).normalized() * 6.0;
        for p in [pa, pb] {
            painter.line_segment([p - n, p + n], Stroke::new(1.2_f32, col));
        }
    }
    let len = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
    let mid = pa + d * 0.5;
    let g = painter.layout_no_wrap(format!("{len:.2} m"), FontId::proportional(11.5), col);
    let pos = mid - g.size() / 2.0 + Vec2::new(0.0, -10.0);
    painter.rect_filled(Rect::from_min_size(pos, g.size()).expand(2.0), 2.0, Color32::from_white_alpha(230));
    painter.galley(pos, g, col);
}

/// Eight-point compass name of a bearing.
fn compass(az: f64) -> &'static str {
    ["N", "NE", "E", "SE", "S", "SW", "W", "NW"][((az.rem_euclid(360.0) + 22.5) / 45.0) as usize % 8]
}

/// Fill any simple polygon (rooms can be L-shaped, so not only convex) by ear clipping.
fn fill_polygon(painter: &egui::Painter, pts: &[Pos2], col: Color32) {
    let n = pts.len();
    if n < 3 {
        return;
    }
    let area: f32 = (0..n).map(|i| { let (a, b) = (pts[i], pts[(i + 1) % n]); a.x * b.y - b.x * a.y }).sum();
    let ccw = area > 0.0;
    let mut idx: Vec<usize> = (0..n).collect();
    let mut mesh = egui::Mesh::default();
    for p in pts {
        mesh.colored_vertex(*p, col);
    }
    let cross = |a: Pos2, b: Pos2, c: Pos2| (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    let mut guard = 0;
    while idx.len() > 3 && guard < n * n {
        guard += 1;
        let m = idx.len();
        let mut clipped = false;
        for k in 0..m {
            let (ia, ib, ic) = (idx[(k + m - 1) % m], idx[k], idx[(k + 1) % m]);
            let (a, b, c) = (pts[ia], pts[ib], pts[ic]);
            let cr = cross(a, b, c);
            if (cr > 0.0) != ccw || cr.abs() < 1e-6 {
                continue;
            }
            let inside = idx.iter().any(|&j| {
                if j == ia || j == ib || j == ic {
                    return false;
                }
                let p = pts[j];
                let (d1, d2, d3) = (cross(a, b, p), cross(b, c, p), cross(c, a, p));
                if ccw { d1 >= 0.0 && d2 >= 0.0 && d3 >= 0.0 } else { d1 <= 0.0 && d2 <= 0.0 && d3 <= 0.0 }
            });
            if inside {
                continue;
            }
            mesh.add_triangle(ia as u32, ib as u32, ic as u32);
            idx.remove(k);
            clipped = true;
            break;
        }
        if !clipped {
            break;
        }
    }
    if idx.len() == 3 {
        mesh.add_triangle(idx[0] as u32, idx[1] as u32, idx[2] as u32);
    }
    painter.add(egui::Shape::mesh(mesh));
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(p) = self.pending.take() {
            if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("sketchloads")) {
                self.open_path(ctx, p);
            } else {
                self.import_path(ctx, p);
            }
        }
        egui::TopBottomPanel::top("menu").frame(egui::Frame::none().fill(Color32::WHITE).inner_margin(egui::Margin::symmetric(8.0, 4.0))).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("SketchLoads").strong().color(canvas::RED));
                ui.separator();
                if ui.button("Summary").on_hover_text("Every AHU, zone and room with its loads and whether its inputs are ready").clicked() {
                    self.show_summary = true;
                }
                ui.menu_button("Data", |ui| {
                    if ui.button("Design data (set points, U-values, space types)").clicked() {
                        self.show_design = true;
                        ui.close_menu();
                    }
                    if ui.button("Climate and method").clicked() {
                        self.show_method = true;
                        ui.close_menu();
                    }
                    if ui.button("Rooms table").clicked() {
                        self.show_table = true;
                        ui.close_menu();
                    }
                    if ui.button("My constructions (layers)").clicked() {
                        self.show_layers = true;
                        ui.close_menu();
                    }
                });
                ui.menu_button("View", |ui| {
                    if ui.button("Load profile graphs").clicked() {
                        self.show_profile = true;
                        ui.close_menu();
                    }
                    if ui.button("3D view").clicked() {
                        self.show_3d = true;
                        ui.close_menu();
                    }
                });
                if ui.button("Report").on_hover_text("PDF load report and Excel export").clicked() {
                    self.show_report = true;
                }
                ui.menu_button("File", |ui| {
                    if ui.button("New").clicked() {
                        *self = App::new();
                        ui.close_menu();
                    }
                    if ui.button("Open…").clicked() {
                        ui.close_menu();
                        self.open(ctx);
                    }
                    if ui.button("Save").clicked() {
                        ui.close_menu();
                        self.save(ctx, false);
                    }
                    if ui.button("Save as…").clicked() {
                        ui.close_menu();
                        self.save(ctx, true);
                    }
                    if ui.button("Import a drawing (PDF or image)…").clicked() {
                        ui.close_menu();
                        self.start_import(ctx);
                    }
                });
            });
        });
        self.side_panel(ctx);
        self.plan(ctx);
        self.import_window(ctx);
        self.design_window(ctx);
        self.summary_window(ctx);
        self.method_window(ctx);
        self.ahu_window(ctx);
        self.report_window(ctx);
        self.profile_window(ctx);
        self.table_window(ctx);
        self.view3d_window(ctx);
        self.layers_window(ctx);
        self.prune_systems();
        self.calibrate_dialog(ctx);
    }
}

fn main() -> eframe::Result<()> {
    let opts = eframe::NativeOptions {
        viewport: {
            let v = egui::ViewportBuilder::default().with_inner_size([1400.0, 860.0]).with_title("SketchLoads");
            match eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/icon.png")) {
                Ok(icon) => v.with_icon(icon),
                Err(_) => v,
            }
        },
        ..Default::default()
    };
    // Batch use: SketchLoads project.sketchloads --report out.pdf [--excel out.xlsx]   (no window opens)
    let args: Vec<String> = std::env::args().collect();
    let after = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    if let (Some(project), true) = (args.get(1), after("--report").is_some() || after("--excel").is_some()) {
        let f: ProjectFile = match std::fs::read(project).map_err(|e| e.to_string()).and_then(|b| serde_json::from_slice(&b).map_err(|e| e.to_string())) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("Could not open {project}: {e}");
                std::process::exit(1);
            }
        };
        let mut app = App::new();
        app.apply_file(f);
        if let Some(out) = after("--report") {
            std::fs::write(&out, report::pdf(&app)).unwrap_or_else(|e| eprintln!("Could not write {out}: {e}"));
        }
        if let Some(out) = after("--excel") {
            match report::xlsx(&app) {
                Ok(b) => std::fs::write(&out, b).unwrap_or_else(|e| eprintln!("Could not write {out}: {e}")),
                Err(e) => eprintln!("Could not build the Excel file: {e}"),
            }
        }
        return Ok(());
    }
    let mut app = App::new();
    app.pending = std::env::args_os().nth(1).map(PathBuf::from);
    eframe::run_native("SketchLoads", opts, Box::new(|cc| {
        canvas::apply_theme(&cc.egui_ctx);
        Ok(Box::new(app))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn project_file_round_trip() {
        let mut a = App::new();
        a.levels[0].rooms.push(Room { id: 1, name: "Office 1".into(), pts: vec![(0.0, 0.0), (6.0, 0.0), (6.0, 4.0), (0.0, 4.0)], height: 2.7, space_type: "Office".into(), window_ratio: None, roof_exposed: true, floor_exposed: false, people: None, unconditioned: false, windows: vec![], oa: None });
        a.levels[0].bgs.push(Bg::new_at_origin("data:image/png;base64,".into(), "GF", 1000.0, 0.01, 0.55));
        let s = serde_json::to_string(&a.to_file()).unwrap();
        let mut f: ProjectFile = serde_json::from_str(&s).unwrap();
        assert_eq!(f.levels[0].rooms[0].name, "Office 1");
        assert!((canvas::poly_area(&f.levels[0].rooms[0].pts) - 24.0).abs() < 1e-9);
        let bg: Bg = f.levels[0].bgs.pop().map(Bg::from).unwrap();
        assert_eq!(bg, a.levels[0].bgs[0]);
    }

    fn room(id: u32, x: f64) -> Room {
        // 10 x 8 m offices standing apart, so every wall is external and all six have the same load
        Room { id, name: format!("Room {id}"), pts: vec![(x, 0.0), (x + 10.0, 0.0), (x + 10.0, 8.0), (x, 8.0)], height: 2.7, space_type: "Office".into(), window_ratio: None, roof_exposed: true, floor_exposed: false, people: None, unconditioned: false, windows: vec![], oa: None }
    }

    #[test]
    fn systems_save_reopen_and_subtotal() {
        // 2 AHUs, 3 zones, 6 rooms: AHU-1 = North (rooms 1, 2) + South (3); AHU-2 = Core (4, 5, 6).
        let mut a = App::new();
        for i in 1..=6u32 {
            a.levels[0].rooms.push(room(i, i as f64 * 20.0));
        }
        a.next_id = 30;
        a.ahus = vec![
            Ahu { id: 10, name: "AHU-1".into(), zones: vec![Zone { id: 11, name: "North".into(), room_ids: vec![1, 2] }, Zone { id: 12, name: "South".into(), room_ids: vec![3] }], ..Default::default() },
            Ahu { id: 20, name: "AHU-2".into(), zones: vec![Zone { id: 21, name: "Core".into(), room_ids: vec![4, 5, 6] }], ..Default::default() },
        ];
        let json = serde_json::to_string(&a.to_file()).unwrap();
        let mut b = App::new();
        b.apply_file(serde_json::from_str(&json).unwrap());
        assert_eq!(b.ahus, a.ahus);
        let all = b.all_room_loads();
        let one = all[&1].clone();
        assert!(one.heating > 0.0 && all.values().all(|l| (l.heating - one.heating).abs() < 1e-6));
        let t = systems::subtotals(&b.ahus, &all);
        let close = |x: f64, y: f64| (x - y).abs() < 1e-6;
        assert!(close(t[0].zones[0].heating, 2.0 * one.heating));
        assert!(close(t[0].zones[1].cool_total(), one.cool_total()));
        assert!(close(t[0].total.heating, 3.0 * one.heating));
        assert!(close(t[1].total.cool_total(), 3.0 * one.cool_total()));
        // deleting a room takes it off its zone
        b.levels[0].rooms.retain(|r| r.id != 2);
        b.prune_systems();
        assert_eq!(b.ahus[0].zones[0].room_ids, vec![1]);
    }

    #[test]
    fn v0_2_project_file_still_opens() {
        // as saved by v0.2: no "ahus", rooms without the optional fields, no "design"
        let old = r#"{"app":"SketchLoads","version":1,"next_id":3,"levels":[{"id":"L1","name":"Ground","bgs":[],
            "rooms":[{"id":1,"name":"Office 1","pts":[[0,0],[6,0],[6,4],[0,4]],"height":2.7,"space_type":"Office"},
                     {"id":2,"name":"Store","pts":[[6,0],[9,0],[9,4],[6,4]],"height":2.7,"space_type":"Store","roof_exposed":false}]}]}"#;
        let mut a = App::new();
        a.apply_file(serde_json::from_str(old).unwrap());
        assert!(a.ahus.is_empty());
        assert_eq!(a.levels[0].rooms.len(), 2);
        assert!(a.levels[0].rooms[0].roof_exposed && !a.levels[0].rooms[1].roof_exposed);
        assert_eq!(a.design, Design::default());
        assert_eq!(a.location, Location::default());
        assert!((a.all_room_loads()[&1].wall_area - (6.0 + 4.0 + 6.0) * 2.7 * 0.7).abs() < 1e-9);
    }

    fn two_ahu_project() -> App {
        let mut a = App::new();
        for i in 1..=4u32 {
            let mut r = room(i, i as f64 * 20.0);
            // a 6 x 1.5 m window on a different wall of each room: south, east, north, west
            r.windows.push(WindowDef { edge: (i as usize - 1) % 4, pos: 4.0, width: 6.0, height: 1.5, sill: 0.9, glazing: "Double clear".into(), shade: Shade::default() });
            a.levels[0].rooms.push(r);
        }
        a.ahus = vec![
            Ahu { id: 10, name: "AHU-1".into(), zones: vec![Zone { id: 11, name: "A".into(), room_ids: vec![1, 2] }], circuit: "CHW-1".into(), ..Default::default() },
            Ahu { id: 20, name: "AHU-2".into(), zones: vec![Zone { id: 21, name: "B".into(), room_ids: vec![3, 4] }], circuit: "CHW-1".into(), ..Default::default() },
        ];
        a
    }

    #[test]
    fn ahu_block_is_the_coincident_load_and_the_coil_balances() {
        let a = two_ahu_project();
        let res = a.results();
        let c = calc::ahu_calc(&a.design, &a.location, &a.ahus[0], &res);
        // together the rooms never need more than their own peaks added up
        let own: f64 = c.rooms.iter().map(|r| r.rsh_peak).sum();
        assert!(c.block.rsh <= own + 1e-6 && c.block.rsh > 0.6 * own, "{} vs {own}", c.block.rsh);
        // coil energy balance: coil = room loads + outdoor air brought to room condition
        let k = &c.sizing.coil;
        let oa_s = 1.2 * k.oa_l_s * (c.block.outdoor.t - c.block.room.t);
        let oa_l = 3.0 * k.oa_l_s * (c.block.outdoor.w - c.block.room.w);
        assert!((k.sensible - (c.block.rsh + oa_s)).abs() < 1e-6);
        assert!((k.latent - (c.block.rlh + oa_l)).abs() < 1e-6);
        // the shared circuit needs no more than the two AHUs added up
        let circuits = calc::circuits(&a.design, &a.location, &a.ahus, &res);
        let c2 = calc::ahu_calc(&a.design, &a.location, &a.ahus[1], &res);
        assert_eq!(circuits.len(), 1);
        assert!(circuits[0].1 <= c.sizing.cooling + c2.sizing.cooling + 1e-6 && circuits[0].1 > 0.0);
    }

    #[test]
    fn report_and_excel_are_built() {
        let mut a = two_ahu_project();
        a.info.name = "Test building".into();
        let pdf = report::pdf(&a);
        assert!(pdf.starts_with(b"%PDF-1.4") && pdf.ends_with(b"%%EOF\n"));
        let text = String::from_utf8_lossy(&pdf).to_string();
        for needle in ["Heating and cooling load report", "Load summary", "Room load sheets", "AHU-1", "Building load profile"] {
            assert!(text.contains(needle), "{needle}");
        }
        // with every section off only the title page is left
        a.report = report::ReportOptions { design: false, summary: false, systems: false, rooms: false, profile: false };
        assert!(report::pdf(&a).len() < pdf.len() / 3);
        let x = report::xlsx(&a).unwrap();
        assert!(x.starts_with(b"PK") && x.len() > 2000);
    }

    #[test]
    fn select_many_duplicate_delete_and_dimensions() {
        let mut a = two_ahu_project();
        a.sel = Some(0);
        a.multi = vec![2, 0, 9]; // a repeat and an index that no longer exists are ignored
        assert_eq!(a.selected_rooms(), vec![0, 2]);
        a.duplicate_selected();
        assert_eq!(a.levels[0].rooms.len(), 6);
        let copy = &a.levels[0].rooms[4];
        // the copy is 1 m right and 1 m down, keeps its window, and has a new id
        assert_eq!(copy.pts[0], (a.levels[0].rooms[0].pts[0].0 + 1.0, a.levels[0].rooms[0].pts[0].1 - 1.0));
        assert_eq!(copy.windows.len(), 1);
        assert!(a.levels[0].rooms.iter().filter(|r| r.id == copy.id).count() == 1);
        assert_eq!(a.selected_rooms(), vec![4, 5]);
        a.delete_selected();
        assert_eq!(a.levels[0].rooms.len(), 4);
        // dimensions are saved with the level
        a.levels[0].dims.push([(0.0, 0.0), (24.0, 0.0)]);
        let mut b = App::new();
        b.apply_file(serde_json::from_str(&serde_json::to_string(&a.to_file()).unwrap()).unwrap());
        assert_eq!(b.levels[0].dims, vec![[(0.0, 0.0), (24.0, 0.0)]]);
    }
}
