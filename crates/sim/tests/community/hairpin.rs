//! A full lap, the two levels at the crossing, and the pit garages.
use sim::consts::{EYE, TICK_HZ, VEH_HEALTH};
use sim::fmath::fabs;
use sim::geom::V3;
use sim::input::Input;
use sim::map::by_id;
use sim::vehicle::{Vehicle, TRUCK};

#[test]
fn the_pits_screen_both_grids() {
    let m = by_id(17).unwrap();
    let eye = |p: V3| p + V3::new(0.0, EYE, 0.0);
    assert_eq!(m.spawns.len(), 16);
    for a in m.spawns.iter().filter(|s| s.team == 0) {
        for b in m.spawns.iter().filter(|s| s.team == 1) {
            assert!(!m.clear(eye(a.pos), eye(b.pos)), "{:?} sees {:?}", a.pos, b.pos);
        }
    }
}

#[test]
fn trucks_cross_over_and_under_the_flying_straight() {
    let m = by_id(17).unwrap();
    for z in -36..=36 {
        assert!(!m.occupied(0.0, z as f32, 2.1, 0.0, 3.5), "underpass blocked at {z}");
    }
    let mut crossed = 0;
    for d in m.vehicles.iter().filter(|d| d.kind == TRUCK && d.pos.z == 0.0) {
        let mut truck = Vehicle {
            active: true,
            grounded: true,
            pos: d.pos,
            yaw: d.yaw,
            health: VEH_HEALTH,
            ..Default::default()
        };
        let mut on_top = false;
        for _ in 0..TICK_HZ * 8 {
            truck.step_local(
                &Input {
                    mz: 127,
                    ..Input::default()
                },
                &m,
            );
            on_top |= fabs(truck.pos.x) < 3.0 && truck.pos.y >= 5.9;
            if truck.pos.x * d.pos.x < 0.0 && fabs(truck.pos.x) > 30.0 {
                break;
            }
        }
        assert!(
            on_top && truck.pos.x * d.pos.x < 0.0 && fabs(truck.pos.x) > 30.0,
            "stopped at {:?}",
            truck.pos
        );
        crossed += 1;
    }
    assert_eq!(crossed, 2);
}

#[test]
fn both_outside_trucks_can_complete_a_lap() {
    let m = by_id(17).unwrap();
    let mut laps = 0;
    for d in m.vehicles.iter().filter(|d| d.kind == TRUCK && fabs(d.pos.z) > 30.0) {
        let mut truck = Vehicle {
            active: true,
            grounded: true,
            pos: d.pos,
            yaw: d.yaw,
            health: VEH_HEALTH,
            ..Default::default()
        };
        let sign = if d.pos.x < 0.0 { 1.0 } else { -1.0 };
        for (x, z) in [
            (35.0, -36.0),
            (47.0, -33.0),
            (54.0, -23.0),
            (55.0, 18.0),
            (50.0, 30.0),
            (40.0, 36.0),
            (-36.0, 36.0),
            (-49.0, 31.0),
            (-55.0, 19.0),
            (-55.0, -19.0),
            (-49.0, -32.0),
            (-40.0, -36.0),
        ] {
            let goal = V3::new(x * sign, 0.0, z * sign);
            let mut ticks = 0;
            while (goal - truck.pos).flat().len() > 5.0 {
                let to = (goal - truck.pos).flat();
                let (nose, _) = truck.axes();
                let turn = (3.0 * (nose.x * to.z - nose.z * to.x) / to.len()).clamp(-1.0, 1.0);
                let throttle = if fabs(turn) > 0.65 || to.len() < 16.0 { 55 } else { 114 };
                truck.step_local(
                    &Input {
                        mx: (turn * 127.0) as i8,
                        mz: throttle,
                        ..Input::default()
                    },
                    &m,
                );
                ticks += 1;
                assert!(ticks < TICK_HZ * 14, "toward {goal:?} at {:?}", truck.pos);
            }
        }
        laps += 1;
    }
    assert_eq!(laps, 2);
}
