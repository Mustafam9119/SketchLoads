//! Sun position, clear-sky irradiance on any surface, and shading of windows.
//!
//! Sun position: standard solar geometry (declination by Cooper's formula, equation of time,
//! hour angle). Irradiance: an open clear-sky model, [CHECK] against measured or ASHRAE data
//! before final design: direct normal = E0 · 0.7^(AM^0.678) (Meinel & Meinel, 1976) with the
//! Kasten-Young air mass, and clear-sky diffuse from Liu & Jordan (1960), τd = 0.271 − 0.294 τb.
//! (The ASHRAE clear-sky model needs per-location optical depths that AES does not hold.)
//! No UI code in here.

use crate::walls::plan_dir;
use serde::{Deserialize, Serialize};

pub const SOLAR_CONSTANT: f64 = 1367.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sun {
    /// degrees above the horizon (negative at night)
    pub altitude: f64,
    /// compass bearing of the sun, 0 = north, 90 = east
    pub azimuth: f64,
    /// direct normal irradiance (W/m²)
    pub dni: f64,
    /// diffuse irradiance on the horizontal (W/m²)
    pub dhi: f64,
}

/// Day of the year of the design day (the 21st) of month 0..=11.
pub fn design_day(month: usize) -> f64 {
    const START: [f64; 12] = [0.0, 31.0, 59.0, 90.0, 120.0, 151.0, 181.0, 212.0, 243.0, 273.0, 304.0, 334.0];
    START[month % 12] + 21.0
}
pub fn declination(day: f64) -> f64 {
    23.45 * (360.0 * (284.0 + day) / 365.0).to_radians().sin()
}
/// Equation of time (minutes).
pub fn equation_of_time(day: f64) -> f64 {
    let b = (360.0 * (day - 81.0) / 364.0).to_radians();
    9.87 * (2.0 * b).sin() - 7.53 * b.cos() - 1.5 * b.sin()
}
/// Solar time (hours) from clock time.
pub fn solar_time(clock: f64, longitude: f64, tz_hours: f64, day: f64) -> f64 {
    clock + (4.0 * (longitude - 15.0 * tz_hours) + equation_of_time(day)) / 60.0
}

/// Sun position and clear-sky irradiance at a solar time (hours, 12 = solar noon).
pub fn sun_at_solar_time(latitude: f64, day: f64, solar_hour: f64) -> Sun {
    let (phi, dec) = (latitude.to_radians(), declination(day).to_radians());
    let h = (15.0 * (solar_hour - 12.0)).to_radians();
    let sin_alt = phi.sin() * dec.sin() + phi.cos() * dec.cos() * h.cos();
    let alt = sin_alt.clamp(-1.0, 1.0).asin();
    let az = (-dec.cos() * h.sin()).atan2(dec.sin() * phi.cos() - dec.cos() * phi.sin() * h.cos()).to_degrees().rem_euclid(360.0);
    let altitude = alt.to_degrees();
    if altitude <= 0.5 {
        return Sun { altitude, azimuth: az, dni: 0.0, dhi: 0.0 };
    }
    let e0 = SOLAR_CONSTANT * (1.0 + 0.033 * (360.0 * day / 365.0).to_radians().cos());
    let am = 1.0 / (sin_alt + 0.50572 * (altitude + 6.07995).powf(-1.6364));
    let tau_b = 0.7f64.powf(am.powf(0.678));
    let tau_d = (0.271 - 0.294 * tau_b).max(0.0);
    Sun { altitude, azimuth: az, dni: e0 * tau_b, dhi: e0 * sin_alt * tau_d }
}
/// Sun at a clock hour for a place.
pub fn sun(latitude: f64, longitude: f64, tz_hours: f64, day: f64, clock: f64) -> Sun {
    sun_at_solar_time(latitude, day, solar_time(clock, longitude, tz_hours, day))
}

/// Cosine of the angle of incidence on a surface (0 if the sun is behind it).
/// `tilt` is 90 for a wall and 0 for a flat roof.
pub fn cos_incidence(s: &Sun, surface_azimuth: f64, tilt: f64) -> f64 {
    if s.altitude <= 0.0 {
        return 0.0;
    }
    let (a, t) = (s.altitude.to_radians(), tilt.to_radians());
    let g = (s.azimuth - surface_azimuth).to_radians();
    (a.cos() * g.cos() * t.sin() + a.sin() * t.cos()).max(0.0)
}
/// (direct, diffuse including ground-reflected) irradiance on a surface, W/m².
pub fn incident(s: &Sun, surface_azimuth: f64, tilt: f64, ground_reflectance: f64) -> (f64, f64) {
    if s.altitude <= 0.0 {
        return (0.0, 0.0);
    }
    let t = tilt.to_radians();
    let direct = s.dni * cos_incidence(s, surface_azimuth, tilt);
    let ghi = s.dni * s.altitude.to_radians().sin() + s.dhi;
    (direct, s.dhi * (1.0 + t.cos()) / 2.0 + ghi * ground_reflectance * (1.0 - t.cos()) / 2.0)
}

/// Fixed shading on one window (all in metres; 0 = none).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Shade {
    /// overhang: how far it projects from the wall
    #[serde(default)]
    pub overhang_depth: f64,
    /// overhang: height of its underside above the window head
    #[serde(default)]
    pub overhang_gap: f64,
    /// side fins (both sides): how far they project
    #[serde(default)]
    pub fin_depth: f64,
    /// reveal: how far the glass is set back from the wall face
    #[serde(default)]
    pub reveal: f64,
}

/// Fraction (0–1) of a vertical window in direct sun.
/// Overhangs and fins are taken as long enough to cover the whole width / height.
pub fn sunlit_fraction(s: &Sun, wall_azimuth: f64, width: f64, height: f64, sh: &Shade) -> f64 {
    if s.altitude <= 0.0 || width <= 0.0 || height <= 0.0 {
        return 0.0;
    }
    let g = (s.azimuth - wall_azimuth).to_radians();
    if g.cos() <= 1e-6 {
        return 0.0;
    }
    // shadow lengths per metre of projection: down the wall and across it
    let down = s.altitude.to_radians().tan() / g.cos();
    let across = g.tan().abs();
    let h = (sh.overhang_depth * down - sh.overhang_gap).max(sh.reveal * down).clamp(0.0, height);
    let w = (sh.fin_depth * across).max(sh.reveal * across).clamp(0.0, width);
    (height - h) * (width - w) / (height * width)
}

/// A neighbouring building or other obstruction, traced on the plan.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Obstruction {
    #[serde(default)]
    pub name: String,
    pub pts: Vec<(f64, f64)>,
    /// height of its top above the plan's floor level (m)
    pub height: f64,
}

/// Is a point (plan position, height z above floor) in the shadow of an obstruction?
pub fn obstructed(s: &Sun, north_deg: f64, p: (f64, f64), z: f64, obs: &[Obstruction]) -> bool {
    if s.altitude <= 0.0 {
        return true;
    }
    let (dx, dy) = plan_dir(s.azimuth, north_deg);
    let rise = s.altitude.to_radians().tan();
    for o in obs {
        let n = o.pts.len();
        for i in 0..n {
            let (a, b) = (o.pts[i], o.pts[(i + 1) % n]);
            let (ex, ey) = (b.0 - a.0, b.1 - a.1);
            let den = dx * ey - dy * ex;
            if den.abs() < 1e-12 {
                continue;
            }
            // p + t·d = a + u·e
            let t = ((a.0 - p.0) * ey - (a.1 - p.1) * ex) / den;
            let u = ((a.0 - p.0) * dy - (a.1 - p.1) * dx) / den;
            if t > 0.05 && (0.0..=1.0).contains(&u) && z + t * rise < o.height {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    const BRISBANE: f64 = -27.47;

    #[test]
    fn noon_altitudes_for_brisbane() {
        // Solar noon altitude = 90 − |latitude − declination|; the sun is due north all year at this latitude.
        // 21 Dec (day 355): δ = −23.45 → 90 − 4.02 = 85.98°. 21 Jun (day 172): δ = +23.45 → 39.08°.
        // 22 Mar (day 81): δ = 0 → 62.53°.
        for (day, alt) in [(355.0, 85.98), (172.0, 39.08), (81.0, 62.53)] {
            let s = sun_at_solar_time(BRISBANE, day, 12.0);
            assert!((s.altitude - alt).abs() < 0.05, "day {day}: {}", s.altitude);
            assert!(s.azimuth < 0.01 || s.azimuth > 359.99);
        }
        // morning sun is in the east, afternoon in the west; equinox sunrise is due east
        assert!((sun_at_solar_time(BRISBANE, 81.0, 6.0).azimuth - 90.0).abs() < 0.01);
        let (am, pm) = (sun_at_solar_time(BRISBANE, 355.0, 9.0), sun_at_solar_time(BRISBANE, 355.0, 15.0));
        assert!(am.azimuth > 0.0 && am.azimuth < 180.0 && pm.azimuth > 180.0);
        assert!((am.altitude - pm.altitude).abs() < 1e-9);
        // a northern-hemisphere check: London (51.5 N) in June has the noon sun due south at 61.95°
        let s = sun_at_solar_time(51.5, 172.0, 12.0);
        assert!((s.altitude - 61.95).abs() < 0.05 && (s.azimuth - 180.0).abs() < 0.01);
    }

    #[test]
    fn clear_sky_is_plausible_and_zero_at_night() {
        let noon = sun_at_solar_time(BRISBANE, 355.0, 12.0);
        // air mass ≈ 1.0025 → τb = 0.7^1.0017 = 0.6996; E0 = 1367 × (1 + 0.033 cos(350.1°)) = 1411.4
        assert!((noon.dni - 1411.4 * 0.6996).abs() < 2.0, "{}", noon.dni);
        // τd = 0.271 − 0.294 × 0.6996 = 0.0653; DHI = 1411.4 × sin(85.98°) × 0.0653 = 91.9
        assert!((noon.dhi - 91.9).abs() < 1.0, "{}", noon.dhi);
        let night = sun_at_solar_time(BRISBANE, 355.0, 0.0);
        assert_eq!((night.dni, night.dhi), (0.0, 0.0));
    }

    #[test]
    fn incidence_on_walls_and_roof() {
        let s = Sun { altitude: 30.0, azimuth: 90.0, dni: 800.0, dhi: 100.0 };
        // east wall: cos θ = cos 30° = 0.866; west wall gets no direct sun; roof: sin 30° = 0.5
        assert!((cos_incidence(&s, 90.0, 90.0) - 0.8660).abs() < 1e-4);
        assert_eq!(cos_incidence(&s, 270.0, 90.0), 0.0);
        assert!((cos_incidence(&s, 0.0, 0.0) - 0.5).abs() < 1e-9);
        // wall diffuse = 100 / 2 + (800 × 0.5 + 100) × 0.2 / 2 = 50 + 50 = 100
        let (d, f) = incident(&s, 90.0, 90.0, 0.2);
        assert!((d - 692.8).abs() < 0.1 && (f - 100.0).abs() < 1e-9);
    }

    #[test]
    fn overhang_fin_and_reveal_shadows() {
        // Sun straight in front of the wall at 45°: an overhang casts a shadow as deep as it projects.
        let s = Sun { altitude: 45.0, azimuth: 0.0, dni: 800.0, dhi: 100.0 };
        let none = Shade::default();
        assert!((sunlit_fraction(&s, 0.0, 2.0, 2.0, &none) - 1.0).abs() < 1e-12);
        // 1 m overhang at the head of a 2 m high window: half shaded
        let oh = Shade { overhang_depth: 1.0, ..none };
        assert!((sunlit_fraction(&s, 0.0, 2.0, 2.0, &oh) - 0.5).abs() < 1e-9);
        // the same overhang 0.5 m above the head: 0.5 m of shadow on the glass → 75 % sunlit
        let oh = Shade { overhang_depth: 1.0, overhang_gap: 0.5, ..none };
        assert!((sunlit_fraction(&s, 0.0, 2.0, 2.0, &oh) - 0.75).abs() < 1e-9);
        // 3 m overhang: fully shaded
        assert_eq!(sunlit_fraction(&s, 0.0, 2.0, 2.0, &Shade { overhang_depth: 3.0, ..none }), 0.0);
        // sun 45° to the side and low (altitude → tan/cos): 1 m fins shade 1 m of a 2 m wide window
        let side = Sun { altitude: 0.001, azimuth: 45.0, dni: 800.0, dhi: 100.0 };
        assert!((sunlit_fraction(&side, 0.0, 2.0, 2.0, &Shade { fin_depth: 1.0, ..none }) - 0.5).abs() < 1e-3);
        // 0.2 m reveal, sun at 45° in front: 0.2 m off the top of a 2 m window → 90 %
        assert!((sunlit_fraction(&s, 0.0, 2.0, 2.0, &Shade { reveal: 0.2, ..none }) - 0.9).abs() < 1e-9);
        // sun behind the wall: no direct sun
        assert_eq!(sunlit_fraction(&s, 180.0, 2.0, 2.0, &none), 0.0);
    }

    #[test]
    fn neighbouring_building_shadow() {
        // Sun due north at 45°. A 10 m high building 6 m to the north shades points below 4 m; not above.
        let s = Sun { altitude: 45.0, azimuth: 0.0, dni: 800.0, dhi: 100.0 };
        let b = [Obstruction { name: "B".into(), pts: vec![(-5.0, 6.0), (5.0, 6.0), (5.0, 12.0), (-5.0, 12.0)], height: 10.0 }];
        assert!(obstructed(&s, 0.0, (0.0, 0.0), 1.0, &b));
        assert!(obstructed(&s, 0.0, (0.0, 0.0), 3.9, &b));
        assert!(!obstructed(&s, 0.0, (0.0, 0.0), 4.1, &b));
        // a point off to the side misses it, and a building to the south never shades
        assert!(!obstructed(&s, 0.0, (20.0, 0.0), 1.0, &b));
        let south = [Obstruction { name: "S".into(), pts: vec![(-5.0, -12.0), (5.0, -12.0), (5.0, -6.0), (-5.0, -6.0)], height: 10.0 }];
        assert!(!obstructed(&s, 0.0, (0.0, 0.0), 1.0, &south));
    }
}
