//! More screens: AHU details with the psychrometric chart, report, load profile, rooms table, 3D view.

use super::*;
use crate::coil::{AhuOa, Air, CoilSpec, Precondition, SystemType};

/// A simple line chart on a painter. `series`: name, values, colour.
fn line_chart(ui: &mut egui::Ui, height: f32, x_labels: &[String], series: &[(&str, Vec<f64>, Color32)], unit: &str) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width().max(300.0), height), Sense::hover());
    let p = ui.painter_at(rect);
    let plot = Rect::from_min_max(rect.min + Vec2::new(44.0, 8.0), rect.max - Vec2::new(8.0, 34.0));
    let max = series.iter().flat_map(|s| s.1.iter().copied()).fold(0.0f64, f64::max).max(1e-9) * 1.08;
    let n = series.iter().map(|s| s.1.len()).max().unwrap_or(2).max(2);
    for k in 0..=4 {
        let y = plot.bottom() - plot.height() * k as f32 / 4.0;
        p.line_segment([Pos2::new(plot.left(), y), Pos2::new(plot.right(), y)], Stroke::new(1.0_f32, canvas::GRID));
        p.text(Pos2::new(plot.left() - 6.0, y), Align2::RIGHT_CENTER, format!("{:.1}", max * k as f64 / 4.0), FontId::proportional(10.5), Color32::DARK_GRAY);
    }
    p.text(rect.left_top() + Vec2::new(2.0, 0.0), Align2::LEFT_TOP, unit, FontId::proportional(10.5), Color32::DARK_GRAY);
    let x_at = |i: usize| plot.left() + plot.width() * i as f32 / (n - 1) as f32;
    for (i, l) in x_labels.iter().enumerate() {
        if !l.is_empty() {
            p.text(Pos2::new(x_at(i), plot.bottom() + 3.0), Align2::CENTER_TOP, l, FontId::proportional(10.5), Color32::DARK_GRAY);
        }
    }
    let mut lx = plot.left();
    for (name, vals, col) in series {
        let pts: Vec<Pos2> = vals.iter().enumerate().map(|(i, v)| Pos2::new(x_at(i), plot.bottom() - plot.height() * (*v / max).clamp(0.0, 1.0) as f32)).collect();
        p.add(egui::Shape::line(pts, Stroke::new(2.0_f32, *col)));
        let y = rect.bottom() - 8.0;
        p.line_segment([Pos2::new(lx, y), Pos2::new(lx + 16.0, y)], Stroke::new(2.0_f32, *col));
        let g = p.text(Pos2::new(lx + 20.0, y), Align2::LEFT_CENTER, *name, FontId::proportional(11.0), canvas::INK);
        lx = g.right() + 16.0;
    }
}

/// Psychrometric chart, 0–40 °C by 0–28 g/kg, with the given states and process line.
fn psychro_chart(ui: &mut egui::Ui, pts: &[(&str, Air)], path: &[Air]) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width().clamp(360.0, 620.0), 280.0), Sense::hover());
    let p = ui.painter_at(rect);
    let plot = Rect::from_min_max(rect.min + Vec2::new(10.0, 8.0), rect.max - Vec2::new(52.0, 30.0));
    let px = |a: Air| Pos2::new(plot.left() + plot.width() * (a.t / 40.0).clamp(0.0, 1.0) as f32, plot.bottom() - plot.height() * (a.w / 28.0).clamp(0.0, 1.0) as f32);
    p.rect_filled(plot, 0.0, Color32::WHITE);
    for t in (0..=40).step_by(5) {
        let x = plot.left() + plot.width() * t as f32 / 40.0;
        p.line_segment([Pos2::new(x, plot.top()), Pos2::new(x, plot.bottom())], Stroke::new(1.0_f32, canvas::GRID));
        if t % 10 == 0 {
            p.text(Pos2::new(x, plot.bottom() + 3.0), Align2::CENTER_TOP, format!("{t}"), FontId::proportional(10.5), Color32::DARK_GRAY);
        }
    }
    for g in (0..=28).step_by(7) {
        let y = plot.bottom() - plot.height() * g as f32 / 28.0;
        p.line_segment([Pos2::new(plot.left(), y), Pos2::new(plot.right(), y)], Stroke::new(1.0_f32, canvas::GRID));
        p.text(Pos2::new(plot.right() + 4.0, y), Align2::LEFT_CENTER, format!("{g} g/kg"), FontId::proportional(10.5), Color32::DARK_GRAY);
    }
    p.text(Pos2::new(plot.center().x, rect.bottom() - 2.0), Align2::CENTER_BOTTOM, "dry-bulb °C", FontId::proportional(10.5), Color32::DARK_GRAY);
    for (rh, col, w) in [(1.0, canvas::INK, 1.6_f32), (0.8, Color32::GRAY, 0.8), (0.6, Color32::GRAY, 0.8), (0.4, Color32::GRAY, 0.8), (0.2, Color32::GRAY, 0.8)] {
        let curve: Vec<Pos2> = (0..=80).map(|i| i as f64 / 2.0).map(|t| Air { t, w: psychro::w_from_rh(t, rh, psychro::P_ATM) * 1000.0 }).filter(|a| a.w <= 28.0).map(px).collect();
        if rh < 1.0 {
            if let Some(last) = curve.last() {
                p.text(*last + Vec2::new(-2.0, 2.0), Align2::RIGHT_TOP, format!("{:.0} %", rh * 100.0), FontId::proportional(9.5), Color32::GRAY);
            }
        }
        p.add(egui::Shape::line(curve, Stroke::new(w, col)));
    }
    p.add(egui::Shape::line(path.iter().map(|a| px(*a)).collect(), Stroke::new(2.0_f32, canvas::RED)));
    for (name, a) in pts {
        let c = px(*a);
        p.circle_filled(c, 4.0, canvas::RED);
        p.circle_stroke(c, 4.0, Stroke::new(1.0_f32, Color32::WHITE));
        p.text(c + Vec2::new(6.0, -6.0), Align2::LEFT_BOTTOM, *name, FontId::proportional(11.0), canvas::INK);
    }
}

impl App {
    // ------------------------------------------------------------ AHU details
    pub(crate) fn ahu_window(&mut self, ctx: &egui::Context) {
        let Some(id) = self.ahu_win else { return };
        let Some(ai) = self.ahus.iter().position(|a| a.id == id) else {
            self.ahu_win = None;
            return;
        };
        let res = self.results();
        let c = calc::ahu_calc(&self.design, &self.location, &self.ahus[ai], &res);
        let names: HashMap<u32, String> = self.levels.iter().flat_map(|l| l.rooms.iter().map(|r| (r.id, r.name.clone()))).collect();
        let mut open = true;
        let a = &mut self.ahus[ai];
        egui::Window::new(format!("{} — system and coil", a.name)).id(egui::Id::new("ahuwin")).open(&mut open).default_width(660.0).default_height(680.0).show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                let s = &mut a.settings;
                egui::Grid::new("ahuset").num_columns(2).spacing([14.0, 6.0]).show(ui, |ui| {
                    ui.label("System").on_hover_text("Constant volume: one air quantity, the sum of the room peaks. VAV: the AHU is sized on the coincident peak. Heat pump / VRF: one indoor unit per room. Direct evaporative: 100 % outdoor air, no coil.");
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_salt("sys").selected_text(report::system_name(s.system)).width(170.0).show_ui(ui, |ui| {
                            for t in [SystemType::ConstantVolume, SystemType::Vav { min_fraction: 0.3 }, SystemType::HeatPump, SystemType::EvaporativeDirect { effectiveness: 0.8 }] {
                                if ui.selectable_label(std::mem::discriminant(&s.system) == std::mem::discriminant(&t), report::system_name(t)).clicked() {
                                    s.system = t;
                                }
                            }
                        });
                        match &mut s.system {
                            SystemType::Vav { min_fraction } => {
                                let mut pc = *min_fraction * 100.0;
                                if ui.add(egui::DragValue::new(&mut pc).range(0.0..=100.0).prefix("minimum air ").suffix(" %")).on_hover_text("Lowest air flow of each VAV box, as a share of its design flow").changed() {
                                    *min_fraction = pc / 100.0;
                                }
                            }
                            SystemType::EvaporativeDirect { effectiveness } => {
                                let mut pc = *effectiveness * 100.0;
                                if ui.add(egui::DragValue::new(&mut pc).range(0.0..=100.0).prefix("effectiveness ").suffix(" %")).changed() {
                                    *effectiveness = pc / 100.0;
                                }
                            }
                            _ => {}
                        }
                    });
                    ui.end_row();
                    let has_coil = matches!(s.system, SystemType::ConstantVolume | SystemType::Vav { .. });
                    if has_coil {
                        ui.label("Cooling coil").on_hover_text("Leaving temperature: air leaves the coil at this temperature. Bypass factor: the apparatus dew point is found from the room loads. Fixed air: a nominated supply air quantity.");
                        ui.horizontal(|ui| {
                            let cur = match s.coil {
                                CoilSpec::LeavingTemp(_) => "Leaving temperature",
                                CoilSpec::BypassFactor(_) => "Bypass factor",
                                CoilSpec::FixedAir(_) => "Fixed air quantity",
                            };
                            egui::ComboBox::from_id_salt("coil").selected_text(cur).width(170.0).show_ui(ui, |ui| {
                                if ui.selectable_label(matches!(s.coil, CoilSpec::LeavingTemp(_)), "Leaving temperature").clicked() {
                                    s.coil = CoilSpec::LeavingTemp(13.0);
                                }
                                if ui.selectable_label(matches!(s.coil, CoilSpec::BypassFactor(_)), "Bypass factor").clicked() {
                                    s.coil = CoilSpec::BypassFactor(0.1);
                                }
                                if ui.selectable_label(matches!(s.coil, CoilSpec::FixedAir(_)), "Fixed air quantity").clicked() {
                                    s.coil = CoilSpec::FixedAir((c.sizing.supply_l_s / 10.0).round() * 10.0);
                                }
                            });
                            match &mut s.coil {
                                CoilSpec::LeavingTemp(t) => {
                                    ui.add(egui::DragValue::new(t).speed(0.1).range(4.0..=22.0).suffix(" °C"));
                                }
                                CoilSpec::BypassFactor(b) => {
                                    ui.add(egui::DragValue::new(b).speed(0.01).range(0.0..=0.9));
                                }
                                CoilSpec::FixedAir(v) => {
                                    ui.add(egui::DragValue::new(v).speed(5.0).range(1.0..=1e6).suffix(" L/s"));
                                }
                            }
                        });
                        ui.end_row();
                        ui.label("Reheat");
                        ui.checkbox(&mut s.reheat, "zone reheat fitted");
                        ui.end_row();
                    }
                    if !matches!(s.system, SystemType::EvaporativeDirect { .. }) {
                        ui.label("Outdoor air").on_hover_text("From rooms: the sum of each room's outdoor air (ventilation and infiltration). Or a fixed quantity, or a share of supply air.");
                        ui.horizontal(|ui| {
                            let cur = match s.oa {
                                AhuOa::FromRooms => "From the rooms",
                                AhuOa::Fixed(_) => "Fixed L/s",
                                AhuOa::PercentSupply(_) => "% of supply air",
                                AhuOa::MultipleSpaces => "Rooms, multiple-spaces",
                            };
                            egui::ComboBox::from_id_salt("ahuoa").selected_text(cur).width(170.0).show_ui(ui, |ui| {
                                if ui.selectable_label(s.oa == AhuOa::FromRooms, "From the rooms").clicked() {
                                    s.oa = AhuOa::FromRooms;
                                }
                                if ui.selectable_label(matches!(s.oa, AhuOa::Fixed(_)), "Fixed L/s").clicked() {
                                    s.oa = AhuOa::Fixed(c.block.oa_l_s.round());
                                }
                                if ui.selectable_label(matches!(s.oa, AhuOa::PercentSupply(_)), "% of supply air").clicked() {
                                    s.oa = AhuOa::PercentSupply(15.0);
                                }
                                if ui.selectable_label(s.oa == AhuOa::MultipleSpaces, "Rooms, multiple-spaces").on_hover_text("Raises the outdoor air so the room with the highest outdoor-air share still gets its amount: Y = X / (1 + X − Z). Check against AS 1668.2 before using for compliance.").clicked() {
                                    s.oa = AhuOa::MultipleSpaces;
                                }
                            });
                            match &mut s.oa {
                                AhuOa::Fixed(v) => {
                                    ui.add(egui::DragValue::new(v).speed(5.0).range(0.0..=1e6).suffix(" L/s"));
                                }
                                AhuOa::PercentSupply(v) => {
                                    ui.add(egui::DragValue::new(v).speed(0.5).range(0.0..=100.0).suffix(" %"));
                                }
                                AhuOa::FromRooms => {
                                    ui.label(format!("{:.0} L/s", c.block.oa_l_s));
                                }
                                AhuOa::MultipleSpaces => {
                                    ui.label(format!("{:.0} L/s (rooms add up to {:.0})", c.sizing.coil.oa_l_s, c.block.oa_l_s));
                                }
                            }
                        });
                        ui.end_row();
                        ui.label("Outdoor air treatment").on_hover_text("A heat exchanger or an indirect evaporative cooler on the outdoor air before the coil.");
                        ui.horizontal(|ui| {
                            let cur = match s.precondition {
                                Precondition::None => "None",
                                Precondition::HeatExchanger(_) => "Air-to-air heat exchanger",
                                Precondition::IndirectEvaporative(_) => "Indirect evaporative cooler",
                            };
                            egui::ComboBox::from_id_salt("pre").selected_text(cur).width(170.0).show_ui(ui, |ui| {
                                if ui.selectable_label(s.precondition == Precondition::None, "None").clicked() {
                                    s.precondition = Precondition::None;
                                }
                                if ui.selectable_label(matches!(s.precondition, Precondition::HeatExchanger(_)), "Air-to-air heat exchanger").clicked() {
                                    s.precondition = Precondition::HeatExchanger(0.6);
                                }
                                if ui.selectable_label(matches!(s.precondition, Precondition::IndirectEvaporative(_)), "Indirect evaporative cooler").clicked() {
                                    s.precondition = Precondition::IndirectEvaporative(0.7);
                                }
                            });
                            if let Precondition::HeatExchanger(e) | Precondition::IndirectEvaporative(e) = &mut s.precondition {
                                let mut pc = *e * 100.0;
                                if ui.add(egui::DragValue::new(&mut pc).range(0.0..=100.0).prefix("effectiveness ").suffix(" %")).changed() {
                                    *e = pc / 100.0;
                                }
                            }
                        });
                        ui.end_row();
                    }
                    ui.label("Circuit").on_hover_text("Name of the chilled / heating water circuit this AHU is on. AHUs with the same name are added up under Systems.");
                    ui.add(egui::TextEdit::singleline(&mut a.circuit).desired_width(170.0).hint_text("e.g. CHW-1"));
                    ui.end_row();
                });

                ui.separator();
                let (sz, k) = (&c.sizing, &c.sizing.coil);
                ui.heading("Sizing");
                if !k.ok {
                    ui.colored_label(canvas::RED, "This specification cannot meet the room loads at the design point.");
                }
                let kw = |w: f64| format!("{:.2} kW", w / 1000.0);
                egui::Grid::new("ahures").num_columns(4).spacing([18.0, 5.0]).striped(true).show(ui, |ui| {
                    ui.label("Peak");
                    ui.label(c.peak.map(|p| calc::when(p.0, p.1)).unwrap_or_else(|| "steady state".into()));
                    ui.label("Cooling to select");
                    ui.strong(kw(sz.cooling));
                    ui.end_row();
                    ui.label("Room sensible");
                    ui.label(kw(c.block.rsh));
                    ui.label("Room latent");
                    ui.label(kw(c.block.rlh));
                    ui.end_row();
                    ui.label("Coil sensible");
                    ui.label(kw(k.sensible));
                    ui.label("Coil latent");
                    ui.label(kw(k.latent));
                    ui.end_row();
                    ui.label("Supply air");
                    ui.strong(format!("{:.0} L/s", sz.supply_l_s));
                    ui.label("Supply temperature");
                    ui.label(format!("{:.1} °C", k.supply.t));
                    ui.end_row();
                    ui.label("Outdoor air");
                    ui.label(format!("{:.0} L/s", k.oa_l_s));
                    ui.label("Mixed air");
                    ui.label(format!("{:.1} °C, {:.1} g/kg", k.mixed.t, k.mixed.w));
                    ui.end_row();
                    ui.label("Heating (rooms)");
                    ui.label(kw(sz.heating));
                    ui.label("Reheat");
                    ui.label(if a.settings.reheat { kw(sz.reheat) } else { "none".into() });
                    ui.end_row();
                    if let Some(t) = k.adp {
                        ui.label("Apparatus dew point");
                        ui.label(format!("{t:.1} °C"));
                        ui.end_row();
                    }
                });
                ui.label(egui::RichText::new(&sz.note).small().color(Color32::GRAY));
                ui.label(egui::RichText::new(if a.settings.oa == AhuOa::MultipleSpaces { "Outdoor air uses the multiple-spaces equation Y = X / (1 + X − Z). [CHECK] against AS 1668.2 before using it for compliance. Fan heat is not added." } else { "Outdoor air is the sum of the rooms unless another option is chosen. Fan heat is not added." }).small().color(Color32::GRAY));
                if sz.supply_l_s > 0.0 {
                    egui::CollapsingHeader::new("Air quantity per room").show(ui, |ui| {
                        egui::Grid::new("roomair").num_columns(3).striped(true).show(ui, |ui| {
                            ui.strong("Room");
                            ui.strong("Supply L/s");
                            ui.strong("Minimum L/s");
                            ui.end_row();
                            for (id, v, vmin) in &sz.room_air {
                                ui.label(names.get(id).cloned().unwrap_or_default());
                                ui.label(format!("{v:.0}"));
                                ui.label(format!("{vmin:.0}"));
                                ui.end_row();
                            }
                        });
                    });
                }
                ui.separator();
                ui.heading("Psychrometric chart");
                let (pts, path) = report::psychro_states(&c);
                psychro_chart(ui, &pts, &path);
            });
        });
        if !open {
            self.ahu_win = None;
        }
    }

    // ------------------------------------------------------------ report
    pub(crate) fn report_window(&mut self, ctx: &egui::Context) {
        if !self.show_report {
            return;
        }
        let mut open = true;
        let (mut pdf, mut xlsx) = (false, false);
        egui::Window::new("Report").open(&mut open).default_width(460.0).resizable(false).show(ctx, |ui| {
            egui::Grid::new("info").num_columns(2).spacing([14.0, 6.0]).show(ui, |ui| {
                ui.label("Project");
                ui.add(egui::TextEdit::singleline(&mut self.info.name).desired_width(300.0));
                ui.end_row();
                ui.label("Job number");
                ui.add(egui::TextEdit::singleline(&mut self.info.number).desired_width(300.0));
                ui.end_row();
                ui.label("Engineer");
                ui.add(egui::TextEdit::singleline(&mut self.info.engineer).desired_width(300.0));
                ui.end_row();
                ui.label("Notes");
                ui.add(egui::TextEdit::multiline(&mut self.info.notes).desired_width(300.0).desired_rows(3));
                ui.end_row();
            });
            ui.separator();
            ui.label("Sections to include (saved with the project):");
            let o = &mut self.report;
            ui.checkbox(&mut o.design, "Design data");
            ui.checkbox(&mut o.summary, "Load summary by AHU, zone and room");
            ui.checkbox(&mut o.systems, "Systems: coils, air quantities and psychrometric charts");
            ui.checkbox(&mut o.rooms, "Room load sheets");
            ui.checkbox(&mut o.profile, "Building load profile graphs");
            ui.separator();
            ui.horizontal(|ui| {
                pdf = canvas::red_button(ui, "Save PDF report…").clicked();
                xlsx = ui.button("Export to Excel…").clicked();
            });
        });
        self.show_report = open;
        let stem = if self.info.name.is_empty() { "SketchLoads".to_string() } else { self.info.name.clone() };
        if pdf {
            if let Some(p) = rfd::FileDialog::new().add_filter("PDF", &["pdf"]).set_file_name(format!("{stem} load report.pdf")).save_file() {
                let msg = std::fs::write(&p, report::pdf(self)).map(|_| "Report saved.".to_string()).unwrap_or_else(|e| format!("Could not save: {e}"));
                self.toast(ctx, msg);
            }
        }
        if xlsx {
            if let Some(p) = rfd::FileDialog::new().add_filter("Excel", &["xlsx"]).set_file_name(format!("{stem} loads.xlsx")).save_file() {
                let msg = report::xlsx(self).and_then(|b| std::fs::write(&p, b).map_err(|e| e.to_string())).map(|_| "Excel file saved.".to_string()).unwrap_or_else(|e| format!("Could not save: {e}"));
                self.toast(ctx, msg);
            }
        }
    }

    // ------------------------------------------------------------ load profile graphs
    pub(crate) fn profile_window(&mut self, ctx: &egui::Context) {
        if !self.show_profile {
            return;
        }
        let res = self.results();
        let sel_room = self.sel.and_then(|i| self.level().rooms.get(i)).map(|r| (r.id, r.name.clone()));
        let mut open = true;
        egui::Window::new("Load profile").open(&mut open).default_width(640.0).show(ctx, |ui| {
            if self.design.method != loads::Method::Hourly {
                ui.label("Load profiles need the hourly method. Choose it under Data > Climate and method.");
                return;
            }
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.profile_room, false, "Whole building");
                if let Some((_, name)) = &sel_room {
                    ui.selectable_value(&mut self.profile_room, true, format!("Selected room: {name}"));
                } else {
                    self.profile_room = false;
                }
            });
            let profile = match (&sel_room, self.profile_room) {
                (Some((id, _)), true) => res.profiles.get(id).cloned(),
                _ => calc::building_profile(&res),
            };
            let Some(p) = profile else {
                ui.label("No rooms to show yet.");
                return;
            };
            let (peak, pm, ph) = p.peak();
            let m = self.profile_month.unwrap_or(pm).min(11);
            ui.horizontal(|ui| {
                ui.label("Month");
                egui::ComboBox::from_id_salt("pmonth").selected_text(if self.profile_month.is_none() { format!("{} (peak month)", climate::MONTHS[pm]) } else { climate::MONTHS[m].to_string() }).show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.profile_month, None, format!("{} (peak month)", climate::MONTHS[pm]));
                    for i in 0..12 {
                        ui.selectable_value(&mut self.profile_month, Some(i), climate::MONTHS[i]);
                    }
                });
                ui.label(egui::RichText::new(format!("Peak {:.2} kW at {}", peak / 1000.0, calc::when(pm, ph))).strong().color(canvas::INK));
            });
            let hours: Vec<String> = (0..24).map(|h| if h % 3 == 0 { format!("{h:02}") } else { String::new() }).collect();
            let day = |g: &dyn Fn(usize) -> f64| (0..24).map(|h| g(m * 24 + h) / 1000.0).collect::<Vec<f64>>();
            ui.label(format!("Cooling load by hour, design day in {}", climate::MONTHS[m]));
            line_chart(ui, 230.0, &hours, &[("Total", day(&|i| p.total(i)), canvas::RED), ("Sensible", day(&|i| p.sens[i]), canvas::WATER), ("Latent", day(&|i| p.lat[i]), Color32::from_rgb(0x2E, 0x8B, 0x57))], "kW");
            ui.label("Peak cooling load by month");
            let monthly: Vec<f64> = (0..12).map(|mm| (0..24).map(|h| p.total(mm * 24 + h)).fold(0.0, f64::max) / 1000.0).collect();
            line_chart(ui, 170.0, &climate::MONTHS.iter().map(|s| s.to_string()).collect::<Vec<_>>(), &[("Peak", monthly, canvas::RED)], "kW");
        });
        self.show_profile = open;
    }

    // ------------------------------------------------------------ rooms table (edit many rooms at once)
    pub(crate) fn table_window(&mut self, ctx: &egui::Context) {
        if !self.show_table {
            return;
        }
        let types: Vec<String> = self.design.types.iter().map(|t| t.name.clone()).collect();
        let zones = systems::zone_options(&self.ahus);
        let mut assign: Vec<(u32, Option<(u32, u32)>)> = vec![];
        let mut fill: Option<usize> = None;
        let mut open = true;
        let cur_zones: HashMap<u32, Option<(u32, u32)>> = self.level().rooms.iter().map(|r| (r.id, systems::zone_of(&self.ahus, r.id))).collect();
        let all_levels = &mut self.table_all_levels;
        let rooms = &mut self.levels[self.cur].rooms;
        egui::Window::new("Rooms table").open(&mut open).default_width(760.0).default_height(420.0).show(ctx, |ui| {
            ui.label(egui::RichText::new("Edit rooms side by side. \"Fill\" copies the first row's value in that column to every room below it.").small().color(Color32::GRAY));
            ui.checkbox(all_levels, "Fill on every level, not only this one").on_hover_text("A global change: the first row's value goes to every room in the project.");
            egui::ScrollArea::both().show(ui, |ui| {
                egui::Grid::new("rtable").striped(true).num_columns(8).spacing([10.0, 5.0]).show(ui, |ui| {
                    for (i, h) in ["Room", "Space type", "Height m", "Zone", "Own window %", "Roof exposed", "Floor exposed", "Conditioned"].iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.strong(*h);
                            if i > 0 && ui.small_button("Fill").on_hover_text("Copy the first row's value to all rows").clicked() {
                                fill = Some(i);
                            }
                        });
                    }
                    ui.end_row();
                    for r in rooms.iter_mut() {
                        ui.push_id(r.id, |ui| {
                            ui.add(egui::TextEdit::singleline(&mut r.name).desired_width(130.0));
                            egui::ComboBox::from_id_salt("t").selected_text(r.space_type.clone()).width(90.0).show_ui(ui, |ui| {
                                for t in &types {
                                    ui.selectable_value(&mut r.space_type, t.clone(), t);
                                }
                            });
                            ui.add(egui::DragValue::new(&mut r.height).speed(0.05).range(1.0..=30.0));
                            let cz = cur_zones.get(&r.id).copied().flatten();
                            let zname = cz.and_then(|c| zones.iter().find(|o| (o.0, o.1) == c)).map(|o| o.2.clone()).unwrap_or_else(|| "Not on a system".into());
                            egui::ComboBox::from_id_salt("z").selected_text(zname).width(140.0).show_ui(ui, |ui| {
                                if ui.selectable_label(cz.is_none(), "Not on a system").clicked() {
                                    assign.push((r.id, None));
                                }
                                for (aid, zid, n) in &zones {
                                    if ui.selectable_label(cz == Some((*aid, *zid)), n).clicked() {
                                        assign.push((r.id, Some((*aid, *zid))));
                                    }
                                }
                            });
                            ui.horizontal(|ui| {
                                let mut own = r.window_ratio.is_some();
                                if ui.checkbox(&mut own, "").changed() {
                                    r.window_ratio = if own { Some(0.3) } else { None };
                                }
                                if let Some(w) = r.window_ratio.as_mut() {
                                    let mut pc = *w * 100.0;
                                    if ui.add(egui::DragValue::new(&mut pc).range(0.0..=100.0)).changed() {
                                        *w = pc / 100.0;
                                    }
                                }
                            });
                            ui.checkbox(&mut r.roof_exposed, "");
                            ui.checkbox(&mut r.floor_exposed, "");
                            let mut cond = !r.unconditioned;
                            if ui.checkbox(&mut cond, "").changed() {
                                r.unconditioned = !cond;
                            }
                        });
                        ui.end_row();
                    }
                });
            });
        });
        self.show_table = open;
        for (id, z) in assign {
            systems::assign(&mut self.ahus, id, z);
        }
        if let Some(col) = fill {
            let Some(first) = self.levels[self.cur].rooms.first().cloned() else { return };
            let zone = systems::zone_of(&self.ahus, first.id);
            let (cur, all) = (self.cur, self.table_all_levels);
            let mut ids = vec![];
            for (li, l) in self.levels.iter_mut().enumerate() {
                if li != cur && !all {
                    continue;
                }
                for r in l.rooms.iter_mut().filter(|r| r.id != first.id) {
                    match col {
                        1 => r.space_type = first.space_type.clone(),
                        2 => r.height = first.height,
                        3 => ids.push(r.id),
                        4 => r.window_ratio = first.window_ratio,
                        5 => r.roof_exposed = first.roof_exposed,
                        6 => r.floor_exposed = first.floor_exposed,
                        _ => r.unconditioned = first.unconditioned,
                    }
                }
            }
            for id in ids {
                systems::assign(&mut self.ahus, id, zone);
            }
        }
    }

    // ------------------------------------------------------------ 3D view
    pub(crate) fn view3d_window(&mut self, ctx: &egui::Context) {
        if !self.show_3d {
            return;
        }
        let res = self.results();
        let mut open = true;
        egui::Window::new("3D view").open(&mut open).default_size([640.0, 460.0]).show(ctx, |ui| {
            ui.label(egui::RichText::new("Drag to turn. External walls are red, windows blue, neighbouring buildings grey.").small().color(Color32::GRAY));
            let (rect, resp) = ui.allocate_exact_size(ui.available_size().max(Vec2::new(300.0, 260.0)), Sense::drag());
            if resp.dragged() {
                self.view3d.0 += resp.drag_delta().x * 0.01;
                self.view3d.1 = (self.view3d.1 - resp.drag_delta().y * 0.01).clamp(0.15, 1.45);
            }
            let p = ui.painter_at(rect);
            p.rect_filled(rect, 0.0, canvas::CANVAS_FILL);
            let lvl = self.level();
            // faces: (corner points in 3D, fill, outline)
            let mut faces: Vec<(Vec<[f64; 3]>, Color32, Color32)> = vec![];
            let quad = |a: (f64, f64), b: (f64, f64), z0: f64, z1: f64| vec![[a.0, a.1, z0], [b.0, b.1, z0], [b.0, b.1, z1], [a.0, a.1, z1]];
            for r in &lvl.rooms {
                let col = if r.unconditioned { Color32::from_rgb(0xD0, 0xD0, 0xD0) } else { systems::ahu_index_of(&self.ahus, r.id).map(ahu_colour).unwrap_or(canvas::WATER).gamma_multiply(0.35) };
                faces.push((r.pts.iter().map(|q| [q.0, q.1, 0.0]).collect(), col, canvas::INK));
                for w in res.walls.get(&r.id).into_iter().flatten() {
                    let (fill, line) = match w.kind {
                        walls::WallKind::External => (Color32::from_rgba_unmultiplied(0xC6, 0x28, 0x28, 70), canvas::RED),
                        walls::WallKind::Partition => (Color32::from_rgba_unmultiplied(0xE6, 0x7E, 0x22, 60), PARTITION),
                        walls::WallKind::Internal => (Color32::from_rgba_unmultiplied(0x12, 0x2B, 0x4A, 22), canvas::INK.gamma_multiply(0.4)),
                    };
                    faces.push((quad(w.a, w.b, 0.0, r.height), fill, line));
                }
                let n = r.pts.len();
                for x in &r.windows {
                    let (a, b) = (r.pts[x.edge % n], r.pts[(x.edge + 1) % n]);
                    let len = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt().max(1e-9);
                    let u = ((b.0 - a.0) / len, (b.1 - a.1) / len);
                    let at = |t: f64| (a.0 + u.0 * t, a.1 + u.1 * t);
                    faces.push((quad(at(x.pos - x.width / 2.0), at(x.pos + x.width / 2.0), x.sill, x.sill + x.height), WINDOW_BLUE.gamma_multiply(0.8), WINDOW_BLUE));
                }
            }
            for b in &lvl.buildings {
                let n = b.pts.len();
                for i in 0..n {
                    faces.push((quad(b.pts[i], b.pts[(i + 1) % n], 0.0, b.height), Color32::from_rgba_unmultiplied(0x45, 0x5A, 0x64, 90), Color32::from_rgb(0x45, 0x5A, 0x64)));
                }
                faces.push((b.pts.iter().map(|q| [q.0, q.1, b.height]).collect(), Color32::from_rgba_unmultiplied(0x45, 0x5A, 0x64, 120), Color32::from_rgb(0x45, 0x5A, 0x64)));
            }
            if faces.is_empty() {
                p.text(rect.center(), Align2::CENTER_CENTER, "Trace some rooms first.", FontId::proportional(13.0), Color32::GRAY);
                return;
            }
            // centre and size of the model
            let all: Vec<[f64; 3]> = faces.iter().flat_map(|f| f.0.iter().copied()).collect();
            let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
            for q in &all {
                for k in 0..3 {
                    lo[k] = lo[k].min(q[k]);
                    hi[k] = hi[k].max(q[k]);
                }
            }
            let c = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0];
            let size = ((hi[0] - lo[0]).powi(2) + (hi[1] - lo[1]).powi(2) + (hi[2] - lo[2]).powi(2)).sqrt().max(1.0);
            let scale = (rect.width().min(rect.height()) as f64 * 0.85) / size;
            let (yaw, pitch) = (self.view3d.0 as f64, self.view3d.1 as f64);
            // turn about the vertical axis, then tip towards the viewer; returns screen point and depth
            let proj = |q: &[f64; 3]| {
                let (x, y, z) = (q[0] - c[0], q[1] - c[1], q[2] - c[2]);
                let (xr, yr) = (x * yaw.cos() - y * yaw.sin(), x * yaw.sin() + y * yaw.cos());
                let (ys, depth) = (yr * pitch.sin() + z * pitch.cos(), yr * pitch.cos() - z * pitch.sin());
                (Pos2::new(rect.center().x + (xr * scale) as f32, rect.center().y - (ys * scale) as f32), depth)
            };
            let mut drawn: Vec<(f64, Vec<Pos2>, Color32, Color32)> = faces
                .iter()
                .map(|(pts, fill, line)| {
                    let pr: Vec<(Pos2, f64)> = pts.iter().map(proj).collect();
                    (pr.iter().map(|x| x.1).sum::<f64>() / pr.len() as f64, pr.iter().map(|x| x.0).collect(), *fill, *line)
                })
                .collect();
            drawn.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
            for (_, pts, fill, line) in drawn {
                fill_polygon(&p, &pts, fill);
                p.add(egui::Shape::closed_line(pts, Stroke::new(1.0_f32, line)));
            }
        });
        self.show_3d = open;
    }
}

impl App {
    // ------------------------------------------------------------ the project's own constructions
    pub(crate) fn layers_window(&mut self, ctx: &egui::Context) {
        use crate::constructions::{Construction, Element, Layer, MATERIALS};
        if !self.show_layers {
            return;
        }
        let mut open = true;
        let d = &mut self.design;
        egui::Window::new("My constructions").open(&mut open).default_width(560.0).default_height(480.0).show(ctx, |ui| {
            ui.label(egui::RichText::new("Build a wall or roof from layers, outside to inside. Its U-value and weight are calculated. Choose it under Data > Climate and method. Material values are generic: check them against the product data.").small().color(Color32::GRAY));
            ui.horizontal(|ui| {
                for (label, element) in [("+ Wall", Element::Wall), ("+ Roof", Element::Roof)] {
                    if ui.button(label).clicked() {
                        let n = d.custom_constructions.len() + 1;
                        d.custom_constructions.push(Construction { name: format!("My construction {n}"), element, layers: vec![Layer::Solid { material: MATERIALS[0].0.into(), thickness: 0.11, k: MATERIALS[0].1, density: MATERIALS[0].2 }] });
                    }
                }
            });
            let mut remove = None;
            egui::ScrollArea::vertical().show(ui, |ui| {
                for (ci, c) in d.custom_constructions.iter_mut().enumerate() {
                    ui.push_id(("con", ci), |ui| {
                        ui.separator();
                        let old = c.name.clone();
                        ui.horizontal(|ui| {
                            ui.label(if c.element == Element::Wall { "Wall" } else { "Roof" });
                            ui.add(egui::TextEdit::singleline(&mut c.name).desired_width(240.0));
                            ui.strong(format!("U {:.2} W/m²K · {:.0} kg/m² · {:?}", c.u_value(), c.surface_density(), c.weight()));
                            if ui.small_button("Remove").clicked() {
                                remove = Some(ci);
                            }
                        });
                        // keep the project pointing at this construction when it is renamed
                        if c.name != old {
                            for f in [&mut d.wall_construction, &mut d.roof_construction] {
                                if *f == old {
                                    *f = c.name.clone();
                                }
                            }
                        }
                        let mut drop_layer = None;
                        for (li, l) in c.layers.iter_mut().enumerate() {
                            ui.push_id(li, |ui| {
                                ui.horizontal(|ui| {
                                    ui.add_space(18.0);
                                    match l {
                                        Layer::Solid { material, thickness, k, density } => {
                                            egui::ComboBox::from_id_salt("mat").selected_text(material.clone()).width(150.0).show_ui(ui, |ui| {
                                                for (name, mk, md) in MATERIALS {
                                                    if ui.selectable_label(*material == name, name).clicked() {
                                                        *material = name.to_string();
                                                        *k = mk;
                                                        *density = md;
                                                    }
                                                }
                                            });
                                            let mut mm = *thickness * 1000.0;
                                            if ui.add(egui::DragValue::new(&mut mm).speed(1.0).range(0.1..=2000.0).suffix(" mm")).changed() {
                                                *thickness = mm / 1000.0;
                                            }
                                            ui.add(egui::DragValue::new(k).speed(0.005).range(0.005..=400.0).prefix("k ")).on_hover_text("Conductivity, W/m·K");
                                            ui.add(egui::DragValue::new(density).speed(5.0).range(1.0..=9000.0).suffix(" kg/m³"));
                                        }
                                        Layer::Resistance { name, r } => {
                                            ui.add(egui::TextEdit::singleline(name).desired_width(150.0));
                                            ui.add(egui::DragValue::new(r).speed(0.01).range(0.0..=20.0).prefix("R ")).on_hover_text("Resistance, m²K/W");
                                        }
                                    }
                                    if ui.small_button("Remove").clicked() {
                                        drop_layer = Some(li);
                                    }
                                });
                            });
                        }
                        if let Some(li) = drop_layer {
                            c.layers.remove(li);
                        }
                        ui.horizontal(|ui| {
                            ui.add_space(18.0);
                            if ui.small_button("+ Material layer").clicked() {
                                c.layers.push(Layer::Solid { material: MATERIALS[3].0.into(), thickness: 0.013, k: MATERIALS[3].1, density: MATERIALS[3].2 });
                            }
                            if ui.small_button("+ Air space").clicked() {
                                c.layers.push(Layer::Resistance { name: "Air space".into(), r: 0.17 });
                            }
                        });
                    });
                }
            });
            if let Some(ci) = remove {
                let name = d.custom_constructions.remove(ci).name;
                for f in [&mut d.wall_construction, &mut d.roof_construction] {
                    if *f == name {
                        f.clear();
                    }
                }
            }
        });
        self.show_layers = open;
    }
}
