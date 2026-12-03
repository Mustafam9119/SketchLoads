//! SketchLoads load engine, v0: steady-state peak heating and cooling per room.
//!
//! Method (preliminary, for early sizing; no time lag or hourly profile yet):
//! - Heating: conduction U·A·ΔT through external walls, windows, roof and floor, plus
//!   outdoor air (ventilation + infiltration) 1.2 · L/s · ΔT. Internal gains are not credited.
//! - Cooling, sensible: conduction U·A·ΔT, solar through glass (glass area × peak solar × shading
//!   coefficient), people, lighting, equipment, and outdoor air 1.2 · L/s · ΔT.
//! - Cooling, latent: people, plus outdoor air 3.0 · L/s · Δw (g/kg).
//!
//! The hourly Radiant Time Series method (ASHRAE) replaces this in a later version. Every default
//! here is a starting value for the engineer to check against the project's code and brief.

use crate::solar::Shade;
use crate::walls::WallKind;
use serde::{Deserialize, Serialize};

/// Air: ρ·cp ≈ 1.2 kJ/m³·K, so sensible W = 1.2 × L/s × ΔT.
pub const AIR_SENSIBLE: f64 = 1.2;
/// Air: ρ·hfg ≈ 3.0 kJ/m³ per g/kg, so latent W = 3.0 × L/s × Δw.
pub const AIR_LATENT: f64 = 3.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Method {
    /// 24-hour design day in each month, with thermal storage
    #[default]
    Hourly,
    /// one steady-state peak
    Quick,
}
/// How heavy the building fabric is: sets how long heat gains are stored before they become load.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Weight {
    Light,
    #[default]
    Medium,
    Heavy,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Glazing {
    pub name: String,
    pub u: f64,
    /// solar heat gain coefficient (0–1)
    pub shgc: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Design {
    pub location: String,
    pub winter_out_c: f64,
    pub summer_out_c: f64,
    /// outdoor moisture at summer design (g/kg)
    pub summer_out_w: f64,
    pub heat_in_c: f64,
    pub cool_in_c: f64,
    /// indoor moisture at the cooling set point (g/kg)
    pub cool_in_w: f64,
    pub u_wall: f64,
    pub u_window: f64,
    pub u_roof: f64,
    pub u_floor: f64,
    /// windows as a share of external wall area (0–1), unless a room sets its own
    pub window_ratio: f64,
    /// peak solar irradiance on glass used for all orientations (W/m²)
    pub peak_solar: f64,
    pub shading_coeff: f64,
    /// infiltration (air changes per hour)
    pub infiltration_ach: f64,
    /// heating safety / pick-up margin (0.1 = 10 %)
    pub heat_margin: f64,
    pub cool_margin: f64,
    pub types: Vec<SpaceType>,
    pub method: Method,
    /// direction of true north on the plan, degrees clockwise from "up the page"
    pub north_deg: f64,
    /// U-value of walls next to unconditioned rooms
    pub u_partition: f64,
    /// share of the indoor-outdoor temperature difference across a partition (0.5 = the
    /// unconditioned room sits halfway between inside and outside)
    pub partition_dt_fraction: f64,
    pub glazings: Vec<Glazing>,
    pub weight: Weight,
    /// sol-air factor α/ho for walls and roofs (m²K/W): about 0.026 light colours, 0.052 dark
    pub solair_factor: f64,
    pub ground_reflectance: f64,
    /// plant diversity (0.25–1.0) on people, lighting and equipment
    pub diversity_people: f64,
    pub diversity_lights: f64,
    pub diversity_equipment: f64,
    /// construction names from the library; empty = use the U-values typed above
    pub wall_construction: String,
    pub roof_construction: String,
    /// the project's own constructions (added to the starter library)
    pub custom_constructions: Vec<crate::constructions::Construction>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SpaceType {
    pub name: String,
    /// floor area per person (m²); 0 = nobody
    pub m2_per_person: f64,
    pub lighting_w_m2: f64,
    pub equipment_w_m2: f64,
    /// outdoor air per person (L/s)
    pub oa_l_s_person: f64,
    /// outdoor air per floor area (L/s·m²), added to the per-person rate
    pub oa_l_s_m2: f64,
    pub sensible_w_person: f64,
    pub latent_w_person: f64,
    /// occupied hours (clock): people, lighting, equipment and ventilation run from start to end
    #[serde(default = "occ_start")]
    pub occ_start: f64,
    #[serde(default = "occ_end")]
    pub occ_end: f64,
}
fn occ_start() -> f64 {
    8.0
}
fn occ_end() -> f64 {
    18.0
}
impl SpaceType {
    /// 1 during occupied hours, 0 outside them.
    pub fn schedule(&self, hour: usize) -> f64 {
        let h = hour as f64;
        if h >= self.occ_start && h < self.occ_end {
            1.0
        } else {
            0.0
        }
    }
}

fn st(name: &str, m2p: f64, light: f64, equip: f64, oa_p: f64, oa_a: f64) -> SpaceType {
    SpaceType {
        name: name.into(),
        m2_per_person: m2p,
        lighting_w_m2: light,
        equipment_w_m2: equip,
        oa_l_s_person: oa_p,
        oa_l_s_m2: oa_a,
        sensible_w_person: 75.0,
        latent_w_person: 55.0,
        occ_start: 8.0,
        occ_end: 18.0,
    }
}

impl Default for Design {
    /// Brisbane-like starting values. [CHECK] every one against the project's climate data and code.
    fn default() -> Self {
        Design {
            location: "Brisbane (check design data)".into(),
            winter_out_c: 5.0,
            summer_out_c: 32.0,
            summer_out_w: 17.0,
            heat_in_c: 21.0,
            cool_in_c: 24.0,
            cool_in_w: 9.3,
            u_wall: 0.5,
            u_window: 4.5,
            u_roof: 0.3,
            u_floor: 0.0,
            window_ratio: 0.3,
            peak_solar: 300.0,
            shading_coeff: 0.6,
            infiltration_ach: 0.5,
            heat_margin: 0.1,
            cool_margin: 0.1,
            types: vec![
                st("Office", 10.0, 7.0, 10.0, 10.0, 0.0),
                st("Meeting", 2.0, 7.0, 5.0, 10.0, 0.0),
                st("Retail", 5.0, 14.0, 5.0, 10.0, 0.0),
                st("Corridor", 0.0, 5.0, 0.0, 0.0, 0.5),
                st("Toilet", 0.0, 5.0, 0.0, 0.0, 0.0),
                st("Plant", 0.0, 5.0, 0.0, 0.0, 0.0),
                st("Store", 0.0, 5.0, 0.0, 0.0, 0.0),
                st("Other", 10.0, 7.0, 5.0, 10.0, 0.0),
            ],
            method: Method::Hourly,
            north_deg: 0.0,
            u_partition: 1.5,
            partition_dt_fraction: 0.5,
            glazings: vec![
                Glazing { name: "Single clear".into(), u: 5.8, shgc: 0.8 },
                Glazing { name: "Single tinted".into(), u: 5.8, shgc: 0.6 },
                Glazing { name: "Double clear".into(), u: 2.8, shgc: 0.7 },
                Glazing { name: "Double low-e".into(), u: 1.8, shgc: 0.4 },
            ],
            weight: Weight::Medium,
            solair_factor: 0.04,
            ground_reflectance: 0.2,
            diversity_people: 1.0,
            diversity_lights: 1.0,
            diversity_equipment: 1.0,
            wall_construction: String::new(),
            roof_construction: String::new(),
            custom_constructions: vec![],
        }
    }
}

/// What the engine needs to know about one room (geometry is measured from the trace).
#[derive(Clone, Debug, Default)]
pub struct RoomInput {
    pub area: f64,
    pub height: f64,
    /// length of wall facing outside (m)
    pub ext_wall_len: f64,
    pub space_type: String,
    /// room's own window share of its external wall (overrides the project value)
    pub window_ratio: Option<f64>,
    pub roof_exposed: bool,
    pub floor_exposed: bool,
    /// people set by hand (overrides the space type's density)
    pub people: Option<f64>,
}

/// One window as the engine sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct WindowIn {
    pub width: f64,
    pub height: f64,
    pub sill: f64,
    pub u: f64,
    pub shgc: f64,
    pub shade: Shade,
    /// plan position of the window's centre, and the unit direction of its wall (for shadows of buildings)
    pub centre: (f64, f64),
    pub along: (f64, f64),
}
impl WindowIn {
    pub fn area(&self) -> f64 {
        self.width * self.height
    }
}
/// One wall piece as the engine sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct WallIn {
    pub kind: WallKind,
    pub length: f64,
    /// compass bearing of the outward normal
    pub azimuth: f64,
    pub windows: Vec<WindowIn>,
}
/// How a room's outdoor air is set when it is not taken from the space type.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum OaSpec {
    /// air changes per hour of ventilation
    Ach(f64),
    /// fixed L/s
    Fixed(f64),
}
/// A room with its walls, for both calculation methods.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RoomGeom {
    pub area: f64,
    pub height: f64,
    pub walls: Vec<WallIn>,
    pub space_type: String,
    pub window_ratio: Option<f64>,
    pub roof_exposed: bool,
    pub floor_exposed: bool,
    pub people: Option<f64>,
    pub oa: Option<OaSpec>,
}

/// Areas and steady coefficients of a room's envelope, shared by both methods.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Envelope {
    pub wall_area: f64,
    pub window_area: f64,
    /// U·A of external walls, of glass, of roof, of exposed floor (W/K)
    pub ua_wall: f64,
    pub ua_glass: f64,
    pub ua_roof: f64,
    pub ua_floor: f64,
    /// U·A of partitions already multiplied by the partition temperature fraction (W/K)
    pub ua_partition: f64,
    /// Σ glass area × solar factor (m²), for the quick method's single peak solar value
    pub solar_aperture: f64,
    pub people: f64,
    /// ventilation and infiltration, L/s
    pub vent_l_s: f64,
    pub infil_l_s: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Loads {
    /// month (1–12) and clock hour of the cooling peak; month 0 = steady-state estimate
    pub peak_month: u8,
    pub peak_hour: u8,
    /// latent from people, and from outdoor air (W, before margin)
    pub lat_people: f64,
    pub lat_air: f64,
    /// room sensible and latent cooling without outdoor air, incl. margin (W): what the supply air removes
    pub rsh: f64,
    pub rlh: f64,
    /// ventilation part of the outdoor air (L/s); the rest of `oa_l_s` is infiltration
    pub vent_l_s: f64,
    pub wall_area: f64,
    pub window_area: f64,
    pub people: f64,
    /// outdoor air (ventilation + infiltration), L/s
    pub oa_l_s: f64,
    pub heat_conduction: f64,
    pub heat_air: f64,
    /// total heating incl. margin (W)
    pub heating: f64,
    pub cool_conduction: f64,
    pub cool_solar: f64,
    pub cool_people: f64,
    pub cool_lights: f64,
    pub cool_equipment: f64,
    pub cool_air: f64,
    /// total sensible cooling incl. margin (W)
    pub cool_sensible: f64,
    /// total latent cooling incl. margin (W)
    pub cool_latent: f64,
}
impl Loads {
    pub fn cool_total(&self) -> f64 {
        self.cool_sensible + self.cool_latent
    }
    pub fn add(&mut self, o: &Loads) {
        self.wall_area += o.wall_area;
        self.window_area += o.window_area;
        self.people += o.people;
        self.oa_l_s += o.oa_l_s;
        self.heat_conduction += o.heat_conduction;
        self.heat_air += o.heat_air;
        self.heating += o.heating;
        self.cool_conduction += o.cool_conduction;
        self.cool_solar += o.cool_solar;
        self.cool_people += o.cool_people;
        self.cool_lights += o.cool_lights;
        self.cool_equipment += o.cool_equipment;
        self.cool_air += o.cool_air;
        self.cool_sensible += o.cool_sensible;
        self.cool_latent += o.cool_latent;
        self.lat_people += o.lat_people;
        self.lat_air += o.lat_air;
        self.rsh += o.rsh;
        self.rlh += o.rlh;
        self.vent_l_s += o.vent_l_s;
    }
}

impl Design {
    pub fn space_type(&self, name: &str) -> Option<&SpaceType> {
        self.types.iter().find(|t| t.name == name)
    }

    /// Wall and roof U-values in use: from the constructions library when one is chosen.
    pub fn u_wall_eff(&self) -> f64 {
        crate::constructions::find(&self.custom_constructions, &self.wall_construction).map(|c| c.u_value()).unwrap_or(self.u_wall)
    }
    pub fn u_roof_eff(&self) -> f64 {
        crate::constructions::find(&self.custom_constructions, &self.roof_construction).map(|c| c.u_value()).unwrap_or(self.u_roof)
    }
    /// Fabric weight in use: from the wall construction's surface density when one is chosen.
    pub fn weight_eff(&self) -> Weight {
        crate::constructions::find(&self.custom_constructions, &self.wall_construction).map(|c| c.weight()).unwrap_or(self.weight)
    }

    /// Areas, U·A values, people and outdoor air of a room.
    pub fn envelope(&self, r: &RoomGeom) -> Envelope {
        let fallback = st("", 0.0, 0.0, 0.0, 0.0, 0.0);
        let t = self.space_type(&r.space_type).unwrap_or(&fallback);
        let wr = r.window_ratio.unwrap_or(self.window_ratio).clamp(0.0, 1.0);
        let h = r.height.max(0.0);
        let mut e = Envelope::default();
        for w in &r.walls {
            let gross = w.length.max(0.0) * h;
            match w.kind {
                WallKind::Internal => {}
                WallKind::Partition => e.ua_partition += self.u_partition * gross * self.partition_dt_fraction,
                WallKind::External => {
                    if w.windows.is_empty() {
                        // no windows placed on this wall: the room's (or project's) window share applies
                        let win = gross * wr;
                        e.window_area += win;
                        e.ua_glass += self.u_window * win;
                        e.solar_aperture += win * self.shading_coeff;
                        e.wall_area += gross - win;
                    } else {
                        let total: f64 = w.windows.iter().map(|x| x.area()).sum();
                        let k = if total > gross && total > 0.0 { gross / total } else { 1.0 };
                        for x in &w.windows {
                            let a = x.area() * k;
                            e.window_area += a;
                            e.ua_glass += x.u * a;
                            e.solar_aperture += x.shgc * a;
                        }
                        e.wall_area += gross - total * k;
                    }
                }
            }
        }
        e.ua_wall = self.u_wall_eff() * e.wall_area;
        e.ua_roof = if r.roof_exposed { self.u_roof_eff() * r.area } else { 0.0 };
        e.ua_floor = if r.floor_exposed { self.u_floor * r.area } else { 0.0 };
        e.people = r.people.unwrap_or(if t.m2_per_person > 0.0 { r.area / t.m2_per_person } else { 0.0 });
        e.vent_l_s = match r.oa {
            Some(OaSpec::Ach(ach)) => ach * r.area * h / 3.6,
            Some(OaSpec::Fixed(v)) => v,
            None => e.people * t.oa_l_s_person + r.area * t.oa_l_s_m2,
        };
        e.infil_l_s = self.infiltration_ach * r.area * h / 3.6; // ACH × m³ → L/s
        e
    }

    /// Quick estimate for a room described only by its external wall length (no orientation).
    pub fn room_loads(&self, r: &RoomInput) -> Loads {
        self.room_loads_geom(&RoomGeom {
            area: r.area,
            height: r.height,
            walls: vec![WallIn { kind: WallKind::External, length: r.ext_wall_len, azimuth: 0.0, windows: vec![] }],
            space_type: r.space_type.clone(),
            window_ratio: r.window_ratio,
            roof_exposed: r.roof_exposed,
            floor_exposed: r.floor_exposed,
            people: r.people,
            oa: None,
        })
    }

    /// Quick estimate: one steady-state peak (see the module notes).
    pub fn room_loads_geom(&self, r: &RoomGeom) -> Loads {
        let fallback = st("", 0.0, 0.0, 0.0, 0.0, 0.0);
        let t = self.space_type(&r.space_type).unwrap_or(&fallback);
        let e = self.envelope(r);
        let ua = e.ua_wall + e.ua_glass + e.ua_roof + e.ua_floor + e.ua_partition;
        let oa = e.vent_l_s + e.infil_l_s;

        let dt_h = (self.heat_in_c - self.winter_out_c).max(0.0);
        let dt_c = (self.summer_out_c - self.cool_in_c).max(0.0);
        let dw = (self.summer_out_w - self.cool_in_w).max(0.0);

        let heat_conduction = ua * dt_h;
        let heat_air = AIR_SENSIBLE * oa * dt_h;
        let heating = (heat_conduction + heat_air) * (1.0 + self.heat_margin);

        let cool_conduction = ua * dt_c;
        let cool_solar = e.solar_aperture * self.peak_solar;
        let cool_people = e.people * t.sensible_w_person;
        let cool_lights = r.area * t.lighting_w_m2;
        let cool_equipment = r.area * t.equipment_w_m2;
        let cool_air = AIR_SENSIBLE * oa * dt_c;
        let m = 1.0 + self.cool_margin;
        let room_sensible = cool_conduction + cool_solar + cool_people + cool_lights + cool_equipment;
        let lat_people = e.people * t.latent_w_person;
        let lat_air = AIR_LATENT * oa * dw;

        Loads {
            peak_month: 0,
            peak_hour: 0,
            lat_people,
            lat_air,
            rsh: room_sensible * m,
            rlh: lat_people * m,
            vent_l_s: e.vent_l_s,
            wall_area: e.wall_area,
            window_area: e.window_area,
            people: e.people,
            oa_l_s: oa,
            heat_conduction,
            heat_air,
            heating,
            cool_conduction,
            cool_solar,
            cool_people,
            cool_lights,
            cool_equipment,
            cool_air,
            cool_sensible: (room_sensible + cool_air) * m,
            cool_latent: (lat_people + lat_air) * m,
        }
    }
}

// ---------------------------------------------------------------- external walls from the trace
/// Parts of a room's edges not shared with another room's edge: these face outside.
/// Returns, per edge of `room`, the external pieces as (start, end) points.
pub fn external_pieces(room: &[(f64, f64)], others: &[&[(f64, f64)]], tol: f64) -> Vec<Vec<((f64, f64), (f64, f64))>> {
    let n = room.len();
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let a = room[i];
        let b = room[(i + 1) % n];
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len = (dx * dx + dy * dy).sqrt();
        if len < 1e-9 {
            out.push(vec![]);
            continue;
        }
        let (ux, uy) = (dx / len, dy / len);
        // covered intervals along this edge, in metres from a
        let mut cov: Vec<(f64, f64)> = vec![];
        for o in others {
            let m = o.len();
            for j in 0..m {
                let p = o[j];
                let q = o[(j + 1) % m];
                // both ends of the other edge must lie on this edge's line
                let off = |pt: (f64, f64)| ((pt.0 - a.0) * uy - (pt.1 - a.1) * ux).abs();
                if off(p) > tol || off(q) > tol {
                    continue;
                }
                let tp = (p.0 - a.0) * ux + (p.1 - a.1) * uy;
                let tq = (q.0 - a.0) * ux + (q.1 - a.1) * uy;
                let (s, e) = (tp.min(tq).max(0.0), tp.max(tq).min(len));
                if e - s > tol {
                    cov.push((s, e));
                }
            }
        }
        cov.sort_by(|x, y| x.0.partial_cmp(&y.0).unwrap());
        let mut pieces = vec![];
        let mut t = 0.0;
        for (s, e) in cov {
            if s > t + tol {
                pieces.push((t, s));
            }
            t = t.max(e);
        }
        if len > t + tol {
            pieces.push((t, len));
        }
        out.push(
            pieces
                .into_iter()
                .map(|(s, e)| ((a.0 + ux * s, a.1 + uy * s), (a.0 + ux * e, a.1 + uy * e)))
                .collect(),
        );
    }
    out
}

/// Total external wall length (m) of a room.
pub fn external_length(room: &[(f64, f64)], others: &[&[(f64, f64)]]) -> f64 {
    external_pieces(room, others, 0.05)
        .iter()
        .flatten()
        .map(|(p, q)| ((q.0 - p.0).powi(2) + (q.1 - p.1).powi(2)).sqrt())
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<(f64, f64)> {
        vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
    }

    #[test]
    fn shared_walls_are_not_external() {
        // Two 10 × 8 rooms side by side: each has 8 + 10 + 10 = 28 m outside, 8 m shared.
        let a = rect(0.0, 0.0, 10.0, 8.0);
        let b = rect(10.0, 0.0, 20.0, 8.0);
        assert!((external_length(&a, &[&b]) - 28.0).abs() < 1e-9);
        assert!((external_length(&b, &[&a]) - 28.0).abs() < 1e-9);
        // A room alone is all outside.
        assert!((external_length(&a, &[]) - 36.0).abs() < 1e-9);
        // Partial share: a 4 m-deep room against the 8 m wall shares only 4 m.
        let c = rect(10.0, 0.0, 14.0, 4.0);
        assert!((external_length(&a, &[&c]) - 32.0).abs() < 1e-9);
    }

    #[test]
    fn hand_calculation_office() {
        // 10 × 8 m office, 2.7 m high, 18 m of external wall, roof exposed, defaults.
        let d = Design::default();
        let r = RoomInput { area: 80.0, height: 2.7, ext_wall_len: 18.0, space_type: "Office".into(), roof_exposed: true, ..Default::default() };
        let l = d.room_loads(&r);
        // walls: 18 × 2.7 = 48.6 m² gross, 30 % glass = 14.58, wall 34.02
        assert!((l.window_area - 14.58).abs() < 1e-9);
        assert!((l.wall_area - 34.02).abs() < 1e-9);
        // UA = 0.5·34.02 + 4.5·14.58 + 0.3·80 = 17.01 + 65.61 + 24 = 106.62 W/K
        let ua = 106.62;
        // people 8; OA = 8·10 + 0.5·216/3.6 = 80 + 30 = 110 L/s
        assert!((l.people - 8.0).abs() < 1e-9);
        assert!((l.oa_l_s - 110.0).abs() < 1e-9);
        // heating ΔT 16: (106.62·16 + 1.2·110·16)·1.1 = (1705.92 + 2112)·1.1 = 4199.712
        assert!((l.heat_conduction - ua * 16.0).abs() < 1e-6);
        assert!((l.heating - 4199.712).abs() < 1e-6);
        // cooling ΔT 8: cond 852.96, solar 14.58·300·0.6 = 2624.4, people 600, lights 560,
        // equipment 800, air 1056 → 6493.36 × 1.1 = 7142.696
        assert!((l.cool_sensible - 7142.696).abs() < 1e-6);
        // latent: (8·55 + 3·110·7.7)·1.1 = (440 + 2541)·1.1 = 3279.1
        assert!((l.cool_latent - 3279.1).abs() < 1e-6);
    }

    #[test]
    fn inner_room_has_no_envelope() {
        let d = Design::default();
        let r = RoomInput { area: 20.0, height: 2.7, ext_wall_len: 0.0, space_type: "Store".into(), ..Default::default() };
        let l = d.room_loads(&r);
        assert_eq!(l.heat_conduction, 0.0);
        assert_eq!(l.cool_solar, 0.0);
        assert_eq!(l.people, 0.0);
        assert!(l.cool_sensible > 0.0); // lights still count
    }
}
