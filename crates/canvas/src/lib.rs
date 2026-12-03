//! SketchLoads' 2D tracing canvas: SketchFlow's, so drawings are traced exactly as in SketchFlow.
//!
//! Lifted from the SketchFlow app (`crates/app/src/plan.rs` and `io.rs`, v1.2.4) with the
//! SketchFlow-specific parts (nodes, pipes, results) taken out:
//! - [`Camera`]: world (m, y up) ↔ screen, zoom around the pointer, pan with the middle / right button, fit;
//! - [`apply_theme`]: SketchFlow's light theme, widget colours and text sizes;
//! - [`paint_background`] / [`paint_origin`]: the canvas fill, white page, 0.1 m grid and origin cross;
//! - [`import`]: PDF pages through Pdfium (thumbnails, page sizes, render to JPEG) and images;
//! - [`Underlays`]: decoding, tone (colour / grey / halftone), texture cache and painting of drawings;
//! - [`snap_pick`] / [`draw_snap`]: the point, midpoint, edge, tracking and grid snaps, with Ortho / Shift;
//! - [`Tracer`]: click each corner, Enter / double-click / right-click finishes, Backspace, Esc.
//!
//! Drawings are stored as [`drawing::Bg`], the same record SketchFlow saves, so
//! calibration (`Bg::calibrate`) and 1:N scales (`Bg::set_ratio`) behave identically.

pub mod drawing;
pub use drawing::Bg;
use eframe::egui::{self, Align2, Color32, FontId, PointerButton, Pos2, Rect, Stroke, Vec2};
use std::collections::HashMap;

// ---------------------------------------------------------------- colours (SketchFlow app.rs / plan.rs)
pub const RED: Color32 = Color32::from_rgb(0xC6, 0x28, 0x28);
pub const INK: Color32 = Color32::from_rgb(0x12, 0x2B, 0x4A);
pub const WATER: Color32 = Color32::from_rgb(0x17, 0x69, 0xA8);
pub const BAR_GREY: Color32 = Color32::from_rgb(0xF0, 0xF0, 0xF0);
pub const BAR_LINE: Color32 = Color32::from_rgb(0xD2, 0xD2, 0xD2);
/// Fill of the panel around the plan.
pub const CANVAS_FILL: Color32 = Color32::from_rgb(0xF7, 0xF8, 0xFA);
/// The plan itself.
pub const PAGE: Color32 = Color32::WHITE;
pub const GRID: Color32 = Color32::from_rgb(0xEC, 0xEF, 0xF3);
/// Snap marker accent.
pub const ACCENT: Color32 = Color32::from_rgb(0xE6, 0x7E, 0x22);
pub const SELECT: Color32 = Color32::from_rgb(0xEF, 0x8A, 0x00);

// ---------------------------------------------------------------- camera
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    /// world point (m) at the canvas centre
    pub cx: f64,
    pub cy: f64,
    /// pixels per metre
    pub scale: f64,
}
impl Default for Camera {
    fn default() -> Self {
        Camera { cx: 10.0, cy: 8.0, scale: 30.0 }
    }
}
impl Camera {
    pub fn w2s(&self, rect: Rect, x: f64, y: f64) -> Pos2 {
        let c = rect.center();
        Pos2::new(
            c.x + ((x - self.cx) * self.scale) as f32,
            c.y - ((y - self.cy) * self.scale) as f32,
        )
    }
    pub fn s2w(&self, rect: Rect, p: Pos2) -> (f64, f64) {
        let c = rect.center();
        (
            self.cx + (p.x - c.x) as f64 / self.scale,
            self.cy - (p.y - c.y) as f64 / self.scale,
        )
    }
    /// Wheel / pinch zoom around the pointer (same rate and limits as SketchFlow).
    pub fn zoom_input(&mut self, ctx: &egui::Context, resp: &egui::Response, rect: Rect) {
        if !resp.hovered() {
            return;
        }
        let (scroll, zoom) = ctx.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
        let factor = (scroll as f64 * 0.0018).exp() * zoom as f64;
        if (factor - 1.0).abs() > 1e-6 {
            if let Some(mp) = resp.hover_pos() {
                let (wx, wy) = self.s2w(rect, mp);
                self.scale = (self.scale * factor).clamp(0.2, 2000.0);
                let (wx2, wy2) = self.s2w(rect, mp);
                self.cx += wx - wx2;
                self.cy += wy - wy2;
            }
        }
    }
    /// Pan with the middle or right button. Returns true while panning.
    pub fn pan_input(&mut self, resp: &egui::Response) -> bool {
        if resp.dragged_by(PointerButton::Middle) || resp.dragged_by(PointerButton::Secondary) {
            let d = resp.drag_delta();
            self.cx -= d.x as f64 / self.scale;
            self.cy += d.y as f64 / self.scale;
            return true;
        }
        false
    }
    /// Fit a set of world points (SketchFlow's Fit view). With nothing to fit, the default 25 m view.
    pub fn fit(&mut self, rect: Rect, pts: &[(f64, f64)]) {
        if pts.is_empty() {
            *self = Camera {
                cx: 10.0,
                cy: 8.0,
                scale: (rect.width().min(rect.height()) as f64 / 25.0).max(5.0),
            };
            return;
        }
        let (mut x0, mut x1, mut y0, mut y1) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
        for &(x, y) in pts {
            x0 = x0.min(x);
            x1 = x1.max(x);
            y0 = y0.min(y);
            y1 = y1.max(y);
        }
        let w = (x1 - x0).max(2.0);
        let h = (y1 - y0).max(2.0);
        let s = ((rect.width() as f64 - 80.0) / w)
            .min((rect.height() as f64 - 80.0) / h)
            .clamp(0.5, 400.0);
        *self = Camera { cx: (x0 + x1) / 2.0, cy: (y0 + y1) / 2.0, scale: s };
    }
}

// ---------------------------------------------------------------- background
/// The plan page and its grid, drawn as SketchFlow draws them: white page, 0.1 m squares
/// (never coarser) in light grey-blue, skipped when zoomed out so far they would smear,
/// and the origin cross. Draw underlays after this, then [`paint_origin`] again on top.
pub fn paint_background(painter: &egui::Painter, cam: &Camera, rect: Rect, snap_step: f64, grid_label: &str) {
    painter.rect_filled(rect, 0.0, PAGE);
    let step_m = if snap_step > 0.0 { snap_step.min(0.1) } else { 0.1 };
    let (wx0, wy1) = cam.s2w(rect, rect.min);
    let (wx1, wy0) = cam.s2w(rect, rect.max);
    if ((wx1 - wx0).abs() + (wy1 - wy0).abs()) / step_m < 4000.0 {
        let mut gx = (wx0 / step_m).floor() * step_m;
        while gx <= wx1 {
            let a = cam.w2s(rect, gx, wy0);
            painter.line_segment([Pos2::new(a.x, rect.top()), Pos2::new(a.x, rect.bottom())], Stroke::new(1.0_f32, GRID));
            gx += step_m;
        }
        let mut gy = (wy0 / step_m).floor() * step_m;
        while gy <= wy1 {
            let a = cam.w2s(rect, wx0, gy);
            painter.line_segment([Pos2::new(rect.left(), a.y), Pos2::new(rect.right(), a.y)], Stroke::new(1.0_f32, GRID));
            gy += step_m;
        }
    }
    paint_origin(painter, cam, rect);
    painter.text(rect.left_top() + Vec2::new(8.0, 8.0), Align2::LEFT_TOP, grid_label, FontId::proportional(11.0), Color32::GRAY);
}
pub fn paint_origin(painter: &egui::Painter, cam: &Camera, rect: Rect) {
    let o = cam.w2s(rect, 0.0, 0.0);
    painter.line_segment([o - Vec2::new(8.0, 0.0), o + Vec2::new(8.0, 0.0)], Stroke::new(1.5_f32, WATER));
    painter.line_segment([o - Vec2::new(0.0, 8.0), o + Vec2::new(0.0, 8.0)], Stroke::new(1.5_f32, WATER));
}
/// The pointer position, bottom right of the plan (as SketchFlow shows it).
pub fn paint_pointer(painter: &egui::Painter, rect: Rect, x: f64, y: f64) {
    painter.text(rect.right_bottom() - Vec2::new(10.0, 8.0), Align2::RIGHT_BOTTOM, format!("x {:.2}  y {:.2} m", x, y), FontId::monospace(11.0), Color32::DARK_GRAY);
}
/// The coloured instruction banner at the top of the plan.
pub fn banner(painter: &egui::Painter, rect: Rect, text: &str, col: Color32) {
    let g = painter.layout(text.to_string(), FontId::proportional(12.5), Color32::WHITE, (rect.width() - 80.0).max(200.0));
    let pos = Pos2::new(rect.center().x - g.size().x / 2.0, rect.top() + 10.0);
    painter.rect_filled(Rect::from_min_size(pos, g.size()).expand2(Vec2::new(10.0, 6.0)), 5.0, col);
    painter.galley(pos, g, Color32::WHITE);
}
/// The grey tool bar above the plan (SketchFlow's sub row).
pub fn tool_bar_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(BAR_GREY)
        .inner_margin(egui::Margin::symmetric(8.0, 5.0))
        .stroke(Stroke::new(1.0_f32, BAR_LINE))
}
/// The red primary button (Import PDF, Apply …).
pub fn red_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(egui::Button::new(egui::RichText::new(text).color(Color32::WHITE).strong()).fill(RED))
}

/// SketchFlow's look: light visuals, white panels, its widget colours, rounding, spacing and text sizes.
/// Call once at start-up (from the eframe creation context).
pub fn apply_theme(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    if let Some(f) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
        if !f.iter().any(|x| x == "Hack") {
            f.push("Hack".to_owned());
        }
    }
    ctx.set_fonts(fonts);
    let mut v = egui::Visuals::light();
    v.selection.bg_fill = Color32::from_rgb(0xD6, 0xE6, 0xF5);
    v.selection.stroke = Stroke::new(1.0_f32, INK);
    v.hyperlink_color = WATER;
    v.panel_fill = Color32::WHITE;
    v.window_fill = Color32::WHITE;
    v.extreme_bg_color = Color32::WHITE;
    v.faint_bg_color = Color32::from_rgb(0xF6, 0xF8, 0xFA);
    v.widgets.inactive.weak_bg_fill = Color32::from_rgb(0xF2, 0xF4, 0xF6);
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(0xD5, 0xDB, 0xE1));
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, INK);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(0x2A, 0x3B, 0x4F));
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0xE6, 0xEE, 0xF6);
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open, &mut v.widgets.noninteractive] {
        w.rounding = egui::Rounding::same(3.0);
    }
    ctx.set_visuals(v);
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(8.0, 4.0);
    use egui::{FontFamily, TextStyle};
    style.text_styles = [
        (TextStyle::Heading, FontId::new(19.0, FontFamily::Proportional)),
        (TextStyle::Body, FontId::new(13.0, FontFamily::Proportional)),
        (TextStyle::Button, FontId::new(13.0, FontFamily::Proportional)),
        (TextStyle::Small, FontId::new(11.0, FontFamily::Proportional)),
        (TextStyle::Monospace, FontId::new(12.5, FontFamily::Monospace)),
    ]
    .into();
    ctx.set_style(style);
}

// ---------------------------------------------------------------- import (PDF via Pdfium, images)
pub mod import {
    use super::*;
    use crate::drawing::{data_url, decode_data_url};

    #[derive(Clone, Debug)]
    pub struct PdfPageInfo {
        pub w_pt: f64,
        pub h_pt: f64,
    }

    thread_local! {
        /// Pdfium can be bound only once per process, so one instance is kept for the whole session.
        static PDFIUM: std::cell::RefCell<Option<std::rc::Rc<pdfium_render::prelude::Pdfium>>> = const { std::cell::RefCell::new(None) };
    }
    fn pdfium() -> Result<std::rc::Rc<pdfium_render::prelude::Pdfium>, String> {
        use pdfium_render::prelude::*;
        if let Some(p) = PDFIUM.with(|c| c.borrow().clone()) {
            return Ok(p);
        }
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or_default();
        let b = Pdfium::bind_to_library(Pdfium::pdfium_platform_library_name_at_path(&exe_dir))
            .or_else(|_| Pdfium::bind_to_system_library())
            .map_err(|e| format!("The PDF engine (pdfium) was not found next to the program. ({:?})", e))?;
        let p = std::rc::Rc::new(Pdfium::new(b));
        PDFIUM.with(|c| *c.borrow_mut() = Some(p.clone()));
        Ok(p)
    }

    pub fn is_pdf(bytes: &[u8]) -> bool {
        bytes.starts_with(b"%PDF")
    }

    pub fn pdf_pages(bytes: &[u8]) -> Result<Vec<PdfPageInfo>, String> {
        let p = pdfium()?;
        let doc = p.load_pdf_from_byte_slice(bytes, None).map_err(|e| format!("{:?}", e))?;
        let mut out = vec![];
        for i in 0..doc.pages().len() {
            let pg = doc.pages().get(i).map_err(|e| format!("{:?}", e))?;
            out.push(PdfPageInfo { w_pt: pg.width().value as f64, h_pt: pg.height().value as f64 });
        }
        Ok(out)
    }

    /// Small preview images of every PDF page (about 160 px), for the import window.
    pub fn pdf_thumbs(bytes: &[u8], n: usize) -> Vec<Option<egui::ColorImage>> {
        use pdfium_render::prelude::*;
        let Ok(p) = pdfium() else { return vec![None; n] };
        let Ok(doc) = p.load_pdf_from_byte_slice(bytes, None) else { return vec![None; n] };
        (0..n)
            .map(|i| {
                let pg = doc.pages().get(i as PdfPageIndex).ok()?;
                let (w, h) = (pg.width().value as f64, pg.height().value as f64);
                let k = 160.0 / w.max(h).max(1.0);
                let cfg = PdfRenderConfig::new().set_target_width(((w * k).round() as Pixels).max(8));
                let img = pg.render_with_config(&cfg).ok()?.as_image().ok()?.to_rgba8();
                Some(egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw()))
            })
            .collect()
    }

    pub fn image_thumb(bytes: &[u8]) -> Option<egui::ColorImage> {
        let img = image::load_from_memory(bytes).ok()?;
        let k = 160.0 / (img.width().max(img.height()).max(1) as f64);
        let img = if k < 1.0 {
            img.resize(((img.width() as f64 * k) as u32).max(1), ((img.height() as f64 * k) as u32).max(1), image::imageops::FilterType::Triangle)
        } else {
            img
        };
        let rgba = img.to_rgba8();
        Some(egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw()))
    }

    /// Render a PDF page to a JPEG data URL; returns (url, width px, height px, pixels per point).
    pub fn render_pdf_page(bytes: &[u8], index: usize) -> Result<(String, u32, u32, f64), String> {
        use pdfium_render::prelude::*;
        let p = pdfium()?;
        let doc = p.load_pdf_from_byte_slice(bytes, None).map_err(|e| format!("{:?}", e))?;
        let pg = doc.pages().get(index as PdfPageIndex).map_err(|e| format!("{:?}", e))?;
        let (w, h) = (pg.width().value as f64, pg.height().value as f64);
        let k = (6000.0 / w.max(h)).min(2.5);
        let cfg = PdfRenderConfig::new().set_target_width((w * k).round() as Pixels);
        let bmp = pg.render_with_config(&cfg).map_err(|e| format!("{:?}", e))?;
        let img = bmp.as_image().map_err(|e| format!("{:?}", e))?.to_rgb8();
        let (wp, hp) = (img.width(), img.height());
        let mut out = std::io::Cursor::new(Vec::new());
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85)
            .encode_image(&img)
            .map_err(|e| e.to_string())?;
        Ok((data_url("image/jpeg", &out.into_inner()), wp, hp, wp as f64 / w))
    }

    /// Read an image file: (data URL of the original bytes, width, height).
    pub fn read_image(bytes: &[u8]) -> Result<(String, u32, u32), String> {
        let img = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
        match image::guess_format(bytes) {
            Ok(image::ImageFormat::Png) => Ok((data_url("image/png", bytes), img.width(), img.height())),
            Ok(image::ImageFormat::Jpeg) => Ok((data_url("image/jpeg", bytes), img.width(), img.height())),
            _ => {
                let mut out = std::io::Cursor::new(Vec::new());
                image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 88)
                    .encode_image(&img.to_rgb8())
                    .map_err(|e| e.to_string())?;
                Ok((data_url("image/jpeg", &out.into_inner()), img.width(), img.height()))
            }
        }
    }

    /// A page (or image) as a new drawing at 1:`ratio`, bottom-left on 0,0 — the same record SketchFlow makes.
    pub fn make_bg(bytes: &[u8], page: usize, ratio: f64, dpi: f64, opacity: f64, name: &str) -> Result<Bg, String> {
        if is_pdf(bytes) {
            let (url, _w, h, k) = render_pdf_page(bytes, page)?;
            let mut bg = Bg::new_at_origin(url, name, h as f64, Bg::pdf_mpp(ratio, k), opacity);
            bg.pt = Some(1.0 / k);
            bg.ratio = Some(ratio);
            bg.page = Some(page as f64 + 1.0);
            Ok(bg)
        } else {
            let (url, _w, h) = read_image(bytes)?;
            let mut bg = Bg::new_at_origin(url, name, h as f64, Bg::image_mpp(ratio, dpi), opacity);
            bg.dpi = Some(dpi);
            bg.ratio = Some(ratio);
            Ok(bg)
        }
    }

    /// Decode an underlay into an egui image, applying the drawing colour (tone). Large drawings are scaled down.
    pub fn underlay_image(bg: &Bg) -> Option<(egui::ColorImage, f64)> {
        let (_, bytes) = decode_data_url(bg.src.as_deref()?)?;
        let img = image::load_from_memory(&bytes).ok()?;
        let max = 8192u32;
        let (w, h) = (img.width(), img.height());
        let (img, shrink) = if w.max(h) > max {
            let k = max as f64 / w.max(h) as f64;
            (img.resize((w as f64 * k) as u32, (h as f64 * k) as u32, image::imageops::FilterType::Triangle), 1.0 / k)
        } else {
            (img, 1.0)
        };
        let mut rgba = img.to_rgba8();
        if bg.tone != "colour" {
            let half = bg.tone == "halftone";
            for px in rgba.pixels_mut() {
                let mut v = 0.299 * px[0] as f64 + 0.587 * px[1] as f64 + 0.114 * px[2] as f64;
                if half {
                    v = 255.0 - (255.0 - v) * 0.42;
                }
                let v = v.round().clamp(0.0, 255.0) as u8;
                px[0] = v;
                px[1] = v;
                px[2] = v;
            }
        }
        let size = [rgba.width() as usize, rgba.height() as usize];
        Some((egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()), shrink))
    }

    /// Drawing scales offered on import (as in SketchFlow).
    pub const SCALE_PRESETS: [f64; 14] = [1.0, 5.0, 10.0, 20.0, 25.0, 50.0, 75.0, 100.0, 125.0, 150.0, 200.0, 250.0, 500.0, 1000.0];
}

// ---------------------------------------------------------------- underlays (texture cache + painting)
#[derive(Default)]
pub struct Underlays {
    tex: HashMap<String, (egui::TextureHandle, f64)>,
}
impl Underlays {
    fn key(level: &str, bg: &Bg) -> String {
        // sampled hash of the source, as in SketchFlow's tex_key
        let src = bg.src.as_deref().unwrap_or("").as_bytes();
        let mut h: u64 = 0xcbf29ce484222325;
        let n = src.len();
        let step = (n / 4096).max(1);
        let mut i = 0;
        while i < n {
            h = (h ^ src[i] as u64).wrapping_mul(0x100000001b3);
            i += step;
        }
        for &b in src.iter().rev().take(64) {
            h = (h ^ b as u64).wrapping_mul(0x100000001b3);
        }
        format!("{}|{}|{:016x}|{}", level, n, h, bg.tone)
    }
    /// The texture for a drawing (decoded once and kept): (id, size px, shrink).
    pub fn texture(&mut self, ctx: &egui::Context, level: &str, bg: &Bg) -> Option<(egui::TextureId, [usize; 2], f64)> {
        let key = Self::key(level, bg);
        if !self.tex.contains_key(&key) {
            let (img, shrink) = import::underlay_image(bg)?;
            let t = ctx.load_texture(key.clone(), img, egui::TextureOptions::LINEAR);
            self.tex.insert(key.clone(), (t, shrink));
        }
        self.tex.get(&key).map(|(t, s)| (t.id(), t.size(), *s))
    }
    /// Drop textures of a level that no longer belong to any of its drawings.
    pub fn retain_level(&mut self, level: &str, bgs: &[Bg]) {
        let keep: Vec<String> = bgs.iter().map(|b| Self::key(level, b)).collect();
        let pre = format!("{}|", level);
        self.tex.retain(|k, _| !k.starts_with(&pre) || keep.contains(k));
    }
    /// World size (m) of a drawing once its texture is loaded.
    pub fn size_m(&mut self, ctx: &egui::Context, level: &str, bg: &Bg) -> Option<(f64, f64)> {
        let (_, s, shrink) = self.texture(ctx, level, bg)?;
        Some((s[0] as f64 * shrink * bg.scale, s[1] as f64 * shrink * bg.scale))
    }
    /// Paint every drawing of the level, the first one underneath; `sel` outlines one in orange.
    pub fn paint(&mut self, ctx: &egui::Context, painter: &egui::Painter, cam: &Camera, rect: Rect, level: &str, bgs: &[Bg], sel: Option<usize>) {
        for (i, bg) in bgs.iter().enumerate() {
            if bg.hidden {
                continue;
            }
            if let Some((tid, size, shrink)) = self.texture(ctx, level, bg) {
                let w = size[0] as f64 * shrink * bg.scale;
                let h = size[1] as f64 * shrink * bg.scale;
                let r = Rect::from_two_pos(cam.w2s(rect, bg.x, bg.y), cam.w2s(rect, bg.x + w, bg.y - h));
                let a = (bg.opacity.clamp(0.0, 1.0) * 255.0) as u8;
                painter.image(tid, r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::from_white_alpha(a));
                if sel == Some(i) && bgs.len() > 1 {
                    painter.rect_stroke(r, 0.0, Stroke::new(2.0_f32, SELECT));
                    painter.text(r.left_top() + Vec2::new(4.0, 4.0), Align2::LEFT_TOP, &bg.name, FontId::proportional(11.0), SELECT);
                }
            }
        }
    }
    /// Corners of the visible drawings, for Fit view.
    pub fn extents(&mut self, ctx: &egui::Context, level: &str, bgs: &[Bg]) -> Vec<(f64, f64)> {
        let mut pts = vec![];
        for bg in bgs.iter().filter(|b| !b.hidden) {
            if let Some((w, h)) = self.size_m(ctx, level, bg) {
                pts.push((bg.x, bg.y));
                pts.push((bg.x + w, bg.y - h));
            }
        }
        pts
    }
}

// ---------------------------------------------------------------- snapping
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SnapCfg {
    /// Snap on (grid, edges, tracking)
    pub snap: bool,
    /// grid step (m)
    pub step: f64,
    /// Ortho: square to the last point (Shift does the same while held)
    pub ortho: bool,
}
impl Default for SnapCfg {
    fn default() -> Self {
        SnapCfg { snap: true, step: 0.1, ortho: false }
    }
}
impl SnapCfg {
    pub fn grid(&self, x: f64, y: f64) -> (f64, f64) {
        if self.snap && self.step > 0.0 {
            ((x / self.step).round() * self.step, (y / self.step).round() * self.step)
        } else {
            (x, y)
        }
    }
}

/// Something the pointer can snap to: a corner (point) or a wall / pipe (edge between two corners).
#[derive(Clone, Debug)]
pub struct SnapPoint {
    pub x: f64,
    pub y: f64,
    pub label: String,
}
#[derive(Clone, Debug)]
pub struct SnapEdge {
    pub a: (f64, f64),
    pub b: (f64, f64),
    pub label: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SnapKind {
    Point(usize),
    Mid(usize),
    Edge(usize),
    /// lined up with a point vertically (first) and / or horizontally (second)
    Track(Option<usize>, Option<usize>),
    Grid,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Snap {
    pub x: f64,
    pub y: f64,
    pub kind: SnapKind,
}

fn seg_dist(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = if ab.length_sq() > 0.0 { ((p - a).dot(ab) / ab.length_sq()).clamp(0.0, 1.0) } else { 0.0 };
    (a + ab * t - p).length()
}

/// Snap the pointer like SketchFlow: a point (9 px), the middle of an edge, a point on an edge (7 px),
/// or the grid; with Ortho / Shift square to `anchor`; with Snap on, a point lined up with another
/// point (tracking, 7 px) takes that point's X and / or Y.
#[allow(clippy::too_many_arguments)]
pub fn snap_pick(cam: &Camera, rect: Rect, hp: Pos2, anchor: Option<(f64, f64)>, shift: bool, cfg: &SnapCfg, pts: &[SnapPoint], edges: &[SnapEdge]) -> Snap {
    let mut best: Option<(f32, usize)> = None;
    for (i, n) in pts.iter().enumerate() {
        let d = (cam.w2s(rect, n.x, n.y) - hp).length();
        if d < 9.0 && best.map(|b| d < b.0).unwrap_or(true) {
            best = Some((d, i));
        }
    }
    if let Some((_, i)) = best {
        return Snap { x: pts[i].x, y: pts[i].y, kind: SnapKind::Point(i) };
    }
    if cfg.snap {
        let mut hit: Option<(usize, f64, f32, f32)> = None;
        for (i, e) in edges.iter().enumerate() {
            let (pa, pb) = (cam.w2s(rect, e.a.0, e.a.1), cam.w2s(rect, e.b.0, e.b.1));
            let ab = pb - pa;
            if ab.length_sq() < 4.0 {
                continue;
            }
            let d = seg_dist(hp, pa, pb);
            if d < 7.0 && hit.map(|h| d < h.3).unwrap_or(true) {
                let t = ((hp - pa).dot(ab) / ab.length_sq()).clamp(0.0, 1.0) as f64;
                hit = Some((i, t, ab.length(), d));
            }
        }
        if let Some((i, mut t, len_px, _)) = hit {
            let mid = (t - 0.5).abs() * len_px as f64 <= 9.0;
            if mid {
                t = 0.5;
            }
            let e = &edges[i];
            return Snap {
                x: e.a.0 + (e.b.0 - e.a.0) * t,
                y: e.a.1 + (e.b.1 - e.a.1) * t,
                kind: if mid { SnapKind::Mid(i) } else { SnapKind::Edge(i) },
            };
        }
    }
    let (wx, wy) = cam.s2w(rect, hp);
    let (mut x, mut y) = cfg.grid(wx, wy);
    let (mut lock_x, mut lock_y) = (false, false);
    if let Some((ax, ay)) = anchor {
        if cfg.ortho || shift {
            if (wx - ax).abs() > (wy - ay).abs() {
                y = ay;
                lock_y = true;
            } else {
                x = ax;
                lock_x = true;
            }
        }
    }
    let mut kind = SnapKind::Grid;
    if cfg.snap {
        let tol = 7.0f32;
        let (mut dv, mut dh) = (tol, tol);
        let (mut bv, mut bh) = (None, None);
        for (i, n) in pts.iter().enumerate() {
            let q = cam.w2s(rect, n.x, n.y);
            if !rect.expand(50.0).contains(q) {
                continue;
            }
            if !lock_x {
                let d = (q.x - hp.x).abs();
                if d < dv && (q.y - hp.y).abs() > 6.0 {
                    dv = d;
                    bv = Some(i);
                }
            }
            if !lock_y {
                let d = (q.y - hp.y).abs();
                if d < dh && (q.x - hp.x).abs() > 6.0 {
                    dh = d;
                    bh = Some(i);
                }
            }
        }
        if let Some(i) = bv {
            x = pts[i].x;
        }
        if let Some(i) = bh {
            y = pts[i].y;
        }
        if bv.is_some() || bh.is_some() {
            kind = SnapKind::Track(bv, bh);
        }
    }
    Snap { x, y, kind }
}

/// Snap marker, tracking lines and the small tip ("Tracking C4", "Midpoint W3" …), as in SketchFlow.
pub fn draw_snap(painter: &egui::Painter, cam: &Camera, rect: Rect, s: &Snap, pts: &[SnapPoint], edges: &[SnapEdge]) {
    let c = cam.w2s(rect, s.x, s.y);
    let ch = Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(0x12, 0x2B, 0x4A, 70));
    painter.line_segment([Pos2::new(rect.left(), c.y), Pos2::new(rect.right(), c.y)], ch);
    painter.line_segment([Pos2::new(c.x, rect.top()), Pos2::new(c.x, rect.bottom())], ch);
    let st = Stroke::new(2.0_f32, ACCENT);
    let plab = |i: usize| pts.get(i).map(|p| p.label.clone()).unwrap_or_default();
    let elab = |i: usize| edges.get(i).map(|p| p.label.clone()).unwrap_or_default();
    let tip = match &s.kind {
        SnapKind::Point(i) => {
            painter.rect_stroke(Rect::from_center_size(c, Vec2::splat(14.0)), 0.0, st);
            Some(format!("Corner {}", plab(*i)))
        }
        SnapKind::Mid(i) => {
            painter.add(egui::Shape::closed_line(vec![c + Vec2::new(0.0, -8.0), c + Vec2::new(8.0, 6.0), c + Vec2::new(-8.0, 6.0)], st));
            Some(format!("Midpoint {}", elab(*i)))
        }
        SnapKind::Edge(i) => {
            painter.add(egui::Shape::closed_line(
                vec![c + Vec2::new(-7.0, -7.0), c + Vec2::new(7.0, -7.0), c + Vec2::new(-7.0, 7.0), c + Vec2::new(7.0, 7.0)],
                st,
            ));
            Some(format!("On {}", elab(*i)))
        }
        SnapKind::Track(v, h) => {
            let ws = Stroke::new(1.0_f32, WATER);
            for i in [v, h].into_iter().flatten() {
                if let Some(n) = pts.get(*i) {
                    let q = cam.w2s(rect, n.x, n.y);
                    painter.add(egui::Shape::dashed_line(&[q, c], ws, 6.0, 4.0));
                    painter.line_segment([q - Vec2::new(5.0, 0.0), q + Vec2::new(5.0, 0.0)], ws);
                    painter.line_segment([q - Vec2::new(0.0, 5.0), q + Vec2::new(0.0, 5.0)], ws);
                }
            }
            let x = Stroke::new(2.0_f32, WATER);
            painter.line_segment([c + Vec2::new(-6.0, -6.0), c + Vec2::new(6.0, 6.0)], x);
            painter.line_segment([c + Vec2::new(6.0, -6.0), c + Vec2::new(-6.0, 6.0)], x);
            Some(match (v, h) {
                (Some(a), Some(b)) if a != b => format!("Intersection {} · {}", plab(*a), plab(*b)),
                (Some(a), _) | (_, Some(a)) => format!("Tracking {}", plab(*a)),
                _ => String::new(),
            })
        }
        SnapKind::Grid => None,
    };
    if let Some(tip) = tip.filter(|s| !s.is_empty()) {
        let g = painter.layout_no_wrap(tip, FontId::proportional(11.5), INK);
        let mut pos = c + Vec2::new(14.0, 12.0);
        if pos.x + g.size().x > rect.right() - 4.0 {
            pos.x = c.x - 14.0 - g.size().x;
        }
        let border = if matches!(s.kind, SnapKind::Track(..)) { WATER } else { ACCENT };
        painter.rect(Rect::from_min_size(pos, g.size()).expand(4.0), 2.0, Color32::WHITE, Stroke::new(1.0_f32, border));
        painter.galley(pos, g, INK);
    }
}

// ---------------------------------------------------------------- polygon tracer
/// What a click on the plan did while tracing.
#[derive(Clone, Debug, PartialEq)]
pub enum TraceEvent {
    None,
    /// finished: the corners (at least `min_pts`)
    Done(Vec<(f64, f64)>),
    Cancelled,
}

/// SketchFlow's corner-by-corner tracing (the Irregular-grid mains): click each corner
/// (corners snap); Enter, double-click on the last corner or right-click finishes;
/// Backspace removes the last corner; Esc cancels. A click on the first corner closes the shape.
#[derive(Clone, Debug, Default)]
pub struct Tracer {
    pub pts: Vec<(f64, f64)>,
    pub min_pts: usize,
    /// close the shape when the first corner is clicked again
    pub closed: bool,
}
impl Tracer {
    pub fn new(min_pts: usize, closed: bool) -> Self {
        Tracer { pts: vec![], min_pts, closed }
    }
    fn finish(&mut self) -> TraceEvent {
        if self.pts.len() >= self.min_pts.max(1) {
            TraceEvent::Done(std::mem::take(&mut self.pts))
        } else {
            TraceEvent::None
        }
    }
    /// Handle the keys and clicks for one frame and paint the trace. `snap` is the snapped pointer.
    #[allow(clippy::too_many_arguments)]
    pub fn input(&mut self, ctx: &egui::Context, painter: &egui::Painter, cam: &Camera, rect: Rect, resp: &egui::Response, snap: Option<&Snap>, col: Color32, len_fmt: &dyn Fn(f64) -> String) -> TraceEvent {
        let (enter, back, esc) = ctx.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Backspace), i.key_pressed(egui::Key::Escape)));
        if esc {
            self.pts.clear();
            return TraceEvent::Cancelled;
        }
        if back {
            self.pts.pop();
        }
        if enter {
            let e = self.finish();
            if e != TraceEvent::None {
                return e;
            }
        }
        let last_s = self.pts.last().map(|(x, y)| cam.w2s(rect, *x, *y));
        if resp.double_clicked() {
            if let (Some(ls), Some(pp)) = (last_s, resp.interact_pointer_pos()) {
                if (ls - pp).length() < 8.0 {
                    return self.finish();
                }
            }
        }
        // a right-click without dragging finishes (a right-drag pans)
        if resp.secondary_clicked() {
            let e = self.finish();
            if e != TraceEvent::None {
                return e;
            }
        }
        if resp.clicked() {
            if let Some(s) = snap {
                let pt = (s.x, s.y);
                if self.closed && self.pts.len() >= 3 {
                    let f = self.pts[0];
                    if (f.0 - pt.0).abs() < 1e-6 && (f.1 - pt.1).abs() < 1e-6 {
                        return self.finish();
                    }
                }
                let dup = self.pts.last().map(|l| (l.0 - pt.0).abs() < 1e-6 && (l.1 - pt.1).abs() < 1e-6).unwrap_or(false);
                if !dup {
                    self.pts.push(pt);
                }
            }
        }
        if resp.hovered() {
            ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        // paint: rubber band with its length, the halo line, the corners
        let mut sp: Vec<Pos2> = self.pts.iter().map(|(x, y)| cam.w2s(rect, *x, *y)).collect();
        let n = sp.len();
        if let (Some(s), Some(last)) = (snap, self.pts.last()) {
            let q = cam.w2s(rect, s.x, s.y);
            painter.add(egui::Shape::dashed_line(&[*sp.last().unwrap(), q], Stroke::new(2.0_f32, col), 8.0, 5.0));
            let len = ((s.x - last.0).powi(2) + (s.y - last.1).powi(2)).sqrt();
            painter.text(q + Vec2::new(10.0, 10.0), Align2::LEFT_TOP, len_fmt(len), FontId::proportional(11.0), INK);
            if self.closed && n >= 2 {
                painter.add(egui::Shape::dashed_line(&[q, sp[0]], Stroke::new(1.0_f32, col.gamma_multiply(0.6)), 4.0, 4.0));
            }
            sp.push(q);
        }
        if sp.len() >= 2 {
            painter.add(egui::Shape::line(sp.clone(), Stroke::new(9.0_f32, col.gamma_multiply(0.18))));
            painter.add(egui::Shape::line(sp.clone(), Stroke::new(2.0_f32, col)));
        }
        for p in sp.iter().take(n) {
            painter.circle_filled(*p, 4.0, Color32::WHITE);
            painter.circle_stroke(*p, 4.0, Stroke::new(1.6_f32, col));
        }
        TraceEvent::None
    }
}

// ---------------------------------------------------------------- geometry helpers
/// Shoelace area (m², always positive) of a closed polygon.
pub fn poly_area(pts: &[(f64, f64)]) -> f64 {
    let n = pts.len();
    if n < 3 {
        return 0.0;
    }
    let mut a = 0.0;
    for i in 0..n {
        let (x1, y1) = pts[i];
        let (x2, y2) = pts[(i + 1) % n];
        a += x1 * y2 - x2 * y1;
    }
    (a / 2.0).abs()
}
/// Perimeter (m) of a closed polygon.
pub fn poly_perimeter(pts: &[(f64, f64)]) -> f64 {
    let n = pts.len();
    if n < 2 {
        return 0.0;
    }
    (0..n)
        .map(|i| {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt()
        })
        .sum()
}
/// Area-weighted centre of a polygon (falls back to the mean of its corners).
pub fn poly_centroid(pts: &[(f64, f64)]) -> (f64, f64) {
    let n = pts.len();
    let mut a = 0.0;
    let (mut cx, mut cy) = (0.0, 0.0);
    for i in 0..n {
        let (x1, y1) = pts[i];
        let (x2, y2) = pts[(i + 1) % n];
        let c = x1 * y2 - x2 * y1;
        a += c;
        cx += (x1 + x2) * c;
        cy += (y1 + y2) * c;
    }
    if a.abs() < 1e-12 {
        let k = n.max(1) as f64;
        return (pts.iter().map(|p| p.0).sum::<f64>() / k, pts.iter().map(|p| p.1).sum::<f64>() / k);
    }
    (cx / (3.0 * a), cy / (3.0 * a))
}
/// Is a world point inside a polygon (even-odd rule)?
pub fn point_in_poly(p: (f64, f64), pts: &[(f64, f64)]) -> bool {
    let n = pts.len();
    let mut inside = false;
    let mut j = n.wrapping_sub(1);
    for i in 0..n {
        let (xi, yi) = pts[i];
        let (xj, yj) = pts[j];
        if (yi > p.1) != (yj > p.1) && p.0 < (xj - xi) * (p.1 - yi) / (yj - yi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn camera_round_trip() {
        let cam = Camera { cx: 3.0, cy: -2.0, scale: 47.0 };
        let r = Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(800.0, 600.0));
        let p = cam.w2s(r, 12.5, 7.25);
        let (x, y) = cam.s2w(r, p);
        assert!((x - 12.5).abs() < 1e-3 && (y - 7.25).abs() < 1e-3);
    }
    #[test]
    fn rectangle_room() {
        let pts = [(0.0, 0.0), (6.0, 0.0), (6.0, 4.0), (0.0, 4.0)];
        assert!((poly_area(&pts) - 24.0).abs() < 1e-9);
        assert!((poly_perimeter(&pts) - 20.0).abs() < 1e-9);
        let c = poly_centroid(&pts);
        assert!((c.0 - 3.0).abs() < 1e-9 && (c.1 - 2.0).abs() < 1e-9);
        assert!(point_in_poly((1.0, 1.0), &pts) && !point_in_poly((7.0, 1.0), &pts));
    }
    #[test]
    fn grid_snap_and_ortho() {
        let cam = Camera { cx: 0.0, cy: 0.0, scale: 100.0 };
        let r = Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 1000.0));
        let cfg = SnapCfg::default();
        let hp = cam.w2s(r, 1.234, 0.061);
        let s = snap_pick(&cam, r, hp, None, false, &cfg, &[], &[]);
        assert!((s.x - 1.2).abs() < 1e-9 && (s.y - 0.1).abs() < 1e-9);
        let s = snap_pick(&cam, r, cam.w2s(r, 2.0, 0.3), Some((0.0, 0.0)), true, &cfg, &[], &[]);
        assert_eq!(s.y, 0.0);
    }
    #[test]
    fn calibrate_matches_sketchflow() {
        let mut bg = Bg::new_at_origin(String::new(), "p", 1000.0, 0.01, 0.55);
        assert!(bg.calibrate((0.0, 0.0), (5.0, 0.0), 10.0));
        assert!((bg.scale - 0.02).abs() < 1e-12);
    }
}
