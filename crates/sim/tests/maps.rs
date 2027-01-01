//! Every map holds up: spawns stand clear on a floor, pads sit where a
//! fighter can take them, red and blue start alike, every spawn and pad can
//! be walked to from the first spawn, and bots fight on it. The compiler
//! (`tools/maps/compile.mjs`) checks a map's shape; this checks it plays.

use std::collections::{BTreeSet, VecDeque};

use sim::bot::Bot;
use sim::consts::*;
use sim::events::{Cause, Kind as Ev};
use sim::fmath::{fabs, round};
use sim::input::Input;
use sim::map::{by_id, Def, Map, ANY_TEAM};
use sim::maps::ALL;
use sim::world::{Rules, World};

/// The maps a test of every map is of: all, or the one `MAP` names by its id
/// (`tools/maps/try.sh`), so no other's fault stops a test before it.
fn maps() -> Vec<&'static Def> {
    match std::env::var("MAP") {
        Ok(id) => vec![ALL.iter().find(|d| d.id.to_string() == id).expect("MAP is a map's id")],
        Err(_) => ALL.to_vec(),
    }
}

/// Whether a body of radius `r` standing at height `y` at (x, z) is in a
/// box (beyond touching its top).
fn blocked(m: &Map, x: f32, z: f32, y: f32, r: f32) -> bool {
    m.occupied(x, z, r, y, y + BODY_H)
}

#[test]
fn ids_are_the_maps_and_one_each() {
    let ids: BTreeSet<u8> = ALL.iter().map(|d| d.id).collect();
    assert_eq!(ids.len(), ALL.len());
    for d in ALL {
        let m = by_id(d.id).unwrap();
        assert_eq!(m.id, d.id);
        assert_eq!(m.looks.len(), m.boxes.len(), "{}", m.name);
        assert_eq!(m.solid_looks.len(), m.solids.len(), "{}", m.name);
    }
    assert_eq!(Map::proving_grounds().id, 0);
}

#[test]
fn spawns_stand_clear_and_pads_can_be_taken() {
    for d in maps() {
        let m = d.build();
        for (i, s) in m.spawns.iter().enumerate() {
            let p = s.pos;
            assert!(
                p.x - BODY_R >= m.lo.0 && p.x + BODY_R <= m.hi.0 && p.z - BODY_R >= m.lo.1 && p.z + BODY_R <= m.hi.1,
                "{} spawn {i}: out of bounds",
                m.name
            );
            assert_eq!(
                m.floor(p.x, p.z, BODY_R, p.y + STEP),
                p.y,
                "{} spawn {i}: not on its floor",
                m.name
            );
            assert!(!blocked(&m, p.x, p.z, p.y, BODY_R), "{} spawn {i}: in a box", m.name);
            assert!(!m.over_void(p.x, p.z, p.y), "{} spawn {i}: over the void", m.name);
        }
        assert!(m.pads.len() <= MAX_PADS, "{}", m.name);
        for (i, p) in m.siege.iter().flatten().enumerate() {
            assert_eq!(
                m.floor(p.x, p.z, BODY_R, p.y + STEP),
                p.y,
                "{} siege node {i}: not on a floor",
                m.name
            );
            assert!(
                !blocked(&m, p.x, p.z, p.y, BODY_R),
                "{} siege node {i}: in a box",
                m.name
            );
        }
        for (i, pad) in m.pads.iter().enumerate() {
            let p = pad.pos;
            assert_eq!(
                m.floor(p.x, p.z, BODY_R, p.y + STEP),
                p.y,
                "{} pad {i}: not on a floor",
                m.name
            );
            assert!(!blocked(&m, p.x, p.z, p.y, BODY_R), "{} pad {i}: in a box", m.name);
            assert!(!m.over_void(p.x, p.z, p.y), "{} pad {i}: over the void", m.name);
        }
        let side = |t: u8| m.spawns.iter().filter(|s| s.team == t || s.team == ANY_TEAM).count();
        assert!(
            side(0) >= 2 && side(0) == side(1),
            "{}: red {} blue {}",
            m.name,
            side(0),
            side(1)
        );
        assert!(m.spawns.len() >= 8, "{}: eight seats need eight spawns", m.name);
        // Big Team can be Capture the Flag (`Rules::big_ctf`): its maps have flags.
        if d.plays(sim::map::ROT_BIG_TEAM) {
            assert!(m.flags.is_some(), "{}: a Big Team map with no flags", m.name);
        }
    }
}

/// Walkable places from `from` on a grid: a step to a neighbour climbs at
/// most STEP and needs the body's height clear; walking off a ledge drops
/// to the floor below. No jumps: everything must be reachable on foot.
fn walk(m: &Map, from: (f32, f32, f32)) -> BTreeSet<(i32, i32, i32)> {
    const G: f32 = 0.25;
    let key = |x: f32, z: f32, y: f32| (round(x / G) as i32, round(z / G) as i32, round(y * 64.0) as i32);
    let mut seen = BTreeSet::new();
    let mut q = VecDeque::new();
    let k0 = key(from.0, from.2, from.1);
    seen.insert(k0);
    q.push_back(k0);
    let r = BODY_R;
    while let Some((ix, iz, iy)) = q.pop_front() {
        let y = iy as f32 / 64.0;
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let (nx, nz) = (ix + dx, iz + dz);
            let (x, z) = (nx as f32 * G, nz as f32 * G);
            if x - r < m.lo.0 || x + r > m.hi.0 || z - r < m.lo.1 || z + r > m.hi.1 {
                continue;
            }
            let ny = m.floor(x, z, r, y + STEP);
            if m.lost_floor(x, z, ny) || blocked(m, x, z, ny, r) {
                continue;
            }
            // Up ground steeper than movement climbs (movement::too_steep).
            let (px, pz) = (ix as f32 * G, iz as f32 * G);
            if m.terrain.is_some() && m.ground(x, z) > y + 0.01 && m.ground(x, z) - m.ground(px, pz) > G * MAX_CLIMB {
                continue;
            }
            let k = key(x, z, ny);
            if seen.insert(k) {
                q.push_back(k);
            }
        }
    }
    seen
}

#[test]
fn everything_can_be_walked_to() {
    for d in maps() {
        let m = d.build();
        let s0 = m.spawns[0].pos;
        let reach = walk(&m, (s0.x, s0.y, s0.z));
        let near = |x: f32, z: f32, y: f32| {
            reach.iter().any(|&(ix, iz, iy)| {
                fabs(ix as f32 * 0.25 - x) <= 0.25
                    && fabs(iz as f32 * 0.25 - z) <= 0.25
                    && fabs(iy as f32 / 64.0 - y) < 0.01
            })
        };
        for (i, s) in m.spawns.iter().enumerate() {
            assert!(
                near(s.pos.x, s.pos.z, s.pos.y),
                "{}: spawn {i} can't be walked to",
                m.name
            );
        }
        for (i, p) in m.pads.iter().enumerate() {
            assert!(
                near(p.pos.x, p.pos.z, p.pos.y),
                "{}: pad {i} can't be walked to",
                m.name
            );
        }
        for (i, p) in m.siege.iter().flatten().enumerate() {
            assert!(near(p.x, p.z, p.y), "{}: siege node {i} can't be walked to", m.name);
        }
        for (i, r) in m.roam.iter().enumerate() {
            assert!(
                reach
                    .iter()
                    .any(|&(ix, iz, _)| fabs(ix as f32 * 0.25 - r.x) <= 0.25 && fabs(iz as f32 * 0.25 - r.z) <= 0.25),
                "{}: roam point {i} can't be walked to",
                m.name
            );
        }
    }
}

/// Cloudbreak's tower climbs on foot, floor by floor, and its walks join on.
#[test]
fn cloudbreak_climbs_and_its_walks_join() {
    let m = by_id(7).unwrap();
    let s0 = m.spawns[0].pos;
    let reach = walk(&m, (s0.x, s0.y, s0.z));
    let stands = |x: f32, z: f32, y: f32| {
        reach.iter().any(|&(ix, iz, iy)| {
            fabs(ix as f32 * 0.25 - x) <= 0.25
                && fabs(iz as f32 * 0.25 - z) <= 0.25
                && fabs(iy as f32 / 64.0 - y) < 0.03
        })
    };
    for (what, x, z, y) in [
        ("the sighting room", 0.0, 18.9, 4.5),
        ("the shoulder", -4.8, 18.5, 4.5),
        ("the corner", -4.8, 24.8, 6.9),
        ("the back walk", 0.0, 24.8, 8.5),
        ("the gallery", 0.0, 19.0, 8.5),
        ("the north walk", 0.0, 26.2, -1.3),
        ("red's north walk", -9.9, 23.3, -1.3),
        ("blue's north walk", 9.9, 23.3, -1.3),
        ("red's south walk", -12.0, -19.7, -1.3),
        ("blue's south walk", 12.0, -19.7, -1.3),
    ] {
        assert!(stands(x, z, y), "{what} can't be walked to");
    }
}

/// Cistern's levels all join, up and back, and its lifts land on its bridges.
#[test]
fn cisterns_levels_join() {
    let m = by_id(2).unwrap();
    let s0 = m.spawns[0].pos;
    let reach = walk(&m, (s0.x, s0.y, s0.z));
    let stands = |x: f32, z: f32, y: f32| {
        reach.iter().any(|&(ix, iz, iy)| {
            fabs(ix as f32 * 0.25 - x) <= 0.25
                && fabs(iz as f32 * 0.25 - z) <= 0.25
                && fabs(iy as f32 / 64.0 - y) < 0.03
        })
    };
    for (what, x, z, y) in [
        ("the far quay", 19.0, 0.0, 1.8),
        ("the dais", 0.0, 0.0, 1.0),
        ("a stair's foot", -11.5, 22.0, 1.8),
        ("a landing", 0.0, 21.0, 5.2),
        ("the red arm", -11.0, 0.0, 5.2),
        ("the ring", 4.3, 0.0, 5.2),
    ] {
        assert!(stands(x, z, y), "{what} can't be walked to");
    }
}

/// Overpass' slip roads and its blocks' stairs all climb, both sides.
#[test]
fn overpass_climbs() {
    let m = by_id(1).unwrap();
    let s0 = m.spawns[0].pos;
    let reach = walk(&m, (s0.x, s0.y, s0.z));
    let stands = |x: f32, z: f32, y: f32| {
        reach.iter().any(|&(ix, iz, iy)| {
            fabs(ix as f32 * 0.25 - x) <= 0.25
                && fabs(iz as f32 * 0.25 - z) <= 0.25
                && fabs(iy as f32 / 64.0 - y) < 0.03
        })
    };
    for (what, x, z, y) in [
        ("the road", 0.0, 0.0, 0.0),
        ("the flyover", 0.0, 0.0, 5.0),
        ("red's roof", -27.0, 0.0, 3.5),
        ("blue's roof", 27.0, 0.0, 3.5),
        ("the north alley", 0.0, 19.5, 0.0),
    ] {
        assert!(stands(x, z, y), "{what} can't be walked to");
    }
}

/// Bulkhead's spawns don't look down each other's throats across the dock.
#[test]
fn bulkheads_spawns_are_mostly_out_of_each_others_sight() {
    let m = by_id(5).unwrap();
    let head = |p: sim::geom::V3| sim::geom::V3::new(p.x, p.y + EYE, p.z);
    let (mut seen, mut pairs) = (0, 0);
    for a in m.spawns.iter().filter(|s| s.team == 0) {
        for b in m.spawns.iter().filter(|s| s.team == 1) {
            pairs += 1;
            seen += usize::from(m.clear(head(a.pos), head(b.pos)));
        }
    }
    assert!(seen * 3 <= pairs, "{seen} of {pairs} pairs of spawns see each other");
}

/// Every rotation the server plays has a map in it (else it falls back to
/// any map that can play the mode), and a map out of the rotation is in
/// none of them.
#[test]
fn every_rotation_has_a_map() {
    use sim::map::*;
    for (rot, name) in [
        (ROT_CASUAL, "casual"),
        (ROT_DUEL, "duel"),
        (ROT_DOUBLES, "doubles"),
        (ROT_FFA, "ffa"),
        (ROT_GUN_GAME, "gun game"),
        (ROT_CUP, "cup"),
        (ROT_BIG_TEAM, "big team"),
        (ROT_CTF, "ctf"),
        (ROT_SIEGE, "siege"),
        (ROT_TEAM_SLAYER, "team slayer"),
    ] {
        assert!(ALL.iter().any(|d| d.plays(rot)), "no map plays {name}");
        for d in ALL.iter().filter(|d| !d.public()) {
            assert!(!d.plays(rot), "{} is out of the rotation", d.name);
        }
    }
}

#[test]
fn bots_fight_on_every_map() {
    for d in maps() {
        // A map kept to Big Team (Icefall: too far across for four to meet
        // in the time) is fought on by Big Team's sixteen.
        let played = if d.modes == sim::map::ROT_BIG_TEAM {
            vec![Rules::big_team()]
        } else {
            vec![Rules::doubles(), Rules::ffa()]
        };
        for rules in played {
            let rules = Rules {
                score_limit: 1000,
                time_limit_ms: 0,
                ..rules
            };
            let n = rules.seats as usize;
            let mut w = World::new(d.build(), rules, 3, (1, 2));
            let mut bots: Vec<Bot> = (0..n).map(|s| Bot::new(3, s, 0.6)).collect();
            for s in 0..n {
                w.seat(s, (s & 1) as u8);
            }
            let mut inputs = [Input::default(); MAX_FIGHTERS];
            // Off the edge with nobody's help (a map with a void).
            let mut own_falls = 0;
            for _ in 0..20_000 {
                for (s, b) in bots.iter_mut().enumerate() {
                    inputs[s] = b.think(&w, s);
                }
                w.step(&inputs, &[0; MAX_FIGHTERS]);
                own_falls += w
                    .events
                    .as_slice()
                    .iter()
                    .filter(|e| e.kind == Ev::Kill && e.c == Cause::Fall as u16 && e.a == e.b)
                    .count();
            }
            let kills: u16 = w.fighters.iter().map(|f| f.kills).sum();
            assert!(
                kills >= 5,
                "{} with {n} seats: only {kills} kills in 20000 ticks",
                d.name
            );
            assert_eq!(own_falls, 0, "{} with {n} seats: bots walked off the edge", d.name);
        }
    }
}

/// The gatehouses shelter the first wave. The truck road is open under
/// the rocket even though the bridge cuts across it.
#[test]
fn tidegate_screens_the_starts_and_leaves_the_underpass_clear() {
    use sim::geom::V3;
    let m = by_id(10).unwrap();
    let eye = |p: V3| V3::new(p.x, p.y + EYE, p.z);
    for red in m.spawns.iter().filter(|s| s.team == 0) {
        for blue in m.spawns.iter().filter(|s| s.team == 1) {
            assert!(
                !m.clear(eye(red.pos), eye(blue.pos)),
                "open spawn line {:?} to {:?}",
                red.pos,
                blue.pos
            );
        }
    }
    for x in [-3.0, 3.0] {
        for z in -18..=12 {
            assert!(!m.occupied(x, z as f32, 2.0, 0.0, 4.0), "blocked at {x}, {z}");
        }
    }
}

/// Big Team's sixteen seated at once on its maps:
/// nobody on top of anyone, and each side spread over its spawns, never one
/// heap at its base.
#[test]
fn a_full_big_team_spreads_over_its_spawns() {
    for id in ALL.iter().filter(|d| d.big()).map(|d| d.id) {
        let mut w = World::new(by_id(id).unwrap(), Rules::big_team(), 1, (2, 3));
        for s in 0..MAX_FIGHTERS {
            w.seat(s, (s & 1) as u8);
        }
        for a in 0..MAX_FIGHTERS {
            for b in a + 1..MAX_FIGHTERS {
                let d = (w.fighters[a].body.pos - w.fighters[b].body.pos).len();
                assert!(d > 2.0, "map {id}: {a} and {b} spawned {d} m apart");
            }
            let crowd = (0..MAX_FIGHTERS)
                .filter(|&b| b != a && w.fighters[b].team == w.fighters[a].team)
                .filter(|&b| (w.fighters[a].body.pos - w.fighters[b].body.pos).len() < SPAWN_CROWD_R)
                .count();
            assert!(
                crowd <= 2,
                "map {id}: {a} spawned with {crowd} teammates within {SPAWN_CROWD_R} m"
            );
        }
    }
}

/// Icefall's launchers throw where they are meant to, each side's alike:
/// the long throw from the main door onto the massif's perch, the north
/// door's to the lake's shore, the south door's to the first drumlin, and
/// the lift up through the parapet's gap onto the terrace. A throw that
/// clips the facade or a spur on the way lands somewhere else.
#[test]
fn icefalls_launchers_land_on_their_marks() {
    use sim::geom::V3;
    use sim::movement::{step, Body};
    let m = by_id(9).unwrap();
    // Red's marks (x, z, feet); blue's are their mirror images.
    let marks: [(f32, f32, f32); 4] = [
        (-84.0, 0.0, 25.9),
        (-106.0, 48.0, -1.6),
        (-118.0, -72.0, 0.3),
        (-211.0, 23.0, 12.5),
    ];
    assert_eq!(m.launchers.len(), 8);
    for (n, l) in m.launchers.iter().enumerate() {
        let mid = (l.area.min + l.area.max) * 0.5;
        let mut b = Body {
            pos: V3::new(mid.x, m.floor(mid.x, mid.z, BODY_R, l.area.max.y), mid.z),
            vel: V3::new(0.0, 0.0, 0.0),
            grounded: true,
            crouched: false,
            duck: 0,
        };
        step(&mut b, &Input::default(), &m);
        assert!(!b.grounded, "launcher {n} throws nobody");
        let mut t = 0;
        while !b.grounded && t < TICK_HZ * 8 {
            step(&mut b, &Input::default(), &m);
            t += 1;
        }
        let (x, z, y) = marks[n / 2];
        let x = if n % 2 == 1 { -x } else { x };
        let off = fabs(b.pos.x - x) + fabs(b.pos.z - z);
        assert!(
            off < 4.0 && fabs(b.pos.y - y) < 1.5,
            "launcher {n} lands at {:?}, {off} m off its mark ({x}, {z}, {y})",
            b.pos
        );
    }
}

/// Icefall's ring is a road: a truck leaves red's hangar by its main door,
/// goes out by the north gate, along the lake's shore, over the col, back
/// along the moraine and through the snow shed, and home by the south gate,
/// never stopped by a door, a rock or a bank. And a lap takes about as long
/// as the route is at its speed: nothing on it is a crawl.
#[test]
fn a_truck_drives_icefalls_ring() {
    let m = by_id(9).unwrap();
    let d = m.vehicles[0];
    let mut v = sim::vehicle::Vehicle {
        active: true,
        pos: d.pos,
        yaw: d.yaw,
        grounded: true,
        health: VEH_HEALTH,
        ..Default::default()
    };
    let way: [(f32, f32); 18] = [
        (-200.0, 0.0),
        (-176.0, 6.0),
        (-158.0, 52.0),
        (-112.0, 48.0),
        (-60.0, 52.0),
        (-28.0, 54.0),
        (-8.0, 44.0),
        (-12.0, 16.0),
        (-12.0, -16.0),
        (-6.0, -46.0),
        (40.0, -100.0),
        (30.0, -121.0),
        (-30.0, -121.0),
        (-60.0, -116.0),
        (-110.0, -100.0),
        (-158.0, -52.0),
        (-176.0, -6.0),
        (-200.0, 0.0),
    ];
    let mut ticks = 0u32;
    let mut length = 0.0;
    let mut from = (v.pos.x, v.pos.z);
    for (k, &(x, z)) in way.iter().enumerate() {
        length += ((x - from.0) * (x - from.0) + (z - from.1) * (z - from.1)).sqrt();
        from = (x, z);
        let mut t = 0;
        loop {
            let (dx, dz) = (x - v.pos.x, z - v.pos.z);
            if dx * dx + dz * dz < 36.0 {
                break;
            }
            let (f, _) = v.axes();
            // Which way the mark lies off the nose, and how far round.
            let cross = f.x * dz - f.z * dx;
            let dot = f.x * dx + f.z * dz;
            let far = (dx * dx + dz * dz).sqrt();
            let steer = (cross / far * 3.0).clamp(-1.0, 1.0);
            let inp = Input {
                mx: (steer * 127.0) as i8,
                // Slower into a mark behind it or hard round.
                mz: if dot < 0.0 || fabs(steer) > 0.9 { 50 } else { 127 },
                ..Input::default()
            };
            v.step_local(&inp, &m);
            t += 1;
            assert!(
                t < TICK_HZ * 25,
                "stuck on the way to mark {k} ({x}, {z}) at {:?}",
                v.pos
            );
        }
        ticks += t;
    }
    let secs = ticks as f32 / TICK_HZ as f32;
    assert!(secs < length / VEH_TOP * 1.6, "a lap of {length} m took {secs} s");
}

/// Icefall's hangar trucks face out of the main door: driven straight from
/// where each comes back, it is out past the facade, its nose on no jamb (a
/// bot drives at its goal, not round a post, and one parked there kept its
/// gunner in the hangar).
#[test]
fn icefalls_hangar_trucks_drive_straight_out_the_door() {
    let m = by_id(9).unwrap();
    for (i, d) in m
        .vehicles
        .iter()
        .enumerate()
        .filter(|(_, d)| d.kind == sim::vehicle::TRUCK && fabs(d.pos.x) > 206.0)
    {
        let mut v = sim::vehicle::Vehicle {
            active: true,
            pos: d.pos,
            yaw: d.yaw,
            grounded: true,
            health: VEH_HEALTH,
            ..Default::default()
        };
        let ahead = Input {
            mz: 127,
            ..Input::default()
        };
        for _ in 0..TICK_HZ * 4 {
            v.step_local(&ahead, &m);
        }
        assert!(fabs(v.pos.x) < 200.0, "vehicle {i} stopped at {:?}", v.pos);
    }
}

/// Icefall's mountains are what hold a flier in, never its bounds: all
/// along them the ground stands over the highest a flier climbs (its
/// ceiling over the terrace it starts from).
#[test]
fn icefalls_rim_stands_over_a_fliers_ceiling() {
    let m = by_id(9).unwrap();
    let pad = m
        .vehicles
        .iter()
        .filter(|v| v.kind == sim::vehicle::FLIER)
        .map(|v| v.pos.y)
        .fold(f32::NEG_INFINITY, f32::max);
    assert!(pad.is_finite(), "Icefall has fliers");
    let ceil = pad + FLY_CEIL + FLY_H;
    let mut x = m.lo.0;
    while x <= m.hi.0 {
        for z in [m.lo.1, m.hi.1] {
            assert!(m.ground(x, z) > ceil, "the rim at ({x}, {z}) is {} m", m.ground(x, z));
        }
        x += 2.0;
    }
    let mut z = m.lo.1;
    while z <= m.hi.1 {
        for x in [m.lo.0, m.hi.0] {
            assert!(m.ground(x, z) > ceil, "the rim at ({x}, {z}) is {} m", m.ground(x, z));
        }
        z += 2.0;
    }
}

/// A jump goes up and over, never sideways: a head stopped at a ceiling
/// (Dry Fork's bunker, under its roof), feet on a top the grid rounds into
/// (Overpass' van) or a top a float holds a hair high (Chrysalis' bridge)
/// each threw a body out of it sideways, half a metre to three.
#[test]
fn a_jump_is_never_thrown_sideways() {
    use sim::geom::V3;
    use sim::input::JUMP;
    use sim::movement::{step, Body};
    // (map, x, z, feet, yaw): a run at the wall, or a jump standing.
    let runs: [(u8, f32, f32, f32, Option<u16>); 4] = [
        (3, -98.0, 0.3, 0.125, Some(0)),
        (1, -16.4, 19.0, 2.3, None),
        (6, -12.0, -1.0, 7.0, None),
        (6, -12.0, 1.2, 7.0, None),
    ];
    for (id, x, z, y, yaw) in runs {
        let m = by_id(id).unwrap();
        let mut b = Body {
            pos: V3::new(x, m.floor(x, z, BODY_R, y + STEP), z),
            vel: V3::new(0.0, 0.0, 0.0),
            grounded: true,
            crouched: false,
            duck: 0,
        };
        // Over by tick 100, short of the launcher at its door.
        for t in 0..100u32 {
            let inp = Input {
                buttons: if t == 15 { JUMP } else { 0 },
                yaw: yaw.unwrap_or(0),
                pitch: 0,
                mx: 0,
                mz: if yaw.is_some() { 127 } else { 0 },
            };
            let (px, pz) = (b.pos.x, b.pos.z);
            step(&mut b, &inp, &m);
            let d = fabs(b.pos.x - px) + fabs(b.pos.z - pz);
            assert!(d < 0.1, "{}: thrown {d} m at tick {t} from ({px}, {pz})", m.name);
        }
        if yaw.is_some() {
            assert!(
                b.pos.x > -95.0,
                "{}: never cleared the low wall, at {:?}",
                m.name,
                b.pos
            );
        }
    }
}

/// Nor is one whose head has only just met a ledge over them, the grid a
/// hair into it: that is a ceiling. The lip over Dry Fork's bunker doors, and
/// a pipe of Cistern's, were a wall to it, and put them out from under
/// metres off.
#[test]
fn a_head_just_under_a_ledge_is_not_thrown_out_from_under_it() {
    use sim::geom::V3;
    use sim::input::CROUCH;
    use sim::movement::{step, Body};
    // (map, where, how fast, facing), legs tucked in the air.
    for (id, at, vel, yaw) in [
        (3, [-98.682_6, 2.700_195_3, -7.500_976_6], [4.538, 1.572, 1.802], 43161),
        (3, [96.290_04, 2.700_195_3, 2.517_578], [-4.396, 10.441, -5.046], 43810),
        (2, [4.192_383, 3.400_390_6, 0.482_421_88], [0.714, 8.947, -1.56], 19197),
    ] {
        let m = by_id(id).unwrap();
        let mut b = Body {
            pos: V3::new(at[0], at[1], at[2]),
            vel: V3::new(vel[0], vel[1], vel[2]),
            grounded: false,
            crouched: true,
            duck: CROUCH_TICKS,
        };
        let inp = Input {
            yaw,
            mz: 127,
            buttons: CROUCH,
            ..Input::default()
        };
        let was = b.pos;
        step(&mut b, &inp, &m);
        let d = (b.pos - was).flat().len();
        assert!(d < 0.3, "{}: thrown {d} m, from {was:?} to {:?}", m.name, b.pos);
    }
}

/// Dry Fork's closed end is held by its cliff, never by the bound: a run up
/// the bank behind red's base, jumping all the way, stops against rock
/// short of it. The bound once stood 20 m out on the bank, a wall nobody
/// could see.
#[test]
fn dry_forks_closed_end_is_its_cliff() {
    use sim::geom::V3;
    use sim::input::JUMP;
    use sim::movement::{step, Body};
    let m = by_id(3).unwrap();
    for z in [-50.0, -30.0, -10.0, 0.0, 10.0, 30.0, 50.0] {
        let mut b = Body {
            pos: V3::new(-125.0, m.floor(-125.0, z, BODY_R, 40.0), z),
            vel: V3::new(0.0, 0.0, 0.0),
            grounded: true,
            crouched: false,
            duck: 0,
        };
        for t in 0..TICK_HZ * 30 {
            let inp = Input {
                buttons: if t % 2 == 0 { JUMP } else { 0 },
                yaw: 32768,
                pitch: 0,
                mx: 0,
                mz: 127,
            };
            step(&mut b, &inp, &m);
        }
        assert!(
            b.pos.x < -150.0 && b.pos.x > m.lo.0 + 2.0,
            "z {z}: stopped at {:?}, the bound at {}",
            b.pos,
            m.lo.0
        );
    }
}

/// The top of a wall round a map is nowhere to stand, however low it is: a
/// body put on one comes down inside it. Overpass's and Tidegate's outer
/// walls could be climbed and walked all the way round, over the whole map.
#[test]
fn no_outer_walls_top_is_stood_on() {
    use sim::geom::V3;
    use sim::movement::{step, Body};
    let mut tried = 0;
    for m in maps().iter().map(|d| d.build()) {
        for b in &m.boxes {
            // Outside the bounds on x (true) or on z, its face at them.
            let side = |lo: f32, hi: f32, min: f32, max: f32| {
                (max <= lo && max > lo - BODY_R)
                    .then_some(lo)
                    .or((min >= hi && min < hi + BODY_R).then_some(hi))
            };
            let (x, z) = (
                side(m.lo.0, m.hi.0, b.min.x, b.max.x),
                side(m.lo.1, m.hi.1, b.min.z, b.max.z),
            );
            let along = if x.is_some() {
                (b.min.z, b.max.z)
            } else {
                (b.min.x, b.max.x)
            };
            if (x.is_none() && z.is_none()) || b.max.y < 1.0 {
                continue;
            }
            for k in 1..20 {
                let at = along.0 + (along.1 - along.0) * k as f32 / 20.0;
                let (px, pz) = match (x, z) {
                    (Some(x), _) => (x, at),
                    (_, Some(z)) => (at, z),
                    _ => continue,
                };
                // Room on it, and nothing inside the walls as high.
                let (ix, iz) = (
                    px.clamp(m.lo.0 + BODY_R, m.hi.0 - BODY_R),
                    pz.clamp(m.lo.1 + BODY_R, m.hi.1 - BODY_R),
                );
                if m.occupied(px, pz, BODY_R, b.max.y, b.max.y + BODY_H)
                    || m.floor(ix, iz, BODY_R, b.max.y) > b.max.y - 0.5
                {
                    continue;
                }
                tried += 1;
                let mut body = Body {
                    pos: V3::new(px, b.max.y, pz),
                    grounded: true,
                    ..Body::default()
                };
                for _ in 0..TICK_HZ / 2 {
                    step(&mut body, &Input::default(), &m);
                }
                assert!(
                    body.pos.y < b.max.y - 0.5,
                    "{}: stood on the wall at {:?}",
                    m.name,
                    body.pos
                );
            }
        }
    }
    assert!(tried >= 200 || maps().len() == 1, "only {tried} places tried");
}

/// Nobody running along a wall stops on a seam of it. Where two flush boxes
/// make one wall, a body the grid had left a hair inside the first met the
/// second's end and stood there, room ahead: on Bulkhead, one run along a
/// wall in 25.
#[test]
fn nobody_stops_on_a_walls_seam() {
    use sim::geom::V3;
    use sim::movement::{step, Body};
    use sim::solid::Shape;
    for d in maps().into_iter().filter(|d| d.terrain.is_none()) {
        let m = d.build();
        let mut n = 0xD1B5_4A32u32 ^ d.id as u32;
        let mut next = |of: f32| {
            n ^= n << 13;
            n ^= n >> 17;
            n ^= n << 5;
            (n >> 8) as f32 / (1 << 24) as f32 * of
        };
        // (A map with no walls yet has none to run by.)
        let (mut runs, mut tries) = (0, 0);
        while runs < 400 && tries < 60_000 {
            tries += 1;
            let (x, z) = (m.lo.0 + next(m.hi.0 - m.lo.0), m.lo.1 + next(m.hi.1 - m.lo.1));
            let y = m.floor(x, z, BODY_R, next(8.0));
            // By a wall.
            if blocked(&m, x, z, y, BODY_R) || !m.occupied(x, z, 1.5, y + STEP, y + BODY_H) {
                continue;
            }
            runs += 1;
            let mut b = Body {
                pos: V3::new(x, y, z),
                grounded: true,
                ..Body::default()
            };
            let inp = Input {
                yaw: next(65536.0) as u16,
                mz: 127,
                ..Input::default()
            };
            for _ in 0..TICK_HZ * 2 {
                step(&mut b, &inp, &m);
            }
            // Round a pillar's face they slide, slowly head on.
            let mut round = false;
            m.each_solid_in((b.pos.x - 1.0, b.pos.z - 1.0), (b.pos.x + 1.0, b.pos.z + 1.0), |s| {
                round |= !matches!(s.shape, Shape::Ramp { .. })
            });
            if round {
                continue;
            }
            let (s, c) = sim::geom::yaw_sincos(inp.yaw);
            let free = |dx: f32, dz: f32| {
                let (px, pz) = (b.pos.x + dx, b.pos.z + dz);
                m.inside(px, pz, BODY_R) == (px, pz)
                    && !m.occupied(px, pz, BODY_R - 0.01, b.pos.y + 0.01, b.pos.y + BODY_H)
            };
            let on = |of: f32| if of < 0.0 { -0.2 } else { 0.2 };
            let ahead = (fabs(c) > 0.3 && free(on(c), 0.0)) || (fabs(s) > 0.3 && free(0.0, on(s)));
            assert!(
                !b.grounded || b.vel.flat().len() > 0.5 || !ahead,
                "{}: stopped with room ahead at {:?}, facing {} from ({x}, {y}, {z})",
                m.name,
                b.pos,
                inp.yaw
            );
        }
    }
}

/// Nor does anybody jumping beside a wall: where its boxes stand one on
/// another, flush, a head the grid had left a hair inside the lower met the
/// upper's bottom and came down again. On Cloudbreak, one jump against a wall
/// in seven.
#[test]
fn nobody_jumping_by_a_wall_stops_on_its_seam() {
    use sim::geom::V3;
    use sim::input::JUMP;
    use sim::movement::{step, Body};
    for m in maps().iter().map(|d| d.build()) {
        let mut n = 0xD1B5_4A32u32 ^ m.id as u32;
        let mut next = |of: f32| {
            n ^= n << 13;
            n ^= n >> 17;
            n ^= n << 5;
            (n >> 8) as f32 / (1 << 24) as f32 * of
        };
        let (mut jumps, mut tries) = (0, 0);
        while jumps < 200 && tries < 60_000 {
            tries += 1;
            let (x, z) = (m.lo.0 + next(m.hi.0 - m.lo.0), m.lo.1 + next(m.hi.1 - m.lo.1));
            // On decks over a void the ground is far under every floor.
            let low = if m.ground(x, z) < m.void {
                m.spawns[0].pos.y - 4.0
            } else {
                m.ground(x, z)
            };
            let y = m.floor(x, z, BODY_R, low + next(8.0));
            if blocked(&m, x, z, y, BODY_R) || !m.occupied(x, z, 1.0, y + STEP, y + BODY_H) {
                continue;
            }
            // Up against it, and up.
            let mut b = Body {
                pos: V3::new(x, y, z),
                grounded: true,
                ..Body::default()
            };
            let mut inp = Input {
                yaw: next(65536.0) as u16,
                mz: 127,
                ..Input::default()
            };
            for _ in 0..TICK_HZ / 2 {
                step(&mut b, &inp, &m);
            }
            let p = b.pos;
            if !b.grounded || !m.occupied(p.x, p.z, BODY_R + 0.02, p.y + STEP, p.y + BODY_H) {
                continue;
            }
            jumps += 1;
            (inp.mz, inp.buttons) = (0, JUMP);
            loop {
                let up = b.vel.y;
                step(&mut b, &inp, &m);
                inp.buttons = 0;
                if b.vel.y > 0.0 {
                    continue;
                }
                // At the top of it, or under something.
                let head = b.pos.y + b.height();
                let over = m.ceiling(b.pos.x, b.pos.z, BODY_R - 0.02, head - 0.02);
                assert!(
                    up < 1.0 || over - head < 0.1,
                    "{}: a jump from {p:?} stopped by nothing at {:?}",
                    m.name,
                    b.pos
                );
                break;
            }
        }
        assert!(jumps >= 50, "{}: only {jumps} jumps by a wall", m.name);
    }
}

/// Whoever runs, jumps and tucks about beside a curved wall, the keys at
/// random and a blast at the feet now and then, is never moved through
/// anything, and never out from under Chrysalis' vault. Its walls bulge, as
/// Dry Fork's bunkers' do, and whoever came down on a bulge stepping off it
/// was thrown out of the wall's far side: outside, or under the main deck,
/// where nobody could follow.
#[test]
fn nobody_goes_through_a_wall() {
    use sim::geom::V3;
    use sim::input::{CROUCH, JUMP};
    use sim::movement::{step, Body};
    use sim::rng::Pcg32;
    let up = V3::new(0.0, 1.0, 0.0);
    for m in maps().iter().map(|d| d.build()) {
        let curved: Vec<_> = m.solids.iter().filter(|s| s.is_profile()).collect();
        let hull = m.id == 6;
        for n in 0..if curved.is_empty() { 0 } else { 100 } {
            let mut r = Pcg32::new(n, m.id as u64);
            // Somewhere to stand within a metre and a half of one.
            let c = curved[r.next_u32() as usize % curved.len()].bounds();
            let k = r.next_u32();
            let x = c.min.x - 1.5 + (c.max.x - c.min.x + 3.0) * ((k & 255) as f32 / 255.0);
            let z = c.min.z - 1.5 + (c.max.z - c.min.z + 3.0) * ((k >> 8 & 255) as f32 / 255.0);
            let pos = V3::new(x, m.floor(x, z, BODY_R, c.max.y), z);
            if m.inside(x, z, BODY_R) != (x, z)
                || blocked(&m, x, z, pos.y, BODY_R)
                || (hull && (pos.y < 3.0 || m.ray(pos + up * EYE, up, 99.0) >= 99.0))
            {
                continue;
            }
            let mut b = Body {
                pos,
                grounded: true,
                ..Body::default()
            };
            let mut inp = Input::default();
            for t in 0..TICK_HZ * 12 {
                let k = r.next_u32();
                if t % 24 == 0 {
                    inp = Input {
                        yaw: k as u16,
                        mz: if k >> 16 & 7 == 0 { 0 } else { 127 },
                        mx: [0, 0, 127, -127][(k >> 19 & 3) as usize],
                        buttons: [0, JUMP, CROUCH, JUMP | CROUCH][(k >> 21 & 3) as usize],
                        ..Input::default()
                    };
                } else if k.is_multiple_of(TICK_HZ * 6) {
                    let side = |k: u32| (k & 255) as f32 / 255.0 - 0.5;
                    b.vel = b.vel + V3::new(side(k >> 8), 0.8, side(k >> 16)) * BLAST_PUSH;
                    b.grounded = false;
                }
                let was = b.pos + up * (b.height() * 0.5);
                step(&mut b, &inp, &m);
                if b.pos.y < m.void {
                    break;
                }
                // The way its middle went, on the level.
                let way = V3::new(b.pos.x - was.x, 0.0, b.pos.z - was.z);
                let went = way.len();
                assert!(
                    went < 1.0,
                    "{}: body {n} thrown {went} m in tick {t}, from {was:?}",
                    m.name
                );
                let hit = if went > 0.0 {
                    m.ray(was, way * (1.0 / went), went)
                } else {
                    0.0
                };
                assert!(
                    hit == 0.0 || hit >= went,
                    "{}: body {n} went {went} m through something at tick {t}, from {was:?} to {:?}",
                    m.name,
                    b.pos
                );
                assert!(
                    !hull || m.ray(b.eye(), up, 99.0) < 99.0,
                    "body {n} is out of the hull at tick {t}: {:?}",
                    b.pos
                );
            }
        }
    }
}

/// Ways through Chrysalis that a search found, each a body and the keys it
/// held: its middle goes through nothing on them now.
#[test]
fn the_ways_found_through_chrysalis_are_shut() {
    use sim::geom::V3;
    use sim::input::CROUCH;
    use sim::movement::{step, Body};
    let m = by_id(6).unwrap();
    let up = V3::new(0.0, 1.0, 0.0);
    for (way, pos, vel, tucked, yaw, buttons) in [
        (
            "under red's back ramp, whose edge and the room's wall push either way",
            V3::new(-21.0615, 1.2158, -4.209),
            V3::new(3.2363, 0.5654, -2.8213),
            false,
            32383,
            0,
        ),
        (
            "thrown up where the vault meets a half dome",
            V3::new(9.3486, 15.1963, 9.4141),
            V3::new(8.083, 8.7607, 9.3613),
            false,
            5493,
            CROUCH,
        ),
        (
            "legs let down a hair under the top of a tank",
            V3::new(-18.6064, 11.5996, 16.543),
            V3::new(-3.3887, -3.6914, -1.6875),
            true,
            23539,
            0,
        ),
    ] {
        let mut b = Body {
            pos,
            vel,
            grounded: false,
            crouched: tucked,
            duck: if tucked { CROUCH_TICKS } else { 0 },
        };
        let inp = Input {
            yaw,
            mz: 127,
            buttons,
            ..Input::default()
        };
        for t in 0..TICK_HZ / 4 {
            let was = b.pos + up * (b.height() * 0.5);
            step(&mut b, &inp, &m);
            let level = V3::new(b.pos.x - was.x, 0.0, b.pos.z - was.z);
            let went = level.len();
            assert!(
                went == 0.0 || m.ray(was, level * (1.0 / went), went) >= went,
                "{way}: through something at tick {t}, from {was:?} to {:?}",
                b.pos
            );
        }
    }
}

/// Nobody lies for good on ground too steep to stand on, neither standing
/// nor able to jump. The corners of Pithead's halls, over the rock's cut
/// ones, the notch between Icefall's snow shed and the mountain and the one
/// where Cloudbreak's north walk turns kept whoever fell in; and wherever two
/// steep faces met, one the grid had left a hair under the ground hung there.
#[test]
fn nobody_lies_for_good_on_steep_ground() {
    use sim::geom::V3;
    use sim::input::JUMP;
    use sim::movement::{step, Body};
    let mut falls = 0;
    for d in maps().into_iter().filter(|d| d.terrain.is_some()) {
        let m = d.build();
        let mut spots = Vec::new();
        // Down against every wall's faces, each tenth of a metre.
        for w in m.boxes.iter().copied().chain(m.solids.iter().map(|s| s.bounds())) {
            let r = BODY_R + 0.01;
            let (x0, x1, z0, z1) = (w.min.x - r, w.max.x + r, w.min.z - r, w.max.z + r);
            let along_x = (0..=((x1 - x0) * 10.0) as i32).flat_map(|k| [z0, z1].map(|z| (x0 + k as f32 * 0.1, z)));
            let along_z = (0..=((z1 - z0) * 10.0) as i32).flat_map(|k| [x0, x1].map(|x| (x, z0 + k as f32 * 0.1)));
            let beside = |&(x, z): &(f32, f32)| (w.min.y..w.max.y).contains(&(m.ground(x, z) + STEP));
            spots.extend(along_x.chain(along_z).filter(beside));
        }
        // And all over an arena, each quarter (a big map's mountains have
        // notches of their own, where only a flier gets).
        if !d.big() {
            let (nx, nz) = ((m.hi.0 - m.lo.0) as i32 * 4, (m.hi.1 - m.lo.1) as i32 * 4);
            let at = |i: i32, k: i32| (m.lo.0 + i as f32 * 0.25, m.lo.1 + k as f32 * 0.25);
            spots.extend((1..nx).flat_map(|i| (1..nz).map(move |k| at(i, k))));
        }
        // Whether it stands, or is lost to the void, within `ticks`.
        let away = |b: &mut Body, inp: &Input, ticks: u32| {
            (0..ticks).any(|_| {
                step(b, inp, &m);
                b.grounded || b.pos.y < m.void
            })
        };
        for (x, z) in spots {
            let y = m.ground(x, z) + 0.02;
            if m.ground_normal(x, z).y >= WALK_NY
                || y < m.void
                || m.inside(x, z, BODY_R) != (x, z)
                || blocked(&m, x, z, y, BODY_R)
            {
                continue;
            }
            falls += 1;
            let mut b = Body {
                pos: V3::new(x, y, z),
                ..Body::default()
            };
            if away(&mut b, &Input::default(), TICK_HZ * 2) {
                continue;
            }
            let out = (0..16u32).any(|k| {
                let inp = Input {
                    yaw: (k * 8192) as u16,
                    mz: 127,
                    buttons: if k < 8 { 0 } else { JUMP },
                    ..Input::default()
                };
                let mut b = b;
                away(&mut b, &inp, TICK_HZ * 2)
            });
            assert!(out, "{}: nobody gets out of {:?}", m.name, b.pos);
        }
    }
    assert!(falls >= 2000 || maps().len() == 1, "only {falls} falls tried");
}
