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

use serde::{Deserialize, Serialize};

/// Air: ρ·cp ≈ 1.2 kJ/m³·K, so sensible W = 1.2 × L/s × ΔT.
pub const AIR_SENSIBLE: f64 = 1.2;
/// Air: ρ·hfg ≈ 3.0 kJ/m³ per g/kg, so latent W = 3.0 × L/s × Δw.
pub const AIR_LATENT: f64 = 3.0;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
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

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Loads {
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
    }
}

impl Design {
    pub fn space_type(&self, name: &str) -> Option<&SpaceType> {
        self.types.iter().find(|t| t.name == name)
    }

    pub fn room_loads(&self, r: &RoomInput) -> Loads {
        let fallback = st("", 0.0, 0.0, 0.0, 0.0, 0.0);
        let t = self.space_type(&r.space_type).unwrap_or(&fallback);
        let gross = r.ext_wall_len.max(0.0) * r.height.max(0.0);
        let wr = r.window_ratio.unwrap_or(self.window_ratio).clamp(0.0, 1.0);
        let window = gross * wr;
        let wall = gross - window;
        let roof = if r.roof_exposed { r.area } else { 0.0 };
        let floor = if r.floor_exposed { r.area } else { 0.0 };
        let ua = self.u_wall * wall + self.u_window * window + self.u_roof * roof + self.u_floor * floor;

        let people = r.people.unwrap_or(if t.m2_per_person > 0.0 { r.area / t.m2_per_person } else { 0.0 });
        let vent = people * t.oa_l_s_person + r.area * t.oa_l_s_m2;
        let infil = self.infiltration_ach * r.area * r.height / 3.6; // ACH × m³ → L/s
        let oa = vent + infil;

        let dt_h = (self.heat_in_c - self.winter_out_c).max(0.0);
        let dt_c = (self.summer_out_c - self.cool_in_c).max(0.0);
        let dw = (self.summer_out_w - self.cool_in_w).max(0.0);

        let heat_conduction = ua * dt_h;
        let heat_air = AIR_SENSIBLE * oa * dt_h;
        let heating = (heat_conduction + heat_air) * (1.0 + self.heat_margin);

        let cool_conduction = ua * dt_c;
        let cool_solar = window * self.peak_solar * self.shading_coeff;
        let cool_people = people * t.sensible_w_person;
        let cool_lights = r.area * t.lighting_w_m2;
        let cool_equipment = r.area * t.equipment_w_m2;
        let cool_air = AIR_SENSIBLE * oa * dt_c;
        let m = 1.0 + self.cool_margin;
        let cool_sensible = (cool_conduction + cool_solar + cool_people + cool_lights + cool_equipment + cool_air) * m;
        let cool_latent = (people * t.latent_w_person + AIR_LATENT * oa * dw) * m;

        Loads {
            wall_area: wall,
            window_area: window,
            people,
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
            cool_sensible,
            cool_latent,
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
