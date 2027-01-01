//! Vehicles as a player meets them: getting in and out, driving as the
//! driver's client predicts it, running people down, shooting a hull (as
//! the shooter saw it), blowing it up, and its coming back; and bots that
//! drive.

use sim::bot::Bot;
use sim::consts::*;
use sim::contact::TOP_EPS;
use sim::events::{Cause, Kind as Ev};
use sim::fmath;
use sim::geom::{rad_to_yaw, Aabb, V3};
use sim::input::*;
use sim::map::Map;
use sim::vehicle::{stick, Vehicle, DRIVER, FLIER, NO_TURRET, PASSENGER, SKIMMER, TRUCK};
use sim::world::{Phase, Rules, World};

const NO_LAG: [u32; MAX_FIGHTERS] = [0; MAX_FIGHTERS];

fn dry_fork() -> Map {
    sim::maps::canyon::DEF.build()
}

/// Two fighters on Dry Fork, countdown over: 0 (red) by red's first
/// vehicle, 1 (blue) far off.
fn world(teams: bool) -> World {
    let rules = Rules {
        teams,
        score_limit: 100,
        time_limit_ms: 0,
        ..Rules::doubles()
    };
    let mut w = World::new(dry_fork(), rules, 1, (5, 6));
    w.seat(0, 0);
    w.seat(1, 1);
    let idle = [Input::default(); MAX_FIGHTERS];
    while w.phase == Phase::Countdown {
        w.step(&idle, &NO_LAG);
    }
    let v = w.vehicles[0].pos;
    w.fighters[0].body.pos = V3::new(v.x - 2.0, w.map.ground(v.x - 2.0, v.z), v.z);
    w.fighters[1].body.pos = V3::new(50.0, 0.0, 0.0);
    w
}

fn press(w: &mut World, s: usize, inp: Input) {
    let mut inputs = [Input::default(); MAX_FIGHTERS];
    inputs[s] = inp;
    w.step(&inputs, &NO_LAG);
}

fn tap_use(w: &mut World, s: usize) {
    press(
        w,
        s,
        Input {
            buttons: USE,
            ..Input::default()
        },
    );
    press(w, s, Input::default());
}

#[test]
fn use_gets_in_at_the_wheel_then_out_beside_it() {
    let mut w = world(false);
    tap_use(&mut w, 0);
    assert_eq!(w.fighters[0].riding(), Some((0, DRIVER)));
    assert_eq!(w.vehicles[0].seats[DRIVER], 1);
    assert_eq!(w.fighters[0].body.pos, w.vehicles[0].mount(DRIVER));
    // A second gets the passenger's seat.
    w.fighters[1].body.pos = w.vehicles[0].pos + V3::new(-2.5, 0.0, 0.0);
    tap_use(&mut w, 1);
    assert_eq!(w.fighters[1].riding(), Some((0, PASSENGER)));
    tap_use(&mut w, 0);
    assert_eq!(w.fighters[0].riding(), None);
    assert_eq!(w.vehicles[0].seats[DRIVER], 0);
    let d = (w.fighters[0].body.pos - w.vehicles[0].pos).flat().len();
    assert!(d > VEH_HALF_W && d < 3.0, "beside it: {d}");
}

#[test]
fn a_driver_steers_and_cannot_shoot_and_a_passenger_can() {
    let mut w = world(false);
    tap_use(&mut w, 0);
    let shots = w.fighters[0].shots;
    let start = w.vehicles[0].pos;
    for _ in 0..TICK_HZ * 2 {
        press(
            &mut w,
            0,
            Input {
                buttons: FIRE,
                mz: 127,
                mx: 60,
                ..Input::default()
            },
        );
    }
    let v = w.vehicles[0];
    assert!((v.pos - start).flat().len() > 10.0, "it drove: {:?}", v.pos);
    assert!(v.yaw != 0, "it turned");
    assert_eq!(w.fighters[0].shots, shots, "the driver's hands are on the wheel");
    assert_eq!(w.fighters[0].body.pos, v.mount(DRIVER));
}

/// What a driver's client runs (fighter, then vehicle, then the seat) must
/// match the server to the bit, over slopes, the creek and boxes.
#[test]
fn the_vehicle_prediction_matches_the_server_bit_for_bit() {
    let mut w = world(false);
    tap_use(&mut w, 0);
    let map = w.map.clone();
    let mut mine = w.fighters[0];
    let mut car = w.vehicles[0];
    let mut rng = sim::rng::Pcg32::new(3, 3);
    let mut moved = 0.0f32;
    // Stuck against something: back up, turning the other way.
    let (mut stuck, mut backing) = (0u32, 0u32);
    for t in 0..TICK_HZ * 40 {
        let r = rng.next_u32();
        // Toward a point that wanders round the middle, with a shaky hand
        // and now and then a burst of reverse.
        let goal = V3::new(
            fmath::sin(t as f32 * 0.002) * 50.0,
            0.0,
            fmath::cos(t as f32 * 0.003) * 20.0,
        );
        let to = goal - w.vehicles[0].pos;
        let mut diff = fmath::atan2(to.z, to.x) / core::f32::consts::TAU - w.vehicles[0].yaw as f32 / 65536.0;
        diff -= fmath::round(diff);
        let shake = ((r >> 16) % 61) as f32 - 30.0;
        stuck = if w.vehicles[0].vel.flat().len() < 1.0 {
            stuck + 1
        } else {
            0
        };
        if stuck > TICK_HZ / 2 {
            backing = TICK_HZ;
        }
        backing = backing.saturating_sub(1);
        let steer = (diff * 6.0).clamp(-1.0, 1.0) * 97.0 + shake;
        let inp = Input {
            buttons: (r as u16) & (RELOAD | SWAP),
            yaw: (t * 31) as u16,
            pitch: 0,
            mx: if backing > 0 { -steer } else { steer } as i8,
            mz: if backing > 0 || (r >> 8).is_multiple_of(16) {
                -127
            } else {
                127
            },
        }
        .sanitized();
        let before = w.vehicles[0].pos;
        press(&mut w, 0, inp);
        mine.step_local(&inp, &map);
        car.step_local(&inp, &map);
        mine.body = car.seat_body(DRIVER);
        assert_eq!(car, w.vehicles[0], "tick {t}");
        assert_eq!(mine.body, w.fighters[0].body, "tick {t}");
        moved += (w.vehicles[0].pos - before).flat().len();
    }
    assert!(moved > 300.0, "it went places: {moved} m");
}

#[test]
fn a_fast_vehicle_runs_down_an_enemy_on_foot() {
    let mut w = world(false);
    tap_use(&mut w, 0);
    let v = w.vehicles[0];
    let (f, _) = v.axes();
    // Blue stands 25 m ahead of the hood.
    let at = v.pos + f * 25.0;
    w.fighters[1].body.pos = V3::new(at.x, w.map.ground(at.x, at.z), at.z);
    let mut died = None;
    for _ in 0..TICK_HZ * 3 {
        press(
            &mut w,
            0,
            Input {
                mz: 127,
                ..Input::default()
            },
        );
        if let Some(e) = w.events.as_slice().iter().find(|e| e.kind == Ev::Kill) {
            died = Some(*e);
            break;
        }
    }
    let e = died.expect("ran down");
    assert_eq!((e.a, e.b, e.c), (0, 1, Cause::Splatter as u16));
}

#[test]
fn shots_wreck_a_hull_and_its_riders_and_it_comes_back() {
    let mut w = world(false);
    tap_use(&mut w, 0);
    // Blue with a rifle 20 m off its hood.
    let v = w.vehicles[0];
    let (f, _) = v.axes();
    let at = v.pos + f * 20.0;
    w.fighters[1].body.pos = V3::new(at.x, w.map.ground(at.x, at.z), at.z);
    let mut wrecked = false;
    for _ in 0..TICK_HZ * 30 {
        let hull = w.vehicles[0].pos + V3::new(0.0, 0.5, 0.0);
        let d = hull - w.fighters[1].eye();
        let yaw = rad_to_yaw(fmath::atan2(d.z, d.x));
        let pitch = fmath::round(fmath::atan2(d.y, d.flat().len()) * (65536.0 / core::f32::consts::TAU)) as i16;
        let mut inputs = [Input::default(); MAX_FIGHTERS];
        inputs[1] = Input {
            buttons: if w.tick.is_multiple_of(2) { FIRE } else { 0 },
            yaw,
            pitch,
            ..Input::default()
        };
        if w.fighters[1].gun().mag == 0 {
            inputs[1].buttons |= RELOAD;
        }
        w.step(&inputs, &NO_LAG);
        if w.events.as_slice().iter().any(|e| e.kind == Ev::Wreck) {
            wrecked = true;
            break;
        }
    }
    assert!(wrecked, "health left {}", w.vehicles[0].health);
    assert!(!w.vehicles[0].active);
    assert!(!w.fighters[0].alive, "its driver went with it");
    assert_eq!(w.fighters[0].riding(), None);
    let idle = [Input::default(); MAX_FIGHTERS];
    for _ in 0..ticks(31_000) {
        w.step(&idle, &NO_LAG);
    }
    assert!(w.vehicles[0].active, "back after its respawn");
    assert_eq!(w.vehicles[0].pos, w.map.vehicles[0].pos);
}

/// A rocket beside a truck throws it: up off its wheels and away from
/// the blast, a second or more in the air, and down again on the ground a
/// few metres off, hurt but whole.
#[test]
fn a_rocket_throws_a_truck() {
    let mut w = world(false);
    w.fighters[0].body.pos = V3::new(-50.0, 0.0, 0.0);
    let v = w.vehicles[0];
    let (_, r) = v.axes();
    // Blue with a rocket, 14 m off its right flank, aimed at the ground
    // under its door.
    let at = v.pos + r * 14.0;
    w.fighters[1].body.pos = V3::new(at.x, w.map.ground(at.x, at.z), at.z);
    w.fighters[1].guns[w.fighters[1].cur as usize & 1] = sim::fighter::Gun::full(sim::arms::ROCKET);
    let door = v.pos + r * (VEH_HALF_W + 0.3);
    let d = V3::new(door.x, w.map.ground(door.x, door.z) + 0.2, door.z) - w.fighters[1].eye();
    let yaw = rad_to_yaw(fmath::atan2(d.z, d.x));
    let pitch = fmath::round(fmath::atan2(d.y, d.flat().len()) * (65536.0 / core::f32::consts::TAU)) as i16;
    let aim = Input {
        yaw,
        pitch,
        ..Input::default()
    };
    press(&mut w, 1, Input { buttons: FIRE, ..aim });
    let (mut air, mut top, mut landed) = (0u32, 0.0f32, false);
    for _ in 0..TICK_HZ * 4 {
        press(&mut w, 1, aim);
        let h = &w.vehicles[0];
        let off = h.pos.y - w.map.ground(h.pos.x, h.pos.z);
        top = top.max(off);
        if !h.grounded {
            air += 1;
        } else if air > 0 {
            landed = true;
        }
    }
    let h = w.vehicles[0];
    assert!(h.active && h.health < VEH_HEALTH, "hurt, not wrecked: {}", h.health);
    assert!(top > 2.0, "thrown {top} m up");
    assert!(air as f32 * DT > 1.0, "{} s in the air", air as f32 * DT);
    assert!(landed && h.grounded, "down again");
    let gone = (h.pos - v.pos).flat();
    assert!(gone.len() > 5.0, "thrown {} m", gone.len());
    assert!(gone.dot(r) < 0.0, "away from the blast");
}

/// The truck's steel stops a shot and its glass doesn't: a driver's chest
/// is behind the door, their head behind the window; the bed's sides are
/// higher than the sill, and a passenger's chest stands over them.
#[test]
fn steel_stops_a_shot_and_glass_does_not() {
    let rules = Rules {
        teams: false,
        score_limit: 100,
        time_limit_ms: 0,
        ..Rules::doubles()
    };
    let mut w = World::new(dry_fork(), rules, 1, (5, 6));
    for s in 0..3 {
        w.seat(s, s as u8 & 1);
    }
    let idle = [Input::default(); MAX_FIGHTERS];
    while w.phase == Phase::Countdown {
        w.step(&idle, &NO_LAG);
    }
    let v = w.vehicles[0].pos;
    for s in [0, 2] {
        w.fighters[s].body.pos = V3::new(v.x - 2.0, w.map.ground(v.x - 2.0, v.z), v.z);
        tap_use(&mut w, s);
    }
    assert_eq!(w.fighters[0].riding(), Some((0, DRIVER)));
    assert_eq!(w.fighters[2].riding(), Some((0, PASSENGER)));
    // Blue 12 m off its flank, its eye level with what it aims at, fires
    // once.
    let shoot = |w: &mut World, at: V3| {
        let (_, r) = w.vehicles[0].axes();
        let from = at + r * 12.0;
        w.fighters[1].body.pos = V3::new(from.x, from.y - EYE, from.z);
        let d = at - w.fighters[1].eye();
        let mut inputs = [Input::default(); MAX_FIGHTERS];
        inputs[1] = Input {
            buttons: FIRE,
            yaw: rad_to_yaw(fmath::atan2(d.z, d.x)),
            pitch: fmath::round(fmath::atan2(d.y, d.flat().len()) * (65536.0 / core::f32::consts::TAU)) as i16,
            ..Input::default()
        };
        w.step(&inputs, &NO_LAG);
        // The burst over and the trigger let go before the next.
        for _ in 0..TICK_HZ {
            w.step(&[Input::default(); MAX_FIGHTERS], &NO_LAG);
        }
    };
    let hull = w.vehicles[0].health;
    let chest = w.vehicles[0].mount(DRIVER) + V3::new(0.0, CHEST_Y_CROUCH, 0.0);
    shoot(&mut w, chest);
    assert!(
        w.vehicles[0].health < hull,
        "the door took the shot at its driver's chest"
    );
    assert_eq!(w.fighters[0].shield, SHIELD_MAX, "and the driver none of it");
    let hull = w.vehicles[0].health;
    let head = w.vehicles[0].mount(DRIVER) + V3::new(0.0, HEAD_Y_CROUCH, 0.0);
    shoot(&mut w, head);
    assert!(w.fighters[0].shield < SHIELD_MAX, "the window stopped nothing");
    assert_eq!(w.vehicles[0].health, hull, "and the hull took none of that");
    // Between the sill and the bed's rail, behind the cab: steel.
    let hull = w.vehicles[0].health;
    let (f, _) = w.vehicles[0].axes();
    let rail = w.vehicles[0].pos + f * (VEH_BED_X - 1.5) + V3::new(0.0, (VEH_SILL + VEH_BED_H) / 2.0, 0.0);
    shoot(&mut w, rail);
    assert!(w.vehicles[0].health < hull, "the bed's side took it");
    assert_eq!(w.fighters[2].shield, SHIELD_MAX, "not the passenger standing behind it");
    let hull = w.vehicles[0].health;
    let chest = w.vehicles[0].mount(PASSENGER) + V3::new(0.0, CHEST_Y, 0.0);
    shoot(&mut w, chest);
    assert!(
        w.fighters[2].shield < SHIELD_MAX,
        "the passenger is over the bed's sides"
    );
    assert_eq!(w.vehicles[0].health, hull, "which that shot went over");
}

/// A shot is checked against the hull where the shooter saw it: rewound
/// with it, so a shot at where it was 25 ticks ago (4 m back at speed)
/// hits with that much lag and misses without.
#[test]
fn a_shot_meets_the_hull_where_the_shooter_saw_it() {
    let run = |lag_ticks: u32| {
        let mut w = world(false);
        tap_use(&mut w, 0);
        let go = Input {
            mz: 127,
            ..Input::default()
        };
        // Three seconds: up the hill beside red's base and over its top, at
        // speed again on the way down.
        for _ in 0..TICK_HZ * 3 {
            press(&mut w, 0, go);
        }
        let mut seen = Vec::new();
        for _ in 0..30 {
            press(&mut w, 0, go);
            seen.push(w.vehicles[0].pos);
        }
        // The pose written at the end of the tick 25 before the next.
        let then = seen[seen.len() - 25];
        let (f, r) = w.vehicles[0].axes();
        assert!((w.vehicles[0].pos - then).dot(f) > VEH_HALF_L + 1.0, "it moved on");
        // Blue high over its flank, aiming at where it was.
        let at = then + r * 12.0;
        w.fighters[1].body.pos = V3::new(at.x, w.map.ground(at.x, at.z) + 6.0, at.z);
        let d = then + V3::new(0.0, 0.7, 0.0) - w.fighters[1].eye();
        let mut inputs = [Input::default(); MAX_FIGHTERS];
        inputs[0] = go;
        inputs[1] = Input {
            buttons: FIRE,
            yaw: rad_to_yaw(fmath::atan2(d.z, d.x)),
            pitch: fmath::round(fmath::atan2(d.y, d.flat().len()) * (65536.0 / core::f32::consts::TAU)) as i16,
            ..Input::default()
        };
        let mut lag = NO_LAG;
        lag[1] = lag_ticks << 8;
        let health = w.vehicles[0].health;
        w.step(&inputs, &lag);
        w.vehicles[0].health < health
    };
    assert!(run(25), "the hull where blue saw it was hit");
    assert!(!run(0), "where it is now, it wasn't");
}

#[test]
fn bots_drive_on_dry_fork() {
    let rules = Rules {
        score_limit: 1000,
        time_limit_ms: 0,
        ..Rules::big_team()
    };
    let mut w = World::new(dry_fork(), rules, 3, (1, 2));
    let mut bots: Vec<Bot> = (0..MAX_FIGHTERS).map(|s| Bot::new(3, s, 0.6)).collect();
    for s in 0..MAX_FIGHTERS {
        w.seat(s, (s & 1) as u8);
    }
    let mut inputs = [Input::default(); MAX_FIGHTERS];
    let (mut driven, mut rides, mut kills) = (0u32, 0u32, 0u32);
    for _ in 0..30_000 {
        for (s, b) in bots.iter_mut().enumerate() {
            inputs[s] = b.think(&w, s);
        }
        w.step(&inputs, &NO_LAG);
        driven += w
            .vehicles
            .iter()
            .filter(|v| v.active && v.driver().is_some() && v.vel.flat().len() > 3.0)
            .count() as u32;
        for e in w.events.as_slice() {
            rides += (e.kind == Ev::Ride && e.c == 0) as u32;
            kills += (e.kind == Ev::Kill) as u32;
        }
    }
    assert!(rides >= 4, "bots got in {rides} times");
    assert!(driven > TICK_HZ * 20, "bots drove for {} s", driven / TICK_HZ);
    assert!(kills >= 20, "and still fought: {kills} kills");
}

/// From beside its cab, USE on a minigun truck takes the wheel; from beside
/// its bed, the gun; and with the gun taken, the wheel from anywhere.
#[test]
fn use_takes_the_seat_its_nearest_on_a_turret_truck() {
    let mut w = world(false);
    let i = turret_truck(&w);
    let v = w.vehicles[i];
    let (f, r) = v.axes();
    w.fighters[0].body.pos = v.pos + f * 0.5 + r * -2.0;
    tap_use(&mut w, 0);
    assert_eq!(w.fighters[0].riding(), Some((i, DRIVER)), "at the wheel from its cab");
    tap_use(&mut w, 0);
    assert_eq!(w.fighters[0].riding(), None);
    w.fighters[0].body.pos = v.pos + f * -2.0 + r * 2.0;
    tap_use(&mut w, 0);
    assert_eq!(w.fighters[0].riding(), Some((i, PASSENGER)), "on the gun from its bed");
    w.fighters[1].body.pos = v.pos + f * -2.0 + r * -2.0;
    tap_use(&mut w, 1);
    assert_eq!(w.fighters[1].riding(), Some((i, DRIVER)), "the wheel, the gun taken");
}

/// Dry Fork's minigun trucks: its second vehicle and its mirror.
fn turret_truck(w: &World) -> usize {
    (0..w.vehicles.len())
        .find(|&i| w.vehicles[i].active && w.vehicles[i].turret == sim::vehicle::MINIGUN)
        .expect("a minigun truck on Dry Fork")
}

/// A gunner holds the minigun's trigger at an enemy off its hood: the
/// barrels spin up first, then it pours rounds (never its own gun's)
/// from the turret's muzzle and kills; held on, it runs hot and vents.
/// What its client predicts of the turret is the server's to the bit.
#[test]
fn a_gunner_spins_up_the_minigun_kills_and_it_runs_hot() {
    let mut w = world(false);
    let i = turret_truck(&w);
    let v = w.vehicles[i];
    // Seat 0 walks up to its bed and gets on the gun, though the wheel is
    // free: USE takes the seat it is nearest.
    w.fighters[0].body.pos = v.pos + v.axes().0 * -3.0;
    tap_use(&mut w, 0);
    assert_eq!(w.fighters[0].riding(), Some((i, PASSENGER)), "on the gun from its bed");
    assert_eq!(w.fighters[0].gunning(&w.map), sim::vehicle::MINIGUN);
    assert_eq!(w.fighters[0].body.pos, w.vehicles[i].mount(PASSENGER));
    // Blue 18 m off its hood.
    let (f, _) = v.axes();
    let at = v.pos + f * 18.0;
    w.fighters[1].body.pos = V3::new(at.x, w.map.ground(at.x, at.z), at.z);
    let map = w.map.clone();
    let mut mine = w.fighters[0];
    let mag = w.fighters[0].gun().mag;
    let (mut first, mut killed, mut rounds) = (None, None, 0);
    for t in 0..ticks(4000) {
        let d = w.fighters[1].body.pos + V3::new(0.0, CHEST_Y, 0.0) - w.fighters[0].eye();
        let inp = Input {
            buttons: FIRE,
            yaw: rad_to_yaw(fmath::atan2(d.z, d.x)),
            pitch: fmath::round(fmath::atan2(d.y, d.flat().len()) * (65536.0 / core::f32::consts::TAU)) as i16,
            ..Input::default()
        };
        press(&mut w, 0, inp);
        mine.step_local(&inp, &map);
        mine.body = w.fighters[0].body;
        assert_eq!(mine.mount, w.fighters[0].mount, "tick {t}");
        for e in w.events.as_slice() {
            if e.kind == Ev::Shot && e.a == 0 {
                assert_eq!(e.c, Cause::Minigun as u16);
                let muzzle = w.vehicles[i].muzzle((e.end - e.pos).norm());
                assert!((e.pos - muzzle).len() < 0.2, "from the muzzle");
                first.get_or_insert(t);
                rounds += 1;
            }
            if e.kind == Ev::Kill && e.b == 1 {
                assert_eq!(e.c, Cause::Minigun as u16);
                killed.get_or_insert(t);
            }
        }
        if killed.is_some() {
            break;
        }
    }
    let spin = ticks(sim::arms::MINIGUN.spin_ms);
    let first = first.expect("it fired");
    assert!(first + 1 >= spin, "spun up first: {first} of {spin}");
    let killed = killed.expect("it killed") - first;
    assert!(killed < ticks(2500), "{killed} ticks, {rounds} rounds");
    assert_eq!(w.fighters[0].gun().mag, mag, "its own gun never fired");
    // Held on at nothing, it runs hot and vents: a pause in its rounds.
    let mut quiet = 0;
    for _ in 0..ticks(8000) {
        press(
            &mut w,
            0,
            Input {
                buttons: FIRE,
                ..Input::default()
            },
        );
        quiet = if w.events.as_slice().iter().any(|e| e.kind == Ev::Shot && e.a == 0) {
            0
        } else {
            quiet + 1
        };
        if quiet > ticks(1000) {
            break;
        }
    }
    assert!(w.fighters[0].mount.vent, "vented: {:?}", w.fighters[0].mount);
}

/// A driver drives a vehicle at a waypoint: steering toward it, the
/// throttle held to `top` m/s.
fn toward(v: &sim::vehicle::Vehicle, gx: f32, gz: f32, top: f32) -> Input {
    let to = V3::new(gx - v.pos.x, 0.0, gz - v.pos.z);
    let mut diff = fmath::atan2(to.z, to.x) / core::f32::consts::TAU - v.yaw as f32 / 65536.0;
    diff -= fmath::round(diff);
    Input {
        mx: ((diff * 8.0).clamp(-1.0, 1.0) * 127.0) as i8,
        mz: if v.vel.flat().len() < top { 127 } else { 0 },
        ..Input::default()
    }
}

/// Up red's ramp and onto its base's roof, at speed or slowly: the nose
/// rides the slope ahead of the middle, never shoved off its foot.
#[test]
fn a_truck_drives_up_the_ramp_onto_the_base() {
    for top in [8.0, VEH_TOP] {
        let mut w = world(false);
        tap_use(&mut w, 0);
        let start = (-135.0, 0.0);
        let path = [(-124.0, 0.0), (-115.0, 0.0), (-104.0, 0.0)];
        w.vehicles[0].pos = V3::new(start.0, w.map.ground(start.0, start.1), start.1);
        w.vehicles[0].yaw = 0;
        let mut k = 0;
        for _ in 0..TICK_HZ * 6 {
            let v = w.vehicles[0];
            let (gx, gz) = path[k];
            if (V3::new(gx, 0.0, gz) - v.pos).flat().len() < 2.0 {
                k += 1;
                if k == path.len() {
                    break;
                }
                continue;
            }
            press(&mut w, 0, toward(&v, gx, gz, top));
        }
        let v = w.vehicles[0];
        assert_eq!(k, path.len(), "at {top} m/s it stopped at {:?}", v.pos);
        assert!(v.pos.y > 4.4 && v.grounded, "on the roof: {:?}", v.pos);
    }
}

/// Two trucks driven into each other don't pass through: their hulls stay
/// apart, the one hit is shoved on, and the one that hit slows.
#[test]
fn trucks_crash_into_each_other() {
    let mut w = world(false);
    tap_use(&mut w, 0);
    let v = w.vehicles[0];
    let (f, _) = v.axes();
    let at = v.pos + f * 14.0;
    w.vehicles[1].pos = V3::new(at.x, w.map.ground(at.x, at.z), at.z);
    w.vehicles[1].yaw = v.yaw.wrapping_add(16384);
    w.vehicles[1].vel = V3::ZERO;
    let parked = w.vehicles[1].pos;
    let (mut top, mut hit) = (0.0f32, false);
    for _ in 0..TICK_HZ * 3 {
        press(
            &mut w,
            0,
            Input {
                mz: 127,
                ..Input::default()
            },
        );
        let (a, b) = (w.vehicles[0], w.vehicles[1]);
        let mut near = f32::MAX;
        for ca in a.circles() {
            for cb in b.circles() {
                near = near.min((cb - ca).flat().len());
            }
        }
        assert!(near > 2.0 * VEH_HULL_R - 0.05, "hulls through each other: {near}");
        let speed = a.vel.flat().len();
        top = top.max(speed);
        hit |= (b.pos - parked).flat().len() > 0.5;
    }
    assert!(hit, "the parked truck was shoved");
    assert!(top > 10.0, "it got going: {top}");
    assert!(w.vehicles[0].health < VEH_HEALTH, "the one that hit is hurt");
    assert!(w.vehicles[1].health < VEH_HEALTH, "and the one it hit");
    assert!(w.vehicles[0].active && w.vehicles[1].active, "not wrecked by one ram");
}

/// Head on at full speed, both go up and their riders with them.
#[test]
fn a_head_on_crash_at_speed_wrecks_both() {
    let mut w = world(false);
    tap_use(&mut w, 0);
    let v = w.vehicles[0];
    let (f, _) = v.axes();
    let at = v.pos + f * 30.0;
    w.vehicles[1].pos = V3::new(at.x, w.map.ground(at.x, at.z), at.z);
    w.vehicles[1].yaw = v.yaw.wrapping_add(32768);
    // Blue at the other's wheel.
    let b = w.vehicles[1].pos - f * 2.0;
    w.fighters[1].body.pos = V3::new(b.x, w.map.ground(b.x, b.z), b.z);
    tap_use(&mut w, 1);
    assert_eq!(w.fighters[1].riding(), Some((1, DRIVER)));
    // Both already at full speed, at each other.
    w.vehicles[0].vel = f * VEH_TOP;
    w.vehicles[1].vel = f * -VEH_TOP;
    let mut wrecks = 0;
    let go = Input {
        mz: 127,
        ..Input::default()
    };
    for _ in 0..TICK_HZ * 2 {
        let mut inputs = [Input::default(); MAX_FIGHTERS];
        inputs[0] = go;
        inputs[1] = go;
        w.step(&inputs, &NO_LAG);
        wrecks += w.events.as_slice().iter().filter(|e| e.kind == Ev::Wreck).count();
    }
    assert_eq!(wrecks, 2, "both wrecked");
    assert!(!w.fighters[0].alive && !w.fighters[1].alive, "their drivers with them");
}

/// A slow truck hurts, not kills; the one it meets is carried off ahead,
/// hit once, not dragged.
#[test]
fn a_slow_truck_hurts_and_carries_off() {
    let mut w = world(false);
    tap_use(&mut w, 0);
    let v = w.vehicles[0];
    let (f, _) = v.axes();
    let at = v.pos + f * 8.0;
    w.fighters[1].body.pos = V3::new(at.x, w.map.ground(at.x, at.z), at.z);
    let mut hits = 0;
    for _ in 0..TICK_HZ * 2 {
        let fast = w.vehicles[0].vel.flat().len() > 3.6;
        press(
            &mut w,
            0,
            Input {
                // Held near 3.6 m/s till it hits, then braked.
                mz: if hits > 0 {
                    -127
                } else if fast {
                    0
                } else {
                    127
                },
                ..Input::default()
            },
        );
        hits += w
            .events
            .as_slice()
            .iter()
            .filter(|e| e.kind == Ev::Hit && e.b == 1)
            .count();
    }
    assert!(w.fighters[1].alive, "a slow hit is not a kill");
    assert!(
        w.fighters[1].health + w.fighters[1].shield < HEALTH_MAX + SHIELD_MAX,
        "but it hurts"
    );
    assert_eq!(hits, 1, "hit once");
}

/// Every tick's hash through five scripted contacts, folded: a fast truck
/// through a still enemy; the same at a driver's depth through one
/// strafing across (met where the driver saw them); a slow carry-off; a
/// teammate spared; two trucks head-on into a wreck. Pinned so a change
/// to how contacts are stepped that should change nothing changes nothing
/// (Dry Fork's golden has bots that seldom meet).
const CONTACTS: u64 = 0x3693_acb3_fc63_5243;

#[test]
fn run_downs_and_crashes_hash_as_before() {
    let mut fold = 0u64;
    // Each scenario's splatters (kills or hits of seat 1) and wrecks.
    let mut run =
        |w: &mut World, ticks: u32, inputs: &dyn Fn(u32, &World) -> [Input; MAX_FIGHTERS], lag: [u32; MAX_FIGHTERS]| {
            let (mut splats, mut wrecks) = (0, 0);
            for t in 0..ticks {
                let i = inputs(t, w);
                w.step(&i, &lag);
                fold = sim::rng::splitmix64(fold ^ w.hash());
                for e in w.events.as_slice() {
                    // A hit's `c` is its damage; a kill's, its cause.
                    let splat = e.kind == Ev::Hit || (e.kind == Ev::Kill && e.c == Cause::Splatter as u16);
                    splats += (splat && e.b == 1) as u32;
                    wrecks += (e.kind == Ev::Wreck) as u32;
                }
            }
            (splats, wrecks)
        };
    let go = |mz: i8| Input { mz, ..Input::default() };
    // 1. Fast, through a still enemy 25 m ahead.
    let mut w = world(false);
    tap_use(&mut w, 0);
    let (f, r) = w.vehicles[0].axes();
    let at = w.vehicles[0].pos + f * 25.0;
    w.fighters[1].body.pos = V3::new(at.x, w.map.ground(at.x, at.z), at.z);
    let one = run(
        &mut w,
        TICK_HZ * 3,
        &|_, _| {
            let mut i = [Input::default(); MAX_FIGHTERS];
            i[0] = go(127);
            i
        },
        NO_LAG,
    );
    assert!(one.0 >= 1 && !w.fighters[1].alive, "1: {one:?}");
    // 2. At 8 ticks' depth, through one strafing across its path.
    let mut w = world(false);
    tap_use(&mut w, 0);
    let at = w.vehicles[0].pos + f * 20.0 - r * 0.6;
    w.fighters[1].body.pos = V3::new(at.x, w.map.ground(at.x, at.z), at.z);
    w.fighters[1].yaw = w.vehicles[0].yaw;
    let mut lag = NO_LAG;
    lag[0] = 8 << 8;
    let two = run(
        &mut w,
        TICK_HZ * 3,
        &|t, w| {
            let mut i = [Input::default(); MAX_FIGHTERS];
            i[0] = go(127);
            i[1] = Input {
                yaw: w.vehicles[0].yaw,
                mx: if (t / 20) % 2 == 0 { 127 } else { -127 },
                ..Input::default()
            };
            i
        },
        lag,
    );
    assert!(two.0 >= 1, "2: {two:?}");
    // 3. Slow, near 3.6 m/s, into one 8 m ahead, braked once it hurt them.
    let mut w = world(false);
    tap_use(&mut w, 0);
    let at = w.vehicles[0].pos + f * 8.0;
    w.fighters[1].body.pos = V3::new(at.x, w.map.ground(at.x, at.z), at.z);
    let three = run(
        &mut w,
        TICK_HZ * 2,
        &|_, w| {
            let mut i = [Input::default(); MAX_FIGHTERS];
            let fast = w.vehicles[0].vel.flat().len() > 3.6;
            let hurt = w.fighters[1].health + w.fighters[1].shield < HEALTH_MAX + SHIELD_MAX;
            i[0] = go(if hurt {
                -127
            } else if fast {
                0
            } else {
                127
            });
            i
        },
        NO_LAG,
    );
    assert!(three.0 >= 1 && w.fighters[1].alive, "3: {three:?}");
    // 4. Sides on, friendly fire off: a teammate 20 m ahead is spared.
    let mut w = world(true);
    w.rules.friendly_fire = false;
    w.fighters[1].team = 0;
    tap_use(&mut w, 0);
    let at = w.vehicles[0].pos + f * 20.0;
    w.fighters[1].body.pos = V3::new(at.x, w.map.ground(at.x, at.z), at.z);
    let four = run(
        &mut w,
        TICK_HZ * 3,
        &|_, _| {
            let mut i = [Input::default(); MAX_FIGHTERS];
            i[0] = go(127);
            i
        },
        NO_LAG,
    );
    assert!(four.0 == 0 && w.fighters[1].health == HEALTH_MAX, "4: {four:?}");
    // 5. Head-on at full speed, both driven.
    let mut w = world(false);
    tap_use(&mut w, 0);
    let v = w.vehicles[0];
    let at = v.pos + f * 30.0;
    w.vehicles[1].pos = V3::new(at.x, w.map.ground(at.x, at.z), at.z);
    w.vehicles[1].yaw = v.yaw.wrapping_add(32768);
    let b = w.vehicles[1].pos - f * 2.0;
    w.fighters[1].body.pos = V3::new(b.x, w.map.ground(b.x, b.z), b.z);
    tap_use(&mut w, 1);
    w.vehicles[0].vel = f * VEH_TOP;
    w.vehicles[1].vel = f * -VEH_TOP;
    let five = run(
        &mut w,
        TICK_HZ * 2,
        &|_, _| {
            let mut i = [Input::default(); MAX_FIGHTERS];
            i[0] = go(127);
            i[1] = go(127);
            i
        },
        NO_LAG,
    );
    assert_eq!(five.1, 2, "5: {five:?}");
    assert_eq!(fold, CONTACTS, "contacts fold to {fold:#018x}");
}

/// A run-down seen at share 0 (the victim drawn on the driver's present,
/// predicted) meets the body where it is, never where it stood the
/// driver's depth ago; at the whole share, where the driver saw it.
fn run_down_seen(share: u8) -> u32 {
    let mut w = world(false);
    tap_use(&mut w, 0);
    let (f, r) = w.vehicles[0].axes();
    let at = w.vehicles[0].pos + f * 14.0;
    w.fighters[1].body.pos = V3::new(at.x, w.map.ground(at.x, at.z), at.z);
    let mut lag = sim::world::Lag::past(NO_LAG);
    lag.depth_q8[0] = 10 << 8;
    lag.seen[0].share[1] = share;
    let (mut moved, mut splats) = (false, 0);
    let mut inputs = [Input::default(); MAX_FIGHTERS];
    inputs[0] = Input {
        mz: 127,
        ..Input::default()
    };
    for _ in 0..TICK_HZ * 2 {
        // Just before the hood reaches it, it is somewhere else (as if it
        // dived clear in the driver's last few ticks).
        let ahead = (w.fighters[1].body.pos - w.vehicles[0].pos).dot(f);
        if !moved && ahead < VEH_HALF_L + BODY_R + 0.8 {
            let p = w.fighters[1].body.pos + r * 4.0;
            w.fighters[1].body.pos = V3::new(p.x, w.map.ground(p.x, p.z), p.z);
            moved = true;
        }
        w.step_with(&inputs, &lag);
        splats += w
            .events
            .as_slice()
            .iter()
            .filter(|e| e.kind == Ev::Hit && e.b == 1)
            .count() as u32;
    }
    assert!(moved);
    splats
}

#[test]
fn a_run_down_at_share_zero_meets_the_body_where_it_is() {
    assert!(
        run_down_seen(SHARE_FULL) > 0,
        "the whole share: met where the driver saw it"
    );
    assert_eq!(run_down_seen(0), 0, "none of it: it is clear");
}

/// Whether a body at `p` overlaps hull `v`'s footprint (as solid hulls
/// put bodies out of it).
fn in_hull(v: &sim::vehicle::Vehicle, p: V3) -> bool {
    let (s, c) = sim::geom::yaw_sincos(v.yaw);
    let hull = sim::solid::Solid {
        shape: sim::solid::Shape::Turned {
            x: v.pos.x,
            z: v.pos.z,
            hx: VEH_HALF_L,
            hz: VEH_HALF_W,
            c,
            s,
        },
        y0: v.pos.y,
        y1: v.pos.y + VEH_H,
    };
    hull.push(p.x, p.z, BODY_R - 0.01).is_some()
}

/// Running at a parked truck's side: stopped at it, never through it, and
/// the truck never moves for it.
#[test]
fn a_parked_truck_stops_a_runner_at_its_side() {
    let mut w = world(false);
    let v = w.vehicles[0];
    let (_, r) = v.axes();
    let at = v.pos + r * 6.0;
    w.fighters[1].body.pos = V3::new(at.x, w.map.ground(at.x, at.z), at.z);
    let toward = rad_to_yaw(fmath::atan2(-r.z, -r.x));
    let mut inputs = [Input::default(); MAX_FIGHTERS];
    inputs[1] = Input {
        yaw: toward,
        mz: 127,
        ..Input::default()
    };
    for _ in 0..TICK_HZ * 3 {
        w.step(&inputs, &NO_LAG);
        assert!(!in_hull(&w.vehicles[0], w.fighters[1].body.pos), "ran into the hull");
    }
    let side = (w.fighters[1].body.pos - v.pos).flat().dot(r);
    assert!(fmath::fabs(side - (VEH_HALF_W + BODY_R)) < 0.05, "stopped {side} m out");
    assert_eq!(w.vehicles[0].pos, v.pos, "the hull gave way");
}

/// A truck too slow to run anyone down pushes them ahead of it, unhurt.
#[test]
fn a_creeping_truck_pushes_without_hurting() {
    let mut w = world(false);
    tap_use(&mut w, 0);
    let (f, _) = w.vehicles[0].axes();
    let at = w.vehicles[0].pos + f * 6.0;
    w.fighters[1].body.pos = V3::new(at.x, w.map.ground(at.x, at.z), at.z);
    let start = w.fighters[1].body.pos;
    for _ in 0..TICK_HZ * 5 {
        let slow = w.vehicles[0].vel.flat().len() < 2.0;
        press(
            &mut w,
            0,
            Input {
                mz: if slow { 127 } else { 0 },
                ..Input::default()
            },
        );
        assert!(!in_hull(&w.vehicles[0], w.fighters[1].body.pos), "inside the hull");
    }
    let pushed = (w.fighters[1].body.pos - start).flat().dot(f);
    assert!(pushed > 4.0, "pushed only {pushed} m");
    let f1 = &w.fighters[1];
    assert!(
        f1.alive && f1.health == HEALTH_MAX && f1.shield == SHIELD_MAX,
        "hurt: {f1:?}"
    );
}

/// Pinned between a truck and a wall: left where the wall holds it,
/// unhurt; the truck drives as if it weren't there.
#[test]
fn a_body_against_a_wall_is_left_where_the_wall_holds_it() {
    let run = |body: bool| {
        let rules = Rules {
            score_limit: 100,
            time_limit_ms: 0,
            ..Rules::doubles()
        };
        let mut w = World::new(Map::open(), rules, 1, (5, 6));
        w.seat(0, 0);
        w.seat(1, 1);
        let idle = [Input::default(); MAX_FIGHTERS];
        while w.phase == Phase::Countdown {
            w.step(&idle, &NO_LAG);
        }
        // Truck 0 near the east wall (x = 50), creeping at it under
        // SPLAT_SPEED; seat 1 between, its back to the wall.
        let hull = sim::vehicle::Vehicle {
            seats: [1, 0],
            vel: V3::new(2.0, 0.0, 0.0),
            ..sim::vehicle::Vehicle::new(V3::new(44.0, 0.0, 0.0), 0, 0, sim::vehicle::NO_TURRET)
        };
        w.vehicles[0] = hull;
        w.fighters[0].ride = sim::fighter::Fighter::ride_of(0, DRIVER);
        w.fighters[0].body = hull.seat_body(DRIVER);
        w.fighters[1].body.pos = if body {
            V3::new(49.5, 0.0, 0.0)
        } else {
            V3::new(0.0, 0.0, 40.0)
        };
        let mut inputs = [Input::default(); MAX_FIGHTERS];
        let mut track = Vec::new();
        for _ in 0..TICK_HZ * 3 {
            // Creeping: never fast enough to run anyone down.
            inputs[0].mz = if w.vehicles[0].vel.flat().len() < 2.0 { 30 } else { 0 };
            w.step(&inputs, &NO_LAG);
            track.push(w.vehicles[0].pos);
            assert!(w.fighters[1].body.pos.x <= 50.0 - BODY_R + 0.01, "into the wall");
        }
        (track, w.fighters[1])
    };
    let (with, f1) = run(true);
    let (without, _) = run(false);
    assert_eq!(with, without, "the truck gave way to a body");
    assert!(f1.alive && f1.health == HEALTH_MAX, "hurt: {f1:?}");
}

/// One stood up against a wall is pushed along it by a truck creeping by, as
/// one in the open is. The grid leaves them a hair inside it, and that hair
/// kept them where they were, the truck driving through them.
#[test]
fn a_creeping_truck_pushes_somebody_along_a_wall() {
    let mut w = floor_with(&[], TRUCK, 0.0);
    // Along the wall at z 50, its side just off it.
    let v = &mut w.vehicles[0];
    v.pos = V3::new(0.0, 0.0, 48.8);
    v.seats = [2, 0];
    let body = v.seat_body(DRIVER);
    w.fighters[1].ride = sim::fighter::Fighter::ride_of(0, DRIVER);
    w.fighters[1].body = body;
    w.fighters[0].body.pos = V3::new(6.0, 0.0, 49.0);
    let mut inputs = [Input::default(); MAX_FIGHTERS];
    for t in 0..TICK_HZ * 6 {
        // Into the wall, then stood there.
        inputs[0].yaw = 16384;
        inputs[0].mz = if t < TICK_HZ / 2 { 127 } else { 0 };
        inputs[1].mz = if t > TICK_HZ && w.vehicles[0].vel.x < 2.0 {
            30
        } else {
            0
        };
        w.step(&inputs, &NO_LAG);
        assert!(
            t < TICK_HZ || !in_hull(&w.vehicles[0], w.fighters[0].body.pos),
            "driven through at tick {t}: {:?} by {:?}",
            w.fighters[0].body.pos,
            w.vehicles[0].pos
        );
    }
    let gone = w.vehicles[0].pos.x;
    assert!(gone > 5.0, "only {gone} m along");
    assert!(w.fighters[0].alive && w.fighters[0].body.pos.x > gone + VEH_HALF_L);
}

/// Getting out lands clear of the hull, from either seat; getting in works
/// from every side, the solid hull notwithstanding.
#[test]
fn getting_in_from_every_side_and_out_clear_of_the_hull() {
    for side in 0..4 {
        let mut w = world(false);
        let v = w.vehicles[0];
        let (f, r) = v.axes();
        let off = [f * (VEH_HALF_L + 0.5), f * -(VEH_HALF_L + 0.5), r * 1.8, r * -1.8][side];
        let at = v.pos + off;
        w.fighters[0].body.pos = V3::new(at.x, w.map.ground(at.x, at.z), at.z);
        press(&mut w, 0, Input::default());
        assert!(
            !in_hull(&w.vehicles[0], w.fighters[0].body.pos),
            "side {side}: in the hull to start"
        );
        tap_use(&mut w, 0);
        assert!(w.fighters[0].riding().is_some(), "side {side}: couldn't get in");
        out_clear(&mut w, 0, ["side 0", "side 1", "side 2", "side 3"][side]);
    }
    // From the passenger's seat, with someone at the wheel.
    let mut w = world(false);
    w.vehicles[0].seats[DRIVER] = 2;
    w.fighters[1].ride = sim::fighter::Fighter::ride_of(0, DRIVER);
    tap_use(&mut w, 0);
    assert_eq!(w.fighters[0].riding(), Some((0, PASSENGER)));
    out_clear(&mut w, 0, "the passenger");
}

/// Seat `s` gets out: on the tick it does, where getting out puts it
/// (beside the wheel, or behind the bed), clear of the hull with nothing
/// pushing it out; and clear still a moment on.
fn out_clear(w: &mut World, s: usize, what: &str) {
    let (_, seat) = w.fighters[s].riding().unwrap();
    press(
        w,
        s,
        Input {
            buttons: USE,
            ..Input::default()
        },
    );
    assert!(w.fighters[s].riding().is_none(), "{what}: couldn't get out");
    let v = w.vehicles[0];
    let (f, r) = v.axes();
    let spot = if seat == DRIVER {
        v.pos - r * (VEH_HALF_W + 0.9)
    } else {
        v.pos - f * (VEH_HALF_L + 0.9)
    };
    let at = w.fighters[s].body.pos;
    assert!((at - spot).flat().len() < 0.01, "{what}: out at {at:?}, not {spot:?}");
    assert!(!in_hull(&v, at), "{what}: out into the hull");
    for _ in 0..TICK_HZ / 2 {
        press(w, s, Input::default());
    }
    assert!(
        !in_hull(&w.vehicles[0], w.fighters[s].body.pos),
        "{what}: into the hull"
    );
}

/// Hull 0 parked at `at` facing `yaw`, seat 0 in `seat` of it, who presses
/// USE: whether they got out.
fn park_and_leave(w: &mut World, at: V3, yaw: u16, seat: usize) -> bool {
    let v = &mut w.vehicles[0];
    (v.pos, v.yaw, v.vel, v.grounded) = (at, yaw, V3::ZERO, true);
    v.seats = [0; 2];
    v.seats[seat] = 1;
    let body = v.seat_body(seat);
    w.fighters[0].ride = sim::fighter::Fighter::ride_of(0, seat);
    w.fighters[0].body = body;
    tap_use(w, 0);
    w.fighters[0].riding().is_none()
}

/// Nobody gets out of a vehicle into a wall, or through one: parked
/// anywhere it can stand with something solid beside it, on every map that
/// has any, they are out where a body fits with nothing between them and the
/// hull, and hardly ever kept in for want of room. They were put on their
/// own side whatever was there, and from inside a wall nothing could hit
/// them while their grenades flew out.
#[test]
fn nobody_gets_out_into_a_wall() {
    for def in sim::maps::ALL.iter().filter(|d| !d.vehicles.is_empty()) {
        let mut w = World::new(def.build(), Rules::big_team(), 7, (1, 2));
        w.seat(0, 0);
        while w.phase == Phase::Countdown {
            w.step(&[Input::default(); MAX_FIGHTERS], &NO_LAG);
        }
        let map = def.build();
        let (mut kept, mut tried, mut n) = (0, 0, 0x9E37_79B9u32);
        let mut next = |of: f32| {
            n ^= n << 13;
            n ^= n >> 17;
            n ^= n << 5;
            (n >> 8) as f32 / (1 << 24) as f32 * of
        };
        while tried < 300 {
            let (x, z) = (
                map.lo.0 + next(map.hi.0 - map.lo.0),
                map.lo.1 + next(map.hi.1 - map.lo.1),
            );
            let (reach, yaw) = (map.ground(x, z) + next(8.0), next(65536.0) as u16);
            let at = V3::new(x, map.floor(x, z, VEH_HALF_W, reach), z);
            let mut v = w.vehicles[0];
            (v.pos, v.yaw) = (at, yaw);
            let (lo, hi) = (at.y + VEH_STEP, at.y + VEH_H);
            let free = |c: V3| !map.occupied(c.x, c.z, VEH_HULL_R, lo, hi);
            if !v.circles().into_iter().all(free) || !map.occupied(x, z, VEH_HALF_L + 1.5, lo, hi) {
                continue;
            }
            tried += 1;
            if !park_and_leave(&mut w, at, yaw, tried % 2) {
                kept += 1;
                w.vehicles[0].seats = [0; 2];
                w.fighters[0].ride = 0;
                continue;
            }
            let b = w.fighters[0].body.pos;
            assert!(
                !map.occupied(b.x, b.z, BODY_R - 0.01, b.y + 0.01, b.y + BODY_H - 0.01),
                "{}: out into something at {b:?}, off a hull at {at:?} facing {yaw}",
                def.name
            );
            let eye = V3::new(0.0, EYE, 0.0);
            assert!(
                map.clear(at + eye, b + eye),
                "{}: out through a wall at {b:?}, off a hull at {at:?} facing {yaw}",
                def.name
            );
        }
        assert!(kept * 50 <= tried, "{}: {kept} of {tried} kept in", def.name);
    }
}

/// The open floor with `boxes` on it (x, y, z, low then high), hull 0 a
/// `kind` at `y` over its middle, its nose to +x and so its driver's side to
/// -z; seat 0 on foot.
fn floor_with(boxes: &[[f32; 6]], kind: u8, y: f32) -> World {
    let mut map = Map::open();
    let corner = |a: &[f32]| V3::new(a[0], a[1], a[2]);
    map.boxes
        .extend(boxes.iter().map(|b| Aabb::new(corner(&b[..3]), corner(&b[3..]))));
    map.looks.resize(map.boxes.len(), 0);
    let mut w = World::new(map.indexed(), Rules::doubles(), 1, (5, 6));
    w.seat(0, 0);
    w.seat(1, 1);
    while w.phase == Phase::Countdown {
        w.step(&[Input::default(); MAX_FIGHTERS], &NO_LAG);
    }
    w.vehicles[0] = Vehicle::new_kind(V3::new(0.0, y, 0.0), 0, 0, NO_TURRET, kind);
    w
}

/// Beside a thin wall they get out on another side, not through it; beside
/// another hull, not into it; walled in all round, on top; and with a roof
/// on that, not at all: they keep their seat.
#[test]
fn they_get_out_only_where_there_is_room() {
    let wall = |z: f32| [-9.0, 0.0, z - 0.1, 9.0, 4.0, z + 0.1];
    let end = |x: f32| [x - 0.1, 0.0, -9.0, x + 0.1, 4.0, 9.0];
    let shut = [wall(-1.4), wall(1.4), end(-3.2), end(3.2)];
    let roof = [-9.0, 3.5, -9.0, 9.0, 4.0, 9.0];
    for seat in [DRIVER, PASSENGER] {
        // A wall down the left, then a truck close down the right as well.
        let mut w = floor_with(&shut[..1], TRUCK, 0.0);
        for beside in [false, true] {
            if beside {
                w.vehicles[1] = Vehicle::new(V3::new(0.0, 0.0, 2.6), 0, 0, NO_TURRET);
            }
            assert!(park_and_leave(&mut w, V3::ZERO, 0, seat), "kept in seat {seat}");
            let b = w.fighters[0].body.pos;
            assert!(b.z > -1.3 + BODY_R, "seat {seat}: through the wall, at {b:?}");
            assert!(
                !w.vehicles.iter().any(|v| v.active && in_hull(v, b)),
                "seat {seat}: into a hull, at {b:?}"
            );
        }
        let mut w = floor_with(&shut, TRUCK, 0.0);
        assert!(park_and_leave(&mut w, V3::ZERO, 0, seat), "no way up");
        let b = w.fighters[0].body;
        assert!(b.grounded && b.pos.y >= VEH_H, "seat {seat}: not on top: {b:?}");
        let mut w = floor_with(&[&shut[..], &[roof]].concat(), TRUCK, 0.0);
        assert!(!park_and_leave(&mut w, V3::ZERO, 0, seat), "out, but where?");
        assert_eq!(w.fighters[0].riding(), Some((0, seat)));
        assert_eq!(w.vehicles[0].seats[seat], 1, "kept in, but not in the seat");
    }
}

/// A wall between keeps them out of a hull as it keeps them in: getting in
/// through it and out on the hull's side was a way through any wall.
#[test]
fn nobody_gets_in_through_a_wall() {
    for (wall, gets_in) in [(-1.4, false), (-9.0, true)] {
        let mut w = floor_with(&[[-9.0, 0.0, wall - 0.1, 9.0, 4.0, wall + 0.1]], TRUCK, 0.0);
        w.fighters[0].body.pos = V3::new(0.0, 0.0, -2.0);
        tap_use(&mut w, 0);
        assert_eq!(w.fighters[0].riding().is_some(), gets_in, "a wall at z {wall}");
    }
}

/// Out of a flier in the air, onto something a little higher than its belly:
/// they stand on it, whatever its height is on the sim's grid. A hair under
/// its top, their legs came down inside it, and they stood there, where
/// nothing could hit them. Close under a roof, they drop from under it.
#[test]
fn out_of_a_flier_they_land_on_a_roof_never_in_it() {
    for k in 0..40 {
        let top = 5.2 + k as f32 * 0.031_7;
        let mut w = floor_with(&[[-3.0, 0.0, -6.0, 3.0, top, -3.0]], FLIER, 5.0);
        let v = &mut w.vehicles[0];
        (v.grounded, v.seats) = (false, [1, 0]);
        let body = v.seat_body(DRIVER);
        w.fighters[0].ride = sim::fighter::Fighter::ride_of(0, DRIVER);
        w.fighters[0].body = body;
        tap_use(&mut w, 0);
        assert!(w.fighters[0].riding().is_none(), "kept in, a roof at {top}");
        for _ in 0..TICK_HZ {
            press(&mut w, 0, Input::default());
        }
        let b = w.fighters[0].body;
        assert!(b.grounded && b.pos.y >= top, "in a roof at {top}: {b:?}");
    }
    let mut w = floor_with(&[[-9.0, 4.6, -9.0, 9.0, 5.0, 9.0]], FLIER, 3.0);
    let v = &mut w.vehicles[0];
    (v.grounded, v.seats) = (false, [1, 0]);
    let body = v.seat_body(DRIVER);
    w.fighters[0].ride = sim::fighter::Fighter::ride_of(0, DRIVER);
    w.fighters[0].body = body;
    tap_use(&mut w, 0);
    let b = w.fighters[0].body;
    assert!(w.fighters[0].riding().is_none() && b.pos.y < 2.8, "under a roof: {b:?}");
}

/// Its nose on a wall, a skimmer turns away from it wherever along it it
/// stands: the grid could leave its end a hair deeper in than a turn may
/// swing it, and then no turn was let through again, for good.
#[test]
fn a_skimmer_turns_away_from_a_wall() {
    let map = Map::open();
    for k in 0..300u32 {
        // At the wall at z 50, 45 to 135 degrees round to it.
        let yaw = (8192 + k * 7919 % 16384) as u16;
        let x = -30.0 + k as f32 * 0.200_7;
        let mut v = Vehicle::new_kind(V3::new(fmath::round(x * QUANT) / QUANT, 0.0, 47.0), yaw, 0, 0, SKIMMER);
        let to = yaw.wrapping_add(if k & 1 == 0 { 28_000 } else { 37_000 });
        for look in [yaw, to] {
            let inp = Input {
                mz: 127,
                yaw: look,
                ..Input::default()
            };
            for _ in 0..TICK_HZ * 2 {
                v.step_local(&stick(SKIMMER, &inp), &map);
            }
        }
        let left = (to.wrapping_sub(v.yaw) as i16).unsigned_abs();
        assert!(left < 2000, "from x {x}, facing {yaw}: {left} short of {to}: {v:?}");
    }
}

/// With one end fallen deep in a wall, the rest of a hull is still held out
/// of it, whatever pushes it: a round post behind it shoved the middle in,
/// where nothing held it any more, and it drove along inside the wall with a
/// driver nobody could hit.
#[test]
fn a_hull_with_an_end_in_a_wall_goes_no_deeper() {
    use sim::solid::{Shape, Solid};
    let mut map = Map::open();
    for z in -3..=3 {
        map.solids.push(Solid {
            shape: Shape::Round {
                x: 45.8,
                z: z as f32 * 6.0,
                r: 0.5,
            },
            y0: 0.0,
            y1: 3.0,
        });
    }
    map.solid_looks.resize(map.solids.len(), 0);
    let map = map.indexed();
    let mut n = 0x9E37_79B9u32;
    let mut next = |of: f32| {
        n ^= n << 13;
        n ^= n >> 17;
        n ^= n << 5;
        (n >> 8) as f32 / (1 << 24) as f32 * of
    };
    for _ in 0..200 {
        // The nose 0.2 to 1.2 m in the wall at x 50, the middle clear of it.
        let deep = 0.2 + next(1.0);
        let yaw = (next(1.0) - 0.5) * 1.6;
        let x = 50.0 + deep - VEH_HULL_R - VEH_HULL_OFF * fmath::cos(yaw);
        if x + VEH_HULL_R > 50.0 {
            continue;
        }
        let mut v = Vehicle::new(V3::new(x, 0.0, next(20.0) - 10.0), rad_to_yaw(yaw), 0, NO_TURRET);
        for _ in 0..12 {
            let inp = Input {
                mz: if next(1.0) < 0.5 { 127 } else { -127 },
                mx: [-127, 0, 127][next(3.0) as usize % 3],
                ..Input::default()
            };
            for t in 0..TICK_HZ / 2 {
                v.step_local(&inp, &map);
                let (lo, hi) = (VEH_STEP, VEH_H);
                let deep = map.depth(v.pos.x, v.pos.z, VEH_HULL_R, 0.0, lo, hi, lo);
                assert!(deep <= HULL_HELD, "its middle {deep} m in at tick {t}: {v:?}");
            }
        }
    }
}

/// Thrown up under a roof, a hull stops at it: two rockets together carried
/// one through, riders and all, to stand on top.
#[test]
fn a_hull_thrown_up_stops_at_a_roof() {
    for kind in [TRUCK, SKIMMER] {
        let roof = 4.0;
        let mut w = floor_with(&[[-9.0, roof, -9.0, 9.0, 4.5, 9.0]], kind, 0.0);
        w.vehicles[0].vel = V3::new(3.0, 14.0, 0.0);
        w.vehicles[0].grounded = false;
        let mut top = 0f32;
        for _ in 0..TICK_HZ {
            press(&mut w, 0, Input::default());
            let v = &w.vehicles[0];
            top = top.max(v.pos.y + v.spec().h);
        }
        let v = &w.vehicles[0];
        assert!(top <= roof && top > roof - 0.2, "kind {kind}: up to {top}");
        assert!(v.grounded && v.pos.y == 0.0, "kind {kind}: not down again: {v:?}");
    }
}

/// Another hull shoves a hull no way it couldn't drive: never into a wall,
/// and never under a hillside, where the next tick stood it on the cliff's
/// top.
#[test]
fn a_shove_puts_no_hull_in_a_wall_or_under_a_hillside() {
    let mut v = Vehicle::new(V3::new(46.0, 0.0, 0.0), 0, 0, NO_TURRET);
    assert!(
        v.nudge(V3::new(1.0, 0.0, 0.0), &Map::open()),
        "no room, 1 m off the wall"
    );
    assert!(!v.nudge(V3::new(1.0, 0.0, 0.0), &Map::open()), "into the wall: {v:?}");
    for def in sim::maps::ALL
        .iter()
        .filter(|d| d.terrain.is_some() && !d.vehicles.is_empty())
    {
        let map = def.build();
        let (mut n, mut went) = (0x9E37_79B9u32, 0);
        let mut next = |of: f32| {
            n ^= n << 13;
            n ^= n >> 17;
            n ^= n << 5;
            (n >> 8) as f32 / (1 << 24) as f32 * of
        };
        for k in 0..4000u32 {
            let (x, z) = (
                map.lo.0 + next(map.hi.0 - map.lo.0),
                map.lo.1 + next(map.hi.1 - map.lo.1),
            );
            let kind = [TRUCK, SKIMMER][k as usize % 2];
            let mut v = Vehicle::new_kind(
                V3::new(x, map.ground(x, z), z),
                next(65536.0) as u16,
                0,
                NO_TURRET,
                kind,
            );
            let d = V3::new(next(2.0) - 1.0, 0.0, next(2.0) - 1.0);
            went += v.nudge(d, &map) as u32;
            let under = map.ground(v.pos.x, v.pos.z) - v.pos.y;
            assert!(under <= 2.0, "{}: {under} m under the ground: {v:?}", def.name);
        }
        assert!(went > 1000, "{}: only {went} shoves went", def.name);
    }
}

/// Tidegate, its countdown over, with seat 0 at the wheel of its first truck
/// at `at` facing `yaw`.
fn driving(at: V3, yaw: u16) -> World {
    let map = sim::maps::ALL.iter().find(|d| d.id == 10).expect("Tidegate").build();
    let mut w = World::new(map, Rules::big_team(), 7, (1, 2));
    w.seat(0, 0);
    while w.phase == Phase::Countdown {
        w.step(&[Input::default(); MAX_FIGHTERS], &NO_LAG);
    }
    let v = &mut w.vehicles[0];
    (v.pos, v.yaw) = (at, yaw);
    v.seats[DRIVER] = 1;
    let body = v.seat_body(DRIVER);
    w.fighters[0].ride = sim::fighter::Fighter::ride_of(0, DRIVER);
    w.fighters[0].body = body;
    w
}

/// Steered hard into the wall it drives along, forward or back, a truck
/// comes off it: no part of it is ever deeper in the wall than a turn may
/// swing it, and it drives away again. Its nose used to go in, where nothing
/// held it any more, and the cab followed.
#[test]
fn a_truck_turned_into_a_wall_stays_out_of_it() {
    // Tidegate's long north and south walls (z -48 and 48), along each.
    for (z, into) in [(-46.6, -127i8), (46.6, 127)] {
        for ahead in [127i8, -127] {
            let mut w = driving(V3::new(-60.0, 0.0, z), 0);
            for t in 0..TICK_HZ * 4 {
                let mx = if t < TICK_HZ / 4 { 0 } else { into };
                press(
                    &mut w,
                    0,
                    Input {
                        mz: ahead,
                        mx,
                        ..Input::default()
                    },
                );
                let v = w.vehicles[0];
                for c in v.circles() {
                    let (lo, hi) = (v.pos.y + VEH_STEP, v.pos.y + VEH_H);
                    let deep = w.map.depth(c.x, c.z, VEH_HULL_R, v.pos.y, lo, hi, lo);
                    assert!(deep <= HULL_HELD, "{deep} m in the wall at {c:?}, tick {t}: {v:?}");
                }
            }
            let from = w.vehicles[0].pos;
            for _ in 0..TICK_HZ * 4 {
                press(
                    &mut w,
                    0,
                    Input {
                        mz: -ahead,
                        mx: 0,
                        ..Input::default()
                    },
                );
            }
            let far = (w.vehicles[0].pos - from).len();
            assert!(far > 5.0, "only {far} m back from the wall");
        }
    }
}

/// Nose on a wall with the throttle held, a truck can still be steered off
/// it: a turn bites with speed, and against a wall it has none.
#[test]
fn a_truck_nose_on_to_a_wall_turns_along_it() {
    let map = Map::open();
    for steer in [127i8, -127] {
        // Facing the wall at x 50.
        let mut v = Vehicle::new(V3::new(46.0, 0.0, 0.0), 0, 0, NO_TURRET);
        let inp = Input {
            mz: 127,
            mx: steer,
            ..Input::default()
        };
        for _ in 0..TICK_HZ {
            v.step_local(&Input { mx: 0, ..inp }, &map);
        }
        for _ in 0..TICK_HZ * 4 {
            v.step_local(&inp, &map);
        }
        let turned = (v.yaw as i16).unsigned_abs();
        assert!(turned > 6000, "turned {turned} in 4 s, steered {steer}: {v:?}");
    }
}

/// Scraped along a wall made of several boxes, flush, a truck runs on past
/// their seams: its nose rides a little way in, and met the next one's end.
#[test]
fn a_truck_scrapes_past_a_walls_seams() {
    let mut map = Map::open();
    for k in -10..10 {
        let x = k as f32 * 4.0;
        map.boxes
            .push(Aabb::new(V3::new(x, 0.0, 4.0), V3::new(x + 4.0, 4.0, 5.0)));
    }
    map.looks.resize(map.boxes.len(), 0);
    let map = map.indexed();
    for k in 0..200u32 {
        // Along it from 1.1 to 1.6 m off, steered into it harder or less.
        let z = 4.0 - VEH_HULL_R - (k % 9) as f32 * 0.061;
        let mut v = Vehicle::new(V3::new(-34.0, 0.0, z), 0, 0, NO_TURRET);
        v.vel = V3::new((k % 7) as f32 * 3.0, 0.0, 0.0);
        let mut last = v;
        for t in 0..TICK_HZ * 3 {
            let inp = Input {
                mz: 127,
                // On and off it, as whoever hugs a wall steers.
                mx: if t % 96 < 48 { 10 + (k % 50) as i8 } else { -8 },
                ..Input::default()
            };
            v.step_local(&inp, &map);
            let (was, now) = (last.vel.flat().len(), v.vel.flat().len());
            assert!(
                was - now < 3.0,
                "run {k}, tick {t}: from {was} m/s to {now} at {:?}",
                v.pos
            );
            last = v;
        }
    }
}

/// Steered off the side of the bridge's ramp at speed, a truck goes over it:
/// the ramp its nose had just been over was a wall to it the tick its wheels
/// left, and it stopped dead there, hooked on it as long as it was steered.
#[test]
fn a_truck_steered_off_a_ramps_side_is_not_hooked_on_it() {
    let map = sim::map::by_id(10).expect("Tidegate");
    for (x, z, yaw, from, mx) in [
        (48.0, -0.5, 32768, 222, -80),
        (48.0, -0.5, 32768, 228, 80),
        (48.0, -1.5, 32768, 240, 80),
        (48.0, 3.0, 32768, 210, -127),
        (-48.0, 3.5, 0, 156, -40),
    ] {
        let mut v = Vehicle::new(V3::new(x, 0.0, z), yaw, 0, NO_TURRET);
        let mut stood = (v.pos, 0);
        for t in 0..600 {
            let inp = Input {
                mz: 127,
                mx: if t < from { 0 } else { mx },
                ..Input::default()
            };
            v.step_local(&inp, &map);
            stood = if (v.pos - stood.0).len() > 0.5 {
                (v.pos, 0)
            } else {
                (stood.0, stood.1 + 1)
            };
            assert!(
                stood.1 < TICK_HZ || v.pos.y < 0.5,
                "steered {mx} from tick {from}: hooked at {:?}",
                v.pos
            );
        }
    }
}

/// Off a round wall and a turned one together, a hull is never put as far
/// aside as it is wide: that is through one of them.
#[test]
fn a_hull_is_not_pushed_through_a_wall() {
    let map = dry_fork();
    // By red's tower, its nose between the ring and a buttress.
    let mut v = Vehicle::new(V3::new(-117.310_55, -0.001_953_125, 2.800_781_3), 51618, 0, NO_TURRET);
    v.vel = V3::new(0.529_296_9, 0.0, -0.105_468_75);
    let was = v.pos;
    let inp = Input {
        mz: 127,
        mx: -127,
        ..Input::default()
    };
    v.step_local(&inp, &map);
    let far = (v.pos - was).flat().len();
    assert!(far < VEH_HULL_R, "{far} m aside in a tick, to {:?}", v.pos);
}

/// Jammed with an end in a wall as far as it goes and the other against
/// something too, or nose and tail each up a bank, a truck still drives out
/// before long, its keys held at random. Every way it could move was once
/// one it might not, and at a standstill it hardly turned.
#[test]
fn a_jammed_truck_drives_out() {
    for (id, at, yaw) in [
        // Tidegate: thrice between a round pump and a block (out of the one
        // is into the other); by a round gauge and the end wall; twice across
        // the slot under the bridge, shorter than it is.
        (10, [-3.566_406_3, 0.0, 22.852_54], 46336),
        (10, [4.0, 0.0, 16.605_469], 63178),
        (10, [-4.099_609_4, 0.0, 16.563_477], 2713),
        (10, [-77.664_06, 0.0, 30.031_25], 40754),
        (10, [-15.142_578, 0.0, -4.351_562_5], 9064),
        (10, [-15.017_578, 0.0, 3.833_984_4], 55581),
        // Set down with an end over a metre in a wall: thrice under the
        // bridge and in a slot by a ramp.
        (10, [-14.64, 0.0, -0.12], 29750),
        (10, [-14.28, 0.0, -2.8], 63719),
        (10, [78.57, 0.75, 23.94], 35775),
        // Icefall: up on red's deck, across it; two dips in the ground.
        (9, [-208.753_9, 5.0, 10.656_25], 17247),
        (9, [-95.991_21, 0.120_117_19, -23.997_07], 64463),
        (9, [26.065_43, -0.322_265_63, 132.041_02], 588),
        // Dry Fork: one more.
        (3, [-158.000_98, 12.016_602, -23.036_133], 17516),
    ] {
        let map = sim::map::by_id(id).expect("a map");
        let at = V3::new(at[0], at[1], at[2]);
        let mut n = 0x9E37_79B9u32;
        let mut next = |of: u32| {
            n ^= n << 13;
            n ^= n >> 17;
            n ^= n << 5;
            (n >> 8) % of
        };
        let out = (0..12).any(|_| {
            let mut v = Vehicle::new(at, yaw, 0, NO_TURRET);
            let mut inp = Input::default();
            (0..20u32).any(|_| {
                inp.mz = [127, -127][next(2) as usize];
                inp.mx = [-127, 0, 127][next(3) as usize];
                (0..64 + next(400)).any(|_| {
                    v.step_local(&inp, &map);
                    (v.pos - at).len() > 8.0
                })
            })
        });
        assert!(out, "map {id}: no way out of {at:?} facing {yaw}");
    }
}

/// Off Tidegate's roofs with the throttle held, whichever way it faces, a
/// truck ends neither in a wall nor in the slot behind a roof ramp, where
/// whoever comes back there stands: it used to drop in over the low wall
/// along the ramp, and drive out through the end wall.
#[test]
fn a_truck_off_tidegates_roof_lands_in_the_open() {
    let map = sim::map::by_id(10).expect("Tidegate");
    let mut left = 0;
    for k in 0..240u32 {
        let (x, z) = (61.5 + (k % 5) as f32 * 3.0, (k % 7) as f32 * 3.0 - 9.0);
        let mut v = Vehicle::new(V3::new(x, 6.0, z), (k * 2731) as u16, 0, NO_TURRET);
        let clear = |c: V3| !map.occupied(c.x, c.z, VEH_HULL_R, 6.0 + VEH_STEP, 6.0 + VEH_H);
        if !v.circles().into_iter().all(clear) {
            continue;
        }
        let inp = Input {
            mz: 127,
            mx: [0, 0, 40, -40][k as usize / 60],
            ..Input::default()
        };
        for t in 0..TICK_HZ * 7 {
            v.step_local(&inp, &map);
            let p = v.pos;
            let (lo, hi) = (p.y + VEH_STEP, p.y + VEH_H);
            let deep = map.depth(p.x, p.z, VEH_HULL_R, p.y, lo, hi, lo);
            assert!(deep <= HULL_HELD, "{deep} m in a wall at tick {t} of {k}: {v:?}");
            let slot = p.x > 76.5 && p.y < 5.0 && (13.0..27.0).contains(&fmath::fabs(p.z));
            assert!(!slot, "in the slot at tick {t} of {k}: {v:?}");
        }
        left += (v.pos.y < 1.0) as u32;
    }
    assert!(left > 30, "only {left} drove off it");
}

/// Up on Tidegate's bridge at its edge, the wheel's side over a drop: out on
/// the deck, the other side. Out over the drop with nowhere level to stand,
/// they fall from the hull's height: never put straight down on the road
/// under it.
#[test]
fn out_beside_a_drop_they_keep_to_the_deck_or_fall() {
    let map = sim::maps::ALL.iter().find(|d| d.id == 10).expect("Tidegate").build();
    let mut w = World::new(map, Rules::big_team(), 7, (1, 2));
    w.seat(0, 0);
    while w.phase == Phase::Countdown {
        w.step(&[Input::default(); MAX_FIGHTERS], &NO_LAG);
    }
    let deck = 6.0;
    // Facing along the bridge (+x), its left is north, off the edge.
    assert!(park_and_leave(&mut w, V3::new(-2.0, deck, -3.8), 0, DRIVER));
    let b = w.fighters[0].body;
    assert!(b.grounded && fmath::fabs(b.pos.y - deck) < 0.01, "off the deck: {b:?}");
    // Nothing level left: the deck's as wide as the hull.
    for b in w.map.boxes.iter_mut().filter(|b| b.max.y == deck) {
        (b.min.z, b.max.z) = (-1.2, 1.2);
        (b.min.x, b.max.x) = (b.min.x.max(-3.0), b.max.x.min(3.0));
    }
    w.map = w.map.clone().indexed();
    assert!(park_and_leave(&mut w, V3::new(0.0, deck, 0.0), 0, DRIVER));
    let b = w.fighters[0].body;
    assert!(!b.grounded && b.pos.y > deck - 1.0, "put down under the bridge: {b:?}");
}

/// Dropped onto a parked truck: on its top, never through it and pushed
/// out a side.
#[test]
fn a_body_dropped_onto_a_truck_lands_on_it() {
    let mut w = world(false);
    let v = w.vehicles[0];
    w.fighters[1].body.pos = v.pos + V3::new(0.3, VEH_H + 1.5, 0.2);
    w.fighters[1].body.grounded = false;
    let start = w.fighters[1].body.pos;
    let idle = [Input::default(); MAX_FIGHTERS];
    let mut landed = false;
    for _ in 0..TICK_HZ {
        w.step(&idle, &NO_LAG);
        let b = w.fighters[1].body;
        let flat = (b.pos - start).flat().len();
        assert!(flat < 0.1, "pushed {flat} m flat");
        assert!(b.pos.y >= v.pos.y + VEH_H - TOP_EPS - 0.01, "through the top: {b:?}");
        landed |= b.grounded && fmath::fabs(b.pos.y - (v.pos.y + VEH_H)) < 0.01;
    }
    assert!(landed, "never stood on it: {:?}", w.fighters[1].body);
    // Stood on it every tick, on it and never a hair inside.
    for _ in 0..TICK_HZ / 2 {
        w.step(&idle, &NO_LAG);
        let b = w.fighters[1].body;
        assert!(b.grounded && b.pos.y >= v.pos.y + VEH_H, "sinking: {b:?}");
    }
    // Its enemy drives it off flat out from under them: left standing where
    // they were, then down off its tail, never run down, shoved or hurt.
    let at = w.fighters[1].body.pos;
    tap_use(&mut w, 0);
    assert_eq!(w.fighters[0].riding(), Some((0, DRIVER)));
    let mut inputs = [Input::default(); MAX_FIGHTERS];
    inputs[0].mz = 127;
    let mut off = false;
    for _ in 0..TICK_HZ * 2 {
        w.step(&inputs, &NO_LAG);
        let f = w.fighters[1];
        assert!(f.alive && f.health == HEALTH_MAX, "hurt on the roof: {f:?}");
        let flat = (f.body.pos - at).flat().len();
        assert!(flat < 0.05, "shoved {flat} m: {:?}", f.body);
        off |= f.body.grounded && f.body.pos.y < at.y - 1.0;
    }
    assert!(w.vehicles[0].vel.flat().len() > SPLAT_SPEED, "never got going");
    assert!(off, "never came down: {:?}", w.fighters[1].body);
}

/// A truck nobody drives, rolling fast, runs someone down: their death,
/// nobody's kill, and no suicide off their score.
#[test]
fn a_truck_nobody_drives_runs_down_but_scores_for_nobody() {
    let mut w = world(false);
    let v = w.vehicles[0];
    let (f, _) = v.axes();
    w.fighters[0].body.pos = V3::new(50.0, 0.0, 50.0);
    let at = v.pos + f * (VEH_HALF_L + 2.0);
    w.fighters[1].body.pos = V3::new(at.x, w.map.ground(at.x, at.z), at.z);
    w.vehicles[0].vel = f * 18.0;
    let idle = [Input::default(); MAX_FIGHTERS];
    for _ in 0..TICK_HZ / 2 {
        w.step(&idle, &NO_LAG);
    }
    let (a, b) = (w.fighters[0], w.fighters[1]);
    assert!(!b.alive && b.deaths == 1, "never run down: {b:?}");
    assert_eq!((a.kills, b.kills), (0, 0), "somebody's kill");
    assert_eq!(w.score[1], 0, "a suicide off their score");
}
