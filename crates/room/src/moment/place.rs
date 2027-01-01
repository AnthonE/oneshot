//! The map as a sketch holds it: everything a body or a shot meets near the
//! kill, each shape in its own terms.

use sim::geom::{Aabb, V3};
use sim::map::Map;
use sim::solid::{Shape, Solid};

use super::json::Json;

/// How far round the two the map is kept, m: on an arena (nearly all of it),
/// on a Big Team map.
const ROUND_M: f32 = 45.0;
const ROUND_BIG_M: f32 = 75.0;
/// And round where the killer went to get there.
const PATH_M: f32 = 30.0;
/// The most heights the ground is kept as, and how far apart they may be, m,
/// before it is kept to less of the way round: past that a bank's edge is so
/// far off that people float over it.
const HEIGHTS: usize = 6_000;
const COARSE_M: f32 = 3.0;
/// Maps under snow, as they are drawn (the client's `look::mood`), besides
/// those that name such a sky: Proving Grounds, Pithead, Icefall.
const SNOWED: [u8; 3] = [0, 8, 9];

/// Whole centimetres.
pub fn cm(m: f32) -> i32 {
    (m * 100.0).round() as i32
}

/// Hundredths of a degree, 0 up to 36000, of a direction in x and z.
fn bearing(x: f32, z: f32) -> i32 {
    ((z.atan2(x).to_degrees() * 100.0).round() as i32).rem_euclid(36_000)
}

/// The part of the map kept: discs in x and z.
pub struct Round(Vec<(V3, f32)>);

impl Round {
    /// Round `two`, and round the killer's `path` to there.
    pub fn new(m: &Map, two: [V3; 2], path: &[V3]) -> Round {
        let r = if m.big() { ROUND_BIG_M } else { ROUND_M };
        let two = two.iter().map(|&p| (p, r));
        Round(two.chain(path.iter().map(|&p| (p, PATH_M))).collect())
    }

    /// Whether `p` is over it: who isn't has nothing under their feet.
    pub fn holds(&self, p: V3) -> bool {
        self.0.iter().any(|&(c, r)| (p - c).flat().len() <= r)
    }

    fn touches(&self, b: &Aabb) -> bool {
        self.0.iter().any(|&(c, r)| {
            let dx = c.x - c.x.clamp(b.min.x, b.max.x);
            let dz = c.z - c.z.clamp(b.min.z, b.max.z);
            dx * dx + dz * dz <= r * r
        })
    }

    /// The square round all of it, each disc `k` as wide: min x, min z, max x,
    /// max z.
    fn square(&self, k: f32) -> [f32; 4] {
        let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for (c, r) in self.0.iter().map(|&(c, r)| (c, r * k)) {
            b = [
                b[0].min(c.x - r),
                b[1].min(c.z - r),
                b[2].max(c.x + r),
                b[3].max(c.z + r),
            ];
        }
        b
    }
}

/// The map, as much of it as `near` keeps.
pub fn write(j: &mut Json, m: &Map, near: &Round) {
    j.open(b'{');
    j.key_num("id", m.id as i32);
    j.key_text("name", m.name);
    // No sun in it: under a roof.
    j.key_bool("indoors", m.light.sun == 0.0);
    let sky = matches!(m.light.sky, "snow" | "frost");
    j.key_bool("snow", sky || SNOWED.contains(&m.id));
    j.key("lo");
    j.row([cm(m.lo.0), cm(m.lo.1)]);
    j.key("hi");
    j.row([cm(m.hi.0), cm(m.hi.1)]);
    j.key("void");
    if m.void > f32::NEG_INFINITY {
        j.num(cm(m.void));
    } else {
        j.word("null");
    }
    j.list("boxes");
    for b in m.boxes.iter().filter(|b| near.touches(b)) {
        j.row([b.min.x, b.min.y, b.min.z, b.max.x, b.max.y, b.max.z].map(cm));
    }
    j.close(b']');
    let solids: Vec<&Solid> = m.solids.iter().filter(|s| near.touches(&s.bounds())).collect();
    j.list("rounds");
    for s in &solids {
        if let Shape::Round { x, z, r } = s.shape {
            j.row([x, z, r, s.y0, s.y1].map(cm));
        }
    }
    j.close(b']');
    j.list("hexas");
    for s in &solids {
        if let Some(c) = corners(s) {
            j.row(c.iter().flat_map(|p| [p.x, p.y, p.z]).map(cm));
        }
    }
    j.close(b']');
    j.list("profiles");
    for s in &solids {
        let ([x, z, y], [turn, sweep, half], k) = match s.shape {
            Shape::Revolve { x, z, y, sector, k } => {
                let (turn, sweep) = sector.map_or((0, 36_000), |e| {
                    let from = bearing(e.e0[0], e.e0[1]);
                    (from, (bearing(e.e1[0], e.e1[1]) - from).rem_euclid(36_000))
                });
                ([x, z, y], [turn, sweep, 0], k)
            }
            Shape::Sweep { x, z, y, c, s, l, k } => ([x, z, y], [bearing(c, s), 0, cm(l)], k),
            _ => continue,
        };
        j.open(b'[');
        j.nums([x, z, y].map(cm));
        j.nums([turn, sweep, half]);
        j.row(k.iter().flat_map(|k| k.map(cm)));
        j.close(b']');
    }
    j.close(b']');
    j.key("ground");
    ground(j, m, near);
    j.close(b'}');
}

/// A turned box's or a ramp's corners: its bottom's four, then its top's, the
/// same way round.
fn corners(s: &Solid) -> Option<[V3; 8]> {
    // Each corner in x and z, and the top over it.
    let four: [(f32, f32, f32); 4] = match s.shape {
        Shape::Turned { x, z, hx, hz, c, s: sn } => {
            [(-hx, -hz), (hx, -hz), (hx, hz), (-hx, hz)].map(|(u, v)| (x + u * c - v * sn, z + u * sn + v * c, s.y1))
        }
        Shape::Ramp {
            x0,
            z0,
            x1,
            z1,
            dir,
            low,
            high,
        } => {
            // The way up: 0 +x, 1 -x, 2 +z, 3 -z.
            let top = |far_x: bool, far_z: bool| match (dir, far_x, far_z) {
                (0, true, _) | (1, false, _) | (2, _, true) | (3, _, false) => high,
                _ => low,
            };
            [
                (x0, z0, top(false, false)),
                (x1, z0, top(true, false)),
                (x1, z1, top(true, true)),
                (x0, z1, top(false, true)),
            ]
        }
        _ => return None,
    };
    Some(core::array::from_fn(|i| {
        let (x, z, top) = four[i % 4];
        V3::new(x, if i < 4 { s.y0 } else { top }, z)
    }))
}

/// The terrain's heights round there, coarse enough to be few; `null` where
/// the ground is flat at 0.
fn ground(j: &mut Json, m: &Map, near: &Round) {
    let def = sim::maps::ALL.iter().find(|d| d.id == m.id);
    let (Some(d), Some(t)) = (def.and_then(|d| d.terrain.as_ref()), &m.terrain) else {
        return j.word("null");
    };
    // The vertices round the square, an axis: the first, and how many cells.
    let span = |lo: f32, hi: f32, from: f32, n: u16| {
        let last = (n - 1) as f32;
        let i0 = ((lo - from) / d.cell).floor().clamp(0.0, last - 1.0);
        let i1 = ((hi - from) / d.cell).ceil().clamp(i0 + 1.0, last);
        (i0 as usize, (i1 - i0) as usize)
    };
    let laid = |k: f32| {
        let b = near.square(k);
        let (i0, cx) = span(b[0], b[2], d.x0, d.nx);
        let (k0, cz) = span(b[1], b[3], d.z0, d.nz);
        let count = |step: usize| (cx / step + 1, cz / step + 1);
        let step = (1..).find(|&n| count(n).0 * count(n).1 <= HEIGHTS).unwrap_or(1);
        (i0, k0, step, count(step))
    };
    let fine = [1.0, 0.8]
        .map(laid)
        .into_iter()
        .find(|l| l.2 as f32 * d.cell <= COARSE_M);
    let (i0, k0, step, (nx, nz)) = fine.unwrap_or_else(|| laid(0.6));
    let x = |i: usize| d.x0 + (i0 + i * step) as f32 * d.cell;
    let z = |k: usize| d.z0 + (k0 + k * step) as f32 * d.cell;
    j.open(b'{');
    j.key_num("x", cm(x(0)));
    j.key_num("z", cm(z(0)));
    j.key_num("step", cm(d.cell * step as f32));
    j.key_num("nx", nx as i32);
    j.key_num("nz", nz as i32);
    j.key("h");
    j.row(
        (0..nz)
            .flat_map(|k| (0..nx).map(move |i| (i, k)))
            .map(|(i, k)| cm(t.height(x(i), z(k)).unwrap_or(0.0))),
    );
    j.close(b'}');
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn row(v: &Value) -> Vec<f32> {
        v.as_array()
            .expect("a list")
            .iter()
            .filter_map(|n| Some(n.as_f64()? as f32 / 100.0))
            .collect()
    }

    /// What stands over (x, z) by the sketch alone, as a reader has it: each
    /// shape's bottom and top there.
    fn spans(map: &Value, x: f32, z: f32) -> Vec<(f32, f32)> {
        let mut out = Vec::new();
        let list = |k: &str| map[k].as_array().expect("a list").clone();
        for b in list("boxes").iter().map(row) {
            if x > b[0] && x < b[3] && z > b[2] && z < b[5] {
                out.push((b[1], b[4]));
            }
        }
        for r in list("rounds").iter().map(row) {
            if (x - r[0]).hypot(z - r[1]) < r[2] {
                out.push((r[3], r[4]));
            }
        }
        for h in list("hexas").iter().map(row) {
            let c = |i: usize| (h[3 * i], h[3 * i + 1], h[3 * i + 2]);
            let inside = (0..4).all(|i| {
                let (a, b) = (c(i), c((i + 1) % 4));
                (b.0 - a.0) * (z - a.2) - (b.2 - a.2) * (x - a.0) > 0.0
            });
            if inside {
                // The top's plane, by its first corner and the two beside it.
                let (o, u, v) = (c(4), c(5), c(7));
                let (ux, uz, vx, vz) = (u.0 - o.0, u.2 - o.2, v.0 - o.0, v.2 - o.2);
                let d = ux * vz - uz * vx;
                let (dx, dz) = (x - o.0, z - o.2);
                let (p, q) = ((dx * vz - dz * vx) / d, (ux * dz - uz * dx) / d);
                out.push((c(0).1, o.1 + p * (u.1 - o.1) + q * (v.1 - o.1)));
            }
        }
        for p in list("profiles") {
            let (n, k) = (row(&p), row(&p[6]));
            let (dx, dz) = (x - n[0], z - n[1]);
            let (turn, sweep, half) = (n[3], n[4], n[5]);
            let s = if half > 0.0 {
                let (sn, cs) = turn.to_radians().sin_cos();
                if (dx * cs + dz * sn).abs() > half {
                    continue;
                }
                dz * cs - dx * sn
            } else {
                if (dz.atan2(dx).to_degrees() - turn).rem_euclid(360.0) > sweep {
                    continue;
                }
                dx.hypot(dz)
            };
            for w in k.chunks_exact(3).collect::<Vec<_>>().windows(2) {
                let (a, b) = (w[0], w[1]);
                if s >= a[0] && s < b[0] {
                    let u = (s - a[0]) / (b[0] - a[0]);
                    out.push((n[2] + a[1] + (b[1] - a[1]) * u, n[2] + a[2] + (b[2] - a[2]) * u));
                }
            }
        }
        out
    }

    fn ground_at(map: &Value, x: f32, z: f32) -> f32 {
        let g = &map["ground"];
        if g.is_null() {
            return 0.0;
        }
        let m = |k: &str| g[k].as_f64().expect("a number") as f32 / 100.0;
        let (nx, step) = (g["nx"].as_u64().expect("nx") as usize, m("step"));
        let (u, v) = ((x - m("x")) / step, (z - m("z")) / step);
        let (i, k) = (u as usize, v as usize);
        let h = |i: usize, k: usize| g["h"][k * nx + i].as_f64().expect("a height") as f32 / 100.0;
        let (u, v) = (u - i as f32, v - k as f32);
        // The sim's own two triangles a cell.
        if u >= v {
            h(i, k) + (h(i + 1, k) - h(i, k)) * u + (h(i + 1, k + 1) - h(i + 1, k)) * v
        } else {
            h(i, k) + (h(i + 1, k + 1) - h(i, k + 1)) * u + (h(i, k + 1) - h(i, k)) * v
        }
    }

    /// Every map there is: a line dropped from anywhere meets the sketch where
    /// it meets the map.
    #[test]
    fn a_map_s_sketch_is_the_map_wherever_a_line_is_dropped() {
        for m in sim::maps::ALL.iter().map(|d| d.build()) {
            let c = V3::new((m.lo.0 + m.hi.0) * 0.5, 0.0, (m.lo.1 + m.hi.1) * 0.5);
            let s = m.spawns[0].pos;
            let out = s + (c - s) * (30.0 / (c - s).len()).min(1.0);
            for two in [[c, c], [s, out]] {
                let mut j = Json::default();
                write(&mut j, &m, &Round::new(&m, two, &[]));
                let v: Value = serde_json::from_slice(&j.0).expect("JSON");
                assert_eq!(v["void"].is_null(), m.void == f32::NEG_INFINITY);
                let step = v["ground"]["step"].as_f64().map_or(0.0, |s| s as f32 / 100.0);
                let r = if m.big() { 40.0f32 } else { 25.0 };
                let (mut n, mut off) = (0, 0);
                for k in 0..4_000 {
                    // Off any grid the maps are drawn on.
                    let a = k as f32 * 2.399_963;
                    let far = r * (k as f32 / 4_000.0).sqrt();
                    let (x, z) = (two[k % 2].x + far * a.cos(), two[k % 2].z + far * a.sin());
                    if x < m.lo.0 || x > m.hi.0 || z < m.lo.1 || z > m.hi.1 {
                        continue;
                    }
                    let from = [30.0, 9.3, 6.1, 2.9, 1.1][k % 5] + m.ground(x, z).max(-5.0);
                    let floor = ground_at(&v, x, z);
                    let tops = spans(&v, x, z)
                        .into_iter()
                        .filter(|s| s.0 < from)
                        .map(|s| s.1.min(from));
                    let is = from - m.ray(V3::new(x, from, z), V3::new(0.0, -1.0, 0.0), 200.0);
                    n += 1;
                    // Coarser ground is off by as much as it bends between.
                    off += ((tops.fold(floor, f32::max) - is).abs() > 0.03 + step * 0.05) as u32;
                }
                println!("{}: {} B, step {step}, {off} of {n} off", m.name, j.0.len());
                assert!(
                    n > 1_000 && off * 100 <= n,
                    "{}: {off} of {n} lines land elsewhere",
                    m.name
                );
            }
        }
    }
}
