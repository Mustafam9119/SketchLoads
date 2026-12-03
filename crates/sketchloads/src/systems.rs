//! Systems: AHU → zone → room, subtotals and input checks. No UI code in here.
//!
//! A room belongs to at most one zone. Zone and AHU loads in this version are **sums of room
//! peaks**; coincident peaks come with the hourly method (build brief, phase 4).

use crate::loads::Loads;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Zone {
    pub id: u32,
    pub name: String,
    #[serde(default)]
    pub room_ids: Vec<u32>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Ahu {
    pub id: u32,
    pub name: String,
    #[serde(default)]
    pub zones: Vec<Zone>,
    /// system type, coil and outdoor air (added in v0.9)
    #[serde(default)]
    pub settings: crate::coil::AhuSettings,
    /// chilled / heating water circuit this AHU is on (empty = none)
    #[serde(default)]
    pub circuit: String,
}

/// (AHU id, zone id) of the zone a room is in.
pub fn zone_of(ahus: &[Ahu], room_id: u32) -> Option<(u32, u32)> {
    for a in ahus {
        for z in &a.zones {
            if z.room_ids.contains(&room_id) {
                return Some((a.id, z.id));
            }
        }
    }
    None
}

/// Index of the AHU a room is on (for colouring the plan).
pub fn ahu_index_of(ahus: &[Ahu], room_id: u32) -> Option<usize> {
    ahus.iter().position(|a| a.zones.iter().any(|z| z.room_ids.contains(&room_id)))
}

/// Put a room in a zone (`Some((ahu id, zone id))`) or take it off every system (`None`).
/// The room is removed from wherever it was first, so it is never in two zones.
/// Returns false if the target zone does not exist (the room is then left unassigned).
pub fn assign(ahus: &mut [Ahu], room_id: u32, to: Option<(u32, u32)>) -> bool {
    for a in ahus.iter_mut() {
        for z in a.zones.iter_mut() {
            z.room_ids.retain(|r| *r != room_id);
        }
    }
    let Some((aid, zid)) = to else { return true };
    for a in ahus.iter_mut().filter(|a| a.id == aid) {
        for z in a.zones.iter_mut().filter(|z| z.id == zid) {
            z.room_ids.push(room_id);
            return true;
        }
    }
    false
}

/// Drop room ids that no longer exist, and any second listing of the same room.
pub fn prune(ahus: &mut [Ahu], exists: &dyn Fn(u32) -> bool) {
    let mut seen: Vec<u32> = vec![];
    for a in ahus.iter_mut() {
        for z in a.zones.iter_mut() {
            z.room_ids.retain(|r| {
                let keep = exists(*r) && !seen.contains(r);
                if keep {
                    seen.push(*r);
                }
                keep
            });
        }
    }
}

/// Every zone as (AHU id, zone id, "AHU / Zone") for pick lists.
pub fn zone_options(ahus: &[Ahu]) -> Vec<(u32, u32, String)> {
    ahus.iter()
        .flat_map(|a| a.zones.iter().map(move |z| (a.id, z.id, format!("{} / {}", a.name, z.name))))
        .collect()
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AhuTotal {
    /// sum of the room peaks of every zone on the AHU
    pub total: Loads,
    /// sum of room peaks per zone, in zone order
    pub zones: Vec<Loads>,
}

/// Sums of room peaks per zone and per AHU. Rooms without a load entry count as zero.
pub fn subtotals(ahus: &[Ahu], room_loads: &HashMap<u32, Loads>) -> Vec<AhuTotal> {
    ahus.iter()
        .map(|a| {
            let mut t = AhuTotal::default();
            for z in &a.zones {
                let mut zl = Loads::default();
                for id in &z.room_ids {
                    if let Some(l) = room_loads.get(id) {
                        zl.add(l);
                    }
                }
                t.total.add(&zl);
                t.zones.push(zl);
            }
            t
        })
        .collect()
}

/// Why a room's inputs are not ready for a calculation (empty = valid).
pub fn room_problems(area: f64, height: f64, space_type_known: bool, on_a_zone: bool) -> Vec<&'static str> {
    let mut p = vec![];
    if !on_a_zone {
        p.push("not in a zone");
    }
    if !(area > 0.0) {
        p.push("zero area");
    }
    if !(height > 0.0) {
        p.push("no height");
    }
    if !space_type_known {
        p.push("unknown space type");
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two_ahus() -> Vec<Ahu> {
        vec![
            Ahu { id: 10, name: "AHU-1".into(), zones: vec![Zone { id: 11, name: "North".into(), room_ids: vec![] }, Zone { id: 12, name: "South".into(), room_ids: vec![] }], ..Default::default() },
            Ahu { id: 20, name: "AHU-2".into(), zones: vec![Zone { id: 21, name: "Core".into(), room_ids: vec![] }], ..Default::default() },
        ]
    }

    #[test]
    fn a_room_is_in_one_zone_only() {
        let mut a = two_ahus();
        assert!(assign(&mut a, 1, Some((10, 11))));
        assert!(assign(&mut a, 1, Some((20, 21))));
        assert_eq!(zone_of(&a, 1), Some((20, 21)));
        assert!(a[0].zones[0].room_ids.is_empty());
        assert_eq!(ahu_index_of(&a, 1), Some(1));
        // a zone that does not exist: the room ends up unassigned
        assert!(!assign(&mut a, 1, Some((10, 99))));
        assert_eq!(zone_of(&a, 1), None);
        assert!(assign(&mut a, 1, None));
    }

    #[test]
    fn prune_drops_deleted_and_duplicate_rooms() {
        let mut a = two_ahus();
        a[0].zones[0].room_ids = vec![1, 2, 3];
        a[1].zones[0].room_ids = vec![3, 4];
        prune(&mut a, &|id| id != 2);
        assert_eq!(a[0].zones[0].room_ids, vec![1, 3]);
        assert_eq!(a[1].zones[0].room_ids, vec![4]);
    }

    #[test]
    fn subtotals_are_sums_of_room_peaks() {
        // Hand sums: rooms 1..=4 with heating 1, 2, 3, 4 kW and sensible cooling 10× that.
        let mut a = two_ahus();
        a[0].zones[0].room_ids = vec![1, 2]; // 3 kW
        a[0].zones[1].room_ids = vec![3]; // 3 kW
        a[1].zones[0].room_ids = vec![4, 99]; // 4 kW (99 has no load)
        let mut m = HashMap::new();
        for i in 1..=4u32 {
            m.insert(i, Loads { heating: i as f64 * 1000.0, cool_sensible: i as f64 * 10000.0, ..Default::default() });
        }
        let t = subtotals(&a, &m);
        assert_eq!(t[0].zones[0].heating, 3000.0);
        assert_eq!(t[0].zones[1].heating, 3000.0);
        assert_eq!(t[0].total.heating, 6000.0);
        assert_eq!(t[0].total.cool_total(), 60000.0);
        assert_eq!(t[1].total.heating, 4000.0);
    }

    #[test]
    fn room_checks() {
        assert!(room_problems(20.0, 2.7, true, true).is_empty());
        assert_eq!(room_problems(0.0, 0.0, false, false), vec!["not in a zone", "zero area", "no height", "unknown space type"]);
    }
}
