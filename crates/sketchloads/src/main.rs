//! SketchLoads: HVAC heating and cooling loads, room by room.
//!
//! v0 (3 Dec 2026, Rami Qureshi): the drawing side. It uses SketchFlow's canvas
//! (`sketchflow-canvas`): the same PDF / image import through Pdfium, the same scale calibration,
//! the same snapping and corner-by-corner tracing, and the same background (canvas fill, white page,
//! 0.1 m grid, origin cross, grey tool bar, red primary buttons). Rooms are traced as polygons;
//! areas, perimeters and volumes are shown. The load calculation comes next and stays separate
//! from the drawing code.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use serde::{Deserialize, Serialize};
use sketchloads_canvas::{self as canvas, import, Bg, Camera, Snap, SnapCfg, SnapEdge, SnapPoint, TraceEvent, Tracer, Underlays};
use std::path::PathBuf;

mod loads;
use loads::{Design, Loads, RoomInput};

const ROOM_FILL: Color32 = Color32::from_rgba_premultiplied(3, 12, 18, 28);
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
}
#[derive(Serialize, Deserialize)]
struct ProjectFile {
    app: String,
    version: u32,
    next_id: u32,
    #[serde(default)]
    design: Design,
    levels: Vec<LevelFile>,
}

// ---------------------------------------------------------------- app state
#[derive(Clone, Copy, PartialEq)]
enum Tool {
    Select,
    Room,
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
            levels: vec![Level { id: "L1".into(), name: "Ground".into(), bgs: vec![], rooms: vec![] }],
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
            bg_sel: 0,
            next_id: 1,
            toast: None,
            design: Design::default(),
            show_design: false,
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
            levels: self
                .levels
                .iter()
                .map(|l| LevelFile { id: l.id.clone(), name: l.name.clone(), bgs: l.bgs.iter().map(BgFile::from).collect(), rooms: l.rooms.clone() })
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
    /// Open a project file (from File > Open, or a .sketchloads file double-clicked in Windows).
    fn open_path(&mut self, ctx: &egui::Context, path: PathBuf) {
        let res: Result<ProjectFile, String> = std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| serde_json::from_slice(&b).map_err(|e| e.to_string()));
        match res {
            Ok(f) if !f.levels.is_empty() => {
                *self = App::new();
                self.next_id = f.next_id;
                self.design = f.design;
                self.levels = f.levels.into_iter().map(|l| Level { id: l.id, name: l.name, bgs: l.bgs.into_iter().map(Bg::from).collect(), rooms: l.rooms }).collect();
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
                    (Tool::Calibrate, "Scale drawing", "Click two points a known distance apart", has_bg),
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
                Tool::Room => self.tracer.pts.last().copied(),
                Tool::Calibrate => self.cal_pts.last().copied(),
                Tool::Select => None,
            };
            let snap: Option<Snap> = resp.hover_pos().map(|hp| canvas::snap_pick(&self.cam, rect, hp, anchor, shift, &self.snap, &pts, &edges));
            self.pointer = resp.hover_pos().map(|hp| self.cam.s2w(rect, hp));

            if self.cal_ask.is_none() && self.import.is_none() {
                match self.tool {
                    Tool::Room => {
                        let fmt = |m: f64| format!("{:.2} m", m);
                        let ev = self.tracer.input(ctx, &painter, &self.cam, rect, &resp, snap.as_ref(), canvas::WATER, &fmt);
                        match ev {
                            TraceEvent::Done(p) => {
                                if p.len() >= 3 && canvas::poly_area(&p) > 1e-4 {
                                    let id = self.next_id;
                                    self.next_id += 1;
                                    self.level_mut().rooms.push(Room { id, name: format!("Room {id}"), pts: p, height: 2.7, space_type: "Office".into(), window_ratio: None, roof_exposed: true, floor_exposed: false, people: None });
                                    self.sel = Some(self.level().rooms.len() - 1);
                                }
                            }
                            TraceEvent::Cancelled => self.set_tool(Tool::Select),
                            TraceEvent::None => {}
                        }
                        canvas::banner(&painter, rect, "Room — click each corner (corners and walls snap). Enter, double-click or right-click finishes · click the first corner to close · Backspace removes the last corner · Esc cancels.", canvas::WATER);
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
                    Tool::Select => {
                        if resp.clicked() {
                            if let Some(hp) = resp.interact_pointer_pos() {
                                let w = self.cam.s2w(rect, hp);
                                self.sel = self.level().rooms.iter().rposition(|r| canvas::point_in_poly(w, &r.pts));
                            }
                        }
                        let del = ctx.input(|i| i.key_pressed(egui::Key::Delete));
                        if del && !ctx.wants_keyboard_input() {
                            if let Some(i) = self.sel.take() {
                                if i < self.level().rooms.len() {
                                    self.level_mut().rooms.remove(i);
                                }
                            }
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
    fn level_loads(&self) -> Vec<Loads> {
        let rooms = &self.level().rooms;
        (0..rooms.len())
            .map(|i| {
                let r = &rooms[i];
                let others: Vec<&[(f64, f64)]> = rooms.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, o)| o.pts.as_slice()).collect();
                self.design.room_loads(&RoomInput {
                    area: r.area(),
                    height: r.height,
                    ext_wall_len: loads::external_length(&r.pts, &others),
                    space_type: r.space_type.clone(),
                    window_ratio: r.window_ratio,
                    roof_exposed: r.roof_exposed,
                    floor_exposed: r.floor_exposed,
                    people: r.people,
                })
            })
            .collect()
    }

    fn paint_rooms(&self, painter: &egui::Painter, rect: Rect) {
        let rooms = &self.level().rooms;
        let ld = self.level_loads();
        for (i, r) in rooms.iter().enumerate() {
            let sel = self.sel == Some(i);
            let sp: Vec<Pos2> = r.pts.iter().map(|(x, y)| self.cam.w2s(rect, *x, *y)).collect();
            fill_polygon(painter, &sp, if sel { ROOM_SEL_FILL } else { ROOM_FILL });
            let col = if sel { canvas::SELECT } else { canvas::WATER };
            painter.add(egui::Shape::closed_line(sp.clone(), Stroke::new(if sel { 2.5_f32 } else { 1.5_f32 }, col)));
        }
        // external walls, drawn heavier in red
        for (i, r) in rooms.iter().enumerate() {
            let others: Vec<&[(f64, f64)]> = rooms.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, o)| o.pts.as_slice()).collect();
            for (p, q) in loads::external_pieces(&r.pts, &others, 0.05).into_iter().flatten() {
                painter.line_segment([self.cam.w2s(rect, p.0, p.1), self.cam.w2s(rect, q.0, q.1)], Stroke::new(3.5_f32, canvas::RED.gamma_multiply(0.8)));
            }
        }
        for (i, r) in rooms.iter().enumerate() {
            let (cx, cy) = canvas::poly_centroid(&r.pts);
            let c = self.cam.w2s(rect, cx, cy);
            let l = &ld[i];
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
                    self.levels.push(Level { id: format!("L{n}"), name: format!("Level {}", n - 1), bgs: vec![], rooms: vec![] });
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
            if let Some(i) = self.sel.filter(|i| *i < self.level().rooms.len()) {
                ui.separator();
                let mut delete = false;
                let types: Vec<String> = self.design.types.iter().map(|t| t.name.clone()).collect();
                let wr_default = self.design.window_ratio;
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
                });
                ui.add_space(4.0);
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
                if ui.button("Delete room").clicked() {
                    delete = true;
                }
                if delete {
                    self.levels[self.cur].rooms.remove(i);
                    self.sel = None;
                }
            }
            ui.separator();
            ui.label(egui::RichText::new("Preliminary peak loads (steady state). Check the design data for each project. The hourly RTS method comes next.").small().color(Color32::GRAY));
          });
        });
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
            egui::Grid::new("types").striped(true).num_columns(8).show(ui, |ui| {
                for h in ["Type", "m²/person", "Light W/m²", "Equip W/m²", "OA L/s·p", "OA L/s·m²", "Sens W/p", "Lat W/p"] {
                    ui.strong(h);
                }
                ui.end_row();
                for t in d.types.iter_mut() {
                    ui.label(&t.name);
                    for v in [&mut t.m2_per_person, &mut t.lighting_w_m2, &mut t.equipment_w_m2, &mut t.oa_l_s_person, &mut t.oa_l_s_m2, &mut t.sensible_w_person, &mut t.latent_w_person] {
                        ui.add(egui::DragValue::new(v).speed(0.1).range(0.0..=10000.0));
                    }
                    ui.end_row();
                }
            });
        });
        self.show_design = open;
    }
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
                if ui.button("Design data").clicked() {
                    self.show_design = true;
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
        a.levels[0].rooms.push(Room { id: 1, name: "Office 1".into(), pts: vec![(0.0, 0.0), (6.0, 0.0), (6.0, 4.0), (0.0, 4.0)], height: 2.7, space_type: "Office".into(), window_ratio: None, roof_exposed: true, floor_exposed: false, people: None });
        a.levels[0].bgs.push(Bg::new_at_origin("data:image/png;base64,".into(), "GF", 1000.0, 0.01, 0.55));
        let s = serde_json::to_string(&a.to_file()).unwrap();
        let mut f: ProjectFile = serde_json::from_str(&s).unwrap();
        assert_eq!(f.levels[0].rooms[0].name, "Office 1");
        assert!((canvas::poly_area(&f.levels[0].rooms[0].pts) - 24.0).abs() < 1e-9);
        let bg: Bg = f.levels[0].bgs.pop().map(Bg::from).unwrap();
        assert_eq!(bg, a.levels[0].bgs[0]);
    }
}
