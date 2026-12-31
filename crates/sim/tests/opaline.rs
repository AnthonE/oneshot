//! Four walkable banks meet in the spring. The dry route round it stays open.
use sim::consts::{BODY_H, BODY_R, EYE, STEP};
use sim::fmath::fabs;
use sim::geom::V3;
use sim::map::by_id;

#[test]
fn the_lockers_screen_the_first_wave() {
    let m = by_id(20).unwrap();
    assert_eq!(m.spawns.len(), 8);
    let eye = |p: V3| p + V3::new(0.0, EYE, 0.0);
    for a in m.spawns.iter().filter(|s| s.team == 0) {
        for b in m.spawns.iter().filter(|s| s.team == 1) {
            assert!(!m.clear(eye(a.pos), eye(b.pos)), "{:?} sees {:?}", a.pos, b.pos);
        }
    }
}

#[test]
fn all_four_banks_reach_the_camo_and_climb_back_out() {
    let m = by_id(20).unwrap();
    let spring = m.pads.iter().find(|p| p.pos.x == 0.0 && p.pos.z == 0.0).unwrap();
    assert!(spring.pos.y > m.light.sea && m.ground(0.0, 0.0) < m.light.sea);
    for (dx, dz) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
        let mut y = spring.pos.y;
        for i in (0..=64).chain((0..64).rev()) {
            let d = i as f32 * 0.25;
            let (x, z) = (dx * d, dz * d);
            let h = m.floor(x, z, BODY_R, y + STEP);
            assert!(fabs(h - y) <= STEP, "step at {x}, {z}: {y} to {h}");
            assert!(!m.occupied(x, z, BODY_R, h, h + BODY_H), "blocked at {x}, {z}");
            if i == 64 {
                assert!(h > 3.5);
            }
            y = h;
        }
        assert_eq!(y, spring.pos.y);
    }
}

#[test]
fn both_dry_walks_connect_the_sides() {
    let m = by_id(20).unwrap();
    for z in [-17.5, 17.5] {
        for i in -100..=100 {
            let x = i as f32 * 0.25;
            let y = m.ground(x, z);
            assert!(
                y > m.light.sea && !m.occupied(x, z, BODY_R, y, y + BODY_H),
                "blocked at {x}, {z}"
            );
        }
    }
}
