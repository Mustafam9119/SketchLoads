//! Moist-air properties (SI). Equations as published in the ASHRAE Handbook of Fundamentals,
//! Psychrometrics chapter (Hyland-Wexler saturation pressure, perfect-gas relations).
//! Temperatures in °C, pressure in Pa, humidity ratio W in kg/kg dry air, enthalpy in kJ/kg.

pub const P_ATM: f64 = 101_325.0;

/// Saturation pressure over liquid water (Pa), 0 to 200 °C.
pub fn p_ws(t: f64) -> f64 {
    let tk = t + 273.15;
    (-5.8002206e3 / tk + 1.3914993 - 4.8640239e-2 * tk + 4.1764768e-5 * tk * tk - 1.4452093e-8 * tk * tk * tk + 6.5459673 * tk.ln()).exp()
}
pub fn w_from_pw(pw: f64, p: f64) -> f64 {
    0.621945 * pw / (p - pw)
}
pub fn w_sat(t: f64, p: f64) -> f64 {
    w_from_pw(p_ws(t), p)
}
pub fn w_from_rh(t: f64, rh: f64, p: f64) -> f64 {
    w_from_pw(rh * p_ws(t), p)
}
/// Humidity ratio from dry-bulb and wet-bulb.
pub fn w_from_wb(t: f64, wb: f64, p: f64) -> f64 {
    let ws = w_sat(wb, p);
    (((2501.0 - 2.326 * wb) * ws - 1.006 * (t - wb)) / (2501.0 + 1.86 * t - 4.186 * wb)).max(0.0)
}
pub fn rh(t: f64, w: f64, p: f64) -> f64 {
    (w * p / (0.621945 + w)) / p_ws(t)
}
pub fn enthalpy(t: f64, w: f64) -> f64 {
    1.006 * t + w * (2501.0 + 1.86 * t)
}
/// Dew point (°C) by bisection on the saturation curve.
pub fn dew_point(w: f64, p: f64) -> f64 {
    let pw = w * p / (0.621945 + w);
    let (mut lo, mut hi) = (-40.0, 80.0);
    for _ in 0..60 {
        let mid = (lo + hi) / 2.0;
        if p_ws(mid) < pw {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (lo + hi) / 2.0
}
/// Specific volume (m³/kg dry air).
pub fn volume(t: f64, w: f64, p: f64) -> f64 {
    0.287042 * (t + 273.15) * (1.0 + 1.607858 * w) / (p / 1000.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saturation_pressure_matches_steam_tables() {
        // standard steam-table values: 20 °C 2.339 kPa, 25 °C 3.169 kPa, 30 °C 4.246 kPa
        for (t, p) in [(20.0, 2339.0), (25.0, 3169.0), (30.0, 4246.0)] {
            assert!((p_ws(t) - p).abs() < 3.0, "{t}: {}", p_ws(t));
        }
    }
    #[test]
    fn room_state_24c_50pc() {
        // pw = 0.5 × 2985 = 1492.5 Pa; W = 0.621945 × 1492.5 / (101325 − 1492.5) = 0.00930
        let w = w_from_rh(24.0, 0.5, P_ATM);
        assert!((w - 0.00930).abs() < 2e-5);
        // h = 1.006 × 24 + 0.00930 × (2501 + 1.86 × 24) = 47.8 kJ/kg
        assert!((enthalpy(24.0, w) - 47.8).abs() < 0.1);
        assert!((rh(24.0, w, P_ATM) - 0.5).abs() < 1e-9);
        // dew point: saturation at 1492.5 Pa is about 12.9 °C
        assert!((dew_point(w, P_ATM) - 12.9).abs() < 0.1);
        assert!((volume(24.0, w, P_ATM) - 0.854).abs() < 0.002);
    }
    #[test]
    fn wet_bulb() {
        // at saturation wet-bulb = dry-bulb
        assert!((w_from_wb(25.0, 25.0, P_ATM) - w_sat(25.0, P_ATM)).abs() < 1e-12);
        // 32 °C dry-bulb, 25 °C wet-bulb: ((2501 − 58.15) × 0.02017 − 7.042) / 2455.9 = 0.0172
        assert!((w_from_wb(32.0, 25.0, P_ATM) - 0.0172).abs() < 2e-4);
    }
}
