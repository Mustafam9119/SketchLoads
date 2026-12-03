//! More screens: climate and method, neighbouring buildings.

use super::*;
use crate::constructions::{self, Element};
use crate::loads::{Glazing, Method, Weight};

impl App {
    pub(crate) fn buildings_section(&mut self, ui: &mut egui::Ui) {
        if self.level().buildings.is_empty() {
            return;
        }
        ui.separator();
        ui.heading("Neighbouring buildings");
        let mut remove = None;
        for (i, b) in self.level_mut().buildings.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut b.name).desired_width(110.0));
                ui.add(egui::DragValue::new(&mut b.height).speed(0.5).range(0.0..=1000.0).suffix(" m high")).on_hover_text("Height of its top above this level's floor");
                if ui.small_button("Remove").clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            self.level_mut().buildings.remove(i);
        }
        ui.label(egui::RichText::new("Buildings shade the windows placed on walls (hourly method).").small().color(Color32::GRAY));
    }

    pub(crate) fn method_window(&mut self, ctx: &egui::Context) {
        if !self.show_method {
            return;
        }
        let mut open = true;
        let mut toast = None;
        egui::Window::new("Climate and method").open(&mut open).default_width(620.0).default_height(640.0).show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                let d = &mut self.design;
                ui.heading("Method");
                egui::Grid::new("meth").num_columns(4).spacing([14.0, 6.0]).show(ui, |ui| {
                    ui.label("Calculation").on_hover_text("Hourly: a design day in each month with thermal storage, peaks by orientation. Quick estimate: one steady-state peak from Design data.");
                    egui::ComboBox::from_id_salt("method").selected_text(if d.method == Method::Hourly { "Hourly" } else { "Quick estimate" }).show_ui(ui, |ui| {
                        ui.selectable_value(&mut d.method, Method::Hourly, "Hourly");
                        ui.selectable_value(&mut d.method, Method::Quick, "Quick estimate");
                    });
                    ui.label("North angle").on_hover_text("Direction of true north on the plan, in degrees clockwise from up the page. 0 = north is up.");
                    ui.add(egui::DragValue::new(&mut d.north_deg).speed(1.0).range(-360.0..=360.0).suffix("°"));
                    ui.end_row();
                    ui.label("Building weight").on_hover_text("How heavy the walls and floors are. Heavy buildings store heat for longer, which lowers and delays the cooling peak. Taken from the wall construction when one is chosen.");
                    let from_lib = constructions::find(&d.custom_constructions, &d.wall_construction).is_some();
                    let wname = |w: Weight| match w {
                        Weight::Light => "Light",
                        Weight::Medium => "Medium",
                        Weight::Heavy => "Heavy",
                    };
                    if from_lib {
                        ui.label(format!("{} (from the wall construction)", wname(d.weight_eff())));
                    } else {
                        egui::ComboBox::from_id_salt("weight").selected_text(wname(d.weight)).show_ui(ui, |ui| {
                            for w in [Weight::Light, Weight::Medium, Weight::Heavy] {
                                ui.selectable_value(&mut d.weight, w, wname(w));
                            }
                        });
                    }
                    ui.label("Sol-air factor").on_hover_text("Surface absorptance divided by the outside surface coefficient, m²K/W. About 0.026 for light colours and 0.052 for dark. [CHECK]");
                    ui.add(egui::DragValue::new(&mut d.solair_factor).speed(0.001).range(0.0..=0.1));
                    ui.end_row();
                    ui.label("U partition").on_hover_text("U-value of walls between conditioned and unconditioned rooms.");
                    ui.add(egui::DragValue::new(&mut d.u_partition).speed(0.01).range(0.0..=10.0).suffix(" W/m²K"));
                    ui.label("Partition share").on_hover_text("Share of the indoor to outdoor temperature difference across a partition. 0.5 = the unconditioned room sits halfway. [CHECK]");
                    ui.add(egui::DragValue::new(&mut d.partition_dt_fraction).speed(0.01).range(0.0..=1.0));
                    ui.end_row();
                    ui.label("Diversity: people").on_hover_text("Plant diversity factor, 0.25 to 1. Applied to the whole-building peak only.");
                    ui.add(egui::DragValue::new(&mut d.diversity_people).speed(0.01).range(0.25..=1.0));
                    ui.label("Diversity: lighting");
                    ui.add(egui::DragValue::new(&mut d.diversity_lights).speed(0.01).range(0.25..=1.0));
                    ui.end_row();
                    ui.label("Diversity: equipment");
                    ui.add(egui::DragValue::new(&mut d.diversity_equipment).speed(0.01).range(0.25..=1.0));
                    ui.label("Ground reflectance");
                    ui.add(egui::DragValue::new(&mut d.ground_reflectance).speed(0.01).range(0.0..=1.0));
                    ui.end_row();
                });

                ui.separator();
                ui.heading("Constructions");
                ui.label(egui::RichText::new("U-values are calculated from the layers. The starter library uses generic material properties: check them against the project's products.").small().color(Color32::GRAY));
                let mut all = constructions::library();
                all.extend(d.custom_constructions.iter().cloned());
                for (label, element, field, typed) in [("Walls", Element::Wall, &mut d.wall_construction, d.u_wall), ("Roof", Element::Roof, &mut d.roof_construction, d.u_roof)] {
                    ui.horizontal(|ui| {
                        ui.label(label);
                        let shown = if field.is_empty() { format!("Typed U-value ({typed:.2})") } else { field.clone() };
                        egui::ComboBox::from_id_salt(label).selected_text(shown).width(280.0).show_ui(ui, |ui| {
                            ui.selectable_value(field, String::new(), format!("Typed U-value ({typed:.2})"));
                            for c in all.iter().filter(|c| c.element == element) {
                                ui.selectable_value(field, c.name.clone(), format!("{}  (U {:.2})", c.name, c.u_value()));
                            }
                        });
                    });
                    if let Some(c) = all.iter().find(|c| c.name == *field) {
                        ui.label(egui::RichText::new(format!("    U {:.2} W/m²K · {:.0} kg/m² · {}", c.u_value(), c.surface_density(), c.layers.iter().map(|l| l.label()).collect::<Vec<_>>().join(" | "))).small());
                    }
                }

                ui.separator();
                ui.heading("Glazing types");
                let mut remove = None;
                egui::Grid::new("glz").num_columns(4).striped(true).show(ui, |ui| {
                    ui.strong("Name");
                    ui.strong("U W/m²K");
                    ui.strong("SHGC");
                    ui.label("");
                    ui.end_row();
                    for (i, g) in d.glazings.iter_mut().enumerate() {
                        ui.add_sized([170.0, 20.0], egui::TextEdit::singleline(&mut g.name));
                        ui.add(egui::DragValue::new(&mut g.u).speed(0.05).range(0.1..=10.0));
                        ui.add(egui::DragValue::new(&mut g.shgc).speed(0.01).range(0.0..=1.0));
                        if ui.small_button("Remove").clicked() {
                            remove = Some(i);
                        }
                        ui.end_row();
                    }
                });
                if let Some(i) = remove {
                    d.glazings.remove(i);
                }
                if ui.button("+ Glazing type").clicked() {
                    d.glazings.push(Glazing { name: format!("Glazing {}", d.glazings.len() + 1), u: 2.8, shgc: 0.5 });
                }

                ui.separator();
                let loc = &mut self.location;
                ui.heading("Climate");
                if loc.source.contains("[CHECK]") {
                    ui.colored_label(canvas::RED, "These are placeholder values. Enter the design data for the project's location.");
                }
                egui::Grid::new("loc").num_columns(4).spacing([14.0, 6.0]).show(ui, |ui| {
                    ui.label("Location");
                    ui.text_edit_singleline(&mut loc.name);
                    ui.label("Time zone").on_hover_text("Standard time, hours ahead of UTC");
                    ui.add(egui::DragValue::new(&mut loc.tz_hours).speed(0.5).range(-12.0..=14.0).prefix("UTC+"));
                    ui.end_row();
                    ui.label("Latitude").on_hover_text("Degrees; south is negative");
                    ui.add(egui::DragValue::new(&mut loc.latitude).speed(0.1).range(-66.0..=66.0).suffix("°"));
                    ui.label("Longitude").on_hover_text("Degrees; east is positive");
                    ui.add(egui::DragValue::new(&mut loc.longitude).speed(0.1).range(-180.0..=180.0).suffix("°"));
                    ui.end_row();
                    ui.label("Winter design");
                    ui.add(egui::DragValue::new(&mut loc.winter_db).speed(0.1).suffix(" °C"));
                    ui.end_row();
                });
                ui.horizontal(|ui| {
                    ui.label("Source");
                    ui.add(egui::TextEdit::singleline(&mut loc.source).desired_width(460.0));
                });
                if loc.months.len() != 12 {
                    loc.months.resize(12, climate::MonthDesign { db: 32.0, wb: 25.0, range: 8.0 });
                }
                egui::Grid::new("months").num_columns(4).striped(true).show(ui, |ui| {
                    ui.strong("Month");
                    ui.strong("Dry-bulb °C").on_hover_text("Design maximum dry-bulb for the month");
                    ui.strong("Wet-bulb °C").on_hover_text("Coincident wet-bulb");
                    ui.strong("Daily range K");
                    ui.end_row();
                    for (i, m) in loc.months.iter_mut().enumerate() {
                        ui.label(climate::MONTHS[i]);
                        ui.add(egui::DragValue::new(&mut m.db).speed(0.1).range(-50.0..=60.0));
                        ui.add(egui::DragValue::new(&mut m.wb).speed(0.1).range(-50.0..=40.0));
                        ui.add(egui::DragValue::new(&mut m.range).speed(0.1).range(0.0..=30.0));
                        ui.end_row();
                    }
                });
                ui.horizontal(|ui| {
                    if ui.button("Copy January to all months").clicked() {
                        let j = loc.months[0];
                        loc.months = vec![j; 12];
                    }
                    if ui.button("Save location…").on_hover_text("Save this location as a file to reuse on other projects").clicked() {
                        if let Some(p) = rfd::FileDialog::new().add_filter("Location", &["json"]).set_file_name(format!("{}.json", loc.name)).save_file() {
                            let r = serde_json::to_vec_pretty(&*loc).map_err(|e| e.to_string()).and_then(|b| std::fs::write(p, b).map_err(|e| e.to_string()));
                            toast = Some(r.map(|_| "Location saved.".to_string()).unwrap_or_else(|e| format!("Could not save: {e}")));
                        }
                    }
                    if ui.button("Load location…").clicked() {
                        if let Some(p) = rfd::FileDialog::new().add_filter("Location", &["json"]).pick_file() {
                            match std::fs::read(p).map_err(|e| e.to_string()).and_then(|b| serde_json::from_slice::<Location>(&b).map_err(|e| e.to_string())) {
                                Ok(l) => *loc = l,
                                Err(e) => toast = Some(format!("Could not load: {e}")),
                            }
                        }
                    }
                });
                ui.label(egui::RichText::new("The hourly method uses these monthly values and the sun's position for this latitude. The Quick estimate uses the single summer point in Design data.").small().color(Color32::GRAY));
            });
        });
        self.show_method = open;
        if let Some(t) = toast {
            self.toast(ctx, t);
        }
    }
}
