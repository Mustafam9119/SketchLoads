//! Walls from the trace: every room edge is cut into pieces by what is on its other side.
//! External (outside), Internal (another conditioned room) or Partition (an unconditioned room).
//! Each piece has the compass bearing of its outward normal. No UI code in here.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WallKind {
    External,
    Internal,
    Partition,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Wall {
    /// index of the room edge (corner `edge` to corner `edge + 1`)
    pub edge: usize,
    /// start and end, as distances along the edge from its first corner (m)
    pub t0: f64,
    pub t1: f64,
    pub a: (f64, f64),
    pub b: (f64, f64),
    pub length: f64,
    /// compass bearing of the outward normal: 0 = north, 90 = east, 180 = south, 270 = west
    pub azimuth: f64,
    pub kind: WallKind,
}

/// Compass bearing of a plan direction. `north_deg` is the direction of true north on the plan,
/// measured clockwise from "up the page". With north up the page it is 0.
pub fn bearing(dx: f64, dy: f64, north_deg: f64) -> f64 {
    (dx.atan2(dy).to_degrees() - north_deg).rem_euclid(360.0)
}

/// Plan direction (unit vector, y up) of a compass bearing: the inverse of [`bearing`].
pub fn plan_dir(bearing_deg: f64, north_deg: f64) -> (f64, f64) {
    let t = (bearing_deg + north_deg).to_radians();
    (t.sin(), t.cos())
}

fn signed_area(p: &[(f64, f64)]) -> f64 {
    let n = p.len();
    (0..n).map(|i| p[i].0 * p[(i + 1) % n].1 - p[(i + 1) % n].0 * p[i].1).sum::<f64>() / 2.0
}

/// Merged intervals of edge `i` of `room` that lie along an edge of one of `others`.
fn cover(room: &[(f64, f64)], i: usize, others: &[&[(f64, f64)]], tol: f64) -> Vec<(f64, f64)> {
    let n = room.len();
    let (a, b) = (room[i], room[(i + 1) % n]);
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1e-9 {
        return vec![];
    }
    let (ux, uy) = (dx / len, dy / len);
    let mut cov: Vec<(f64, f64)> = vec![];
    for o in others {
        let m = o.len();
        for j in 0..m {
            let (p, q) = (o[j], o[(j + 1) % m]);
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
    let mut out: Vec<(f64, f64)> = vec![];
    for (s, e) in cov {
        match out.last_mut() {
            Some(l) if s <= l.1 + tol => l.1 = l.1.max(e),
            _ => out.push((s, e)),
        }
    }
    out
}

/// `a` minus `b` (both sorted, merged interval lists).
fn subtract(a: &[(f64, f64)], b: &[(f64, f64)], tol: f64) -> Vec<(f64, f64)> {
    let mut out = vec![];
    for &(s, e) in a {
        let mut t = s;
        for &(bs, be) in b {
            if be <= t || bs >= e {
                continue;
            }
            if bs > t + tol {
                out.push((t, bs));
            }
            t = t.max(be);
        }
        if e > t + tol {
            out.push((t, e));
        }
    }
    out
}

/// The walls of a room. `conditioned` and `unconditioned` are the other rooms on the level.
pub fn room_walls(room: &[(f64, f64)], conditioned: &[&[(f64, f64)]], unconditioned: &[&[(f64, f64)]], north_deg: f64) -> Vec<Wall> {
    let tol = 0.05;
    let n = room.len();
    let ccw = signed_area(room) > 0.0;
    let mut out = vec![];
    for i in 0..n {
        let (a, b) = (room[i], room[(i + 1) % n]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len = (dx * dx + dy * dy).sqrt();
        if len < 1e-9 {
            continue;
        }
        let (ux, uy) = (dx / len, dy / len);
        let (nx, ny) = if ccw { (uy, -ux) } else { (-uy, ux) };
        let az = bearing(nx, ny, north_deg);
        let inner = cover(room, i, conditioned, tol);
        let unc = subtract(&cover(room, i, unconditioned, tol), &inner, tol);
        let mut taken: Vec<(f64, f64)> = inner.iter().chain(unc.iter()).copied().collect();
        taken.sort_by(|x, y| x.0.partial_cmp(&y.0).unwrap());
        let ext = subtract(&[(0.0, len)], &taken, tol);
        let mut pieces: Vec<(f64, f64, WallKind)> = vec![];
        pieces.extend(ext.into_iter().map(|(s, e)| (s, e, WallKind::External)));
        pieces.extend(unc.into_iter().map(|(s, e)| (s, e, WallKind::Partition)));
        pieces.extend(inner.into_iter().map(|(s, e)| (s, e, WallKind::Internal)));
        pieces.sort_by(|x, y| x.0.partial_cmp(&y.0).unwrap());
        for (s, e, kind) in pieces {
            out.push(Wall { edge: i, t0: s, t1: e, a: (a.0 + ux * s, a.1 + uy * s), b: (a.0 + ux * e, a.1 + uy * e), length: e - s, azimuth: az, kind });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<(f64, f64)> {
        vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
    }

    #[test]
    fn cardinal_walls_and_north_angle() {
        // 10 x 8 room, north up the page: bottom edge faces south, right east, top north, left west.
        let w = room_walls(&rect(0.0, 0.0, 10.0, 8.0), &[], &[], 0.0);
        let az: Vec<f64> = w.iter().map(|x| x.azimuth).collect();
        assert_eq!(az, vec![180.0, 90.0, 0.0, 270.0]);
        assert!(w.iter().all(|x| x.kind == WallKind::External));
        // traced clockwise gives the same bearings for the same walls
        let cw: Vec<(f64, f64)> = rect(0.0, 0.0, 10.0, 8.0).into_iter().rev().collect();
        let mut az2: Vec<f64> = room_walls(&cw, &[], &[], 0.0).iter().map(|x| x.azimuth).collect();
        az2.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert_eq!(az2, vec![0.0, 90.0, 180.0, 270.0]);
        // true north 90° clockwise from up the page (north points right): the right wall faces north
        let w = room_walls(&rect(0.0, 0.0, 10.0, 8.0), &[], &[], 90.0);
        assert_eq!(w[1].azimuth, 0.0);
        assert_eq!(w[2].azimuth, 270.0);
    }

    #[test]
    fn a_45_degree_wall() {
        // triangle (0,0) (4,0) (0,4): the hypotenuse runs from (4,0) to (0,4), its normal points north-east
        let w = room_walls(&[(0.0, 0.0), (4.0, 0.0), (0.0, 4.0)], &[], &[], 0.0);
        assert!((w[1].azimuth - 45.0).abs() < 1e-9);
        assert!((w[1].length - 32f64.sqrt()).abs() < 1e-9);
        let d = plan_dir(45.0, 0.0);
        assert!((d.0 - d.1).abs() < 1e-12 && d.0 > 0.0);
    }

    #[test]
    fn internal_partition_and_external_pieces() {
        // Room A 10 x 8. Conditioned B shares the lower 4 m of A's east wall,
        // unconditioned C shares the upper 4 m. A's south wall is half against unconditioned D.
        let a = rect(0.0, 0.0, 10.0, 8.0);
        let b = rect(10.0, 0.0, 14.0, 4.0);
        let c = rect(10.0, 4.0, 14.0, 8.0);
        let d = rect(0.0, -3.0, 5.0, 0.0);
        let w = room_walls(&a, &[&b], &[&c, &d], 0.0);
        let len = |k: WallKind| w.iter().filter(|x| x.kind == k).map(|x| x.length).sum::<f64>();
        assert!((len(WallKind::Internal) - 4.0).abs() < 1e-9);
        assert!((len(WallKind::Partition) - 9.0).abs() < 1e-9); // 4 m east + 5 m south
        assert!((len(WallKind::External) - 23.0).abs() < 1e-9); // 36 - 4 - 9
        let east: Vec<&Wall> = w.iter().filter(|x| x.edge == 1).collect();
        assert_eq!(east.len(), 2);
        assert_eq!((east[0].kind, east[1].kind), (WallKind::Internal, WallKind::Partition));
    }
}
