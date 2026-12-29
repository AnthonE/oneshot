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
/// The most heights the ground is kept as.
const HEIGHTS: usize = 6_000;
/// Maps under snow, as they are drawn (the client's `look::mood`): Proving
/// Grounds, Pithead, Icefall.
const SNOWED: [u8; 3] = [0, 8, 9];

/// Whole centimetres.
pub fn cm(m: f32) -> i32 {
    (m * 100.0).round() as i32
}

/// Hundredths of a degree, 0 up to 36000, of a direction in x and z.
fn bearing(x: f32, z: f32) -> i32 {
    ((z.atan2(x).to_degrees() * 100.0).round() as i32).rem_euclid(36_000)
}

/// What is kept: discs in x and z.
struct Round(Vec<(V3, f32)>);

impl Round {
    fn touches(&self, b: &Aabb) -> bool {
        self.0.iter().any(|&(c, r)| {
            let dx = c.x - c.x.clamp(b.min.x, b.max.x);
            let dz = c.z - c.z.clamp(b.min.z, b.max.z);
            dx * dx + dz * dz <= r * r
        })
    }

    /// The square round all of it: min x, min z, max x, max z.
    fn square(&self) -> [f32; 4] {
        let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for &(c, r) in &self.0 {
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

/// `m` round `two`, and round the killer's `path` there.
pub fn write(j: &mut Json, m: &Map, two: [V3; 2], path: &[V3]) {
    let r = if m.big() { ROUND_BIG_M } else { ROUND_M };
    let near = Round(
        two.iter()
            .map(|&p| (p, r))
            .chain(path.iter().map(|&p| (p, PATH_M)))
            .collect(),
    );
    j.open(b'{');
    j.key_num("id", m.id as i32);
    j.key_text("name", m.name);
    // No sun in it: under a roof.
    j.key_bool("indoors", m.light.sun == 0.0);
    j.key_bool("snow", SNOWED.contains(&m.id));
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
    ground(j, m, near.square());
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

/// The terrain's heights over the square `b`, coarse enough to be few; `null`
/// where the ground is flat at 0.
fn ground(j: &mut Json, m: &Map, b: [f32; 4]) {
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
    let (i0, cx) = span(b[0], b[2], d.x0, d.nx);
    let (k0, cz) = span(b[1], b[3], d.z0, d.nz);
    let count = |step: usize| (cx / step + 1, cz / step + 1);
    let mut step = 1;
    while count(step).0 * count(step).1 > HEIGHTS {
        step += 1;
    }
    let (nx, nz) = count(step);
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
