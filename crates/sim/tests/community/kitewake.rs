//! Keep each of the three flag routes open and the water between them lethal.
use sim::consts::{BODY_H, BODY_R, EYE, STEP};
use sim::geom::V3;
use sim::map::by_id;

#[test]
fn the_lockers_screen_both_crews() {
    let m = by_id(14).unwrap();
    let eye = |p: V3| V3::new(p.x, p.y + EYE, p.z);
    for red in m.spawns.iter().filter(|s| s.team == 0) {
        for blue in m.spawns.iter().filter(|s| s.team == 1) {
            assert!(
                !m.clear(eye(red.pos), eye(blue.pos)),
                "{:?} sees {:?}",
                red.pos,
                blue.pos
            );
        }
    }
    for f in m.flags.unwrap() {
        assert_eq!(m.floor(f.x, f.z, BODY_R, f.y + STEP), f.y);
        assert!(!m.over_void(f.x, f.z, f.y));
        assert!(!m.occupied(f.x, f.z, BODY_R, f.y, f.y + BODY_H));
    }
}

#[test]
fn three_crossings_with_open_water_between_them() {
    let m = by_id(14).unwrap();
    for (z, top) in [(-15.0, 5.0), (2.0, 2.0), (14.0, 2.0)] {
        for side in [-1.0, 1.0] {
            let mut y = 2.0;
            for i in -80..=80 {
                let x = side * i as f32 * 0.25;
                // Enter the market between the crates, then pass the stalls on the south side.
                let z = if z == 2.0 {
                    (14.0 - sim::fmath::fabs(x)).clamp(0.0, 2.0)
                } else {
                    z
                };
                let h = m.floor(x, z, BODY_R, y + STEP);
                assert!(
                    sim::fmath::fabs(h - y) <= STEP && !m.lost_floor(x, z, h),
                    "gap at {x}, {z}"
                );
                assert!(!m.occupied(x, z, BODY_R, h, h + BODY_H), "blocked at {x}, {z}");
                if i == 0 {
                    assert_eq!(h, top);
                }
                y = h;
            }
            assert_eq!(y, 2.0);
        }
    }
    for z in [-9.0, 8.0] {
        assert!(m.over_void(0.0, z, 2.0));
    }
}
