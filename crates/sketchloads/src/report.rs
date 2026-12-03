//! The load report (PDF) and the Excel export. Builds documents from the project and its
//! results; no screen code in here.

use super::*;
use crate::coil::{Air, SystemType};
use crate::pdfw::{self, Pdf};

/// Which sections go in the report. Saved with the project as its report template.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReportOptions {
    pub design: bool,
    pub summary: bool,
    pub systems: bool,
    pub rooms: bool,
    pub profile: bool,
}
impl Default for ReportOptions {
    fn default() -> Self {
        ReportOptions { design: true, summary: true, systems: true, rooms: true, profile: true }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectInfo {
    pub name: String,
    pub number: String,
    pub engineer: String,
    pub notes: String,
}

/// Civil date (y, m, d) in UTC from the system clock.
fn today() -> (i64, i64, i64) {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let z = secs.div_euclid(86400) + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    (yoe + era * 400 + if m <= 2 { 1 } else { 0 }, m, d)
}

const LEFT: f64 = 42.0;
const RIGHT: f64 = pdfw::W - 42.0;
const BOTTOM: f64 = pdfw::H - 50.0;
const RED: (f64, f64, f64) = (0.776, 0.157, 0.157);
const GREY: (f64, f64, f64) = (0.6, 0.6, 0.6);

struct Doc {
    pdf: Pdf,
    y: f64,
    header: String,
}
impl Doc {
    fn new(header: String) -> Self {
        let mut d = Doc { pdf: Pdf::new(), y: 0.0, header };
        d.frame();
        d
    }
    fn frame(&mut self) {
        let n = self.pdf.page_count();
        self.pdf.text(LEFT, 30.0, 8.0, true, 0.0, "SketchLoads");
        self.pdf.text(LEFT + 62.0, 30.0, 8.0, false, 0.4, &self.header.clone());
        self.pdf.text(RIGHT - 36.0, 30.0, 8.0, false, 0.4, &format!("Page {n}"));
        self.pdf.line(LEFT, 35.0, RIGHT, 35.0, 0.6, RED);
        self.pdf.text(LEFT, pdfw::H - 28.0, 7.0, false, 0.5, "Preliminary loads for early sizing. Values marked [CHECK] are starting values that must be verified for the project.");
        self.y = 56.0;
    }
    fn need(&mut self, h: f64) {
        if self.y + h > BOTTOM {
            self.pdf.add_page();
            self.frame();
        }
    }
    fn page(&mut self) {
        self.pdf.add_page();
        self.frame();
    }
    fn h1(&mut self, s: &str) {
        self.need(40.0);
        self.y += 8.0;
        self.pdf.text(LEFT, self.y + 12.0, 14.0, true, 0.0, s);
        self.y += 20.0;
    }
    fn h2(&mut self, s: &str) {
        self.need(30.0);
        self.y += 4.0;
        self.pdf.text(LEFT, self.y + 9.0, 10.5, true, 0.07, s);
        self.y += 15.0;
    }
    fn p(&mut self, s: &str) {
        // wrap at about 118 characters
        let mut line = String::new();
        let mut lines = vec![];
        for w in s.split_whitespace() {
            if line.len() + w.len() + 1 > 118 {
                lines.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line += w;
        }
        lines.push(line);
        for l in lines {
            self.need(11.0);
            self.pdf.text(LEFT, self.y + 8.0, 8.5, false, 0.1, &l);
            self.y += 11.0;
        }
    }
    /// Label and value pairs, two per row.
    fn kv(&mut self, items: &[(&str, String)]) {
        // long values get a row of their own so they cannot run into the next column
        if items.len() > 1 && items.iter().any(|(_, v)| v.len() > 30) {
            for it in items {
                self.kv(std::slice::from_ref(it));
            }
            return;
        }
        for pair in items.chunks(2) {
            self.need(11.5);
            for (k, (label, value)) in pair.iter().enumerate() {
                let x = LEFT + k as f64 * 258.0;
                self.pdf.text(x, self.y + 8.0, 8.5, false, 0.4, label);
                self.pdf.text(x + 120.0, self.y + 8.0, 8.5, false, 0.0, value);
            }
            self.y += 11.5;
        }
    }
    /// A table: column headings with widths (points), then rows. Rows starting with "#" are bold group rows.
    fn table(&mut self, cols: &[(&str, f64)], rows: &[Vec<String>]) {
        let head = |d: &mut Doc| {
            d.need(26.0);
            d.pdf.rect_fill(LEFT, d.y, RIGHT - LEFT, 12.5, (0.94, 0.94, 0.94));
            let mut x = LEFT + 3.0;
            for (h, w) in cols {
                d.pdf.text(x, d.y + 9.0, 7.5, true, 0.0, h);
                x += w;
            }
            d.y += 13.5;
        };
        head(self);
        for r in rows {
            if self.y + 11.0 > BOTTOM {
                self.page();
                head(self);
            }
            let bold = r.first().map(|c| c.starts_with('#')).unwrap_or(false);
            let mut x = LEFT + 3.0;
            for (i, (_, w)) in cols.iter().enumerate() {
                if let Some(c) = r.get(i) {
                    self.pdf.text(x, self.y + 8.0, 7.5, bold, 0.0, c.trim_start_matches('#'));
                }
                x += w;
            }
            self.y += 10.5;
            self.pdf.line(LEFT, self.y, RIGHT, self.y, 0.2, (0.85, 0.85, 0.85));
        }
        self.y += 6.0;
    }
    /// A line chart of series over 0..n-1, in a box `h` points high. Returns nothing; advances the cursor.
    fn chart(&mut self, title: &str, x_labels: &[String], series: &[(&str, Vec<f64>, (f64, f64, f64))], unit: &str) {
        let h = 150.0;
        self.need(h + 34.0);
        self.pdf.text(LEFT, self.y + 9.0, 8.5, true, 0.0, &format!("{title} ({unit})"));
        self.y += 18.0;
        let (x0, y0, w) = (LEFT + 34.0, self.y, RIGHT - LEFT - 40.0);
        let max = series.iter().flat_map(|s| s.1.iter().copied()).fold(0.0f64, f64::max).max(1e-9) * 1.08;
        let n = series.iter().map(|s| s.1.len()).max().unwrap_or(2).max(2);
        for k in 0..=4 {
            let yy = y0 + h - h * k as f64 / 4.0;
            self.pdf.line(x0, yy, x0 + w, yy, 0.2, (0.8, 0.8, 0.8));
            self.pdf.text(LEFT, yy + 3.0, 7.0, false, 0.3, &format!("{:.1}", max * k as f64 / 4.0));
        }
        for (i, l) in x_labels.iter().enumerate() {
            if !l.is_empty() {
                self.pdf.text(x0 + w * i as f64 / (n - 1) as f64 - 4.0, y0 + h + 9.0, 7.0, false, 0.3, l);
            }
        }
        let mut lx = x0;
        for (name, vals, col) in series {
            let pts: Vec<(f64, f64)> = vals.iter().enumerate().map(|(i, v)| (x0 + w * i as f64 / (n - 1) as f64, y0 + h - h * (v / max).clamp(0.0, 1.0))).collect();
            self.pdf.polyline(&pts, 1.2, *col);
            self.pdf.line(lx, y0 + h + 21.0, lx + 14.0, y0 + h + 21.0, 1.2, *col);
            self.pdf.text(lx + 18.0, y0 + h + 23.5, 7.5, false, 0.0, name);
            lx += 26.0 + name.len() as f64 * 4.2;
        }
        self.y += h + 32.0;
    }
    /// Psychrometric chart (0–40 °C, 0–28 g/kg) with the AHU's states.
    fn psychro(&mut self, pts: &[(&str, Air)], process: &[Air]) {
        let h = 170.0;
        self.need(h + 30.0);
        let (x0, y0, w) = (LEFT + 10.0, self.y + 4.0, 330.0);
        let px = |a: Air| (x0 + w * (a.t / 40.0).clamp(0.0, 1.0), y0 + h - h * (a.w / 28.0).clamp(0.0, 1.0));
        self.pdf.line(x0, y0 + h, x0 + w, y0 + h, 0.5, (0.0, 0.0, 0.0));
        self.pdf.line(x0 + w, y0, x0 + w, y0 + h, 0.5, (0.0, 0.0, 0.0));
        for t in (0..=40).step_by(10) {
            let x = x0 + w * t as f64 / 40.0;
            self.pdf.text(x - 5.0, y0 + h + 9.0, 7.0, false, 0.3, &format!("{t}"));
        }
        self.pdf.text(x0 + w / 2.0 - 30.0, y0 + h + 19.0, 7.0, false, 0.3, "dry-bulb °C");
        for g in (0..=28).step_by(7) {
            self.pdf.text(x0 + w + 4.0, y0 + h - h * g as f64 / 28.0 + 3.0, 7.0, false, 0.3, &format!("{g} g/kg"));
        }
        for (rh, col, wd) in [(1.0, (0.1, 0.1, 0.1), 0.8), (0.8, GREY, 0.3), (0.6, GREY, 0.3), (0.4, GREY, 0.3), (0.2, GREY, 0.3)] {
            let curve: Vec<(f64, f64)> = (0..=80).map(|i| i as f64 / 2.0).map(|t| Air { t, w: psychro::w_from_rh(t, rh, psychro::P_ATM) * 1000.0 }).filter(|a| a.w <= 28.0).map(px).collect();
            self.pdf.polyline(&curve, wd, col);
        }
        let path: Vec<(f64, f64)> = process.iter().map(|a| px(*a)).collect();
        self.pdf.polyline(&path, 1.2, RED);
        for (name, a) in pts {
            let (x, y) = px(*a);
            self.pdf.rect_fill(x - 2.0, y - 2.0, 4.0, 4.0, RED);
            self.pdf.text(x + 4.0, y - 3.0, 7.5, true, 0.0, name);
        }
        // legend of the states to the right
        let mut ly = y0 + 8.0;
        for (name, a) in pts {
            self.pdf.text(x0 + w + 52.0, ly, 7.5, false, 0.0, &format!("{name}: {:.1} °C, {:.1} g/kg, {:.0} % RH", a.t, a.w, psychro::rh(a.t, a.w / 1000.0, psychro::P_ATM) * 100.0));
            ly += 10.5;
        }
        self.y += h + 28.0;
    }
}

fn kw(w: f64) -> String {
    format!("{:.2}", w / 1000.0)
}
pub fn system_name(s: SystemType) -> &'static str {
    match s {
        SystemType::ConstantVolume => "Constant volume",
        SystemType::Vav { .. } => "Variable air volume",
        SystemType::HeatPump => "Heat pump / VRF",
        SystemType::EvaporativeDirect { .. } => "Direct evaporative",
    }
}
/// The states and process line to draw for an AHU.
pub fn psychro_states(c: &calc::AhuCalc) -> (Vec<(&'static str, Air)>, Vec<Air>) {
    let k = &c.sizing.coil;
    let mut pts = vec![("Outdoor", c.block.outdoor), ("Room", c.block.room)];
    if k.entering_oa != c.block.outdoor {
        pts.push(("Treated outdoor air", k.entering_oa));
    }
    if k.supply_l_s > 0.0 {
        pts.push(("Mixed", k.mixed));
        pts.push(("Supply", k.supply));
        return (pts, vec![c.block.outdoor, k.entering_oa, k.mixed, k.supply, c.block.room, k.mixed]);
    }
    (pts, vec![c.block.outdoor, c.block.room])
}

pub fn pdf(app: &App) -> Vec<u8> {
    let (d, loc, res) = (&app.design, &app.location, app.results());
    let o = app.report;
    let name = if app.info.name.is_empty() { "Untitled project".to_string() } else { app.info.name.clone() };
    let mut doc = Doc::new(name.clone());
    let hourly = d.method == loads::Method::Hourly;
    let rooms: Vec<(&Level, &Room)> = app.levels.iter().flat_map(|l| l.rooms.iter().map(move |r| (l, r))).filter(|(_, r)| !r.unconditioned).collect();
    let ld = |r: &Room| res.loads.get(&r.id).cloned().unwrap_or_default();
    let co = calc::coincident(d, &app.ahus, &res.profiles);
    let when = |l: &Loads| if l.peak_month > 0 { calc::when(l.peak_month as usize - 1, l.peak_hour as usize) } else { "-".into() };

    // ---- title
    let (y, m, day) = today();
    doc.pdf.text(LEFT, doc.y + 22.0, 22.0, true, 0.0, "Heating and cooling load report");
    doc.y += 36.0;
    doc.kv(&[("Project", name.clone()), ("Job number", app.info.number.clone()), ("Engineer", app.info.engineer.clone()), ("Date", format!("{day:02}/{m:02}/{y}")), ("Method", if hourly { "Hourly (design day each month, thermal storage)".into() } else { "Quick estimate (steady state)".into() }), ("Location", loc.name.clone())]);
    if !app.info.notes.trim().is_empty() {
        doc.h2("Notes");
        for l in app.info.notes.lines() {
            doc.p(l);
        }
    }
    let area: f64 = rooms.iter().map(|(_, r)| r.area()).sum();
    let heat: f64 = rooms.iter().map(|(_, r)| ld(r).heating).sum();
    let cool_sum: f64 = rooms.iter().map(|(_, r)| ld(r).cool_total()).sum();
    let cool = co.as_ref().map(|c| c.plant_diversified.0).unwrap_or(cool_sum);
    doc.h2("Building totals");
    doc.kv(&[
        ("Conditioned area", format!("{area:.1} m²")),
        ("Rooms", format!("{}", rooms.len())),
        ("Cooling", format!("{} kW{}", kw(cool), co.as_ref().map(|c| format!(" at {}", calc::when(c.plant_diversified.1, c.plant_diversified.2))).unwrap_or_default())),
        ("Heating", format!("{} kW", kw(heat))),
        ("Sum of room cooling peaks", format!("{} kW", kw(cool_sum))),
        ("Outdoor air", format!("{:.0} L/s", rooms.iter().map(|(_, r)| ld(r).oa_l_s).sum::<f64>())),
    ]);
    if area > 0.0 {
        let people: f64 = rooms.iter().map(|(_, r)| ld(r).people).sum();
        doc.h2("Check figures");
        doc.kv(&[("Cooling", format!("{:.0} W/m²", cool / area)), ("Heating", format!("{:.0} W/m²", heat / area)), ("Outdoor air", format!("{:.2} L/s·m²", rooms.iter().map(|(_, r)| ld(r).oa_l_s).sum::<f64>() / area)), ("Occupancy", if people > 0.0 { format!("{:.1} m²/person", area / people) } else { "-".into() })]);
    }
    if loc.source.contains("[CHECK]") && hourly {
        doc.y += 4.0;
        doc.p("[CHECK] The climate data in this project are placeholder values, not from a climate source. Enter the design data for the project's location before relying on these results.");
    }

    // ---- design data
    if o.design {
        doc.page();
        doc.h1("Design data");
        doc.h2("Indoor and outdoor conditions");
        doc.kv(&[
            ("Cooling set point", format!("{:.1} °C, {:.1} g/kg", d.cool_in_c, d.cool_in_w)),
            ("Heating set point", format!("{:.1} °C", d.heat_in_c)),
            ("Winter outdoor", format!("{:.1} °C", if hourly { loc.winter_db } else { d.winter_out_c })),
            ("Summer outdoor (quick)", format!("{:.1} °C, {:.1} g/kg", d.summer_out_c, d.summer_out_w)),
            ("Latitude, longitude", format!("{:.2}°, {:.2}°", loc.latitude, loc.longitude)),
            ("North angle", format!("{:.0}°", d.north_deg)),
        ]);
        doc.p(&format!("Climate source: {}", loc.source));
        if hourly {
            doc.h2("Monthly design conditions");
            let rows: Vec<Vec<String>> = (0..12).map(|i| loc.month(i)).enumerate().map(|(i, m)| vec![climate::MONTHS[i].to_string(), format!("{:.1}", m.db), format!("{:.1}", m.wb), format!("{:.1}", m.range)]).collect();
            doc.table(&[("Month", 80.0), ("Dry-bulb °C", 90.0), ("Wet-bulb °C", 90.0), ("Daily range K", 90.0)], &rows);
        }
        doc.h2("Fabric");
        let wall = if d.wall_construction.is_empty() { "typed U-value".to_string() } else { d.wall_construction.clone() };
        let roof = if d.roof_construction.is_empty() { "typed U-value".to_string() } else { d.roof_construction.clone() };
        doc.kv(&[
            ("Walls", format!("U {:.2} W/m²K ({wall})", d.u_wall_eff())),
            ("Roof", format!("U {:.2} W/m²K ({roof})", d.u_roof_eff())),
            ("Windows (by share)", format!("U {:.2}, solar factor {:.2}, {:.0} % of wall", d.u_window, d.shading_coeff, d.window_ratio * 100.0)),
            ("Exposed floor", format!("U {:.2} W/m²K", d.u_floor)),
            ("Partitions", format!("U {:.2} W/m²K × {:.2}", d.u_partition, d.partition_dt_fraction)),
            ("Infiltration", format!("{:.2} air changes/h", d.infiltration_ach)),
            ("Building weight", format!("{:?}", d.weight_eff())),
            ("Margins", format!("heating {:.0} %, cooling {:.0} %", d.heat_margin * 100.0, d.cool_margin * 100.0)),
            ("Plant diversity", format!("people {:.2}, lights {:.2}, equipment {:.2}", d.diversity_people, d.diversity_lights, d.diversity_equipment)),
        ]);
        doc.h2("Glazing types");
        doc.table(&[("Name", 200.0), ("U W/m²K", 80.0), ("SHGC", 80.0)], &d.glazings.iter().map(|g| vec![g.name.clone(), format!("{:.2}", g.u), format!("{:.2}", g.shgc)]).collect::<Vec<_>>());
        doc.h2("Space types");
        doc.table(
            &[("Type", 76.0), ("m²/person", 56.0), ("Light W/m²", 60.0), ("Equip W/m²", 62.0), ("OA L/s·p", 52.0), ("OA L/s·m²", 56.0), ("Sens W/p", 52.0), ("Lat W/p", 48.0), ("Hours", 50.0)],
            &d.types.iter().map(|t| vec![t.name.clone(), format!("{:.1}", t.m2_per_person), format!("{:.1}", t.lighting_w_m2), format!("{:.1}", t.equipment_w_m2), format!("{:.1}", t.oa_l_s_person), format!("{:.2}", t.oa_l_s_m2), format!("{:.0}", t.sensible_w_person), format!("{:.0}", t.latent_w_person), format!("{:.0}–{:.0}", t.occ_start, t.occ_end)]).collect::<Vec<_>>(),
        );
    }

    // ---- summary
    let cols = [("Item", 150.0), ("Level", 56.0), ("Area m²", 46.0), ("Heat kW", 46.0), ("Sens kW", 46.0), ("Lat kW", 44.0), ("Cool kW", 48.0), ("Peak", 58.0)];
    if o.summary {
        doc.page();
        doc.h1("Load summary");
        doc.p(if hourly { "Room figures are each room's own peak. AHU and zone cooling is the coincident peak of their rooms; heating is the sum of rooms." } else { "AHU and zone figures are sums of room peaks." });
        let totals = systems::subtotals(&app.ahus, &res.loads);
        let mut rows: Vec<Vec<String>> = vec![];
        let room_row = |lv: &Level, r: &Room, indent: &str| {
            let l = ld(r);
            vec![format!("{indent}{}", r.name), lv.name.clone(), format!("{:.1}", r.area()), kw(l.heating), kw(l.cool_sensible), kw(l.cool_latent), kw(l.cool_total()), when(&l)]
        };
        let find = |id: u32| rooms.iter().find(|(_, r)| r.id == id);
        for (ai, a) in app.ahus.iter().enumerate() {
            let peak = co.as_ref().map(|c| c.ahus[ai].0);
            let t = &totals[ai].total;
            rows.push(vec![format!("#{}", a.name), String::new(), String::new(), kw(t.heating), String::new(), String::new(), kw(peak.map(|p| p.0).unwrap_or(t.cool_total())), peak.filter(|p| p.0 > 0.0).map(|p| calc::when(p.1, p.2)).unwrap_or_default()]);
            for (zi, z) in a.zones.iter().enumerate() {
                let zp = co.as_ref().map(|c| c.ahus[ai].1[zi]);
                let zt = &totals[ai].zones[zi];
                rows.push(vec![format!("#  {}", z.name), String::new(), String::new(), kw(zt.heating), String::new(), String::new(), kw(zp.map(|p| p.0).unwrap_or(zt.cool_total())), zp.filter(|p| p.0 > 0.0).map(|p| calc::when(p.1, p.2)).unwrap_or_default()]);
                for id in &z.room_ids {
                    if let Some((lv, r)) = find(*id) {
                        rows.push(room_row(lv, r, "      "));
                    }
                }
            }
        }
        let loose: Vec<&(&Level, &Room)> = rooms.iter().filter(|(_, r)| systems::zone_of(&app.ahus, r.id).is_none()).collect();
        if !loose.is_empty() {
            rows.push(vec!["#Not on a system".into()]);
            for (lv, r) in loose {
                rows.push(room_row(lv, r, "   "));
            }
        }
        doc.table(&cols, &rows);
    }

    // ---- systems
    if o.systems && !app.ahus.is_empty() {
        doc.page();
        doc.h1("Systems");
        for a in &app.ahus {
            let c = calc::ahu_calc(d, loc, a, &res);
            let (s, k) = (&c.sizing, &c.sizing.coil);
            doc.h2(&format!("{} — {}", a.name, system_name(a.settings.system)));
            doc.kv(&[
                ("Peak", c.peak.map(|p| calc::when(p.0, p.1)).unwrap_or_else(|| "steady state".into())),
                ("Cooling to select", format!("{} kW", kw(s.cooling))),
                ("Room sensible / latent", format!("{} / {} kW", kw(c.block.rsh), kw(c.block.rlh))),
                ("Coil sensible / latent", format!("{} / {} kW", kw(k.sensible), kw(k.latent))),
                ("Supply air", format!("{:.0} L/s at {:.1} °C", s.supply_l_s, k.supply.t)),
                ("Outdoor air", format!("{:.0} L/s", k.oa_l_s)),
                ("Heating (rooms)", format!("{} kW", kw(s.heating))),
                ("Reheat", if a.settings.reheat { format!("{} kW", kw(s.reheat)) } else { "none".into() }),
                ("Apparatus dew point", k.adp.map(|t| format!("{t:.1} °C")).unwrap_or_else(|| "-".into())),
                ("Circuit", if a.circuit.is_empty() { "-".into() } else { a.circuit.clone() }),
            ]);
            doc.p(&s.note);
            doc.p("Outdoor air is the sum of the rooms' outdoor air. The AS 1668.2 multiple-enclosure calculation is not applied.");
            if !k.ok {
                doc.p("[CHECK] The coil specification cannot meet the room loads at this design point.");
            }
            if s.supply_l_s > 0.0 {
                let rows: Vec<Vec<String>> = s.room_air.iter().map(|(id, v, vmin)| vec![rooms.iter().find(|(_, r)| r.id == *id).map(|(_, r)| r.name.clone()).unwrap_or_default(), format!("{v:.0}"), format!("{vmin:.0}")]).collect();
                doc.table(&[("Room", 200.0), ("Supply air L/s", 90.0), ("Minimum L/s", 90.0)], &rows);
            }
            let (pts, path) = psychro_states(&c);
            doc.psychro(&pts, &path);
        }
        let circuits = calc::circuits(d, loc, &app.ahus, &res);
        if !circuits.is_empty() {
            doc.h2("Chillers, boilers and circuits");
            doc.table(&[("Circuit", 200.0), ("Cooling kW", 90.0), ("Heating kW", 90.0)], &circuits.iter().map(|(n, c, h)| vec![n.clone(), kw(*c), kw(*h)]).collect::<Vec<_>>());
        }
    }

    // ---- rooms
    if o.rooms {
        doc.page();
        doc.h1("Room load sheets");
        for (lv, r) in &rooms {
            let l = ld(r);
            doc.need(150.0);
            doc.h2(&format!("{} ({})", r.name, lv.name));
            doc.kv(&[
                ("Space type", r.space_type.clone()),
                ("Area, height", format!("{:.1} m², {:.2} m", r.area(), r.height)),
                ("External wall, glass", format!("{:.1} m², {:.1} m²", l.wall_area, l.window_area)),
                ("People", format!("{:.1}", l.people)),
                ("Outdoor air", format!("{:.0} L/s", l.oa_l_s)),
                ("Cooling peak", when(&l)),
            ]);
            let m = 1.0 + d.cool_margin;
            doc.table(
                &[("Component", 230.0), ("W", 80.0)],
                &[
                    vec!["Cooling: conduction (walls, glass, roof, floor, partitions)".into(), format!("{:.0}", l.cool_conduction)],
                    vec!["Cooling: solar through glass".into(), format!("{:.0}", l.cool_solar)],
                    vec!["Cooling: people (sensible)".into(), format!("{:.0}", l.cool_people)],
                    vec!["Cooling: lighting".into(), format!("{:.0}", l.cool_lights)],
                    vec!["Cooling: equipment".into(), format!("{:.0}", l.cool_equipment)],
                    vec!["Cooling: outdoor air (sensible)".into(), format!("{:.0}", l.cool_air)],
                    vec!["Cooling: people (latent)".into(), format!("{:.0}", l.lat_people)],
                    vec!["Cooling: outdoor air (latent)".into(), format!("{:.0}", l.lat_air)],
                    vec![format!("#Cooling total incl. {:.0} % margin", (m - 1.0) * 100.0), format!("{:.0}", l.cool_total())],
                    vec!["Heating: fabric".into(), format!("{:.0}", l.heat_conduction)],
                    vec!["Heating: outdoor air".into(), format!("{:.0}", l.heat_air)],
                    vec![format!("#Heating total incl. {:.0} % margin", d.heat_margin * 100.0), format!("{:.0}", l.heating)],
                ],
            );
        }
    }

    // ---- profile
    if o.profile {
        if let Some(p) = calc::building_profile(&res) {
            doc.page();
            doc.h1("Building load profile");
            let (_, pm, _) = p.peak();
            let hours: Vec<String> = (0..24).map(|h| if h % 3 == 0 { format!("{h:02}") } else { String::new() }).collect();
            let day = |g: &dyn Fn(usize) -> f64| (0..24).map(|h| g(pm * 24 + h) / 1000.0).collect::<Vec<f64>>();
            doc.chart(&format!("Cooling load by hour, design day in {}", climate::MONTHS[pm]), &hours, &[("Total", day(&|i| p.total(i)), RED), ("Sensible", day(&|i| p.sens[i]), (0.09, 0.41, 0.66)), ("Latent", day(&|i| p.lat[i]), (0.18, 0.55, 0.34))], "kW");
            let monthly: Vec<f64> = (0..12).map(|m| (0..24).map(|h| p.total(m * 24 + h)).fold(0.0, f64::max) / 1000.0).collect();
            doc.chart("Peak cooling load by month", &climate::MONTHS.iter().map(|s| s.to_string()).collect::<Vec<_>>(), &[("Peak", monthly, RED)], "kW");
        }
    }
    doc.pdf.finish()
}

pub fn xlsx(app: &App) -> Result<Vec<u8>, String> {
    use rust_xlsxwriter::{Format, Workbook};
    let (d, loc, res) = (&app.design, &app.location, app.results());
    let e = |x: rust_xlsxwriter::XlsxError| x.to_string();
    let mut wb = Workbook::new();
    let bold = Format::new().set_bold();
    {
        let ws = wb.add_worksheet();
        ws.set_name("Rooms").map_err(e)?;
        let heads = ["Level", "Room", "Space type", "System", "Area m²", "Height m", "People", "Outdoor air L/s", "Wall m²", "Glass m²", "Heating W", "Cooling sensible W", "Cooling latent W", "Cooling total W", "Peak", "Conduction W", "Solar W", "People W", "Lighting W", "Equipment W", "Outdoor air sens W", "W/m² cooling"];
        for (c, h) in heads.iter().enumerate() {
            ws.write_string_with_format(0, c as u16, *h, &bold).map_err(e)?;
        }
        let zones = systems::zone_options(&app.ahus);
        let mut row = 1u32;
        for lv in &app.levels {
            for r in lv.rooms.iter().filter(|r| !r.unconditioned) {
                let l = res.loads.get(&r.id).cloned().unwrap_or_default();
                let sys = systems::zone_of(&app.ahus, r.id).and_then(|z| zones.iter().find(|o| (o.0, o.1) == z)).map(|o| o.2.clone()).unwrap_or_default();
                let peak = if l.peak_month > 0 { calc::when(l.peak_month as usize - 1, l.peak_hour as usize) } else { String::new() };
                for (c, s) in [(0u16, lv.name.as_str()), (1, r.name.as_str()), (2, r.space_type.as_str()), (3, sys.as_str()), (14, peak.as_str())] {
                    ws.write_string(row, c, s).map_err(e)?;
                }
                let a = r.area();
                for (c, v) in [(4u16, a), (5, r.height), (6, l.people), (7, l.oa_l_s), (8, l.wall_area), (9, l.window_area), (10, l.heating), (11, l.cool_sensible), (12, l.cool_latent), (13, l.cool_total()), (15, l.cool_conduction), (16, l.cool_solar), (17, l.cool_people), (18, l.cool_lights), (19, l.cool_equipment), (20, l.cool_air), (21, if a > 0.0 { l.cool_total() / a } else { 0.0 })] {
                    ws.write_number(row, c, (v * 100.0).round() / 100.0).map_err(e)?;
                }
                row += 1;
            }
        }
        ws.set_column_width(1, 22.0).map_err(e)?;
        ws.set_column_width(3, 22.0).map_err(e)?;
    }
    {
        let ws = wb.add_worksheet();
        ws.set_name("Systems").map_err(e)?;
        let heads = ["AHU", "System", "Circuit", "Peak", "Cooling to select W", "Coil sensible W", "Coil latent W", "Supply air L/s", "Supply °C", "Outdoor air L/s", "Heating W", "Reheat W"];
        for (c, h) in heads.iter().enumerate() {
            ws.write_string_with_format(0, c as u16, *h, &bold).map_err(e)?;
        }
        for (i, a) in app.ahus.iter().enumerate() {
            let c = calc::ahu_calc(d, loc, a, &res);
            let r = i as u32 + 1;
            ws.write_string(r, 0, &a.name).map_err(e)?;
            ws.write_string(r, 1, system_name(a.settings.system)).map_err(e)?;
            ws.write_string(r, 2, &a.circuit).map_err(e)?;
            ws.write_string(r, 3, c.peak.map(|p| calc::when(p.0, p.1)).unwrap_or_default()).map_err(e)?;
            for (col, v) in [(4u16, c.sizing.cooling), (5, c.sizing.coil.sensible), (6, c.sizing.coil.latent), (7, c.sizing.supply_l_s), (8, c.sizing.coil.supply.t), (9, c.sizing.coil.oa_l_s), (10, c.sizing.heating), (11, c.sizing.reheat)] {
                ws.write_number(r, col, (v * 100.0).round() / 100.0).map_err(e)?;
            }
        }
        ws.set_column_width(0, 18.0).map_err(e)?;
        ws.set_column_width(1, 22.0).map_err(e)?;
    }
    if let Some(p) = calc::building_profile(&res) {
        let ws = wb.add_worksheet();
        ws.set_name("Building hourly kW").map_err(e)?;
        ws.write_string_with_format(0, 0, "Month \\ hour", &bold).map_err(e)?;
        for h in 0..24u16 {
            ws.write_number_with_format(0, h + 1, h as f64, &bold).map_err(e)?;
        }
        for m in 0..12 {
            ws.write_string(m as u32 + 1, 0, climate::MONTHS[m]).map_err(e)?;
            for h in 0..24 {
                ws.write_number(m as u32 + 1, h as u16 + 1, (p.total(m * 24 + h) / 10.0).round() / 100.0).map_err(e)?;
            }
        }
    }
    wb.save_to_buffer().map_err(e)
}
