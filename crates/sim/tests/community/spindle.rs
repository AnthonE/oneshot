//! The spindle is open in the middle. Both upper looms have a lift and a walk.
use sim::consts::{BODY_H, BODY_R, EYE, STEP, TICK_HZ};
use sim::geom::V3;
use sim::input::Input;
use sim::map::by_id;
use sim::movement::{step, Body};

#[test]
fn the_lockers_screen_all_starts() {
    let m = by_id(16).unwrap();
    let eye = |p: V3| p + V3::new(0.0, EYE, 0.0);
    for a in m.spawns.iter().filter(|s| s.team == 0) {
        for b in m.spawns.iter().filter(|s| s.team == 1) {
            assert!(!m.clear(eye(a.pos), eye(b.pos)), "{:?} sees {:?}", a.pos, b.pos);
        }
    }
}

#[test]
fn both_belts_climb_to_the_looms_and_the_eye_is_open() {
    let m = by_id(16).unwrap();
    assert_eq!(m.floor(0.0, 0.0, BODY_R, 8.0), 0.0);
    assert!(!m.occupied(0.0, 0.0, 2.5, 0.0, 8.0));
    for side in [-1.0, 1.0] {
        let mut y = 0.0;
        let first = (-80..=0).map(|i| (side * i as f32 * 0.25, -21.0 * side));
        let turn = (-84..=-76).map(|i| (0.0, side * i as f32 * 0.25));
        let across = (0..=60).map(|i| (side * i as f32 * 0.25, -19.0 * side));
        let up = (-76..=0).map(|i| (15.0 * side, side * i as f32 * 0.25));
        for (x, z) in first.chain(turn).chain(across).chain(up) {
            let h = m.floor(x, z, BODY_R, y + STEP);
            assert!(h >= y && h <= y + STEP, "step at {x}, {z}: {y} to {h}");
            assert!(!m.occupied(x, z, BODY_R, h, h + BODY_H), "blocked at {x}, {z}");
            y = h;
        }
        assert_eq!(y, 7.0);
        for i in 20..=76 {
            let z = side * i as f32 * 0.25;
            assert_eq!(m.floor(0.0, z, BODY_R, 4.0), 3.5);
            assert!(!m.occupied(0.0, z, BODY_R, 3.5, 3.5 + BODY_H));
        }
    }
}

#[test]
fn both_lifts_land_on_the_high_floor() {
    let m = by_id(16).unwrap();
    assert_eq!(m.launchers.len(), 2);
    for l in &m.launchers {
        let p = (l.area.min + l.area.max) * 0.5;
        // Starting nearest the ledge used to clip the lip on the way up.
        for dx in [-1.0, 0.0, 1.0] {
            let mut b = Body {
                pos: V3::new(p.x + dx, 0.0, p.z),
                vel: V3::ZERO,
                grounded: true,
                crouched: false,
                duck: 0,
            };
            let input = Input::default();
            step(&mut b, &input, &m);
            assert!(!b.grounded);
            for _ in 0..4 * TICK_HZ {
                step(&mut b, &input, &m);
                if b.grounded {
                    break;
                }
            }
            let mark = V3::new(if p.x < 0.0 { -16.0 } else { 16.0 }, 7.0, 0.0) + V3::new(dx, 0.0, 0.0);
            assert!(
                b.grounded && (b.pos - mark).len() < 1.0,
                "landing {:?}, expected {mark:?}",
                b.pos
            );
        }
    }
}
