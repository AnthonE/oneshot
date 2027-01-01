//! Each dispatch gate has a landing clear of the masts. The runways
//! carry trucks both ways and the launch apron has room to take off.
use sim::consts::{BODY_R, EYE, FLY_CEIL, TICK_HZ, VEH_HEALTH};
use sim::fmath::fabs;
use sim::geom::V3;
use sim::input::Input;
use sim::map::by_id;
use sim::movement::{step, Body};
use sim::vehicle::{Vehicle, FLIER, TRUCK};

#[test]
fn the_opening_wave_is_screened() {
    let m = by_id(21).unwrap();
    let eye = |p: V3| p + V3::new(0.0, EYE, 0.0);
    assert_eq!(m.spawns.len(), 16);
    for a in m.spawns.iter().filter(|s| s.team == 0) {
        for b in m.spawns.iter().filter(|s| s.team == 1) {
            assert!(!m.clear(eye(a.pos), eye(b.pos)), "{:?} sees {:?}", a.pos, b.pos);
        }
    }
}

#[test]
fn at_least_half_the_starts_are_hidden_from_a_raider_at_the_flag() {
    let m = by_id(21).unwrap();
    let up = V3::new(0.0, EYE, 0.0);
    for (team, flag) in m.flags.unwrap().into_iter().enumerate() {
        for dx in [-2.0, 0.0, 2.0] {
            for dz in [-2.0, 0.0, 2.0] {
                let eye = flag + V3::new(dx, EYE, dz);
                let hidden = m
                    .spawns
                    .iter()
                    .filter(|s| s.team as usize == team && !m.clear(eye, s.pos + up))
                    .count();
                assert!(hidden >= 4, "team {team}, {hidden} starts hidden from {eye:?}");
            }
        }
    }
}

#[test]
fn all_dispatch_gates_land_in_their_lanes() {
    let m = by_id(21).unwrap();
    assert_eq!(m.launchers.len(), 6);
    for l in &m.launchers {
        let p = (l.area.min + l.area.max) * 0.5;
        let mut b = Body {
            pos: V3::new(p.x, m.floor(p.x, p.z, BODY_R, l.area.max.y), p.z),
            grounded: true,
            ..Body::default()
        };
        let x = if p.z == 0.0 { 14.0 } else { 13.0 };
        let z = if p.z == 0.0 {
            0.0
        } else if p.z < 0.0 {
            -23.0
        } else {
            23.0
        };
        let mark = V3::new(if p.x < 0.0 { -x } else { x }, 0.0, z);
        let idle = Input::default();
        step(&mut b, &idle, &m);
        assert!(!b.grounded);
        for _ in 0..5 * TICK_HZ {
            step(&mut b, &idle, &m);
            if b.grounded {
                break;
            }
        }
        assert!(
            b.grounded && (b.pos - mark).len() < 1.5,
            "from {p:?} to {:?}, expected {mark:?}",
            b.pos
        );
    }
}

#[test]
fn both_aircraft_lift_clear_and_each_truck_can_cross() {
    let m = by_id(21).unwrap();
    let mut counts = (0, 0);
    for d in m.vehicles.iter().filter(|v| v.kind == TRUCK || v.kind == FLIER) {
        let mut v = Vehicle {
            active: true,
            kind: d.kind,
            pos: d.pos,
            yaw: d.yaw,
            grounded: true,
            health: VEH_HEALTH,
            ..Vehicle::default()
        };
        let flying = v.kind == FLIER;
        let input = Input {
            mz: 127,
            yaw: d.yaw,
            pitch: if flying { 3100 } else { 0 },
            ..Input::default()
        };
        for _ in 0..10 * TICK_HZ {
            v.step_local(&input, &m);
            if fabs(v.pos.x - d.pos.x) > 110.0 {
                break;
            }
        }
        assert!(
            v.pos.x * d.pos.x < 0.0 && fabs(v.pos.x) > 40.0,
            "stopped at {:?}",
            v.pos
        );
        if flying {
            assert!(v.pos.y > 12.0 && v.pos.y <= FLY_CEIL, "height {}", v.pos.y);
            counts.0 += 1;
        } else {
            assert!(fabs(v.pos.z - d.pos.z) < 1.0);
            counts.1 += 1;
        }
    }
    assert_eq!(counts, (2, 4));
}

#[test]
fn the_rim_rises_past_the_flight_ceiling() {
    let m = by_id(21).unwrap();
    for x in -104..=104 {
        for z in [-72.0, 72.0] {
            assert!(m.ground(x as f32, z) > FLY_CEIL);
        }
    }
    for z in -72..=72 {
        for x in [-104.0, 104.0] {
            assert!(m.ground(x, z as f32) > FLY_CEIL);
        }
    }
}
