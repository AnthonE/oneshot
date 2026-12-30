//! Keep the kiln's drive-through and the two routes up its roof usable.
use sim::consts::{BODY_H, BODY_R, EYE, STEP};
use sim::geom::V3;
use sim::input::Input;
use sim::map::by_id;
use sim::movement::{step, Body};

#[test]
fn both_launchers_land_short_of_the_kiln_mouth() {
    let m = by_id(13).unwrap();
    assert_eq!(m.launchers.len(), 2);
    for pad in &m.launchers {
        let center = (pad.area.min + pad.area.max) * 0.5;
        let mut body = Body {
            pos: V3::new(center.x, 0.0, center.z),
            vel: V3::ZERO,
            grounded: true,
            crouched: false,
            duck: 0,
        };
        let input = Input::default();
        step(&mut body, &input, &m);
        assert!(!body.grounded);
        for _ in 0..3 * sim::consts::TICK_HZ {
            step(&mut body, &input, &m);
            if body.grounded {
                break;
            }
        }
        let x = if center.x < 0.0 { -14.0 } else { 14.0 };
        assert!(
            body.grounded && (body.pos - V3::new(x, 0.0, 0.0)).len() < 1.5,
            "landed at {:?}",
            body.pos
        );
    }
}

#[test]
fn both_banks_of_sheds_screen_the_opening() {
    let m = by_id(13).unwrap();
    let eye = |p: V3| V3::new(p.x, p.y + EYE, p.z);
    assert_eq!(m.spawns.len(), 16);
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
}

#[test]
fn the_kiln_has_a_road_below_and_two_walks_to_its_roof() {
    let m = by_id(13).unwrap();
    for x in -54..=54 {
        assert!(!m.occupied(x as f32, 0.0, 2.2, 0.0, 4.0), "road blocked at {x}");
    }
    for side in [-1.0, 1.0] {
        let mut y = 0.0;
        for i in 0..=108 {
            let z = side * (27.0 - i as f32 * 0.25);
            let h = m.floor(0.0, z, BODY_R, y + STEP);
            assert!(h >= y && h <= y + STEP, "step at {z}: {y} to {h}");
            assert!(!m.occupied(0.0, z, BODY_R, h, h + BODY_H), "blocked at {z}");
            y = h;
        }
        assert_eq!(y, 6.0);
    }
}
