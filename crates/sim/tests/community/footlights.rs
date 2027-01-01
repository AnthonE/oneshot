//! The stage, side boxes and balcony form one circuit above two crossovers.
use sim::consts::{BODY_H, BODY_R, EYE, STEP};
use sim::fmath::fabs;
use sim::geom::V3;
use sim::map::{by_id, Map};

#[test]
fn the_opening_wave_is_screened() {
    let m = by_id(22).unwrap();
    let eye = |p: V3| p + V3::new(0.0, EYE, 0.0);
    assert_eq!(m.spawns.len(), 8);
    for a in m.spawns.iter().filter(|s| s.team == 0) {
        for b in m.spawns.iter().filter(|s| s.team == 1) {
            assert!(!m.clear(eye(a.pos), eye(b.pos)), "{:?} sees {:?}", a.pos, b.pos);
        }
    }
}

fn trace(m: &Map, path: &[(i32, i32)], start: f32, end: f32) {
    let mut y = start;
    for segment in path.windows(2) {
        let (x, z) = segment[0];
        let (dx, dz) = (segment[1].0 - x, segment[1].1 - z);
        let steps = 4 * (dx.abs() + dz.abs());
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let (u, v) = (x as f32 + t * dx as f32, z as f32 + t * dz as f32);
            let h = m.floor(u, v, BODY_R, y + STEP);
            assert!(fabs(h - y) <= STEP, "step at {u}, {v}: {y} to {h}");
            assert!(!m.occupied(u, v, BODY_R, h, h + BODY_H), "blocked at {u}, {v}");
            y = h;
        }
    }
    assert_eq!(y, end);
}

#[test]
fn either_aisle_leads_round_the_boxes_and_down_the_opposite_wing() {
    let m = by_id(22).unwrap();
    for d in [-1, 1] {
        let mut path = [
            (8 * d, 0),
            (8 * d, 19),
            (15 * d, 19),
            (15 * d, -10),
            (-15 * d, -10),
            (-27 * d, -10),
        ];
        trace(&m, &path, 0.0, 0.0);
        trace(&m, &path[..2], 0.0, 4.0);
        path.reverse();
        trace(&m, &path, 0.0, 0.0);
    }
}

#[test]
fn both_crossovers_stay_open_under_the_upper_loop() {
    let m = by_id(22).unwrap();
    for z in [-17, 21] {
        trace(&m, &[(-25, z), (25, z)], 0.0, 0.0);
    }
}
