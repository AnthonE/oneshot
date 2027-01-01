//! Both trains are playable inside and on top. Keep the routes between them open.
use sim::consts::{BODY_H, BODY_R, EYE, STEP};
use sim::geom::V3;
use sim::map::by_id;

#[test]
fn dispatch_screens_the_starts_and_keeps_the_flags_clear() {
    let m = by_id(18).unwrap();
    let eye = |p: V3| p + V3::new(0.0, EYE, 0.0);
    for a in m.spawns.iter().filter(|s| s.team == 0) {
        for b in m.spawns.iter().filter(|s| s.team == 1) {
            assert!(!m.clear(eye(a.pos), eye(b.pos)), "{:?} sees {:?}", a.pos, b.pos);
        }
    }
    for f in m.flags.unwrap() {
        assert_eq!(m.floor(f.x, f.z, BODY_R, f.y + STEP), f.y);
        assert!(!m.occupied(f.x, f.z, BODY_R, f.y, f.y + BODY_H));
    }
}

#[test]
fn a_carrier_can_pass_through_both_cars_in_three_places() {
    let m = by_id(18).unwrap();
    for z in [-8.5, 0.0, 8.5] {
        for i in -80..=80 {
            let x = i as f32 * 0.25;
            assert_eq!(m.floor(x, z, BODY_R, STEP), 0.0);
            assert!(!m.occupied(x, z, BODY_R, 0.0, BODY_H), "blocked at {x}, {z}");
        }
    }
}

#[test]
fn either_tail_ramp_leads_to_the_signal_bridge() {
    let m = by_id(18).unwrap();
    for side in [-1.0, 1.0] {
        let along = (-100..=0).map(|i| (-11.5 * side, i as f32 * 0.25 * side));
        let across = (-46..=46).map(|i| (i as f32 * 0.25 * side, 0.0));
        let mut y = 0.0;
        for (x, z) in along.chain(across) {
            let h = m.floor(x, z, BODY_R, y + STEP);
            assert!(h >= y && h <= y + STEP, "step at {x}, {z}: {y} to {h}");
            assert!(!m.occupied(x, z, BODY_R, h, h + BODY_H), "blocked at {x}, {z}");
            y = h;
        }
        assert_eq!(y, 4.0);
    }
}
