//! Walking, jumping and falling: Quake's model, ported from Fireplace's
//! `$move` (`src/players.wat`). Ground friction and acceleration, capped air
//! acceleration (air strafing), gravity, then the map's boxes an axis at a
//! time: x, z, then up or down, stepping onto anything up to [`STEP`] high.
//! On a terrain, a slope steeper than [`MAX_CLIMB`] stops a step up it and
//! one too steep to stand on slides the body down; a launcher throws a
//! grounded body. All of it reads only the body, its input and the map.

use crate::consts::*;
use crate::fmath;
use crate::geom::{yaw_sincos, V3};
use crate::input::{Input, CROUCH, JUMP};
use crate::map::Map;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Body {
    /// Feet.
    pub pos: V3,
    pub vel: V3,
    pub grounded: bool,
    pub crouched: bool,
    /// Ticks into a crouch, 0 standing to [`CROUCH_TICKS`] down: how far
    /// the eye and the hit volume have gone. A tuck in the air is the legs
    /// and not the head, so it is whole at once.
    pub duck: u8,
}

/// `up` standing, `down` crouched, and between as far as `duck` has gone.
pub fn ducked(duck: u8, up: f32, down: f32) -> f32 {
    up + (down - up) * (duck.min(CROUCH_TICKS) as f32 * (1.0 / CROUCH_TICKS as f32))
}

impl Body {
    pub fn height(&self) -> f32 {
        if self.crouched {
            CROUCH_H
        } else {
            BODY_H
        }
    }

    pub fn eye(&self) -> V3 {
        V3::new(self.pos.x, self.pos.y + self.eye_h(), self.pos.z)
    }

    /// The eye over the feet, as far down as the crouch has gone.
    pub fn eye_h(&self) -> f32 {
        ducked(self.duck, EYE, CROUCH_EYE)
    }
}

/// Snap to the 1/1024 grid (consts::QUANT).
pub fn quant(v: f32) -> f32 {
    fmath::round(v * QUANT) * (1.0 / QUANT)
}

/// Onto the grid no lower: feet on a top, never a hair inside it.
pub fn quant_up(v: f32) -> f32 {
    fmath::ceil(v * QUANT) * (1.0 / QUANT)
}

/// Onto the grid no higher: a head under a ceiling.
pub fn quant_down(v: f32) -> f32 {
    fmath::floor(v * QUANT) * (1.0 / QUANT)
}

fn quant3(v: V3) -> V3 {
    V3::new(quant(v.x), quant(v.y), quant(v.z))
}

/// Quake's accelerate, speed along `w` (unit) up to `wish` gaining at most
/// `acc` this tick, but Halo's top speed: the flat speed after it is never
/// more than the greater of the speed before and `wish`. So it turns,
/// slows and brings a body up to a run, and never adds past it. Quake's
/// lets a strafe that turns with the mouse gain a little every tick: a run
/// held 5% over its top on the ground, and in the air (with its cap) a
/// jump doubled a run at 128 Hz and each hop doubled it again.
fn accelerate(vel: V3, w: V3, wish: f32, acc: f32) -> V3 {
    let add = wish - vel.dot(w);
    if add <= 0.0 {
        return vel;
    }
    let acc = acc.min(add);
    let (mut x, mut z) = (vel.x + w.x * acc, vel.z + w.z * acc);
    let cap = (vel.x * vel.x + vel.z * vel.z).max(wish * wish);
    let now = x * x + z * z;
    if now > cap {
        let k = (cap / now).sqrt();
        x *= k;
        z *= k;
    }
    V3::new(x, vel.y, z)
}

/// The way the stick points on the ground (unit), or ahead when it is let go.
pub fn wish_dir(inp: &Input) -> V3 {
    let (s, c) = yaw_sincos(inp.yaw);
    let (fwd, side) = (inp.mz as f32, inp.mx as f32);
    let w = V3::new(c * fwd - s * side, 0.0, s * fwd + c * side);
    let len = w.len();
    if len > 0.0 {
        w * (1.0 / len)
    } else {
        V3::new(c, 0.0, s)
    }
}

/// One tick of a body under one input.
pub fn step(b: &mut Body, inp: &Input, map: &Map) {
    step_paced(b, inp, map, 1.0);
}

/// [`step`], its top speed on the ground and in the air times `pace` (a
/// flag carrier's, `FLAG_PACE`).
pub fn step_paced(b: &mut Body, inp: &Input, map: &Map, pace: f32) {
    // Crouch while held; stand back up only where the head fits. In the
    // air (Halo's crouch jump) crouching tucks the legs up under a head
    // that stays, and letting go puts them back down where there's room
    // (from a centimetre up, as landing looks for a floor: the grid can leave
    // feet a hair under the slope they are over, and legs went into it).
    // On the ground the head goes down and up over CROUCH_TICKS; in the
    // air the legs move and the head stays, so the eye is there at once.
    let was = b.crouched;
    let mut legs = false;
    if inp.held(CROUCH) {
        b.crouched = true;
    } else if b.crouched && b.grounded {
        if map.ceiling(b.pos.x, b.pos.z, SIDE, b.pos.y + 0.01) >= b.pos.y + BODY_H {
            b.crouched = false;
        }
    } else if b.crouched
        && map.floor_with(b.pos.x, b.pos.z, SIDE, b.pos.y + 0.01, b.pos.y + STEP) <= b.pos.y - CROUCH_LIFT
    {
        // (Room down to what the feet would land on below: a top they are a
        // hair under, or a slope a step over them, is floor, not room.)
        b.pos.y -= CROUCH_LIFT;
        b.crouched = false;
        legs = true;
    }
    if b.crouched && !was && !b.grounded {
        b.pos.y += CROUCH_LIFT;
        legs = true;
    }
    b.duck = match (legs, b.crouched) {
        (true, true) => CROUCH_TICKS,
        (true, false) => 0,
        (false, true) => (b.duck + 1).min(CROUCH_TICKS),
        (false, false) => b.duck.saturating_sub(1),
    };

    // The wish direction from the stick, turned by yaw: forward is the
    // yaw's direction, right is a quarter turn toward +z from it.
    let (s, c) = yaw_sincos(inp.yaw);
    let fwd = inp.mz as f32 * (1.0 / 127.0);
    let side = inp.mx as f32 * (1.0 / 127.0);
    let mut w = V3::new(c * fwd - s * side, 0.0, s * fwd + c * side);
    let len = w.len();
    let mut wish = 0.0;
    if len > 0.0 {
        w = w * (1.0 / len);
        // Tucked legs in the air never slow it: crouch speed is a walk's.
        let top = if b.crouched && b.grounded {
            CROUCH_RUN
        } else {
            // Halo 2's: full speed ahead, a little less backing up or to
            // the side; between, on the ellipse.
            let ahead = fwd / len * if fwd >= 0.0 { RUN } else { RUN_BACK };
            let aside = side / len * RUN_SIDE;
            (ahead * ahead + aside * aside).sqrt()
        };
        wish = top * len.min(1.0) * pace;
    }

    let mut v = b.vel;
    if b.grounded {
        let speed = (v.x * v.x + v.z * v.z).sqrt();
        // Skiing (an experiment): crouched at speed going down a slope of
        // a terrain map, on its ground, little friction holds it and the
        // slope pulls it on (a run, then a crouch down a scree bank). Slow,
        // on the flat or going up, it is a crouch.
        let on = SKI && b.crouched && speed >= SKI_MIN && map.terrain.is_some();
        let n = if on && b.pos.y - map.ground(b.pos.x, b.pos.z) < SKI_ON_GROUND {
            map.ground_normal(b.pos.x, b.pos.z)
        } else {
            V3::new(0.0, 1.0, 0.0)
        };
        if n.y < SKI_NY && n.x * v.x + n.z * v.z > 0.0 {
            let k = (1.0 - SKI_FRICTION * DT).max(0.0);
            v.x = v.x * k + n.x * (GRAVITY * DT);
            v.z = v.z * k + n.z * (GRAVITY * DT);
        } else if speed > 0.0 {
            let drop = speed.max(STOP) * FRICTION * DT;
            let k = (speed - drop).max(0.0) / speed;
            v.x *= k;
            v.z *= k;
        }
        v = accelerate(v, w, wish, ACCEL * wish * DT);
        // From a crouch too, as in any shooter: a crouch pressed a tick
        // before the jump (a crouch jump's two buttons, mashed) must not
        // eat it. Held, the legs stay tucked; let go, they come down in
        // the air where there's room, the head staying.
        if inp.held(JUMP) {
            v.y = JUMP_SPEED;
            b.grounded = false;
        }
    } else {
        v = accelerate(v, w, wish, AIR_ACCEL * len.min(1.0) * DT);
        v.y -= GRAVITY * DT;
    }
    let sp = v.dot(v);
    if sp > VMAX * VMAX {
        v = v * (VMAX / sp.sqrt());
    }

    let h = b.height();
    let mut p = b.pos;
    // On the ground the body's band starts a step up: it walks onto
    // anything lower and only what is taller blocks it. It ends a hair under
    // the head: what the head has only just met is a ceiling, below, and no
    // wall to be put out from under (a jump into the lip over Dry Fork's
    // bunker doors was, metres in a tick).
    let lo = p.y + if b.grounded { STEP } else { 0.0 };
    let hi = p.y + h - FACE_EPS;

    let tx = p.x + v.x * DT;
    let mut nx = sweep(
        map,
        BODY_R,
        FACE_EPS,
        p.x,
        tx,
        (
            (p.x.min(tx) - BODY_R, p.z - BODY_R),
            (p.x.max(tx) + BODY_R, p.z + BODY_R),
        ),
        |bx| (bx.min.x, bx.max.x),
        |bx| bx.over_z(p.z, SIDE) && bx.min.y < hi && bx.max.y > lo,
    );
    if map.terrain.is_some() && slope_stops(map, (p.x, p.z), (nx, p.z), p.y) {
        nx = p.x;
    }
    if nx != tx {
        v.x = 0.0;
    }
    p.x = map.inside(nx, p.z, BODY_R).0;
    let tz = p.z + v.z * DT;
    let mut nz = sweep(
        map,
        BODY_R,
        FACE_EPS,
        p.z,
        tz,
        (
            (p.x - BODY_R, p.z.min(tz) - BODY_R),
            (p.x + BODY_R, p.z.max(tz) + BODY_R),
        ),
        |bx| (bx.min.z, bx.max.z),
        |bx| bx.over_x(p.x, SIDE) && bx.min.y < hi && bx.max.y > lo,
    );
    if map.terrain.is_some() && slope_stops(map, (p.x, p.z), (p.x, nz), p.y) {
        nz = p.z;
    }
    if nz != tz {
        v.z = 0.0;
    }
    p.z = map.inside(p.x, nz, BODY_R).1;
    if !map.solids.is_empty() {
        // Round and turned walls, and ramps too tall to walk onto: out of
        // them, sliding along (crate::solid).
        map.push_out(
            &mut p.x,
            &mut p.z,
            &mut v,
            BODY_R,
            p.y,
            lo,
            hi,
            p.y + STEP,
            (b.pos.x, b.pos.z),
        );
        (p.x, p.z) = map.inside(p.x, p.z, BODY_R);
    }

    let reach = p.y + if b.grounded { STEP } else { 0.01 };
    let under = |x: f32, z: f32| {
        let floor = map.floor_with(x, z, SIDE, reach, p.y + STEP);
        (floor, map.ceiling(x, z, SIDE, hi))
    };
    let (mut floor, mut ceil) = under(p.x, p.z);
    // Whether the ground there, up from here, puts the head into what is over
    // it, by any hair: a jump from there looks for a ceiling over the head.
    // Looked for from a little under it ([`HEAD_IN`]), as it may be in already.
    let low = |x: f32, z: f32, floor: f32| {
        floor > p.y && floor == map.ground(x, z) && quant_up(floor) + h > map.ceiling(x, z, SIDE, hi - HEAD_IN)
    };
    if map.terrain.is_some() && low(p.x, p.z, floor) {
        // Up a bank to where the head no longer fits (under a bridge the bank
        // climbs to): a wall, slid along like any.
        let fits = |&(x, z): &(f32, f32)| !low(x, z, under(x, z).0);
        let (x, z) = [(p.x, b.pos.z), (b.pos.x, p.z)]
            .into_iter()
            .find(fits)
            .unwrap_or((b.pos.x, b.pos.z));
        v.x = if x == p.x { v.x } else { 0.0 };
        v.z = if z == p.z { v.z } else { 0.0 };
        (p.x, p.z) = (x, z);
        (floor, ceil) = under(x, z);
    }
    let mut ny = p.y + v.y * DT;
    if ny + h > ceil {
        // On the grid below it: rounded to the nearest, a head stopped at a
        // ceiling could end a hair inside it, and the next tick pushed the
        // body out sideways (Dry Fork's bunker threw a jump metres back).
        ny = quant_down(ceil - h);
        v.y = v.y.min(0.0);
    }
    // On the grid above it, as the head is under a ceiling: feet rounded
    // into a top (a wreck's, a crate's) were pushed off it sideways on the
    // tick a jump let the band down to them.
    let stand = quant_up(floor);
    if ny <= floor {
        ny = stand;
        v.y = v.y.max(0.0);
        b.grounded = v.y <= 0.0;
    } else if b.grounded && v.y <= 0.0 && ny - floor < SNAP {
        // Walking down a step stays on the ground.
        ny = stand;
        v.y = 0.0;
    } else {
        // Still in the air, but no lower than that either: rounded a hair
        // under the top they were about to land on, feet were in it for a
        // tick, and a round or turned one threw the body off its side.
        ny = ny.max(stand);
        b.grounded = false;
    }
    p.y = ny;

    if map.terrain.is_some() && v.y <= 0.0 && floor == map.ground(p.x, p.z) && p.y - floor < SNAP {
        // On ground too steep to stand on: the body stays on the face and
        // slides down the fall line, never grounded (no friction, no jump).
        let n = map.ground_normal(p.x, p.z);
        if n.y < WALK_NY {
            p.y = floor;
            v.y = 0.0;
            b.grounded = false;
            v.x += n.x * (SLIDE_ACCEL * DT);
            v.z += n.z * (SLIDE_ACCEL * DT);
        }
    }
    if b.grounded {
        for l in &map.launchers {
            let a = &l.area;
            if p.x >= a.min.x && p.x <= a.max.x && p.z >= a.min.z && p.z <= a.max.z && p.y >= a.min.y && p.y <= a.max.y
            {
                v = l.vel;
                b.grounded = false;
                break;
            }
        }
    }

    b.pos = quant3(p);
    b.vel = quant3(v);
}

/// Whether a move from `a` to `b` (x, z) climbs ground steeper than
/// [`MAX_CLIMB`] to above the feet at `feet`, or onto a face too steep to
/// stand on ([`WALK_NY`]).
pub(crate) fn too_steep(map: &Map, a: (f32, f32), b: (f32, f32), feet: f32) -> bool {
    let g1 = map.ground(b.0, b.1);
    if g1 <= feet {
        return false;
    }
    // A face too steep to stand on refuses any step up it, however small
    // and from whichever side: the rise along one axis alone, under the
    // centimetre below, let a body creep along a cliff at an angle and be
    // lifted up it a few millimetres a tick.
    if map.ground_normal(b.0, b.1).y < WALK_NY {
        return true;
    }
    if g1 <= feet + 0.01 {
        return false;
    }
    let run = crate::fmath::fabs(b.0 - a.0) + crate::fmath::fabs(b.1 - a.1);
    g1 - map.ground(a.0, a.1) > run * MAX_CLIMB
}

/// [`too_steep`] for one on foot or a hull on its wheels, who may always go
/// down a face, level, or along it at a rise as gentle as [`ALONG_FACE`],
/// whatever their feet say: the grid leaves those a hair under the ground as
/// often as over it, and in a notch between two faces, or a face and a wall,
/// every step out then looked like one up. They hung there till somebody
/// killed them, a truck till it was blown up.
pub(crate) fn slope_stops(map: &Map, a: (f32, f32), b: (f32, f32), feet: f32) -> bool {
    let run = crate::fmath::fabs(b.0 - a.0) + crate::fmath::fabs(b.1 - a.1);
    too_steep(map, a, b, feet) && too_steep(map, a, b, map.ground(a.0, a.1) + run * ALONG_FACE)
}

/// Moves a coordinate from `from` toward `to` until it meets a box face
/// that `blocks` says is in the way on the other axes. "Was outside" allows
/// `held` (a body's, [`FACE_EPS`]), so one the grid left a hair inside a
/// face it rests against is still held by it. `area` (x and z, low and high)
/// holds every box that could stop the move; the answer is the nearest stop,
/// so which boxes are visited, and in what order, never changes it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sweep(
    map: &Map,
    r: f32,
    held: f32,
    from: f32,
    to: f32,
    area: ((f32, f32), (f32, f32)),
    span: impl Fn(&crate::geom::Aabb) -> (f32, f32),
    blocks: impl Fn(&crate::geom::Aabb) -> bool,
) -> f32 {
    let mut t = to;
    map.each_box_in(area.0, area.1, |bx| {
        if !blocks(bx) {
            return;
        }
        let (lo, hi) = span(bx);
        if to > from && from + r <= lo + held && t + r > lo {
            t = lo - r;
        } else if to < from && from - r >= hi - held && t - r < hi {
            t = hi + r;
        }
    });
    t
}

/// Far more than the grid's half step (1/2048 m), far less than a tick's
/// travel at a walk.
const FACE_EPS: f32 = 0.01;
/// How far into what is over it a head may be, and have it over it still.
const HEAD_IN: f32 = 0.1;

/// A body's width to what stands across its way, over its head and under its
/// feet: a hair under [`BODY_R`], or one the grid, or a push off a slope's
/// side, left that hair inside the wall it moves along would stop dead at the
/// next flush box of it, on a seam nobody can see: running, jumping, or stood
/// on it in the air. Under [`FACE_EPS`], or no face would hold it.
pub(crate) const SIDE: f32 = BODY_R - 1.0 / 128.0;

impl crate::geom::Aabb {
    pub(crate) fn over_z(&self, z: f32, r: f32) -> bool {
        self.min.z < z + r && self.max.z > z - r
    }
    pub(crate) fn over_x(&self, x: f32, r: f32) -> bool {
        self.min.x < x + r && self.max.x > x - r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fmath::fabs;
    use crate::input::Input;

    fn run(b: &mut Body, inp: Input, map: &Map, n: u32) {
        for _ in 0..n {
            step(b, &inp, map);
        }
    }

    #[test]
    fn runs_at_top_speed_and_stops() {
        let map = Map::proving_grounds();
        let mut b = Body {
            pos: V3::new(-22.0, 0.0, 20.0),
            grounded: true,
            ..Body::default()
        };
        run(
            &mut b,
            Input {
                mz: 127,
                ..Input::default()
            },
            &map,
            TICK_HZ,
        );
        assert!(fmath::fabs(b.vel.x - RUN) < 0.05, "{:?}", b.vel);
        assert!(b.grounded);
        run(&mut b, Input::default(), &map, TICK_HZ);
        assert_eq!(b.vel.x, 0.0);
    }

    #[test]
    fn jumps_and_lands() {
        let map = Map::proving_grounds();
        let mut b = Body {
            pos: V3::new(-22.0, 0.0, 20.0),
            grounded: true,
            ..Body::default()
        };
        step(
            &mut b,
            &Input {
                buttons: JUMP,
                ..Input::default()
            },
            &map,
        );
        assert!(!b.grounded);
        let mut top = 0.0f32;
        let mut air = 1;
        while !b.grounded && air < TICK_HZ * 2 {
            step(&mut b, &Input::default(), &map);
            top = top.max(b.pos.y);
            air += 1;
        }
        // Halo 2's: half again a body's height, 1.4 s up and down.
        assert!(b.grounded && b.pos.y == 0.0);
        assert!(top > 2.6 && top < 2.9, "apex {top}");
        let secs = air as f32 / TICK_HZ as f32;
        assert!((1.35..1.45).contains(&secs), "{secs} s in the air");
    }

    #[test]
    fn backs_up_and_strafes_slower_than_it_runs_ahead() {
        let map = Map::proving_grounds();
        let speed = |mz: i8, mx: i8| {
            let mut b = Body {
                pos: V3::new(-20.0, 0.0, 20.0),
                grounded: true,
                ..Body::default()
            };
            run(
                &mut b,
                Input {
                    mz,
                    mx,
                    ..Input::default()
                },
                &map,
                TICK_HZ / 2,
            );
            (b.vel.x * b.vel.x + b.vel.z * b.vel.z).sqrt()
        };
        assert!(fabs(speed(127, 0) - RUN) < 0.05);
        assert!(fabs(speed(-127, 0) - RUN_BACK) < 0.05);
        assert!(fabs(speed(0, 127) - RUN_SIDE) < 0.05);
        // Ahead and aside at once: on the ellipse between.
        let k = core::f32::consts::FRAC_1_SQRT_2;
        let diag = ((k * RUN) * (k * RUN) + (k * RUN_SIDE) * (k * RUN_SIDE)).sqrt();
        assert!(fabs(speed(127, 127) - diag) < 0.05, "{} vs {diag}", speed(127, 127));
    }

    /// Open floor, nothing on it: room to strafe.
    fn open() -> Map {
        crate::map::Def {
            id: 252,
            community: false,
            practice: true,
            modes: 0,
            name: "open",
            by: "",
            lo: (-500.0, -500.0),
            hi: (500.0, 500.0),
            void: f32::NEG_INFINITY,
            boxes: &[],
            looks: &[],
            spawns: &[([0.0, 0.0, 0.0], 0, 0)],
            pads: &[],
            roam: &[],
            terrain: None,
            launchers: &[],
            vehicles: &[],
            solids: &[],
            solid_looks: &[],
            dress: &[],
            dress_solids: &[],
            profiles: &[],
            dress_profiles: &[],
            light: crate::map::LightDef::DAY,
            flags: &[],
            siege: &[],
        }
        .build()
    }

    fn flat_speed(b: &Body) -> f32 {
        (b.vel.x * b.vel.x + b.vel.z * b.vel.z).sqrt()
    }

    #[test]
    fn air_strafing_and_bunny_hops_never_gain_speed() {
        // Each tick in the air, of the turns and strafes a mouse and keys
        // could make, the one that leaves the body fastest; jump held, so
        // it hops the tick it lands. Quake's air took a run to 13 m/s in
        // one jump and 22 by the fourth.
        let map = open();
        let mut b = standing(&map, 0.0, 0.0);
        run(&mut b, run_x(), &map, TICK_HZ);
        let mut yaw = 0u16;
        let mut top = 0.0f32;
        for _ in 0..3 {
            step(
                &mut b,
                &Input {
                    buttons: JUMP,
                    mz: 127,
                    yaw,
                    ..Input::default()
                },
                &map,
            );
            let mut air = 0;
            while !b.grounded && air < TICK_HZ * 2 {
                let mut best = (f32::MIN, b, yaw);
                for turn in (-1500i32..=1500).step_by(100) {
                    for (mx, mz) in [(127, 0), (-127, 0), (127, 127), (-127, 127)] {
                        let y = yaw.wrapping_add(turn as u16);
                        let mut c = b;
                        step(
                            &mut c,
                            &Input {
                                buttons: JUMP,
                                yaw: y,
                                mx,
                                mz,
                                ..Input::default()
                            },
                            &map,
                        );
                        if flat_speed(&c) > best.0 {
                            best = (flat_speed(&c), c, y);
                        }
                    }
                }
                (_, b, yaw) = best;
                top = top.max(flat_speed(&b));
                air += 1;
            }
        }
        // A landing tick's Quake ground step may turn a run a hair over it;
        // nothing compounds.
        assert!(top < RUN * 1.02, "{top} m/s");
    }

    #[test]
    fn the_air_steers_a_jump_but_commits_it() {
        let map = open();
        // From a standstill, the stick ahead: it drifts to a run.
        let mut b = standing(&map, 0.0, 0.0);
        step(
            &mut b,
            &Input {
                buttons: JUMP,
                ..Input::default()
            },
            &map,
        );
        run(&mut b, run_x(), &map, TICK_HZ / 2);
        let half = b.vel.x;
        assert!(half > 3.0 && half < 4.5, "{half} m/s half a second in");
        // A running jump pulled back: slowed, not stopped dead.
        let mut b = standing(&map, 0.0, 0.0);
        run(&mut b, run_x(), &map, TICK_HZ);
        step(
            &mut b,
            &Input {
                buttons: JUMP,
                mz: 127,
                ..Input::default()
            },
            &map,
        );
        let back = Input {
            mz: -127,
            ..Input::default()
        };
        run(&mut b, back, &map, TICK_HZ / 4);
        assert!(b.vel.x > 4.0, "{} m/s a quarter second in", b.vel.x);
        // Let go of the stick: the jump keeps what it has.
        let was = b.vel.x;
        run(&mut b, Input::default(), &map, TICK_HZ / 4);
        assert_eq!(b.vel.x, was);
    }

    #[test]
    fn a_crouch_jumps() {
        let map = open();
        let mut b = standing(&map, 0.0, 0.0);
        let crouch = Input {
            buttons: CROUCH,
            ..Input::default()
        };
        run(&mut b, crouch, &map, 4);
        assert!(b.crouched && b.grounded);
        // Jump with crouch still held (pressed a tick early): it goes.
        let both = Input {
            buttons: CROUCH | JUMP,
            ..Input::default()
        };
        step(&mut b, &both, &map);
        assert!(!b.grounded && b.vel.y > 0.0, "{b:?}");
        let mut top = 0.0f32;
        while !b.grounded {
            step(&mut b, &crouch, &map);
            top = top.max(b.pos.y);
        }
        assert!(top > 2.6 && top < 2.9, "apex {top}");
    }

    /// On the ground the eye goes down over CROUCH_TICKS and comes back
    /// up over as many, a step a tick, while the walking box and the speed
    /// are the crouch's at once.
    #[test]
    fn a_crouch_takes_a_moment_down_and_up() {
        let map = open();
        let mut b = standing(&map, 0.0, 0.0);
        let crouch = Input {
            buttons: CROUCH,
            ..Input::default()
        };
        let mut eye = b.eye_h();
        assert_eq!(eye, EYE);
        for t in 1..=CROUCH_TICKS {
            step(&mut b, &crouch, &map);
            assert!(b.crouched && b.height() == CROUCH_H, "the box at once");
            assert!(b.eye_h() < eye, "tick {t}: down a step");
            eye = b.eye_h();
        }
        assert_eq!(b.eye_h(), CROUCH_EYE);
        step(&mut b, &crouch, &map);
        assert_eq!(b.eye_h(), CROUCH_EYE, "and stays there");
        for t in 1..=CROUCH_TICKS {
            step(&mut b, &Input::default(), &map);
            assert!(!b.crouched && b.eye_h() > eye, "tick {t}: up a step");
            eye = b.eye_h();
        }
        assert_eq!(b.eye_h(), EYE);
        // A tap: halfway down and straight back.
        run(&mut b, crouch, &map, (CROUCH_TICKS / 2) as u32);
        assert_eq!(b.duck, CROUCH_TICKS / 2);
        run(&mut b, Input::default(), &map, (CROUCH_TICKS / 2) as u32);
        assert_eq!(b.duck, 0);
    }

    #[test]
    fn a_crouch_jump_reaches_a_ledge_a_jump_does_not() {
        // Proving Grounds' 3 m pillar at x 7.25..8.75, z 11.25..12.75: a
        // running jump from 2 m short peaks at its face.
        let map = Map::proving_grounds();
        for crouch in [false, true] {
            // A run-up from 8 m short, the jump at 2 m.
            let mut b = Body {
                pos: V3::new(-6.0, 0.0, 12.0),
                grounded: true,
                ..Body::default()
            };
            let mut eye = b.eye().y;
            let mut jumped = None;
            for t in 0..TICK_HZ * 4 {
                let mut buttons = 0;
                if jumped.is_none() && b.pos.x >= 2.0 {
                    buttons = JUMP;
                    jumped = Some(t);
                } else if crouch && jumped.is_some() {
                    buttons = CROUCH;
                }
                step(
                    &mut b,
                    &Input {
                        buttons,
                        mz: 127,
                        ..Input::default()
                    },
                    &map,
                );
                // Tucking the legs never moves the eye.
                assert!(fabs(b.eye().y - eye) < 0.2, "tick {t}: eye {eye} to {}", b.eye().y);
                eye = b.eye().y;
                if jumped.is_some_and(|j| t > j + 4) && b.grounded {
                    break;
                }
            }
            let on_top = b.pos.y == 3.0;
            assert_eq!(on_top, crouch, "crouch {crouch}: {:?}", b);
        }
    }

    #[test]
    fn walls_stop_and_steps_climb() {
        let map = Map::proving_grounds();
        // Run into the west wall.
        let mut b = Body {
            pos: V3::new(-22.0, 0.0, 20.0),
            grounded: true,
            ..Body::default()
        };
        run(
            &mut b,
            Input {
                mz: 127,
                yaw: 32768,
                ..Input::default()
            },
            &map,
            TICK_HZ * 2,
        );
        assert!(b.pos.x >= -24.0 + BODY_R - 0.01, "{:?}", b.pos);
        // Walk up the red steps onto the platform (2.5 m up).
        let mut b = Body {
            pos: V3::new(-7.0, 0.0, 0.0),
            grounded: true,
            ..Body::default()
        };
        run(
            &mut b,
            Input {
                mz: 127,
                yaw: 32768,
                ..Input::default()
            },
            &map,
            TICK_HZ * 13 / 10,
        );
        assert!(b.pos.x < -12.5 && b.pos.x > -19.5, "{:?}", b.pos);
        assert_eq!(b.pos.y, 2.5, "{:?}", b.pos);
        assert!(b.grounded);
    }

    /// 16 m along x in 2 m cells, rising 3 m a cell over its middle (56°,
    /// too steep), flat at both ends.
    const CLIFF: [i16; 18] = [
        0, 0, 0, 384, 768, 1152, 1152, 1152, 1152, //
        0, 0, 0, 384, 768, 1152, 1152, 1152, 1152,
    ];

    fn cliff() -> Map {
        crate::map::Def {
            id: 254,
            name: "cliff",
            by: "",
            community: false,
            practice: true,
            modes: 0,
            lo: (0.5, 0.5),
            hi: (15.5, 1.5),
            void: f32::NEG_INFINITY,
            boxes: &[],
            looks: &[],
            spawns: &[([1.0, 0.0, 1.0], 0, 0)],
            pads: &[],
            roam: &[],
            terrain: Some(crate::terrain::TerrainDef {
                cell: 2.0,
                x0: 0.0,
                z0: 0.0,
                nx: 9,
                nz: 2,
                heights: &CLIFF,
            }),
            launchers: &[],
            vehicles: &[],
            solids: &[],
            solid_looks: &[],
            dress: &[],
            dress_solids: &[],
            profiles: &[],
            dress_profiles: &[],
            light: crate::map::LightDef::DAY,
            flags: &[],
            siege: &[],
        }
        .build()
    }

    fn standing(map: &Map, x: f32, z: f32) -> Body {
        Body {
            pos: V3::new(x, map.ground(x, z), z),
            grounded: true,
            ..Body::default()
        }
    }

    fn run_x() -> Input {
        Input {
            mz: 127,
            ..Input::default()
        }
    }

    #[test]
    fn a_gentle_slope_is_walked_up_on_the_ground() {
        let map = crate::maps::canyon::DEF.build();
        // Up the south side of the hill at (−60, 28) from its foot.
        let mut b = standing(&map, -64.0, 15.0);
        let up = Input {
            mz: 127,
            yaw: 16384,
            ..Input::default()
        };
        let mut was = b.pos.y;
        for _ in 0..TICK_HZ {
            step(&mut b, &up, &map);
            assert!(b.pos.y >= was - 1e-3, "never down on the way up: {:?}", b.pos);
            was = b.pos.y;
        }
        assert!(b.pos.z > 20.5, "it climbed: {:?}", b.pos);
        assert!(
            b.pos.y > 1.5 && fabs(b.pos.y - map.ground(b.pos.x, b.pos.z)) < 0.01,
            "{:?}",
            b.pos
        );
        assert!(b.grounded);
    }

    /// Under Caldera's road, where the pit's bank climbs to it: whoever walks
    /// up there stops at the road as at a wall, never with their head in it,
    /// nor by a jump from there.
    #[test]
    fn a_bank_up_under_a_bridge_ends_where_the_head_does() {
        let map = crate::maps::caldera::DEF.build();
        // From under the roads, the service walk and the bays, every way.
        let from = [(0, 15), (-25, 17), (-25, -1), (-24, -23), (18, -2), (-5, -9), (16, -25)];
        for ((x, z), turn) in from.into_iter().flat_map(|at| (0..64).map(move |k| (at, k))) {
            let mut b = standing(&map, x as f32, z as f32);
            for t in 0..TICK_HZ * 6 {
                let jump = turn % 2 == 1 && t % 48 == 0;
                let run = Input {
                    mz: 127,
                    yaw: turn / 2 * 2048,
                    buttons: if jump { JUMP } else { 0 },
                    ..Input::default()
                };
                step(&mut b, &run, &map);
                let (p, top) = (b.pos, b.pos.y + b.height() - 2.0 * FACE_EPS);
                assert!(!map.occupied(p.x, p.z, 0.1, p.y, top), "a head in the road at {p:?}");
            }
        }
    }

    #[test]
    fn a_slope_too_steep_stops_a_walk_up_it_and_slides_a_body_off() {
        let map = cliff();
        let mut b = standing(&map, 2.0, 1.0);
        run(&mut b, run_x(), &map, TICK_HZ * 2);
        assert!(b.pos.x < 6.5 && b.pos.y < 1.0, "held at the foot: {:?}", b.pos);
        // Put on the face, it slides back down.
        let mut b = standing(&map, 8.0, 1.0);
        run(&mut b, Input::default(), &map, TICK_HZ);
        assert!(b.pos.x < 6.5, "slid down: {:?}", b.pos);
        assert!(b.pos.y < 0.5 && b.grounded, "{:?}", b.pos);
    }

    /// Open floor with a round pillar, a wall turned 45° and a ramp up +x
    /// from 0 to 3 m: one of each solid (crate::solid).
    fn solids() -> Map {
        crate::map::Def {
            id: 253,
            community: false,
            practice: false,
            modes: 0,
            name: "solids",
            by: "",
            lo: (0.0, -10.0),
            hi: (40.0, 10.0),
            void: f32::NEG_INFINITY,
            boxes: &[],
            looks: &[],
            spawns: &[([1.0, 0.0, 0.0], 0, 0)],
            pads: &[],
            roam: &[],
            terrain: None,
            launchers: &[],
            vehicles: &[],
            solids: &[
                (0, [8.0, 0.3, 1.0, 0.0, 0.0, 0.0, 0.0, 3.0]),
                (1, [18.0, 0.0, 4.0, 0.2, 0.70710677, 0.70710677, 0.0, 3.0]),
                (2, [30.0, -2.0, 36.0, 2.0, 0.0, 0.0, 0.0, 3.0]),
            ],
            solid_looks: &[0, 0, 0],
            dress: &[],
            dress_solids: &[],
            profiles: &[],
            dress_profiles: &[],
            light: crate::map::LightDef::DAY,
            flags: &[],
            siege: &[],
        }
        .build()
    }

    #[test]
    fn a_body_slides_round_a_pillar_and_not_through_it() {
        let map = solids();
        let mut b = standing(&map, 4.0, 0.0);
        let p = map.solids[0];
        for _ in 0..TICK_HZ * 2 {
            step(&mut b, &run_x(), &map);
            assert!(!p.over(b.pos.x, b.pos.z, BODY_R - 0.01), "in the pillar: {:?}", b.pos);
        }
        // Off its south side and on past it.
        assert!(b.pos.x > 10.0 && b.pos.z < -0.5, "{:?}", b.pos);
    }

    #[test]
    fn a_turned_wall_holds_a_body_on_its_side() {
        let map = solids();
        let w = map.solids[1];
        // Across the wall (its own z) and along it (its own x).
        let local = |b: &Body| {
            let (dx, dz) = (b.pos.x - 18.0, b.pos.z);
            (dx * 0.70710677 + dz * 0.70710677, dz * 0.70710677 - dx * 0.70710677)
        };
        let mut b = standing(&map, 13.0, 0.0);
        let mut slid = false;
        for _ in 0..TICK_HZ * 2 {
            step(&mut b, &run_x(), &map);
            let (along, across) = local(&b);
            if fabs(along) < 4.0 {
                assert!(across > 0.2 + BODY_R - 0.01, "through the wall: {:?}", b.pos);
                slid |= along > 0.0;
            }
            assert!(!w.over(b.pos.x, b.pos.z, BODY_R - 0.01));
        }
        // It slid along the wall's face, +x +z, and round its end.
        assert!(slid && b.pos.x > 21.0, "{:?}", b.pos);
    }

    #[test]
    fn a_ramp_is_walked_up_and_its_side_is_a_wall() {
        let map = solids();
        let r = map.solids[2];
        let mut b = standing(&map, 28.0, 0.0);
        let mut top = 0.0f32;
        for _ in 0..TICK_HZ * 2 {
            step(&mut b, &run_x(), &map);
            if b.pos.x > 30.5 && b.pos.x < 35.5 {
                assert!(b.grounded, "on the slope: {:?}", b);
                assert!(fabs(b.pos.y - r.top_at(b.pos.x, b.pos.z)) < 0.01, "{:?}", b.pos);
            }
            top = top.max(b.pos.y);
        }
        assert!(fabs(top - 3.0) < 0.01, "to the top: {top}");
        // Into its side where it stands 2.4 m: held off.
        let south = Input {
            mz: 127,
            yaw: 49152,
            ..Input::default()
        };
        let mut b = standing(&map, 34.8, 4.0);
        run(&mut b, south, &map, TICK_HZ);
        assert!(b.pos.z >= 2.0 + BODY_R && b.pos.y == 0.0, "{:?}", b.pos);
        // Where its side is under a step, walked onto.
        let mut b = standing(&map, 30.4, 4.0);
        let mut up = 0.0f32;
        for _ in 0..TICK_HZ / 2 {
            step(&mut b, &south, &map);
            up = up.max(b.pos.y);
        }
        assert!(b.pos.z < 1.0 && up > 0.15, "{:?} {up}", b.pos);
    }

    #[test]
    fn a_launcher_throws_a_body_where_its_map_says() {
        let map = crate::maps::canyon::DEF.build();
        let l = map.launchers[0];
        let at = (l.area.min + l.area.max) * 0.5;
        let mut b = standing(&map, at.x, at.z);
        step(&mut b, &Input::default(), &map);
        assert!(!b.grounded && b.vel.y > JUMP_SPEED, "thrown: {:?}", b);
        let mut ticks = 0;
        while !b.grounded && ticks < TICK_HZ * 4 {
            step(&mut b, &Input::default(), &map);
            ticks += 1;
        }
        // Red's lands near (−20, 0) after about 2.5 s (the creek bed there
        // is a little under where it is aimed, so a little past it).
        assert!(fabs(b.pos.x - -19.0) < 1.5 && fabs(b.pos.z) < 0.5, "{:?}", b.pos);
        assert!((TICK_HZ * 23 / 10..TICK_HZ * 27 / 10).contains(&ticks), "{ticks} ticks");
    }

    #[test]
    fn cloudbreaks_lift_lands_in_its_gallery_from_all_of_its_pad() {
        let map = crate::maps::cloudbreak::DEF.build();
        let a = map.launchers[0].area;
        for (x, z) in [
            (a.min.x, a.min.z),
            (a.max.x, a.min.z),
            (a.min.x, a.max.z),
            (a.max.x, a.max.z),
        ] {
            let mut b = standing(&map, x, z);
            step(&mut b, &Input::default(), &map);
            assert!(!b.grounded, "not thrown from {x}, {z}: {b:?}");
            let mut ticks = 0;
            while !b.grounded && ticks < TICK_HZ * 4 {
                step(&mut b, &Input::default(), &map);
                ticks += 1;
            }
            assert!(fabs(b.pos.y - 8.5) < 0.01, "from {x}, {z} it lands at {:?}", b.pos);
        }
    }

    #[test]
    fn cisterns_lifts_land_on_its_bridges_from_all_of_their_pads() {
        let map = crate::maps::cistern::DEF.build();
        for (n, l) in map.launchers.iter().enumerate() {
            let a = l.area;
            for (x, z) in [
                (a.min.x, a.min.z),
                (a.max.x, a.min.z),
                (a.min.x, a.max.z),
                (a.max.x, a.max.z),
            ] {
                let mut b = standing(&map, x, z);
                step(&mut b, &Input::default(), &map);
                assert!(!b.grounded, "lift {n} didn't throw from {x}, {z}: {b:?}");
                let mut ticks = 0;
                while !b.grounded && ticks < TICK_HZ * 4 {
                    step(&mut b, &Input::default(), &map);
                    ticks += 1;
                }
                assert!(
                    fabs(b.pos.y - 5.2) < 0.01,
                    "lift {n} from {x}, {z} lands at {:?}",
                    b.pos
                );
            }
        }
    }

    /// Pithead's lifts throw up the headframe's face over its crown's edge,
    /// and up the shaft past the gantry onto the sheave deck.
    #[test]
    fn pitheads_lifts_land_up_top_from_all_of_their_pads() {
        let map = crate::maps::pithead::DEF.build();
        for (n, l) in map.launchers.iter().enumerate() {
            let a = l.area;
            for (x, z) in [
                (a.min.x, a.min.z),
                (a.max.x, a.min.z),
                (a.min.x, a.max.z),
                (a.max.x, a.max.z),
            ] {
                // On the pad, which may be a deck over the void rather than the ground.
                let mut b = Body {
                    pos: V3::new(x, map.floor(x, z, 0.0, a.max.y), z),
                    grounded: true,
                    ..Body::default()
                };
                step(&mut b, &Input::default(), &map);
                assert!(!b.grounded, "lift {n} didn't throw from {x}, {z}: {b:?}");
                let mut ticks = 0;
                while !b.grounded && ticks < TICK_HZ * 4 {
                    step(&mut b, &Input::default(), &map);
                    ticks += 1;
                }
                assert!(
                    fabs(b.pos.y - 7.0) < 0.01 || fabs(b.pos.y - 10.5) < 0.01,
                    "lift {n} from {x}, {z} lands at {:?}",
                    b.pos
                );
            }
        }
    }

    static ZEROS: [u8; 16] = [0; 16];

    /// Open floor with these profile solids and these other solids on it.
    fn with_profiles(profiles: &'static [crate::map::ProfileDef], solids: &'static [(u8, [f32; 8])]) -> Map {
        crate::map::Def {
            id: 251,
            community: false,
            practice: false,
            modes: 0,
            name: "profiles",
            by: "",
            lo: (-40.0, -20.0),
            hi: (60.0, 20.0),
            void: f32::NEG_INFINITY,
            boxes: &[],
            looks: &[],
            spawns: &[([1.0, 0.0, 0.0], 0, 0)],
            pads: &[],
            roam: &[],
            terrain: None,
            launchers: &[],
            vehicles: &[],
            solids,
            solid_looks: &ZEROS[..solids.len()],
            dress: &[],
            dress_solids: &[],
            profiles,
            dress_profiles: &[],
            light: crate::map::LightDef::DAY,
            flags: &[],
            siege: &[],
        }
        .build()
    }

    /// A low dome (a cap 3 m across its radius, 0.8 m high: 30° at its
    /// edge) and a steep one (a hemisphere of 2 m).
    const DOMES: &[crate::map::ProfileDef] = &[
        (
            3,
            [8.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            &[[0.0, 0.0, 0.8], [1.0, 0.0, 0.716], [2.0, 0.0, 0.458], [3.0, 0.0, 0.0]],
            0,
        ),
        (
            3,
            [20.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            &[
                [0.0, 0.0, 2.0],
                [1.0, 0.0, 1.732],
                [1.5, 0.0, 1.323],
                [1.8, 0.0, 0.872],
                [2.0, 0.0, 0.0],
            ],
            0,
        ),
    ];

    #[test]
    fn a_body_walks_over_a_low_dome() {
        let map = with_profiles(DOMES, &[]);
        let d = map.solids[0];
        let mut b = standing(&map, 3.0, 0.0);
        let mut top = 0.0f32;
        for _ in 0..TICK_HZ * 2 {
            step(&mut b, &run_x(), &map);
            if fabs(b.pos.x - 8.0) < 2.5 {
                assert!(b.grounded, "on the dome: {:?}", b);
                // Stood on the slope under its middle, never floating.
                assert!(fabs(b.pos.y - d.top_at(b.pos.x, b.pos.z)) < 0.02, "{:?}", b.pos);
            }
            top = top.max(b.pos.y);
        }
        assert!(
            fabs(top - 0.8) < 0.02 && b.pos.x > 12.0 && b.pos.y == 0.0,
            "over it: {top} {:?}",
            b.pos
        );
    }

    #[test]
    fn a_steep_flank_is_not_climbed_a_step_at_a_time() {
        let map = with_profiles(DOMES, &[]);
        let mut b = standing(&map, 15.0, 0.0);
        for _ in 0..TICK_HZ * 3 {
            step(&mut b, &run_x(), &map);
            assert!(b.pos.y < 0.01, "up the hemisphere: {:?}", b.pos);
        }
        let s = fabs(b.pos.x - 20.0);
        assert!(
            s > 1.8 + BODY_R - 0.02 && s < 2.0 + BODY_R + 0.02,
            "held at its foot: {:?}",
            b.pos
        );
    }

    #[test]
    fn a_jump_into_a_flat_lathe_goes_as_into_a_pillar() {
        // A lathe the shape of a pillar at z = 4, the pillar at z = −4.
        let map = with_profiles(
            &[(
                3,
                [10.0, 4.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                &[[0.0, 0.0, 1.5], [1.0, 0.0, 1.5]],
                0,
            )],
            &[(0, [10.0, -4.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.5])],
        );
        let jump = Input {
            mz: 127,
            buttons: crate::input::JUMP,
            ..Input::default()
        };
        for start in [6.0, 7.5, 8.2] {
            let (mut a, mut p) = (standing(&map, start, 4.0), standing(&map, start, -4.0));
            for t in 0..TICK_HZ * 2 {
                let i = if t < 2 && start > 7.0 { jump } else { run_x() };
                step(&mut a, &i, &map);
                step(&mut p, &i, &map);
                assert!(
                    fabs(a.pos.y - p.pos.y) < 1e-3,
                    "{start} at {t}: {:?} vs {:?}",
                    a.pos,
                    p.pos
                );
                assert!(
                    fabs((a.pos.x - p.pos.x) + 0.0) < 0.01,
                    "{start} at {t}: {:?} vs {:?}",
                    a.pos,
                    p.pos
                );
            }
        }
    }

    #[test]
    fn a_body_stands_under_a_bulbs_undercut() {
        // A mushroom: a stem 0.3 m round, a cap 2 m round from 2.0 m at the
        // stem to 2.5 at its rim.
        let map = with_profiles(
            &[(
                3,
                [10.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                &[[0.0, 0.0, 3.0], [0.3, 0.0, 3.0], [0.3, 2.0, 3.0], [2.0, 2.5, 2.5]],
                0,
            )],
            &[],
        );
        let mut b = standing(&map, 4.0, 0.0);
        run(&mut b, run_x(), &map, TICK_HZ * 2);
        let s = fabs(b.pos.x - 10.0);
        assert!(
            fabs(s - (0.3 + BODY_R)) < 0.02 && b.pos.y == 0.0,
            "under the cap at the stem: {:?}",
            b.pos
        );
    }

    #[test]
    fn a_jump_under_a_vault_stops_at_the_arch() {
        // A vault along x from 40 to 50 over z −3..3, springing at 1.9 m,
        // its crown 2.6.
        let map = with_profiles(
            &[(
                5,
                [45.0, 0.0, 0.0, 1.0, 0.0, 5.0, 0.0, 0.0],
                &[
                    [-3.0, 1.9, 3.0],
                    [-2.0, 2.42, 3.0],
                    [-1.0, 2.56, 3.0],
                    [0.0, 2.6, 3.0],
                    [1.0, 2.56, 3.0],
                    [2.0, 2.42, 3.0],
                    [3.0, 1.9, 3.0],
                ],
                0,
            )],
            &[],
        );
        let jump = Input {
            buttons: crate::input::JUMP,
            ..Input::default()
        };
        for (z, roof) in [(0.0, 2.6 - 0.35 * 0.04), (2.2, 2.42 - 0.55 * 0.52)] {
            let mut b = standing(&map, 45.0, z);
            let mut top = 0.0f32;
            for _ in 0..TICK_HZ {
                step(&mut b, &jump, &map);
                top = top.max(b.pos.y + BODY_H);
            }
            assert!(
                top <= roof + 0.01 && top > roof - 0.1,
                "{z}: the head to {top}, the arch at {roof}"
            );
        }
        // Outside, the same jump goes its full height.
        let mut b = standing(&map, 30.0, 0.0);
        let mut top = 0.0f32;
        for _ in 0..TICK_HZ {
            step(&mut b, &jump, &map);
            top = top.max(b.pos.y);
        }
        assert!(top > 2.5, "{top}");
    }

    #[test]
    fn a_spiral_is_walked_up() {
        // A quarter turn round (0, 0) on the circle r = 6, 2 m wide, from 0
        // to 2 m: straight ramps along it, as the compiler lays them.
        let n = 12;
        let (r, w, rise) = (6.0f32, 2.0f32, 2.0f32);
        let th = core::f32::consts::FRAC_PI_2 / n as f32;
        let mut rows: Vec<crate::map::ProfileDef> = Vec::new();
        for i in 0..n {
            let phi = th * (i as f32 + 0.5);
            let (sn, c) = crate::fmath::sin_cos(phi);
            let ymid = rise * (i as f32 + 0.5) / n as f32;
            let hx = (r + w / 2.0) * crate::fmath::tan(th / 2.0);
            let k = (rise / (r * core::f32::consts::FRAC_PI_2)) * th / (2.0 * crate::fmath::tan(th / 2.0));
            let knots: &'static [[f32; 3]] = Box::leak(Box::new([
                [-hx, 0.0, (ymid - k * hx).max(0.0)],
                [hx, 0.0, ymid + k * hx],
            ]));
            rows.push((5, [r * c, r * sn, 0.0, c, sn, w / 2.0, 0.0, 0.0], knots, 0));
        }
        let map = with_profiles(Box::leak(rows.into_boxed_slice()), &[]);
        // From the foot (6, −1.5), up +z, then round.
        let mut b = standing(&map, 6.0, -1.5);
        let (mut was, mut top) = (0.0f32, 0.0f32);
        for t in 0..TICK_HZ * 2 {
            let (x, z) = (b.pos.x, b.pos.z);
            // Along the circle (the tangent, (−z, x)), back toward it.
            let rho = (x * x + z * z).sqrt();
            let k = (rho - r) * 2.0;
            let (dx, dz) = (-z - x * k, x - z * k);
            let yaw = crate::geom::rad_to_yaw(crate::fmath::atan2(dz, dx));
            let i = Input {
                mz: 127,
                yaw,
                ..Input::default()
            };
            step(&mut b, &i, &map);
            if b.pos.z > 0.5 && b.pos.x > 0.5 {
                assert!(b.grounded && b.pos.y >= was - 0.01, "up the spiral at {t}: {:?}", b.pos);
                top = top.max(b.pos.y);
            }
            was = b.pos.y;
        }
        assert!(top > 1.8, "to its top: {top}");
    }

    #[test]
    fn a_push_ends_unblocked_on_the_side_it_came_from() {
        // A wall 0.4 m thick on the circle r = 5 round (0, 0); a body that
        // got past its middle from outside goes back out.
        let map = with_profiles(
            &[(
                3,
                [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                &[[4.8, 0.0, 3.0], [5.2, 0.0, 3.0]],
                0,
            )],
            &[],
        );
        let s = map.solids[0];
        let band = crate::profile::Band {
            feet: 0.0,
            lo: STEP,
            hi: BODY_H,
            climb: STEP,
        };
        let (x, z, ..) = s.push_band(4.9, 0.0, BODY_R, band, (5.6, 0.0)).unwrap();
        assert!(x > 5.2 + BODY_R && fabs(z) < 1e-4, "out: {x} {z}");
        let (x, ..) = s.push_band(5.1, 0.0, BODY_R, band, (4.4, 0.0)).unwrap();
        assert!(x < 4.8 - BODY_R, "in: {x}");
        // Stepping off it as it closes on them (feet come down on a bulge):
        // out on their own side still, not through it the way they lean.
        let (x, ..) = s.push_band(5.42, 0.0, BODY_R, band, (5.4, 0.0)).unwrap();
        assert!(x > 5.2 + BODY_R, "stepping off: {x}");
        let (x, ..) = s.push_band(4.58, 0.0, BODY_R, band, (4.6, 0.0)).unwrap();
        assert!(x < 4.8 - BODY_R, "stepping off inside: {x}");
    }

    #[test]
    fn a_hairs_breadth_of_a_top_holds_nobody() {
        // Beside a crate 2 m high, over it by as little as the grid or a push
        // may leave them inside its side: down past it, not stood on it.
        let mut map = Map::open();
        map.boxes
            .push(crate::geom::Aabb::new(V3::new(0.0, 0.0, 0.0), V3::new(4.0, 2.0, 4.0)));
        let map = map.indexed();
        for (over, lands) in [(0.004, 0.0), (0.03, 2.0)] {
            let mut b = Body {
                pos: V3::new(over - BODY_R, 2.5, 2.0),
                ..Body::default()
            };
            run(&mut b, Input::default(), &map, TICK_HZ);
            assert_eq!(b.pos.y, lands, "{over} m over it");
        }
    }

    #[test]
    fn feet_come_down_on_a_top_and_never_in_it() {
        // A round step and a ramp, their tops off the grid. Bodies come down
        // on each, tucked, from places and at speeds a hair apart, so that some
        // are a hair over the top a tick before they land, where the nearest
        // step of the grid is under it.
        let map = with_profiles(
            &[],
            &[
                (0, [8.0, 0.0, 3.0, 0.0, 0.0, 0.0, 0.0, 1.0001]),
                (2, [20.0, -3.0, 26.0, 3.0, 0.0, 0.0, 0.0, 3.1]),
            ],
        );
        let tuck = Input {
            buttons: CROUCH,
            ..Input::default()
        };
        let fine = |was: &Body, b: &Body| {
            let went = (b.pos - was.pos).flat().len();
            assert!(went < 0.03, "thrown {went} m off its side at {:?}", was.pos);
            let top = map.floor(b.pos.x, b.pos.z, BODY_R, 9.0);
            assert!(b.pos.y > top - 0.01, "in it at {:?}", b.pos);
        };
        for x in [8.0, 22.0] {
            for k in 0..8192 {
                let x = x + (k % 61) as f32 / QUANT;
                let mut b = Body {
                    pos: V3::new(x, map.floor(x, 0.5, BODY_R, 9.0) + 0.038, 0.5),
                    vel: V3::new(2.0 + (k % 9) as f32 * 0.1, -3.0 - k as f32 / 4096.0, 1.0),
                    crouched: true,
                    duck: CROUCH_TICKS,
                    ..Body::default()
                };
                while !b.grounded {
                    let was = b;
                    step(&mut b, &tuck, &map);
                    fine(&was, &b);
                    // And the legs let down at any moment.
                    let mut legs = b;
                    step(&mut legs, &Input::default(), &map);
                    fine(&b, &legs);
                }
            }
        }
    }

    #[test]
    fn the_end_of_a_walls_bulge_is_no_ledge() {
        // A wall 3 m high along x to x = 10, its -z face bulging 0.4 m out
        // from 0.5 to 2.5 m up.
        let map = with_profiles(
            &[(
                5,
                [5.0, 0.0, 0.0, 1.0, 0.0, 5.0, 0.0, 0.0],
                &[
                    [-0.7, 1.5, 1.5],
                    [-0.6, 0.84, 2.16],
                    [-0.3, 0.5, 2.5],
                    [-0.3, 0.0, 3.0],
                    [0.3, 0.0, 3.0],
                ],
                0,
            )],
            &[],
        );
        let drop = |z: f32, y: f32| {
            let mut b = Body {
                pos: V3::new(10.1, y, z),
                ..Body::default()
            };
            run(&mut b, Input::default(), &map, TICK_HZ);
            assert!(b.grounded, "{:?}", b.pos);
            b.pos.y
        };
        assert_eq!(drop(-0.75, 2.6), 0.0, "stood on the bulge");
        // The wall's own top holds a body past its end, as a box's does.
        assert_eq!(drop(0.0, 3.2), 3.0);
    }
}
