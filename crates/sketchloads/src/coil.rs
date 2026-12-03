//! Air-side sizing of an AHU: supply air, mixed air, coil loads and system types.
//! No UI code in here.
//!
//! Air constants as in `loads.rs`: sensible W = 1.2 × L/s × ΔT, latent W = 3.0 × L/s × Δw (g/kg).
//! Humidity ratios in this file are in g/kg.

use crate::psychro;
use serde::{Deserialize, Serialize};

/// How the cooling coil is specified.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum CoilSpec {
    /// air leaves the coil at this temperature (°C)
    LeavingTemp(f64),
    /// coil bypass factor (0–1): the apparatus dew point is found from the room loads
    BypassFactor(f64),
    /// a nominated supply air quantity (L/s)
    FixedAir(f64),
}
impl Default for CoilSpec {
    fn default() -> Self {
        CoilSpec::LeavingTemp(13.0)
    }
}

/// Where the AHU's outdoor air quantity comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum AhuOa {
    /// the sum of the rooms' outdoor air
    #[default]
    FromRooms,
    /// fixed L/s
    Fixed(f64),
    /// % of supply air
    PercentSupply(f64),
    /// the sum of the rooms corrected by the multiple-spaces equation (see [`multiple_spaces`])
    MultipleSpaces,
}

/// Treatment of outdoor air before it reaches the coil.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Precondition {
    #[default]
    None,
    /// air-to-air heat exchanger with this sensible effectiveness (0–1), exhaust at room temperature
    HeatExchanger(f64),
    /// indirect evaporative cooler: cools towards the outdoor wet-bulb with this effectiveness, no moisture added
    IndirectEvaporative(f64),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum SystemType {
    /// one supply air quantity, sized on the sum of the room peaks
    #[default]
    ConstantVolume,
    /// variable air volume: the AHU is sized on the coincident peak; `min_fraction` is the box turndown
    Vav { min_fraction: f64 },
    /// reverse-cycle heat pump or VRF: one indoor unit per room, outdoor unit on the coincident peak
    HeatPump,
    /// direct evaporative cooler with this saturation effectiveness (0–1), 100 % outdoor air
    EvaporativeDirect { effectiveness: f64 },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AhuSettings {
    pub system: SystemType,
    pub coil: CoilSpec,
    pub oa: AhuOa,
    pub precondition: Precondition,
    /// zone reheat fitted
    pub reheat: bool,
}

/// An air state: dry-bulb °C and humidity ratio g/kg.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Air {
    pub t: f64,
    pub w: f64,
}
impl Air {
    pub fn enthalpy(&self) -> f64 {
        psychro::enthalpy(self.t, self.w / 1000.0)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CoilInput {
    /// room sensible and latent heat the supply air must remove (W)
    pub rsh: f64,
    pub rlh: f64,
    pub room: Air,
    pub outdoor: Air,
    /// outdoor wet-bulb (°C), for evaporative equipment
    pub outdoor_wb: f64,
    /// outdoor air when it is not a share of supply (L/s)
    pub oa_l_s: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CoilResult {
    pub supply_l_s: f64,
    pub oa_l_s: f64,
    /// outdoor air after the preconditioner
    pub entering_oa: Air,
    pub mixed: Air,
    /// leaving the coil = supply to the rooms (fan heat is not added)
    pub supply: Air,
    /// apparatus dew point (bypass-factor coils)
    pub adp: Option<f64>,
    /// coil loads (W)
    pub sensible: f64,
    pub latent: f64,
    /// false when the specification cannot meet the room loads
    pub ok: bool,
}
impl CoilResult {
    pub fn total(&self) -> f64 {
        self.sensible + self.latent
    }
}

/// Outdoor air after the preconditioner.
pub fn precondition(p: Precondition, outdoor: Air, outdoor_wb: f64, room: Air) -> Air {
    match p {
        Precondition::None => outdoor,
        Precondition::HeatExchanger(e) => Air { t: outdoor.t - e.clamp(0.0, 1.0) * (outdoor.t - room.t), w: outdoor.w },
        Precondition::IndirectEvaporative(e) => Air { t: outdoor.t - e.clamp(0.0, 1.0) * (outdoor.t - outdoor_wb), w: outdoor.w },
    }
}

fn mix(room: Air, oa: Air, fraction: f64) -> Air {
    let f = fraction.clamp(0.0, 1.0);
    Air { t: room.t + f * (oa.t - room.t), w: room.w + f * (oa.w - room.w) }
}

/// Size a cooling coil and its supply air for the given room loads.
pub fn coil(i: &CoilInput, spec: CoilSpec, oa: AhuOa, pre: Precondition) -> CoilResult {
    let entering = precondition(pre, i.outdoor, i.outdoor_wb, i.room);
    let oa_at = |v: f64| match oa {
        AhuOa::FromRooms | AhuOa::MultipleSpaces => i.oa_l_s,
        AhuOa::Fixed(x) => x,
        AhuOa::PercentSupply(p) => v * p / 100.0,
    }
    .clamp(0.0, v.max(0.0));
    // the supply state that removes the room loads with V L/s
    let supply_at = |v: f64| Air { t: i.room.t - i.rsh / (1.2 * v), w: i.room.w - i.rlh / (3.0 * v) };
    let finish = |v: f64, adp: Option<f64>, ok: bool| {
        let o = oa_at(v);
        let mixed = mix(i.room, entering, if v > 0.0 { o / v } else { 0.0 });
        let supply = supply_at(v);
        CoilResult { supply_l_s: v, oa_l_s: o, entering_oa: entering, mixed, supply, adp, sensible: 1.2 * v * (mixed.t - supply.t), latent: (3.0 * v * (mixed.w - supply.w)).max(0.0), ok }
    };
    if i.rsh <= 0.0 {
        return CoilResult { entering_oa: entering, mixed: i.room, supply: i.room, ..Default::default() };
    }
    match spec {
        CoilSpec::LeavingTemp(t) => {
            let ok = t < i.room.t - 0.5;
            let v = i.rsh / (1.2 * (i.room.t - if ok { t } else { i.room.t - 0.5 }));
            finish(v, None, ok)
        }
        CoilSpec::FixedAir(v) => finish(v.max(1e-6), None, v > 0.0),
        CoilSpec::BypassFactor(bf) => {
            let bf = bf.clamp(0.0, 0.9);
            // Off-coil state = ADP + bf·(mixed − ADP), with the ADP on the saturation curve.
            // g(V) > 0 while the ADP implied by V is wetter than saturation (V too small).
            let g = |v: f64| {
                let (m, s) = (mix(i.room, entering, oa_at(v) / v), supply_at(v));
                let adp = Air { t: (s.t - bf * m.t) / (1.0 - bf), w: (s.w - bf * m.w) / (1.0 - bf) };
                (adp.w - psychro::w_sat(adp.t, psychro::P_ATM) * 1000.0, adp.t)
            };
            let (mut lo, mut hi) = (i.rsh / (1.2 * (i.room.t - 2.0)), i.rsh / (1.2 * 1.0));
            if g(lo).0 < 0.0 || g(hi).0 > 0.0 {
                // no wet-coil solution in range: fall back to a 13 °C leaving temperature
                let mut r = coil(i, CoilSpec::LeavingTemp(13.0), oa, pre);
                r.ok = false;
                return r;
            }
            for _ in 0..60 {
                let mid = (lo + hi) / 2.0;
                if g(mid).0 > 0.0 {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            let v = (lo + hi) / 2.0;
            finish(v, Some(g(v).1), true)
        }
    }
}

/// One room as the AHU sees it at its own peak.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RoomAir {
    pub id: u32,
    /// room sensible heat at the room's own peak (W)
    pub rsh_peak: f64,
    /// total cooling and heating of the room incl. its outdoor air (W), for unit-per-room systems
    pub cool_total: f64,
    pub heating: f64,
    /// the room's own outdoor air requirement (L/s)
    pub oa_l_s: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AhuSizing {
    /// the coil at the AHU's coincident peak
    pub coil: CoilResult,
    /// AHU supply air (L/s)
    pub supply_l_s: f64,
    /// per room: (id, design supply air L/s, minimum air L/s)
    pub room_air: Vec<(u32, f64, f64)>,
    /// reheat capacity (W), when reheat is fitted
    pub reheat: f64,
    /// heating: sum of the rooms (W)
    pub heating: f64,
    /// cooling capacity to select (W): the coil, or the outdoor unit for heat pumps
    pub cooling: f64,
    pub note: String,
}

/// Outdoor air for a system serving several rooms from one supply, by the multiple-spaces equation
/// (as published in ASHRAE Standard 62-1989, equation 6-1): Y = X / (1 + X − Z), where
/// X = sum of room outdoor air / total supply, Z = the highest room outdoor-air fraction,
/// and the system needs Y × total supply. `rooms`: (outdoor air L/s, supply air L/s) per room.
/// [CHECK] AS 1668.2 has its own multiple-enclosure procedure; compare before using for compliance.
pub fn multiple_spaces(rooms: &[(f64, f64)]) -> f64 {
    let supply: f64 = rooms.iter().map(|r| r.1).sum();
    let oa: f64 = rooms.iter().map(|r| r.0).sum();
    if supply <= 0.0 {
        return oa;
    }
    let x = oa / supply;
    let z = rooms.iter().filter(|r| r.1 > 0.0).map(|r| (r.0 / r.1).min(1.0)).fold(0.0, f64::max);
    (x / (1.0 + x - z) * supply).clamp(oa.min(supply), supply)
}

/// Size an AHU. `block` holds the coincident room loads and the conditions at that hour.
pub fn size_ahu(s: &AhuSettings, block: &CoilInput, rooms: &[RoomAir]) -> AhuSizing {
    let heating: f64 = rooms.iter().map(|r| r.heating).sum();
    let mut out = AhuSizing { heating, ..Default::default() };
    match s.system {
        SystemType::HeatPump => {
            // one indoor unit per room on its own peak; the outdoor unit sees the coincident load incl. outdoor air
            let oa = match s.oa {
                AhuOa::Fixed(x) => x,
                _ => block.oa_l_s,
            };
            let e = precondition(s.precondition, block.outdoor, block.outdoor_wb, block.room);
            out.cooling = block.rsh + block.rlh + 1.2 * oa * (e.t - block.room.t).max(0.0) + 3.0 * oa * (e.w - block.room.w).max(0.0);
            out.coil = CoilResult { oa_l_s: oa, entering_oa: e, mixed: block.room, supply: block.room, ok: true, ..Default::default() };
            out.room_air = rooms.iter().map(|r| (r.id, 0.0, 0.0)).collect();
            out.note = "One indoor unit per room, sized on that room's own cooling and heating. The outdoor unit is sized on the coincident load.".into();
        }
        SystemType::EvaporativeDirect { effectiveness } => {
            let e = effectiveness.clamp(0.0, 1.0);
            let ts = block.outdoor.t - e * (block.outdoor.t - block.outdoor_wb);
            let ok = ts < block.room.t - 0.5;
            let dt = if ok { block.room.t - ts } else { 0.5 };
            let v = block.rsh / (1.2 * dt);
            // adiabatic: moisture rises as the air cools along the wet-bulb line
            let ws = block.outdoor.w + (psychro::w_sat(block.outdoor_wb, psychro::P_ATM) * 1000.0 - block.outdoor.w) * e;
            out.coil = CoilResult { supply_l_s: v, oa_l_s: v, entering_oa: block.outdoor, mixed: block.outdoor, supply: Air { t: ts, w: ws }, ok, ..Default::default() };
            out.supply_l_s = v;
            out.room_air = rooms.iter().map(|r| (r.id, r.rsh_peak / (1.2 * dt), 0.0)).collect();
            out.note = if ok { "100 % outdoor air, no cooling coil. Room humidity is not controlled.".into() } else { "The evaporative cooler cannot reach the room temperature at this design point.".into() };
        }
        SystemType::ConstantVolume | SystemType::Vav { .. } => {
            let mut s = *s;
            let mut c = coil(block, s.coil, s.oa, s.precondition);
            if s.oa == AhuOa::MultipleSpaces {
                // room supply air from the first pass, then the corrected outdoor air as a fixed quantity
                let dt0 = (block.room.t - c.supply.t).max(0.5);
                let pairs: Vec<(f64, f64)> = rooms.iter().map(|r| (r.oa_l_s, r.rsh_peak / (1.2 * dt0))).collect();
                s.oa = AhuOa::Fixed(multiple_spaces(&pairs));
                c = coil(block, s.coil, s.oa, s.precondition);
            }
            let s = &s;
            let dt = (block.room.t - c.supply.t).max(0.5);
            let min_fraction = match s.system {
                SystemType::Vav { min_fraction } => min_fraction.clamp(0.0, 1.0),
                _ => 1.0,
            };
            out.room_air = rooms.iter().map(|r| (r.id, r.rsh_peak / (1.2 * dt), r.rsh_peak / (1.2 * dt) * min_fraction)).collect();
            let sum_rooms: f64 = out.room_air.iter().map(|r| r.1).sum();
            match s.system {
                SystemType::Vav { .. } => {
                    out.supply_l_s = c.supply_l_s;
                    out.coil = c;
                    // reheat lifts the minimum air from supply to room temperature, plus the room heating
                    out.reheat = if s.reheat { out.room_air.iter().map(|r| 1.2 * r.2 * dt).sum::<f64>() + heating } else { 0.0 };
                    out.note = "AHU sized on the coincident peak; each box on its room's own peak.".into();
                }
                _ => {
                    // constant volume carries the sum of the room peaks all the time
                    out.supply_l_s = sum_rooms.max(c.supply_l_s);
                    if s.reheat && out.supply_l_s > c.supply_l_s + 1e-9 {
                        // coil cools all the air to the design supply temperature; reheat makes up the difference
                        let v = out.supply_l_s;
                        let o = match s.oa {
                            AhuOa::PercentSupply(p) => v * p / 100.0,
                            _ => c.oa_l_s,
                        };
                        let m = mix(block.room, c.entering_oa, o / v);
                        out.coil = CoilResult { supply_l_s: v, oa_l_s: o, mixed: m, sensible: 1.2 * v * (m.t - c.supply.t), latent: (3.0 * v * (m.w - c.supply.w)).max(0.0), ..c };
                        out.reheat = 1.2 * v * dt - block.rsh + heating;
                        out.note = "Constant volume with reheat: the coil cools the full air quantity and reheat trims each zone.".into();
                    } else {
                        // without reheat the supply temperature floats up: same coil load, more air
                        out.coil = coil(block, CoilSpec::FixedAir(out.supply_l_s), s.oa, s.precondition);
                        out.coil.adp = c.adp;
                        out.note = "Constant volume: air quantity is the sum of the room peaks.".into();
                    }
                }
            }
            out.cooling = out.coil.total();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block() -> CoilInput {
        CoilInput { rsh: 12000.0, rlh: 3000.0, room: Air { t: 24.0, w: 9.3 }, outdoor: Air { t: 32.0, w: 17.2 }, outdoor_wb: 25.0, oa_l_s: 200.0 }
    }

    #[test]
    fn leaving_temperature_coil_by_hand() {
        // V = 12000 / (1.2 × 11) = 909.09 L/s. Outdoor air share 0.22 → mixed 25.76 °C, 11.038 g/kg.
        // Supply moisture = 9.3 − 3000 / (3.0 × 909.09) = 8.2 g/kg.
        // Coil sensible = 1.2 × 909.09 × 12.76 = 13 920 W = room 12 000 + outdoor air 1.2 × 200 × 8.
        // Coil latent = 3.0 × 909.09 × 2.838 = 7 740 W = room 3 000 + outdoor air 3.0 × 200 × 7.9.
        let c = coil(&block(), CoilSpec::LeavingTemp(13.0), AhuOa::FromRooms, Precondition::None);
        assert!((c.supply_l_s - 909.09).abs() < 0.01);
        assert!((c.mixed.t - 25.76).abs() < 1e-9 && (c.mixed.w - 11.038).abs() < 1e-9);
        assert!((c.supply.w - 8.2).abs() < 1e-9);
        assert!((c.sensible - 13920.0).abs() < 1e-6 && (c.latent - 7740.0).abs() < 1e-6);
        assert!(c.ok);
    }

    #[test]
    fn fixed_air_and_percent_outdoor_air() {
        // 1200 L/s: supply = 24 − 12000 / 1440 = 15.667 °C. 10 % outdoor air = 120 L/s.
        let c = coil(&block(), CoilSpec::FixedAir(1200.0), AhuOa::PercentSupply(10.0), Precondition::None);
        assert!((c.supply.t - 15.6667).abs() < 1e-3 && (c.oa_l_s - 120.0).abs() < 1e-9);
        // energy balance: coil = room loads + outdoor air loads
        assert!((c.sensible - (12000.0 + 1.2 * 120.0 * 8.0)).abs() < 1e-6);
        assert!((c.latent - (3000.0 + 3.0 * 120.0 * 7.9)).abs() < 1e-6);
    }

    #[test]
    fn bypass_factor_coil_is_consistent() {
        let c = coil(&block(), CoilSpec::BypassFactor(0.1), AhuOa::FromRooms, Precondition::None);
        assert!(c.ok);
        let adp = c.adp.unwrap();
        // the off-coil state sits 10 % of the way from the ADP to the mixed state, in T and in W
        assert!((c.supply.t - (adp + 0.1 * (c.mixed.t - adp))).abs() < 1e-6);
        let w_adp = psychro::w_sat(adp, psychro::P_ATM) * 1000.0;
        assert!((c.supply.w - (w_adp + 0.1 * (c.mixed.w - w_adp))).abs() < 1e-4);
        // and it still removes exactly the room loads
        assert!((1.2 * c.supply_l_s * (24.0 - c.supply.t) - 12000.0).abs() < 1e-6);
        assert!((3.0 * c.supply_l_s * (9.3 - c.supply.w) - 3000.0).abs() < 1e-6);
        assert!(adp > 5.0 && adp < 14.0, "{adp}");
        // a bigger bypass factor needs a colder ADP for the same loads
        let c2 = coil(&block(), CoilSpec::BypassFactor(0.3), AhuOa::FromRooms, Precondition::None);
        assert!(c2.adp.unwrap() < adp);
    }

    #[test]
    fn preconditioners_cut_the_outdoor_air_load() {
        let none = coil(&block(), CoilSpec::LeavingTemp(13.0), AhuOa::FromRooms, Precondition::None);
        // 60 % heat exchanger: outdoor air enters at 32 − 0.6 × 8 = 27.2 °C → saves 1.2 × 200 × 4.8 = 1152 W sensible
        let hx = coil(&block(), CoilSpec::LeavingTemp(13.0), AhuOa::FromRooms, Precondition::HeatExchanger(0.6));
        assert!((hx.entering_oa.t - 27.2).abs() < 1e-9);
        assert!((none.sensible - hx.sensible - 1152.0).abs() < 1e-6 && (none.latent - hx.latent).abs() < 1e-9);
        // 70 % indirect evaporative: 32 − 0.7 × (32 − 25) = 27.1 °C, moisture unchanged
        let ie = precondition(Precondition::IndirectEvaporative(0.7), block().outdoor, 25.0, block().room);
        assert!((ie.t - 27.1).abs() < 1e-9 && ie.w == 17.2);
    }

    fn rooms() -> Vec<RoomAir> {
        // two rooms that peak at different hours: 8 kW and 7 kW of room sensible, 12 kW together
        vec![RoomAir { id: 1, rsh_peak: 8000.0, cool_total: 11000.0, heating: 3000.0, oa_l_s: 120.0 }, RoomAir { id: 2, rsh_peak: 7000.0, cool_total: 9000.0, heating: 2000.0, oa_l_s: 80.0 }]
    }

    #[test]
    fn vav_is_sized_on_the_block_and_boxes_on_room_peaks() {
        let s = AhuSettings { system: SystemType::Vav { min_fraction: 0.3 }, reheat: true, ..Default::default() };
        let a = size_ahu(&s, &block(), &rooms());
        // boxes: 8000 / 13.2 = 606.06 and 7000 / 13.2 = 530.30 L/s; AHU: 12000 / 13.2 = 909.09 L/s
        assert!((a.room_air[0].1 - 606.06).abs() < 0.01 && (a.room_air[1].1 - 530.30).abs() < 0.01);
        assert!((a.supply_l_s - 909.09).abs() < 0.01);
        // reheat: minimum air 30 % × 1136.36 = 340.9 L/s lifted 11 K = 4500 W, plus 5000 W heating
        assert!((a.reheat - 9500.0).abs() < 1e-6);
        assert!((a.cooling - (13920.0 + 7740.0)).abs() < 1e-6);
        assert_eq!(a.heating, 5000.0);
    }

    #[test]
    fn constant_volume_with_and_without_reheat() {
        // air = sum of room peaks = 15000 / 13.2 = 1136.36 L/s
        let cv = size_ahu(&AhuSettings::default(), &block(), &rooms());
        assert!((cv.supply_l_s - 1136.36).abs() < 0.01);
        // no reheat: supply floats to 24 − 12000 / (1.2 × 1136.36) = 15.2 °C; coil load is unchanged
        assert!((cv.coil.supply.t - 15.2).abs() < 1e-6);
        assert!((cv.cooling - (13920.0 + 7740.0)).abs() < 1e-6 && cv.reheat == 0.0);
        // with reheat: all the air is cooled to 13 °C; reheat = 1.2 × 1136.36 × 11 − 12000 = 3000 W, plus 5000 W heating
        let rh = size_ahu(&AhuSettings { reheat: true, ..Default::default() }, &block(), &rooms());
        assert!((rh.reheat - 8000.0).abs() < 1e-6);
        assert!(rh.coil.sensible > cv.coil.sensible + 2999.0);
    }

    #[test]
    fn heat_pump_and_evaporative() {
        // heat pump: outdoor unit = 12000 + 3000 + 1.2 × 200 × 8 + 3.0 × 200 × 7.9 = 21 660 W
        let hp = size_ahu(&AhuSettings { system: SystemType::HeatPump, ..Default::default() }, &block(), &rooms());
        assert!((hp.cooling - 21660.0).abs() < 1e-6 && hp.supply_l_s == 0.0);
        // direct evaporative 80 %: supply = 32 − 0.8 × 7 = 26.4 °C, warmer than the 24 °C room → cannot cool it
        let ev = size_ahu(&AhuSettings { system: SystemType::EvaporativeDirect { effectiveness: 0.8 }, ..Default::default() }, &block(), &rooms());
        assert!(!ev.coil.ok && (ev.coil.supply.t - 26.4).abs() < 1e-9);
        // a dry day (38 °C dry-bulb, 20 °C wet-bulb) and a 27 °C room: supply 23.6 °C → 12000 / (1.2 × 3.4) = 2941 L/s
        let mut dry = block();
        dry.outdoor = Air { t: 38.0, w: 7.2 };
        dry.outdoor_wb = 20.0;
        dry.room = Air { t: 27.0, w: 12.0 };
        let ev = size_ahu(&AhuSettings { system: SystemType::EvaporativeDirect { effectiveness: 0.8 }, ..Default::default() }, &dry, &rooms());
        assert!(ev.coil.ok && (ev.supply_l_s - 2941.18).abs() < 0.01 && ev.coil.supply.w > 7.2);
    }

    #[test]
    fn multiple_spaces_by_hand() {
        // Two rooms with 500 L/s of supply each, needing 100 and 50 L/s of outdoor air.
        // X = 150 / 1000 = 0.15, Z = 100 / 500 = 0.2, Y = 0.15 / (1 + 0.15 − 0.2) = 0.15789 → 157.9 L/s
        assert!((multiple_spaces(&[(100.0, 500.0), (50.0, 500.0)]) - 157.895).abs() < 0.001);
        // every room at the same fraction: no correction
        assert!((multiple_spaces(&[(50.0, 500.0), (30.0, 300.0)]) - 80.0).abs() < 1e-9);
        // never less than the plain sum, never more than the supply
        assert!(multiple_spaces(&[(400.0, 400.0), (0.0, 600.0)]) <= 1000.0);
        // in an AHU: boxes 606.06 and 530.30 L/s with 120 and 80 L/s of outdoor air
        // X = 200 / 1136.36 = 0.176, Z = 120 / 606.06 = 0.198, Y = 0.176 / 0.978 = 0.17996 → 204.5 L/s
        let s = AhuSettings { system: SystemType::Vav { min_fraction: 0.3 }, oa: AhuOa::MultipleSpaces, ..Default::default() };
        let a = size_ahu(&s, &block(), &rooms());
        assert!((a.coil.oa_l_s - 204.5).abs() < 0.1, "{}", a.coil.oa_l_s);
    }
}
