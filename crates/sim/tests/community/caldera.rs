//! Trucks take the viaducts. Fighters can cross above or below the drill.
use sim::consts::{BODY_H, BODY_R, EYE, STEP, TICK_HZ, VEH_HEALTH};
use sim::fmath::fabs;
use sim::geom::V3;
use sim::input::Input;
use sim::map::by_id;
use sim::movement::{step, Body};
use sim::vehicle::{Vehicle, TRUCK};

#[test]
fn the_shelters_screen_all_sixteen_starts() {
    let m = by_id(19).unwrap();
    let eye = |p: V3| p + V3::new(0.0, EYE, 0.0);
    assert_eq!(m.spawns.len(), 16);
    for a in m.spawns.iter().filter(|s| s.team == 0) {
        for b in m.spawns.iter().filter(|s| s.team == 1) {
            assert!(!m.clear(eye(a.pos), eye(b.pos)), "{:?} sees {:?}", a.pos, b.pos);
        }
    }
}

#[test]
fn each_truck_can_drive_across_to_the_far_rim() {
    let m = by_id(19).unwrap();
    let mut n = 0;
    for d in m.vehicles.iter().filter(|d| d.kind == TRUCK) {
        let mut v = Vehicle {
            active: true,
            grounded: true,
            pos: d.pos,
            yaw: d.yaw,
            health: VEH_HEALTH,
            ..Default::default()
        };
        for _ in 0..TICK_HZ * 9 {
            v.step_local(
                &Input {
                    mz: 127,
                    ..Input::default()
                },
                &m,
            );
            assert!(v.pos.y > 5.8, "lost the road at {:?}", v.pos);
            if d.pos.x * v.pos.x < 0.0 && fabs(v.pos.x) > 34.0 {
                break;
            }
        }
        assert!(
            d.pos.x * v.pos.x < 0.0 && fabs(v.pos.x) > 34.0,
            "stopped at {:?}",
            v.pos
        );
        n += 1;
    }
    assert_eq!(n, 4);
}

#[test]
fn the_service_walk_is_continuous_and_both_bay_launchers_clear_the_gap() {
    let m = by_id(19).unwrap();
    for i in -140..=140 {
        let x = i as f32 * 0.25;
        assert_eq!(m.floor(x, 0.0, BODY_R, 6.5), 6.0);
        assert!(!m.occupied(x, 0.0, BODY_R, 6.0, 6.0 + BODY_H));
    }
    assert_eq!(m.launchers.len(), 2);
    for l in &m.launchers {
        let p = (l.area.min + l.area.max) * 0.5;
        let side = if p.z < 0.0 { -1.0 } else { 1.0 };
        assert!(m.floor(0.0, 13.25 * side, BODY_R, 6.5) < 0.0);
        let mut body = Body {
            pos: V3::new(p.x, 6.0, p.z),
            vel: V3::ZERO,
            grounded: true,
            crouched: false,
            duck: 0,
        };
        let input = Input::default();
        step(&mut body, &input, &m);
        assert!(!body.grounded);
        for _ in 0..3 * TICK_HZ {
            step(&mut body, &input, &m);
            if body.grounded {
                break;
            }
        }
        assert!(
            body.grounded && (body.pos - V3::new(0.0, 6.0, 8.0 * side)).len() < 1.5,
            "landed at {:?}",
            body.pos
        );
    }
}

#[test]
fn both_lower_routes_climb_back_to_the_rim() {
    let m = by_id(19).unwrap();
    for z in [-10.0, 10.0] {
        let mut y = 6.0;
        for i in -128..=128 {
            let x = i as f32 * 0.25;
            let h = m.floor(x, z, BODY_R, y + STEP);
            assert!(fabs(h - y) <= STEP, "step at {x}, {z}: {y} to {h}");
            assert!(!m.occupied(x, z, BODY_R, h, h + BODY_H), "blocked at {x}, {z}");
            if i == 0 {
                assert!(h < 0.0);
            }
            y = h;
        }
        assert_eq!(y, 6.0);
    }
}
