//! Glue between the project (levels, rooms, windows) and the engine modules: builds each room's
//! walls and geometry and runs the chosen method. No screen code in here.

use super::*;
use crate::hourly::Profile;
use crate::loads::{Method, RoomGeom, WallIn, WindowIn};
use crate::walls::{Wall, WallKind};

#[derive(Default)]
pub struct Results {
    pub loads: HashMap<u32, Loads>,
    /// hourly profiles (hourly method only; unconditioned rooms have none)
    pub profiles: HashMap<u32, Profile>,
    pub walls: HashMap<u32, Vec<Wall>>,
}

/// (W, month 0–11, hour)
pub type Peak = (f64, usize, usize);

pub fn when(month: usize, hour: usize) -> String {
    format!("{} {:02}:00", climate::MONTHS[month % 12], hour)
}

/// The engine's view of one window on a wall.
fn window_in(d: &Design, r: &Room, w: &WindowDef) -> WindowIn {
    let n = r.pts.len();
    let (a, b) = (r.pts[w.edge % n], r.pts[(w.edge + 1) % n]);
    let len = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt().max(1e-9);
    let along = ((b.0 - a.0) / len, (b.1 - a.1) / len);
    let (u, shgc) = d.glazings.iter().find(|g| g.name == w.glazing).map(|g| (g.u, g.shgc)).unwrap_or((d.u_window, d.shading_coeff));
    WindowIn { width: w.width, height: w.height, sill: w.sill, u, shgc, shade: w.shade, centre: (a.0 + along.0 * w.pos, a.1 + along.1 * w.pos), along }
}

pub fn room_geom(d: &Design, r: &Room, walls: &[Wall]) -> RoomGeom {
    RoomGeom {
        area: r.area(),
        height: r.height,
        walls: walls
            .iter()
            .map(|w| WallIn {
                kind: w.kind,
                length: w.length,
                azimuth: w.azimuth,
                windows: if w.kind == WallKind::External { r.windows.iter().filter(|x| x.edge == w.edge && x.pos >= w.t0 - 1e-6 && x.pos <= w.t1 + 1e-6).map(|x| window_in(d, r, x)).collect() } else { vec![] },
            })
            .collect(),
        space_type: r.space_type.clone(),
        window_ratio: r.window_ratio,
        roof_exposed: r.roof_exposed,
        floor_exposed: r.floor_exposed,
        people: r.people,
        oa: r.oa,
    }
}

pub fn compute(d: &Design, loc: &Location, levels: &[Level]) -> Results {
    let mut out = Results::default();
    for l in levels {
        for (i, r) in l.rooms.iter().enumerate() {
            let other = |unc: bool| -> Vec<&[(f64, f64)]> { l.rooms.iter().enumerate().filter(|(j, o)| *j != i && o.unconditioned == unc).map(|(_, o)| o.pts.as_slice()).collect() };
            let walls = walls::room_walls(&r.pts, &other(false), &other(true), d.north_deg);
            if !r.unconditioned {
                let g = room_geom(d, r, &walls);
                match d.method {
                    Method::Quick => {
                        out.loads.insert(r.id, d.room_loads_geom(&g));
                    }
                    Method::Hourly => {
                        let h = hourly::room_hourly(d, loc, &g, &l.buildings);
                        out.loads.insert(r.id, h.loads);
                        out.profiles.insert(r.id, h.profile);
                    }
                }
            } else {
                out.loads.insert(r.id, Loads::default());
            }
            out.walls.insert(r.id, walls);
        }
    }
    out
}

pub struct Coincident {
    /// per AHU: its coincident peak and one per zone
    pub ahus: Vec<(Peak, Vec<Peak>)>,
    /// every room in the project together
    pub plant: Peak,
    /// the same with the plant diversity factors applied
    pub plant_diversified: Peak,
}

/// Coincident cooling peaks (hourly method only).
pub fn coincident(d: &Design, ahus: &[Ahu], profiles: &HashMap<u32, Profile>) -> Option<Coincident> {
    if d.method != Method::Hourly || profiles.is_empty() {
        return None;
    }
    let of = |ids: &mut dyn Iterator<Item = &u32>| hourly::sum(ids.filter_map(|id| profiles.get(id)));
    let per_ahu = ahus
        .iter()
        .map(|a| {
            let zones = a.zones.iter().map(|z| of(&mut z.room_ids.iter()).peak()).collect();
            (of(&mut a.zones.iter().flat_map(|z| z.room_ids.iter())).peak(), zones)
        })
        .collect();
    let all = hourly::sum(profiles.values());
    Some(Coincident { ahus: per_ahu, plant: all.peak(), plant_diversified: all.peak_diversified(d.diversity_people, d.diversity_lights, d.diversity_equipment) })
}

/// The external wall nearest a plan point: (room index, edge, distance along the edge m, distance from the wall m).
pub fn nearest_external_wall(rooms: &[Room], walls: &HashMap<u32, Vec<Wall>>, p: (f64, f64)) -> Option<(usize, usize, f64, f64)> {
    let mut best: Option<(usize, usize, f64, f64)> = None;
    for (ri, r) in rooms.iter().enumerate() {
        for w in walls.get(&r.id).into_iter().flatten().filter(|w| w.kind == WallKind::External) {
            let (dx, dy) = (w.b.0 - w.a.0, w.b.1 - w.a.1);
            let len2 = dx * dx + dy * dy;
            if len2 < 1e-12 {
                continue;
            }
            let t = (((p.0 - w.a.0) * dx + (p.1 - w.a.1) * dy) / len2).clamp(0.0, 1.0);
            let q = (w.a.0 + dx * t, w.a.1 + dy * t);
            let dist = ((p.0 - q.0).powi(2) + (p.1 - q.1).powi(2)).sqrt();
            if best.map(|b| dist < b.3).unwrap_or(true) {
                best = Some((ri, w.edge, w.t0 + t * w.length, dist));
            }
        }
    }
    best
}

// ---------------------------------------------------------------- AHUs, circuits, building
pub struct AhuCalc {
    /// coincident room loads and the conditions at that hour
    pub block: coil::CoilInput,
    pub rooms: Vec<coil::RoomAir>,
    /// (month 0–11, hour) of the AHU's coincident peak (hourly method)
    pub peak: Option<(usize, usize)>,
    pub sizing: coil::AhuSizing,
}

/// The loads an AHU has to meet at its coincident peak, and its sizing.
pub fn ahu_calc(d: &Design, loc: &Location, ahu: &Ahu, res: &Results) -> AhuCalc {
    let ids: Vec<u32> = ahu.zones.iter().flat_map(|z| z.room_ids.iter().copied()).collect();
    // a room's air is sized on its highest room sensible heat, which can fall at a different hour from its total peak
    let rsh_peak = |id: &u32, l: &Loads| res.profiles.get(id).map(|p| p.rsh.iter().copied().fold(0.0, f64::max)).unwrap_or(l.rsh);
    let rooms: Vec<coil::RoomAir> = ids.iter().filter_map(|id| res.loads.get(id).map(|l| coil::RoomAir { id: *id, rsh_peak: rsh_peak(id, l), cool_total: l.cool_total(), heating: l.heating, oa_l_s: l.oa_l_s })).collect();
    let oa: f64 = ids.iter().filter_map(|id| res.loads.get(id)).map(|l| l.oa_l_s).sum();
    let room = coil::Air { t: d.cool_in_c, w: d.cool_in_w };
    let hot = loc.month(loc.hottest_month());
    let (mut block, mut peak) = (coil::CoilInput { rsh: rooms.iter().map(|r| r.rsh_peak).sum(), rlh: ids.iter().filter_map(|id| res.loads.get(id)).map(|l| l.rlh).sum(), room, outdoor: coil::Air { t: d.summer_out_c, w: d.summer_out_w }, outdoor_wb: hot.wb, oa_l_s: oa }, None);
    if d.method == Method::Hourly {
        let sum = hourly::sum(ids.iter().filter_map(|id| res.profiles.get(id)));
        let (total, m, h) = sum.peak();
        if total > 0.0 {
            let md = loc.month(m);
            let i = m * 24 + h;
            block.rsh = sum.rsh[i];
            block.rlh = sum.rlh[i];
            block.outdoor = coil::Air { t: climate::hourly_temp(md.db, md.range, h as f64), w: psychro::w_from_wb(md.db, md.wb, psychro::P_ATM) * 1000.0 };
            block.outdoor_wb = md.wb;
            peak = Some((m, h));
        }
    }
    let sizing = coil::size_ahu(&ahu.settings, &block, &rooms);
    AhuCalc { block, rooms, peak, sizing }
}

/// Chilled and heating water circuits: (name, cooling W, heating W). AHUs with no circuit name are left out.
/// Cooling is the sum of the AHU capacities scaled by how far the circuit's rooms peak together,
/// with the plant diversity factors applied.
pub fn circuits(d: &Design, loc: &Location, ahus: &[Ahu], res: &Results) -> Vec<(String, f64, f64)> {
    let mut names: Vec<String> = ahus.iter().map(|a| a.circuit.trim().to_string()).filter(|n| !n.is_empty()).collect();
    names.sort();
    names.dedup();
    names
        .into_iter()
        .map(|n| {
            let on: Vec<&Ahu> = ahus.iter().filter(|a| a.circuit.trim() == n).collect();
            let calcs: Vec<AhuCalc> = on.iter().map(|a| ahu_calc(d, loc, a, res)).collect();
            let capacity: f64 = calcs.iter().map(|c| c.sizing.cooling).sum();
            let heating: f64 = calcs.iter().map(|c| c.sizing.heating.max(c.sizing.reheat)).sum();
            let mut ratio = 1.0;
            if d.method == Method::Hourly {
                let ids = |a: &Ahu| a.zones.iter().flat_map(|z| z.room_ids.iter().copied()).collect::<Vec<u32>>();
                let each: f64 = on.iter().map(|a| hourly::sum(ids(a).iter().filter_map(|id| res.profiles.get(id))).peak().0).sum();
                let all: Vec<u32> = on.iter().flat_map(|a| ids(a)).collect();
                let together = hourly::sum(all.iter().filter_map(|id| res.profiles.get(id))).peak_diversified(d.diversity_people, d.diversity_lights, d.diversity_equipment).0;
                if each > 0.0 {
                    ratio = (together / each).min(1.0);
                }
            }
            (n, capacity * ratio, heating)
        })
        .collect()
}

/// The whole building's hourly profile (hourly method).
pub fn building_profile(res: &Results) -> Option<Profile> {
    if res.profiles.is_empty() {
        None
    } else {
        Some(hourly::sum(res.profiles.values()))
    }
}
