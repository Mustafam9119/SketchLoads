//! Hourly cooling loads: a 24-hour design day (the 21st) in each month, with thermal storage.
//!
//! The method has the form of ASHRAE's Radiant Time Series method: heat gains are computed hour
//! by hour, conduction through walls and roofs is delayed by a conduction time series, and the
//! radiant part of every gain is spread over later hours by radiant time factors.
//! **The time series here are computed, not ASHRAE's published tables**: each is a periodic
//! first-order (exponential) response whose time constant depends on the fabric weight. [CHECK]
//! against a published worked example before relying on the hour-by-hour shape. The series sum to
//! one, so with steady inputs the result equals the steady-state calculation exactly (tested).
//! Heating stays steady-state at the winter design temperature with no gains credited.
//! No UI code in here.

use crate::climate::{hourly_temp, Location};
use crate::loads::{Design, Loads, RoomGeom, Weight, AIR_LATENT, AIR_SENSIBLE};
use crate::psychro;
use crate::solar::{self, Obstruction, Sun};
use crate::walls::WallKind;

/// 12 months × 24 hours, index = month × 24 + hour.
pub const N: usize = 288;
type Day = [f64; 24];

/// [CHECK] time constants (hours) of the conduction and radiant responses.
pub fn time_constants(w: Weight) -> (f64, f64) {
    match w {
        Weight::Light => (1.5, 2.0),
        Weight::Medium => (4.0, 5.0),
        Weight::Heavy => (8.0, 10.0),
    }
}
/// [CHECK] radiant fractions of each kind of gain.
pub const RAD_OPAQUE: f64 = 0.46;
pub const RAD_GLASS: f64 = 0.33;
pub const RAD_SOLAR: f64 = 1.0;
pub const RAD_PEOPLE: f64 = 0.6;
pub const RAD_LIGHTS: f64 = 0.6;
pub const RAD_EQUIPMENT: f64 = 0.3;

/// Periodic first-order response factors: 24 values that sum to 1.
pub fn response(tau: f64) -> Day {
    let mut f = [0.0; 24];
    if tau <= 1e-6 {
        f[0] = 1.0;
        return f;
    }
    let k = (1.0 - (-1.0 / tau).exp()) / (1.0 - (-24.0 / tau).exp());
    for (j, v) in f.iter_mut().enumerate() {
        *v = k * (-(j as f64) / tau).exp();
    }
    f
}
/// out[h] = Σ f[j] · x[h − j] around the 24-hour day.
pub fn convolve(x: &Day, f: &Day) -> Day {
    let mut out = [0.0; 24];
    for (h, o) in out.iter_mut().enumerate() {
        *o = (0..24).map(|j| f[j] * x[(h + 24 - j) % 24]).sum();
    }
    out
}
/// Load from a gain: the convective part at once, the radiant part through the radiant factors.
fn to_load(gain: &Day, radiant: f64, rtf: &Day) -> Day {
    let stored = convolve(gain, rtf);
    let mut out = [0.0; 24];
    for h in 0..24 {
        out[h] = (1.0 - radiant) * gain[h] + radiant * stored[h];
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    /// sensible and latent cooling load, W incl. margin
    pub sens: Vec<f64>,
    pub lat: Vec<f64>,
    /// parts of the above that plant diversity applies to (W incl. margin)
    pub people: Vec<f64>,
    pub lights: Vec<f64>,
    pub equipment: Vec<f64>,
    /// room sensible and latent without outdoor air (W incl. margin)
    pub rsh: Vec<f64>,
    pub rlh: Vec<f64>,
}
impl Default for Profile {
    fn default() -> Self {
        let z = || vec![0.0; N];
        Profile { sens: z(), lat: z(), people: z(), lights: z(), equipment: z(), rsh: z(), rlh: z() }
    }
}
impl Profile {
    pub fn add(&mut self, o: &Profile) {
        for i in 0..N {
            self.sens[i] += o.sens[i];
            self.lat[i] += o.lat[i];
            self.people[i] += o.people[i];
            self.lights[i] += o.lights[i];
            self.equipment[i] += o.equipment[i];
            self.rsh[i] += o.rsh[i];
            self.rlh[i] += o.rlh[i];
        }
    }
    pub fn total(&self, i: usize) -> f64 {
        self.sens[i] + self.lat[i]
    }
    /// (peak total W, month 0–11, hour 0–23)
    pub fn peak(&self) -> (f64, usize, usize) {
        let mut best = 0;
        for i in 1..N {
            if self.total(i) > self.total(best) {
                best = i;
            }
        }
        (self.total(best), best / 24, best % 24)
    }
    /// Peak with diversity factors on people, lighting and equipment (plant level).
    pub fn peak_diversified(&self, people: f64, lights: f64, equipment: f64) -> (f64, usize, usize) {
        let v = |i: usize| self.total(i) - (1.0 - people) * self.people[i] - (1.0 - lights) * self.lights[i] - (1.0 - equipment) * self.equipment[i];
        let mut best = 0;
        for i in 1..N {
            if v(i) > v(best) {
                best = i;
            }
        }
        (v(best), best / 24, best % 24)
    }
}

/// Sum of profiles: the coincident load of a zone, an AHU or the plant.
pub fn sum<'a>(profiles: impl Iterator<Item = &'a Profile>) -> Profile {
    let mut t = Profile::default();
    for p in profiles {
        t.add(p);
    }
    t
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hourly {
    /// the components at the room's peak hour, plus the heating load
    pub loads: Loads,
    pub profile: Profile,
}

/// Share (0–1) of a window's direct sun not blocked by neighbouring buildings (3 points across it).
fn unobstructed(s: &Sun, north: f64, centre: (f64, f64), along: (f64, f64), width: f64, z: f64, obs: &[Obstruction]) -> f64 {
    if obs.is_empty() {
        return 1.0;
    }
    let mut clear = 0.0;
    for k in [-1.0, 0.0, 1.0] {
        let p = (centre.0 + along.0 * k * width / 3.0, centre.1 + along.1 * k * width / 3.0);
        if !solar::obstructed(s, north, p, z, obs) {
            clear += 1.0;
        }
    }
    clear / 3.0
}

/// Share (0–1) of a window in direct sun: its own shading and the neighbouring buildings.
pub fn sunlit_share(s: &Sun, north: f64, wall_azimuth: f64, x: &crate::loads::WindowIn, obs: &[Obstruction]) -> f64 {
    solar::sunlit_fraction(s, wall_azimuth, x.width, x.height, &x.shade) * unobstructed(s, north, x.centre, x.along, x.width, x.sill + x.height / 2.0, obs)
}

pub fn room_hourly(d: &Design, loc: &Location, r: &RoomGeom, obs: &[Obstruction]) -> Hourly {
    let e = d.envelope(r);
    let t = d.space_type(&r.space_type);
    let (sens_p, lat_p, light, equip) = t.map(|t| (t.sensible_w_person, t.latent_w_person, t.lighting_w_m2, t.equipment_w_m2)).unwrap_or((0.0, 0.0, 0.0, 0.0));
    let sched: Day = std::array::from_fn(|h| t.map(|t| t.schedule(h)).unwrap_or(0.0));
    let (tau_c, tau_r) = time_constants(d.weight_eff());
    let (cts, rtf) = (response(tau_c), response(tau_r));
    let (ti, margin) = (d.cool_in_c, 1.0 + d.cool_margin);
    let h_room = r.height.max(0.0);
    let wr = r.window_ratio.unwrap_or(d.window_ratio).clamp(0.0, 1.0);
    let (u_wall, u_roof) = (d.u_wall_eff(), d.u_roof_eff());

    let mut p = Profile::default();
    // component loads (W, before margin) for the breakdown at the peak hour
    let mut comp: [Vec<f64>; 7] = std::array::from_fn(|_| vec![0.0; N]); // cond, solar, people, lights, equip, air, lat_air
    for m in 0..12 {
        let md = loc.month(m);
        let day = solar::design_day(m);
        let suns: [Sun; 24] = std::array::from_fn(|h| solar::sun(loc.latitude, loc.longitude, loc.tz_hours, day, h as f64));
        let to: Day = std::array::from_fn(|h| hourly_temp(md.db, md.range, h as f64));
        let dw = (psychro::w_from_wb(md.db, md.wb, psychro::P_ATM) * 1000.0 - d.cool_in_w).max(0.0);

        let (mut opaque, mut glass, mut sol): (Day, Day, Day) = ([0.0; 24], [0.0; 24], [0.0; 24]);
        for w in r.walls.iter().filter(|w| w.kind == WallKind::External) {
            let gross = w.length.max(0.0) * h_room;
            let total: f64 = w.windows.iter().map(|x| x.area()).sum();
            let k = if total > gross && total > 0.0 { gross / total } else { 1.0 };
            let glass_area = if w.windows.is_empty() { gross * wr } else { total * k };
            for h in 0..24 {
                let (dir, dif) = solar::incident(&suns[h], w.azimuth, 90.0, d.ground_reflectance);
                opaque[h] += u_wall * (gross - glass_area) * (to[h] + d.solair_factor * (dir + dif) - ti);
                if w.windows.is_empty() {
                    glass[h] += d.u_window * glass_area * (to[h] - ti);
                    sol[h] += glass_area * d.shading_coeff * (dir + dif);
                } else {
                    for x in &w.windows {
                        let a = x.area() * k;
                        glass[h] += x.u * a * (to[h] - ti);
                        let lit = if dir > 0.0 {
                            solar::sunlit_fraction(&suns[h], w.azimuth, x.width, x.height, &x.shade) * unobstructed(&suns[h], d.north_deg, x.centre, x.along, x.width, x.sill + x.height / 2.0, obs)
                        } else {
                            0.0
                        };
                        sol[h] += a * x.shgc * (dir * lit + dif);
                    }
                }
            }
        }
        for h in 0..24 {
            if e.ua_roof > 0.0 {
                let (dir, dif) = solar::incident(&suns[h], 0.0, 0.0, 0.0);
                opaque[h] += u_roof * r.area * (to[h] + d.solair_factor * (dir + dif) - ti);
            }
            glass[h] += (e.ua_floor + e.ua_partition) * (to[h] - ti);
        }
        let opaque_load = to_load(&convolve(&opaque, &cts), RAD_OPAQUE, &rtf);
        let glass_load = to_load(&glass, RAD_GLASS, &rtf);
        let solar_load = to_load(&sol, RAD_SOLAR, &rtf);
        let people_load = to_load(&std::array::from_fn(|h| e.people * sens_p * sched[h]), RAD_PEOPLE, &rtf);
        let lights_load = to_load(&std::array::from_fn(|h| r.area * light * sched[h]), RAD_LIGHTS, &rtf);
        let equip_load = to_load(&std::array::from_fn(|h| r.area * equip * sched[h]), RAD_EQUIPMENT, &rtf);
        for h in 0..24 {
            let i = m * 24 + h;
            let oa = e.vent_l_s * sched[h] + e.infil_l_s;
            let air = AIR_SENSIBLE * oa * (to[h] - ti);
            let lat_people = e.people * lat_p * sched[h];
            let lat_air = AIR_LATENT * oa * dw;
            let room = opaque_load[h] + glass_load[h] + solar_load[h] + people_load[h] + lights_load[h] + equip_load[h];
            p.sens[i] = (room + air) * margin;
            p.lat[i] = (lat_people + lat_air) * margin;
            p.rsh[i] = room * margin;
            p.rlh[i] = lat_people * margin;
            p.people[i] = (people_load[h] + lat_people) * margin;
            p.lights[i] = lights_load[h] * margin;
            p.equipment[i] = equip_load[h] * margin;
            comp[0][i] = opaque_load[h] + glass_load[h];
            comp[1][i] = solar_load[h];
            comp[2][i] = people_load[h];
            comp[3][i] = lights_load[h];
            comp[4][i] = equip_load[h];
            comp[5][i] = air;
            comp[6][i] = lat_air;
        }
    }
    let (_, pm, ph) = p.peak();
    let i = pm * 24 + ph;
    // heating: steady state at the location's winter design temperature
    let mut dh = d.clone();
    dh.winter_out_c = loc.winter_db;
    let q = dh.room_loads_geom(r);
    let loads = Loads {
        peak_month: pm as u8 + 1,
        peak_hour: ph as u8,
        lat_people: p.rlh[i] / margin,
        lat_air: comp[6][i],
        rsh: p.rsh[i],
        rlh: p.rlh[i],
        vent_l_s: e.vent_l_s,
        wall_area: e.wall_area,
        window_area: e.window_area,
        people: e.people,
        oa_l_s: e.vent_l_s + e.infil_l_s,
        heat_conduction: q.heat_conduction,
        heat_air: q.heat_air,
        heating: q.heating,
        cool_conduction: comp[0][i],
        cool_solar: comp[1][i],
        cool_people: comp[2][i],
        cool_lights: comp[3][i],
        cool_equipment: comp[4][i],
        cool_air: comp[5][i],
        cool_sensible: p.sens[i],
        cool_latent: p.lat[i],
    };
    Hourly { loads, profile: p }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::climate::MonthDesign;
    use crate::loads::{WallIn, WindowIn};
    use crate::solar::Shade;

    fn wall(az: f64, len: f64, glass: Option<(f64, f64)>) -> WallIn {
        let windows = glass
            .map(|(w, h)| vec![WindowIn { width: w, height: h, sill: 0.9, u: 2.8, shgc: 0.7, shade: Shade::default(), centre: (0.0, 0.0), along: (1.0, 0.0) }])
            .unwrap_or_default();
        WallIn { kind: WallKind::External, length: len, azimuth: az, windows }
    }
    fn office(walls: Vec<WallIn>) -> RoomGeom {
        RoomGeom { area: 80.0, height: 2.7, walls, space_type: "Office".into(), roof_exposed: false, ..Default::default() }
    }

    #[test]
    fn response_factors_sum_to_one_and_delay() {
        for tau in [0.0, 1.5, 5.0, 10.0] {
            let f = response(tau);
            assert!((f.iter().sum::<f64>() - 1.0).abs() < 1e-12);
        }
        // a one-hour pulse of 100 W at 12:00 through τ = 5 h: the same energy, spread later
        let mut x = [0.0; 24];
        x[12] = 100.0;
        let y = convolve(&x, &response(5.0));
        assert!((y.iter().sum::<f64>() - 100.0).abs() < 1e-9);
        // first factor = (1 − e^−0.2) / (1 − e^−4.8) = 0.18127 / 0.99177 = 0.18277
        assert!((y[12] - 18.277).abs() < 0.01);
        assert!(y[13] < y[12] && y[11] < y[13]);
    }

    #[test]
    fn steady_inputs_give_the_steady_state_answer() {
        // No daily range, no sun on the fabric (sol-air factor 0, no glass), occupied all day:
        // every hour of every month must equal the quick steady-state calculation.
        let mut d = Design::default();
        d.solair_factor = 0.0;
        d.window_ratio = 0.0;
        for t in d.types.iter_mut() {
            t.occ_start = 0.0;
            t.occ_end = 24.0;
        }
        let mut loc = Location::default();
        loc.months = vec![MonthDesign { db: 32.0, wb: 25.0, range: 0.0 }; 12];
        let mut r = office(vec![wall(0.0, 10.0, None), wall(90.0, 8.0, None)]);
        r.roof_exposed = true;
        d.summer_out_c = 32.0;
        d.summer_out_w = psychro::w_from_wb(32.0, 25.0, psychro::P_ATM) * 1000.0;
        let quick = d.room_loads_geom(&r);
        let h = room_hourly(&d, &loc, &r, &[]);
        for i in 0..N {
            assert!((h.profile.sens[i] - quick.cool_sensible).abs() < 1e-6, "hour {i}");
            assert!((h.profile.lat[i] - quick.cool_latent).abs() < 1e-6);
        }
        assert!((h.loads.heating - quick.heating).abs() < 1e-9);
        assert!((h.loads.rsh - quick.rsh).abs() < 1e-6 && (h.loads.rlh - quick.rlh).abs() < 1e-6);
    }

    #[test]
    fn orientation_moves_the_peak_and_coincident_is_less_than_the_sum() {
        let d = Design::default();
        let loc = Location::default();
        let east = room_hourly(&d, &loc, &office(vec![wall(90.0, 10.0, Some((8.0, 2.0)))]), &[]);
        let west = room_hourly(&d, &loc, &office(vec![wall(270.0, 10.0, Some((8.0, 2.0)))]), &[]);
        // the east room peaks earlier in the day than the west room
        assert!(east.loads.peak_hour < west.loads.peak_hour, "{} vs {}", east.loads.peak_hour, west.loads.peak_hour);
        assert!(east.loads.cool_solar > 0.0 && west.loads.cool_solar > 0.0);
        // so the two together peak below the sum of their own peaks
        let both = sum([&east.profile, &west.profile].into_iter());
        let (coincident, _, _) = both.peak();
        let sum_of_peaks = east.loads.cool_total() + west.loads.cool_total();
        assert!(coincident < sum_of_peaks - 1.0);
        assert!(coincident > east.loads.cool_total().max(west.loads.cool_total()));
        // diversity only ever lowers the plant peak; factors of 1 change nothing
        let (full, _, _) = both.peak_diversified(1.0, 1.0, 1.0);
        let (div, _, _) = both.peak_diversified(0.7, 0.8, 0.8);
        assert!((full - coincident).abs() < 1e-9 && div < full);
    }

    #[test]
    fn shading_and_weight_lower_the_peak() {
        let d = Design::default();
        let loc = Location::default();
        let bare = office(vec![wall(270.0, 10.0, Some((8.0, 2.0)))]);
        let mut shaded = bare.clone();
        shaded.walls[0].windows[0].shade = Shade { overhang_depth: 1.5, fin_depth: 1.0, ..Default::default() };
        let (a, b) = (room_hourly(&d, &loc, &bare, &[]), room_hourly(&d, &loc, &shaded, &[]));
        assert!(b.loads.cool_total() < a.loads.cool_total());
        // a heavy building stores more of the afternoon sun: lower peak than a light one
        let (mut light, mut heavy) = (d.clone(), d.clone());
        light.weight = Weight::Light;
        heavy.weight = Weight::Heavy;
        assert!(room_hourly(&heavy, &loc, &bare, &[]).loads.cool_total() < room_hourly(&light, &loc, &bare, &[]).loads.cool_total());
        // a tall building right outside the window removes its direct sun
        let tower = [Obstruction { name: "T".into(), pts: vec![(-60.0, -50.0), (-5.0, -50.0), (-5.0, 50.0), (-60.0, 50.0)], height: 200.0 }];
        let c = room_hourly(&d, &loc, &bare, &tower);
        assert!(c.loads.cool_total() < a.loads.cool_total());
    }
}
