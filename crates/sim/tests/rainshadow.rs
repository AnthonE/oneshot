//! The airfield must be open overhead but the valley must contain both fliers.
use sim::consts::{EYE, FLY_CEIL, FLY_H, FLY_HALF_W, TICK_HZ};
use sim::geom::V3;
use sim::input::Input;
use sim::map::by_id;
use sim::movement::{step, Body};

#[test]
fn two_clear_takeoffs_below_the_rim() {
    let m = by_id(15).unwrap();
    let aircraft: Vec<_> = m.vehicles.iter().filter(|v| v.kind == sim::vehicle::FLIER).collect();
    assert_eq!(aircraft.len(), 2);
    for v in aircraft {
        let p = v.pos;
        let top = p.y + FLY_CEIL + FLY_H;
        assert!(!m.occupied(p.x, p.z, FLY_HALF_W, p.y, top));
        for x in m.lo.0 as i32..=m.hi.0 as i32 {
            for z in [m.lo.1, m.hi.1] {
                assert!(m.ground(x as f32, z) > top, "rim at {x}, {z}");
            }
        }
        for z in m.lo.1 as i32..=m.hi.1 as i32 {
            for x in [m.lo.0, m.hi.0] {
                assert!(m.ground(x, z as f32) > top, "rim at {x}, {z}");
            }
        }
    }
}

#[test]
fn spring_houses_hide_the_starts() {
    let m = by_id(15).unwrap();
    // Four of the twelve a side stand out from the base: in Siege everybody
    // killed came back beside their own core, and none ever fell.
    assert_eq!(m.spawns.len(), 24);
    let eye = |p: V3| p + V3::new(0.0, EYE, 0.0);
    for a in m.spawns.iter().filter(|s| s.team == 0) {
        for b in m.spawns.iter().filter(|s| s.team == 1) {
            assert!(!m.clear(eye(a.pos), eye(b.pos)), "{:?} sees {:?}", a.pos, b.pos);
        }
    }
}

#[test]
fn both_launchers_reach_the_reservoir_slope() {
    let m = by_id(15).unwrap();
    assert_eq!(m.launchers.len(), 2);
    for l in &m.launchers {
        let p = (l.area.min + l.area.max) * 0.5;
        let mut b = Body {
            pos: V3::new(p.x, m.ground(p.x, p.z), p.z),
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
        let x = if p.x < 0.0 { -18.0 } else { 18.0 };
        let mark = V3::new(x, m.ground(x, 0.0), 0.0);
        assert!(
            b.grounded && (b.pos - mark).len() < 2.5,
            "landing {:?}, expected {mark:?}",
            b.pos
        );
    }
}

// The beacon marks a passage, not a solid light panel. Both halves of the
// opening must fit a standing fighter all the way from the core to the gate.
#[test]
fn siege_cores_have_a_walkable_front_exit() {
    use sim::consts::{BODY_H, BODY_R, SIEGE_GENS};
    let m = by_id(15).unwrap();
    let nodes = m.siege.expect("both spring houses need Siege objectives");
    for side in nodes.chunks_exact(SIEGE_GENS + 1) {
        let core = side[SIEGE_GENS];
        for lane in [-2.0, 0.0, 2.0] {
            for i in 0..=64 {
                let x = core.x * (1.0 - i as f32 / 256.0);
                let z = core.z + lane;
                let y = m.ground(x, z);
                assert!(!m.occupied(x, z, BODY_R, y, y + BODY_H), "blocked at {x}, {z}");
            }
        }
    }
}
