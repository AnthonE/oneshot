//! Sunmill's two ways across the field, and the opening lines of sight.
use sim::consts::{BODY_R, EYE, TICK_HZ};
use sim::geom::V3;
use sim::input::Input;
use sim::map::by_id;
use sim::movement::{step, Body};

#[test]
fn sunmill_screens_the_teams_and_keeps_the_two_truck_lanes_open() {
    let m = by_id(11).unwrap();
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
    for x in -56..=56 {
        for z in [-43.0, 43.0] {
            assert!(!m.occupied(x as f32, z, 2.5, 0.0, 4.0), "lane blocked at {x}, {z}");
        }
    }
}

#[test]
fn sunmill_launchers_put_both_sides_on_their_collector() {
    let m = by_id(11).unwrap();
    assert_eq!(m.launchers.len(), 2);
    for l in &m.launchers {
        let mid = (l.area.min + l.area.max) * 0.5;
        let mut b = Body {
            pos: V3::new(mid.x, m.floor(mid.x, mid.z, BODY_R, l.area.max.y), mid.z),
            vel: V3::new(0.0, 0.0, 0.0),
            grounded: true,
            crouched: false,
            duck: 0,
        };
        let side = if mid.x < 0.0 { -1.0 } else { 1.0 };
        step(&mut b, &Input::default(), &m);
        assert!(!b.grounded);
        for _ in 0..4 * TICK_HZ {
            step(&mut b, &Input::default(), &m);
            if b.grounded {
                break;
            }
        }
        let mark = V3::new(14.0 * side, 5.0, 13.0 * side);
        assert!(b.grounded && (b.pos - mark).len() < 2.0, "landed at {:?}", b.pos);
    }
}
