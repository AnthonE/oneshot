//! Siege's own effects (docs/DESIGN.md §18): the frost bird on the wing and
//! its burst, a card played near us, a ring being overloaded, a generator
//! and a core breaking, a core's shield falling, a minion killed or come
//! out. Drawn from what the session says (`on_events`) and from the rings as
//! everything else reads them (`crate::siege`), so the burst, the banner and
//! the bang come in one frame. All of it flies in the pools there are
//! (`mod.rs`), whose caps hold on every rung; lines are the tracers'
//! (`tracers.rs`). Nothing here hides a fight for longer than a rocket's
//! smoke, and no flash of light lasts past a tenth of a second.
//!
//! What lasts (a rope, a wave along the ground, a rewind's clock, a column
//! of smoke, a core's later blasts) is kept in [`State`] and drawn each
//! frame by [`drive`].

use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use client_net::core::Drawn;
use core::f32::consts::TAU;
use proto::EventState;
use sim::consts::{MINION_SIDE, NODE_REACH, SHOCK_RADIUS, SIEGE_NODES};
use sim::map::Map;
use sim::world::{NODE_CONTESTED, NODE_RISING};

use super::atlas::{GLOW, PUFF, RING, SHARD, STAR, STREAK};
use super::pool::{Orient, Particle};
use super::sheets::{TONE_FIRE, TONE_PLASMA};
use super::shell::{self, Shock};
use super::table::{self, Layer, Matter};
use super::tracers::{self, Tracer};
use super::{blast, marks, FlashDef, Fx, Scene};
use crate::look::shake;
use crate::siege::{Cue, Ring, Siege};
use ::fx::recipe::Recipe;

// ── A side's colours ─────────────────────────────────────────────────────

/// What a side's things throw: linear HDR, hot and round it, its light, the
/// paint on a piece of it, and the ramp its baked fire takes.
#[derive(Clone, Copy)]
struct Hue {
    core: [f32; 3],
    edge: [f32; 3],
    light: [f32; 3],
    paint: Color,
    tone: f32,
}

const RED: Hue = Hue {
    core: [14.0, 3.4, 1.9],
    edge: [9.0, 0.9, 0.5],
    light: [1.0, 0.32, 0.2],
    paint: Color::srgb(0.72, 0.1, 0.08),
    tone: TONE_FIRE,
};
const BLUE: Hue = Hue {
    core: [6.0, 10.0, 15.0],
    edge: [0.9, 2.8, 10.0],
    light: [0.35, 0.55, 1.0],
    paint: Color::srgb(0.1, 0.28, 0.8),
    tone: TONE_PLASMA,
};

fn hue(side: u8) -> Hue {
    if side & 1 == 0 {
        RED
    } else {
        BLUE
    }
}

/// The dark steel most of a machine is.
const STEEL: Color = Color::srgb(0.2, 0.21, 0.23);

fn a(c: [f32; 3], k: f32, alpha: f32) -> [f32; 4] {
    [c[0] * k, c[1] * k, c[2] * k, alpha]
}

// ── The ground under it ──────────────────────────────────────────────────

/// The floor an effect stands on: the map's, or the fx stage's, a level one
/// where no map is drawn.
#[derive(Clone, Copy)]
pub enum Ground<'a> {
    Map(&'a Map),
    Flat(f32),
}

impl Ground<'_> {
    /// The floor's height under `p`, from a step over it.
    fn under(&self, p: Vec3) -> f32 {
        match self {
            Ground::Map(m) => m.floor(p.x, p.z, 0.1, p.y + STEP_M),
            Ground::Flat(y) => *y,
        }
    }

    /// The top of what stands over `foot`, if it is under a roof.
    fn roof(&self, foot: Vec3) -> Option<Vec3> {
        let Ground::Map(m) = self else {
            return None;
        };
        let top = m.floor(foot.x, foot.z, 0.1, foot.y + ROOF_MAX_M);
        (top > foot.y + ROOF_MIN_M).then(|| foot.with_y(top))
    }

    fn matter(&self) -> Matter {
        match self {
            Ground::Map(m) if m.terrain.is_some() => Matter::Dirt,
            Ground::Map(_) => Matter::Concrete,
            Ground::Flat(_) => Matter::Dirt,
        }
    }

    /// A mark on the floor under `p`.
    fn mark(&self, fx: &mut Fx, kind: marks::Kind, size: f32, p: Vec3) {
        let at = p.with_y(self.under(p));
        match self {
            Ground::Map(m) => {
                fx.marks.lay(m, kind, size, at, Vec3::Y, self.matter());
            }
            Ground::Flat(_) => {
                fx.marks.place(kind, size, at, Vec3::Y, self.matter());
            }
        }
    }
}

/// A roof is between these over a thing's foot, metres.
const ROOF_MIN_M: f32 = 2.5;
const ROOF_MAX_M: f32 = 40.0;
/// How far over a thing's foot the floor beside it may stand.
const STEP_M: f32 = 1.2;

/// How large a flash of light is drawn for an eye this near it: whole from
/// `full` metres off, less the nearer, so one going off in a face lights it
/// and doesn't blind it.
fn near(fx: &Fx, at: Vec3, full: f32) -> f32 {
    (at.distance(fx.eye) / full).clamp(0.3, 1.0)
}

// ── What lasts ───────────────────────────────────────────────────────────

/// A fighter drawn to where its hook bit.
#[derive(Clone, Copy, Default)]
struct Rope {
    slot: u8,
    to: Vec3,
    age: f32,
    live: bool,
}

/// A ring of force going out along the ground.
#[derive(Clone, Copy, Default)]
struct Wave {
    at: Vec3,
    left: f32,
    life: f32,
    /// How far it goes, and how far it was last frame, metres.
    r1: f32,
    was: f32,
    core: [f32; 3],
    edge: [f32; 3],
    /// How much dust it lifts, 0 none.
    dust: f32,
}

/// A rewind's clock running back at a place left (`back` false) or come
/// back to.
#[derive(Clone, Copy, Default)]
struct Clock {
    at: Vec3,
    left: f32,
    back: bool,
}

/// Something that goes with a body a moment: a leap's streaks, a cloak's
/// shimmer.
#[derive(Clone, Copy, Default)]
struct Run {
    slot: u8,
    left: f32,
    cloak: bool,
    was: Option<Vec3>,
    acc: f32,
}

/// Smoke standing off a thing broken.
#[derive(Clone, Copy, Default)]
struct Column {
    at: Vec3,
    left: f32,
    big: f32,
    acc: f32,
}

/// A blast that comes a moment after the first.
#[derive(Clone, Copy, Default)]
struct Later {
    at: Vec3,
    in_s: f32,
    side: u8,
    big: f32,
    live: bool,
}

/// The light a core breaking stands up over the map.
#[derive(Clone, Copy, Default)]
struct Pillar {
    foot: Vec3,
    left: f32,
    side: u8,
}

/// All that lasts past its first frame, in fixed arrays: the one nearest
/// done makes way.
#[derive(Default)]
pub struct State {
    ropes: [Rope; 16],
    waves: [Wave; 4],
    clocks: [Clock; 4],
    runs: [Run; 8],
    columns: [Column; SIEGE_NODES],
    laters: [Later; 12],
    pillars: [Pillar; 2],
    /// Sparks and arcs each ring owes.
    owes: [(f32, f32); SIEGE_NODES],
    /// Whose shield was up last frame.
    shielded: [bool; SIEGE_NODES],
    /// Our own hook was out last frame.
    hooked: bool,
    /// What lives one frame is drawn this frame. The fx stage's clock holds
    /// (no time passes) while its picture is taken: the frame after a step
    /// draws the step's lines again, and they stand until the next.
    lit: bool,
    owed: bool,
    /// The fx stage's level floor and the bodies it moves.
    pub flat: Option<f32>,
    pub staged: [Option<Drawn>; 2],
}

impl State {
    pub fn clear(&mut self) {
        *self = State {
            flat: self.flat,
            ..State::default()
        };
    }
}

/// The one of `v` nearest done.
fn claim<T>(v: &mut [T], left: impl Fn(&T) -> f32) -> &mut T {
    let i = (0..v.len())
        .min_by(|&i, &j| left(&v[i]).total_cmp(&left(&v[j])))
        .unwrap_or(0);
    &mut v[i]
}

// ── Drawing helpers ──────────────────────────────────────────────────────

/// A line that stands `life` seconds, `width` metres half across and never
/// more than `px` pixels: brightest at `to`.
#[allow(clippy::too_many_arguments)]
fn line(fx: &mut Fx, from: Vec3, to: Vec3, width: f32, px: f32, life: f32, core: [f32; 3], edge: [f32; 3]) {
    fx.tracers.fire(Tracer {
        kind: tracers::Kind::Beam,
        from,
        to,
        width,
        px,
        core,
        edge,
        life,
        ..Tracer::default()
    });
}

/// One frame: a line redrawn each frame where it is by then.
const FRAME_S: f32 = 0.001;

/// Lightning from `from` to `to`: a few straight pieces, off the line by as
/// much as `wild` of its length, standing `life` seconds.
fn bolt(fx: &mut Fx, from: Vec3, to: Vec3, wild: f32, width: f32, life: f32, h: Hue) {
    const PIECES: usize = 5;
    let off = from.distance(to) * wild;
    let mut p = from;
    for k in 1..=PIECES {
        let u = k as f32 / PIECES as f32;
        let bow = 4.0 * u * (1.0 - u);
        let q = from.lerp(to, u) + fx.unit() * off * bow;
        line(fx, p, q, width, BOLT_PX, life, h.core, h.edge);
        p = q;
    }
}
const BOLT_PX: f32 = 2.4;

/// A closed ring of light through `n` points `f` gives by angle, each piece
/// lapping the next (a line is dark at its tail). `turn` is where it starts
/// and which way its pieces run.
#[allow(clippy::too_many_arguments)]
fn hoop(
    fx: &mut Fx,
    n: usize,
    turn: f32,
    way: f32,
    width: f32,
    px: f32,
    h: ([f32; 3], [f32; 3]),
    f: impl Fn(f32) -> Vec3,
) {
    let step = TAU / n as f32 * way;
    for k in 0..n {
        let t = turn + step * k as f32;
        let (p, q) = (f(t), f(t + step * 2.0));
        if (p.y - q.y).abs() < STEP_M {
            line(fx, p, q, width, px, FRAME_S, h.0, h.1);
        }
    }
}

/// The first frames of a burst: stars and a glow, gone in a tenth of a
/// second, smaller to an eye close to it.
fn flare(fx: &mut Fx, at: Vec3, size: f32, core: [f32; 3], edge: [f32; 3]) {
    let size = size * near(fx, at, size * 6.0);
    for k in 0..3 {
        let roll = fx.range(0.0, TAU);
        fx.glow.spawn(Particle {
            left: 0.09,
            life: 0.09,
            pos: at.into(),
            size0: size * 0.55,
            size1: size * 1.1,
            c0: a(core, 0.6, 1.0),
            c1: a(edge, 0.3, 0.0),
            cell: STAR + k,
            roll,
            ..Particle::default()
        });
    }
    fx.glow.spawn(Particle {
        left: 0.16,
        life: 0.16,
        pos: at.into(),
        size0: size * 0.5,
        size1: size,
        c0: a(edge, 0.7, 1.0),
        c1: a(edge, 0.05, 0.0),
        cell: GLOW,
        ..Particle::default()
    });
}

/// `n` of `r` from `at` about `dir`, as `Fx::emit` with a recipe of ours.
#[allow(clippy::too_many_arguments)]
fn throw(fx: &mut Fx, layer: Layer, r: Recipe, n: usize, at: Vec3, dir: Vec3, tint: Color, scale: f32) {
    table::emit_recipe(fx.pool(layer.pool()), &r, n, at, dir, tint, scale);
}

/// Hot sparks in a side's colour, thrown `mps` metres a second.
#[allow(clippy::too_many_arguments)]
fn sparks(fx: &mut Fx, n: usize, at: Vec3, dir: Vec3, spray: f32, mps: (f32, f32), life: (f32, f32), h: Hue) {
    let r = Recipe {
        speed: mps,
        spray,
        drag: 2.0,
        life,
        size: (0.012, 0.018),
        c0: a(h.edge, 2.4, 1.0),
        c1: a(h.edge, 0.4, 0.0),
        bounce: false,
        len_max: 0.5,
        ..table::recipe(Layer::Sparks)
    };
    throw(fx, Layer::Sparks, r, n, at, dir, Color::WHITE, 1.0);
}

/// The ground's dust, low and thin: the smoke's sheet, whose puffs are round
/// where the dust's own are fingers this size.
fn dust() -> Recipe {
    Recipe {
        spray: 0.92,
        up: 0.0,
        gravity: 0.1,
        drag: 3.0,
        size: (0.2, 0.32),
        grow: 2.4,
        c0: [2.0, 2.0, 2.0, 0.4],
        c1: [2.1, 2.1, 2.1, 0.0],
        ..table::recipe(Layer::Cloud)
    }
}

/// `n` puffs of the ground's dust thrown out flat round `at`.
fn dust_ring(fx: &mut Fx, n: usize, at: Vec3, out_m: f32, mps: (f32, f32), size: f32, tint: Color) {
    let r = Recipe {
        speed: mps,
        life: (0.6, 1.1),
        ..dust()
    };
    let turn = fx.range(0.0, TAU);
    for k in 0..n {
        let t = turn + TAU * k as f32 / n as f32 + fx.range(-0.2, 0.2);
        let out = Vec3::new(t.cos(), 0.12, t.sin());
        throw(
            fx,
            Layer::Cloud,
            r,
            1,
            at + out * out_m + Vec3::Y * 0.15,
            out,
            tint,
            size,
        );
    }
}

/// How many of `k` at `lod`, one at least.
fn some(k: usize, lod: f32) -> usize {
    ((k as f32 * lod).ceil() as usize).max(1)
}

// ── The frost bird ───────────────────────────────────────────────────────

const FROST_CORE: [f32; 3] = [6.0, 9.5, 13.0];
const FROST_EDGE: [f32; 3] = [1.0, 3.2, 8.0];
const FROST_FLASH: FlashDef = FlashDef {
    lumens: 3_200_000.0,
    range: 18.0,
    life: 0.3,
    color: [0.55, 0.82, 1.0],
};
/// Its shell, as far as it still hurts much.
const FROST_SHELL_M: f32 = 4.6;
/// Ice: chunks lit by the sun, and glints among them.
const ICE: usize = 44;
const ICE_MPS: (f32, f32) = (4.0, 12.0);
const ICE_S: (f32, f32) = (0.7, 1.4);
const GLINTS: usize = 26;
/// The cold rolled out low along the ground.
const COLD_PUFFS: usize = 14;
/// Snow hanging where it went off.
const FLAKES: usize = 30;
/// The rime: one patch in the middle, this many round it, metres across.
const RIME_M: f32 = 3.6;
const RIME_ROUND: usize = 5;
const RIME_ROUND_M: f32 = 2.2;
/// Ice within this of the floor reaches it.
const FROST_LOW_M: f32 = 2.5;

/// The frost bird going off: a white-blue flash, ice flung and falling, the
/// cold rolling out low and the ground left white. No fire, no soot.
pub fn frost(fx: &mut Fx, ground: &Ground, at: Vec3) {
    fx.shock = Some(at);
    let lod = table::lod_far(at.distance(fx.eye));
    fx.flash(at + Vec3::Y * 0.4, FROST_FLASH);
    flare(fx, at, 2.4, FROST_CORE, FROST_EDGE);
    *shell::claim(&mut fx.shocks) = Shock {
        at,
        left: 0.34,
        life: 0.34,
        r0: 0.4,
        r1: FROST_SHELL_M,
        color: Vec3::new(0.5, 0.8, 1.1),
    };
    fx.energy(at, TONE_PLASMA, 1.7, 1);
    let floor = ground.under(at);
    let low = at.y - floor < FROST_LOW_M;
    let plane = if low { [at.x, floor + 0.03, at.z] } else { [0.0; 3] };
    let up = if low { [0.0, 1.0, 0.0] } else { [0.0; 3] };
    for _ in 0..some(ICE, lod) {
        let d = (fx.unit() + Vec3::Y * 0.55).normalize_or(Vec3::Y);
        let (life, speed) = (fx.range(ICE_S.0, ICE_S.1), fx.range(ICE_MPS.0, ICE_MPS.1));
        let w = fx.range(0.05, 0.13);
        let k = fx.range(0.75, 1.0);
        fx.soft.spawn(Particle {
            left: life,
            life,
            pos: (at + d * 0.3).into(),
            vel: (d * speed).into(),
            gravity: 11.0,
            drag: 0.5,
            size0: w,
            size1: w * 0.6,
            c0: [1.1 * k, 1.55 * k, 2.0 * k, 1.0],
            c1: [1.0 * k, 1.45 * k, 1.9 * k, 0.6],
            cell: SHARD,
            orient: Orient::Stretch,
            stretch: 0.06,
            len_max: 0.6,
            plane_p: plane,
            plane_n: up,
            ..Particle::default()
        });
    }
    for _ in 0..some(GLINTS, lod) {
        let d = (fx.unit() + Vec3::Y * 0.4).normalize_or(Vec3::Y);
        let (life, speed) = (fx.range(0.25, 0.6), fx.range(6.0, 15.0));
        fx.glow.spawn(Particle {
            left: life,
            life,
            pos: at.into(),
            vel: (d * speed).into(),
            gravity: 6.0,
            drag: 1.8,
            size0: 0.035,
            size1: 0.012,
            c0: a(FROST_CORE, 0.9, 1.0),
            c1: a(FROST_EDGE, 0.3, 0.0),
            cell: SHARD,
            orient: Orient::Stretch,
            stretch: 0.03,
            len_max: 0.4,
            ..Particle::default()
        });
    }
    // Snow, falling slowly out of where it was.
    for _ in 0..some(FLAKES, lod) {
        let d = fx.unit();
        let (life, r, speed) = (fx.range(1.0, 2.2), fx.range(0.4, 2.2), fx.range(0.4, 1.6));
        fx.glow.spawn(Particle {
            left: life,
            life,
            pos: (at + d * r * Vec3::new(1.0, 0.6, 1.0)).into(),
            vel: (d * speed).into(),
            gravity: 0.7,
            drag: 1.2,
            size0: 0.028,
            size1: 0.014,
            c0: [1.6, 2.4, 3.4, 1.0],
            c1: [1.0, 1.7, 2.6, 0.0],
            cell: GLOW,
            ..Particle::default()
        });
    }
    // A breath of it where it burst, and the rest along the ground.
    let puff = Recipe {
        speed: (0.4, 1.6),
        gravity: 0.5,
        life: (0.8, 1.3),
        ..cold()
    };
    throw(fx, Layer::Plume, puff, some(3, lod), at, Vec3::Y, Color::WHITE, 1.0);
    if !low {
        return;
    }
    let base = Vec3::new(at.x, floor, at.z);
    let roll = Recipe {
        speed: (3.0, 6.5),
        spray: 0.95,
        up: 0.0,
        gravity: 0.1,
        drag: 2.0,
        life: (1.4, 2.4),
        size: (0.4, 0.6),
        grow: 2.6,
        ..cold()
    };
    let n = some(COLD_PUFFS, lod);
    for k in 0..n {
        let t = TAU * (k as f32 + fx.rand() * 0.6) / n as f32;
        let out = Vec3::new(t.cos(), 0.0, t.sin());
        // High enough that the ground doesn't cut its edge off square.
        let p = base + out * 0.5 + Vec3::Y * 0.65;
        throw(fx, Layer::Plume, roll, 1, p, out, Color::WHITE, 1.0);
        // The same cold with a light of its own: white in a shadow too.
        let (life, speed) = (fx.range(0.7, 1.3), fx.range(2.5, 5.5));
        fx.glow.spawn(Particle {
            left: life,
            life,
            pos: p.into(),
            vel: (out * speed).into(),
            drag: 2.0,
            size0: 0.35,
            size1: 1.0,
            c0: [0.09, 0.2, 0.26, 0.7],
            c1: [0.02, 0.06, 0.08, 0.0],
            cell: PUFF + (k % 3) as u8,
            roll: t,
            ..Particle::default()
        });
    }
    fx.glow.spawn(Particle {
        left: 0.3,
        life: 0.3,
        pos: (base + Vec3::Y * 0.08).into(),
        size0: 0.6,
        size1: FROST_SHELL_M,
        c0: a(FROST_EDGE, 0.5, 0.8),
        c1: a(FROST_EDGE, 0.1, 0.0),
        cell: RING,
        orient: Orient::Flat,
        ..Particle::default()
    });
    ground.mark(fx, marks::Kind::Rime, RIME_M, base);
    let turn = fx.range(0.0, TAU);
    for k in 0..RIME_ROUND {
        let t = turn + TAU * k as f32 / RIME_ROUND as f32;
        let r = fx.range(1.6, 2.5);
        ground.mark(
            fx,
            marks::Kind::Rime,
            RIME_ROUND_M,
            base + Vec3::new(t.cos(), 0.0, t.sin()) * r,
        );
    }
}

/// A puff of cold: the generated sheet's, lit like the ground under it. The
/// baked smoke's rims burn white in the sun at a brightness that is frost.
fn cold() -> Recipe {
    Recipe {
        speed: (0.4, 1.2),
        drag: 2.0,
        life: (0.8, 1.4),
        size: (0.3, 0.5),
        grow: 2.6,
        c0: [1.15, 1.3, 1.5, 0.6],
        c1: [1.2, 1.35, 1.5, 0.0],
        tinted: false,
        ..table::recipe(Layer::Plume)
    }
}

/// Birds drawn with a body at once; any more are their light alone.
const BIRDS: usize = 4;
/// A wing's inner and outer lengths, metres: 2 m tip to tip.
const WING_IN_M: f32 = 0.42;
const WING_OUT_M: f32 = 0.62;
/// Beats a second, how far a wing goes up and down of level (radians), and
/// how far behind the inner wing the outer comes (of a beat).
const BEAT_HZ: f32 = 3.4;
const BEAT: (f32, f32) = (0.85, -0.45);
const BEAT_LAG: f32 = 0.17;
/// It comes out of a hand this size of its whole, and is whole this long
/// after.
const HATCH: f32 = 0.2;
const HATCH_S: f32 = 0.35;
const BIRD_FLASH: FlashDef = FlashDef {
    lumens: 260_000.0,
    range: 11.0,
    life: 0.08,
    color: [0.55, 0.8, 1.0],
};
/// Its trail: a puff of cold every this many metres.
const BIRD_PUFF_M: f32 = 0.7;

/// A bird's body, and the round it draws.
#[derive(Component)]
pub struct Bird {
    id: u16,
    age: f32,
    /// Where its last puff was, and its wings' tips last frame.
    puffed: Vec3,
    tips: Option<[Vec3; 2]>,
    /// Its wings: left and right, the inner and the outer each.
    wings: [[Entity; 2]; 2],
}

/// One of its wings' joints.
#[derive(Component)]
pub struct BirdWing;

/// A mesh of flat triangles, each drawn from both sides.
fn facets(tris: &[[Vec3; 3]]) -> Mesh {
    let (mut pos, mut nrm) = (Vec::new(), Vec::new());
    for t in tris {
        let n = (t[1] - t[0]).cross(t[2] - t[0]).normalize_or(Vec3::Y);
        for (tri, n) in [([t[0], t[1], t[2]], n), ([t[0], t[2], t[1]], -n)] {
            for p in tri {
                pos.push(p.to_array());
                nrm.push(n.to_array());
            }
        }
    }
    let count = pos.len();
    let mut m = Mesh::new(PrimitiveTopology::TriangleList, default());
    m.insert_attribute(Mesh::ATTRIBUTE_POSITION, pos);
    m.insert_attribute(Mesh::ATTRIBUTE_NORMAL, nrm);
    m.insert_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0.0f32; 2]; count]);
    m.insert_indices(Indices::U32((0..count as u32).collect()));
    m
}

/// The body, nose along -Z: a long cut stone with a beak and a tail of three
/// feathers.
fn body_mesh() -> Mesh {
    let v = Vec3::new;
    let (nose, tail) = (v(0.0, 0.02, -0.62), v(0.0, 0.03, 0.42));
    let ring = [
        v(0.0, 0.12, -0.16),
        v(0.13, 0.02, -0.12),
        v(0.0, -0.12, -0.14),
        v(-0.13, 0.02, -0.12),
    ];
    let mut t = Vec::new();
    for k in 0..4 {
        let (p, q) = (ring[k], ring[(k + 1) % 4]);
        t.push([nose, p, q]);
        t.push([tail, q, p]);
    }
    for (x, y, z) in [(0.0, 0.0, 0.95), (-0.24, -0.02, 0.82), (0.24, -0.02, 0.82)] {
        let tip = v(x, y, z);
        let side = v(0.07, 0.0, -x * 0.25);
        let mid = tail.lerp(tip, 0.55);
        t.push([tail, mid + side, tip]);
        t.push([tail, tip, mid - side]);
    }
    facets(&t)
}

/// A wing's piece out along +X from its joint, its front edge along -Z: the
/// inner a broad blade, the outer drawn out into three long feathers.
fn wing_mesh(outer: bool) -> Mesh {
    let v = Vec3::new;
    let t: Vec<[Vec3; 3]> = if outer {
        let l = WING_OUT_M;
        let (front, root) = (v(0.0, 0.0, -0.17), v(0.0, 0.0, 0.2));
        let elbow = v(0.0, 0.03, 0.02);
        let mut t = vec![[front, elbow, v(l, 0.0, 0.16)], [elbow, root, v(l * 0.45, 0.0, 0.42)]];
        t.push([elbow, v(l * 0.3, 0.0, 0.2), v(l * 0.78, 0.0, 0.34)]);
        t.push([front, v(l * 0.5, -0.02, 0.04), elbow]);
        t
    } else {
        let l = WING_IN_M;
        let (a0, a1) = (v(0.0, 0.0, -0.14), v(0.0, 0.0, 0.2));
        let (b0, b1) = (v(l, 0.0, -0.17), v(l, 0.0, 0.2));
        let (ma, mb) = (v(0.0, 0.05, 0.0), v(l, 0.03, 0.02));
        vec![
            [a0, ma, b0],
            [ma, mb, b0],
            [ma, a1, mb],
            [a1, b1, mb],
            [a1, v(l * 0.5, 0.0, 0.36), b1],
        ]
    };
    facets(&t)
}

/// The birds, hidden until one flies.
pub fn setup(commands: &mut Commands, meshes: &mut Assets<Mesh>, mats: &mut Assets<StandardMaterial>) {
    let ice = mats.add(StandardMaterial {
        base_color: Color::srgb(0.62, 0.86, 1.0),
        emissive: LinearRgba::rgb(0.22, 0.75, 1.7),
        metallic: 0.0,
        perceptual_roughness: 0.25,
        ..default()
    });
    let body = meshes.add(body_mesh());
    let wing = [meshes.add(wing_mesh(false)), meshes.add(wing_mesh(true))];
    for _ in 0..BIRDS {
        let wings = [-1.0f32, 1.0].map(|x| {
            let part = |k: usize, at: Vec3| {
                (
                    BirdWing,
                    Mesh3d(wing[k].clone()),
                    MeshMaterial3d(ice.clone()),
                    Transform::from_translation(at),
                    NotShadowCaster,
                )
            };
            let outer = commands.spawn(part(1, Vec3::X * WING_IN_M)).id();
            let inner = commands.spawn(part(0, Vec3::ZERO)).add_child(outer).id();
            // The left one is the right one mirrored (`facets` draws both
            // faces, so its winding doesn't matter).
            let joint = commands
                .spawn((
                    Transform::from_xyz(0.08 * x, 0.05, -0.08).with_scale(Vec3::new(x, 1.0, 1.0)),
                    Visibility::default(),
                ))
                .add_child(inner)
                .id();
            (joint, [inner, outer])
        });
        commands
            .spawn((
                Bird {
                    id: 0,
                    age: 0.0,
                    puffed: Vec3::ZERO,
                    tips: None,
                    wings: [wings[0].1, wings[1].1],
                },
                Mesh3d(body.clone()),
                MeshMaterial3d(ice.clone()),
                Transform::default(),
                Visibility::Hidden,
                NotShadowCaster,
            ))
            .add_children(&[wings[0].0, wings[1].0]);
    }
}

/// Each frost bird in flight: its body on its round, turned along its way,
/// its wings beating; its light, the cold it sheds and the ribbons off its
/// wings' tips.
#[allow(clippy::type_complexity)]
pub fn birds(
    seen: Res<crate::Seen>,
    time: Res<Time>,
    mut fx: ResMut<Fx>,
    mut have: Query<(&mut Bird, &mut Transform, &mut Visibility), Without<BirdWing>>,
    mut wings: Query<&mut Transform, With<BirdWing>>,
) {
    let dt = time.delta_secs().min(0.1);
    let flying = |id: u16| {
        seen.projectiles
            .iter()
            .find(|p| p.kind == super::flying::BIRD && p.id == id)
    };
    // Whose round has ended goes.
    let mut shown = 0;
    for (b, _, mut v) in &mut have {
        if *v != Visibility::Hidden {
            if flying(b.id).is_some() {
                shown += 1;
            } else {
                *v = Visibility::Hidden;
            }
        }
    }
    let birds = seen.projectiles.iter().filter(|p| p.kind == super::flying::BIRD);
    if birds.clone().count() > shown {
        for p in birds.clone() {
            if have.iter().any(|(b, _, v)| *v != Visibility::Hidden && b.id == p.id) {
                continue;
            }
            if let Some((mut b, _, mut v)) = have.iter_mut().find(|(_, _, v)| **v == Visibility::Hidden) {
                *v = Visibility::Visible;
                (b.id, b.age, b.tips) = (p.id, 0.0, None);
                b.puffed = Vec3::new(p.pos.x, p.pos.y, p.pos.z);
            }
        }
    }
    let t = time.elapsed_secs();
    for (mut b, mut tr, v) in &mut have {
        if *v == Visibility::Hidden {
            continue;
        }
        let Some(p) = flying(b.id) else {
            continue;
        };
        b.age += dt;
        let at = Vec3::new(p.pos.x, p.pos.y, p.pos.z);
        let way = Vec3::new(p.vel.x, p.vel.y, p.vel.z).normalize_or(Vec3::NEG_Z);
        let big = HATCH + (1.0 - HATCH) * (b.age / HATCH_S).min(1.0);
        let phase = |lag: f32| (TAU * (t * BEAT_HZ - lag)).sin() * 0.5 + 0.5;
        let lift = |k: f32| BEAT.1 + (BEAT.0 - BEAT.1) * k;
        let (inner, outer) = (lift(phase(0.0)), lift(phase(BEAT_LAG)) * 0.9 - 0.15);
        // A bird rises on the stroke down.
        let bob = -0.06 * (inner - 0.2);
        tr.translation = at + Vec3::Y * bob;
        tr.rotation = Transform::IDENTITY.looking_to(way, Vec3::Y).rotation;
        tr.scale = Vec3::splat(big);
        for w in b.wings {
            for (e, turn) in w.into_iter().zip([inner, outer]) {
                if let Ok(mut j) = wings.get_mut(e) {
                    j.rotation = Quat::from_rotation_z(turn);
                }
            }
        }
        // Its light and what glows round it.
        if fx.siege.lit {
            let glow = |size: f32, c: [f32; 4]| Particle {
                left: FRAME_S,
                life: FRAME_S,
                pos: at.into(),
                size0: size * big,
                size1: size * big,
                c0: c,
                c1: c,
                cell: GLOW,
                ..Particle::default()
            };
            fx.glow.spawn(glow(1.5, a(FROST_EDGE, 0.08, 1.0)));
            fx.glow.spawn(glow(0.3, a(FROST_CORE, 0.3, 1.0)));
        }
        if fx.trail_ticks() > 0 {
            fx.flash(at, BIRD_FLASH);
        }
        for k in 0..fx.trail_ticks() {
            let back = way * (0.4 + 14.0 * k as f32 / super::TRAIL_HZ);
            let life = fx.range(0.5, 1.1);
            let off = fx.unit() * 0.35;
            fx.glow.spawn(Particle {
                left: life,
                life,
                pos: (at - back + off).into(),
                vel: (off * 0.8 + way * 1.5).into(),
                gravity: 1.2,
                drag: 1.5,
                size0: 0.03,
                size1: 0.008,
                c0: a(FROST_EDGE, 0.9, 1.0),
                c1: a(FROST_EDGE, 0.2, 0.0),
                cell: GLOW,
                ..Particle::default()
            });
        }
        let gone = at.distance(b.puffed);
        if gone >= BIRD_PUFF_M {
            let r = Recipe {
                life: (0.5, 0.9),
                size: (0.13, 0.2),
                c0: [0.85, 0.95, 1.05, 0.4],
                c1: [0.95, 1.0, 1.05, 0.0],
                gravity: 0.3,
                ..table::recipe(Layer::Wisp)
            };
            for k in 0..((gone / BIRD_PUFF_M) as usize).min(6) {
                let q = at - way * (0.6 + k as f32 * BIRD_PUFF_M);
                throw(&mut fx, Layer::Wisp, r, 1, q, -way, Color::WHITE, 1.6);
            }
            b.puffed = at;
        }
        // The wings' tips draw two ribbons that hang and sink.
        let tip = |x: f32| {
            let (si, ci) = inner.sin_cos();
            let (so, co) = (inner + outer).sin_cos();
            let p = Vec3::new(
                x * (0.08 + WING_IN_M * ci + WING_OUT_M * co),
                0.05 + WING_IN_M * si + WING_OUT_M * so,
                0.08,
            );
            tr.translation + tr.rotation * (p * big)
        };
        let tips = [tip(-1.0), tip(1.0)];
        if dt > 0.0 {
            if let Some(was) = b.tips {
                for (p, q) in was.into_iter().zip(tips) {
                    line(&mut fx, p, q, 0.02, 2.0, 0.4, [0.7, 1.3, 2.2], [0.2, 0.7, 1.9]);
                }
            }
            b.tips = Some(tips);
        }
    }
}

// ── Cards played ─────────────────────────────────────────────────────────

/// The hook: how long it takes to get there, how near its end a body is
/// done with it (its middle, metres), how slowly it may go toward it before
/// it is not being drawn any more (m/s), after this long.
const HOOK_S: f32 = 0.07;
const HOOK_DONE_M: f32 = sim::consts::GRAPPLE_DONE + 0.5;
const HOOK_MIN_MPS: f32 = 2.0;
const HOOK_SETTLE_S: f32 = 0.35;
const HOOK_MAX_S: f32 = sim::consts::GRAPPLE_MS as f32 / 1000.0;
/// Where a rope leaves a body: this far up it, this far out ahead.
const HAND_UP_M: f32 = 1.2;
const HAND_OUT_M: f32 = 0.35;
/// Ours, from the left hand, in view space.
const OWN_HAND: Vec3 = Vec3::new(-0.3, -0.32, -0.6);
/// The rope: a dark line that shows against the sky, a cold one down its
/// middle that shows against the ground.
const ROPE_HALF_M: f32 = 0.034;
/// Its dark is never narrower than this share of its distance: under that
/// the two lines are one grey one.
const ROPE_MIN: f32 = 0.0042;
const ROPE_DARK: [f32; 4] = [0.03, 0.035, 0.045, 1.0];
const ROPE_CORE: [f32; 3] = [2.4, 3.2, 3.9];
const ROPE_EDGE: [f32; 3] = [0.08, 0.2, 0.36];

/// How long a rewind's clock runs, and its light: a violet nothing else in
/// the game is.
const CLOCK_S: f32 = 0.75;
const CLOCK_CORE: [f32; 3] = [4.2, 2.6, 9.5];
const CLOCK_EDGE: [f32; 3] = [2.2, 0.7, 7.5];
const CLOCK_FLASH: FlashDef = FlashDef {
    lumens: 380_000.0,
    range: 8.0,
    life: 0.3,
    color: [0.68, 0.5, 1.0],
};
/// Its face, metres, and how fast its two hands run back, radians a second.
const CLOCK_R_M: f32 = 1.05;
const CLOCK_UP_M: f32 = 1.1;
const CLOCK_HANDS: (f32, f32) = (26.0, 7.0);
/// A body's light: motes, over a body this tall and wide.
const GHOST: usize = 44;
const GHOST_H_M: f32 = 1.85;
const GHOST_R_M: f32 = 0.34;

/// How long a shock's ring takes to go its way, its light, the dust it
/// lifts.
const SHOCK_S: f32 = 0.42;
const SHOCK_CORE: [f32; 3] = [3.6, 3.9, 4.2];
const SHOCK_EDGE: [f32; 3] = [0.7, 0.95, 1.3];
/// How long a leap's streaks follow, and a cloak's shimmer runs.
const LEAP_S: f32 = 0.45;
const CLOAK_S: f32 = 0.8;
const CLOAK_CORE: [f32; 3] = [3.2, 4.6, 5.4];
const CLOAK_EDGE: [f32; 3] = [0.7, 1.5, 2.2];

/// A card played where we can see it.
pub fn played(fx: &mut Fx, scene: &Scene, e: &EventState) {
    if e.part == super::HEARD {
        return;
    }
    let ground = Ground::Map(scene.map);
    let feet = Vec3::new(e.pos.x, e.pos.y, e.pos.z);
    let end = Vec3::new(e.end.x, e.end.y, e.end.z);
    card(fx, &ground, e.c as u8, e.a, e.part, feet, end, e.a == scene.me);
}

/// Card `c` played by `slot` at `feet`; `part` 2 is a rewind's arrival, `end`
/// a grapple's bite, `own` ours.
#[allow(clippy::too_many_arguments)]
pub fn card(fx: &mut Fx, ground: &Ground, c: u8, slot: u8, part: u8, feet: Vec3, end: Vec3, own: bool) {
    match c {
        // Ours is drawn off our own fighter (`drive`), the frame it bites.
        sim::card::GRAPPLE if !own => {
            *claim(&mut fx.siege.ropes, |r| if r.live { 9.0 - r.age } else { 0.0 }) = Rope {
                slot,
                to: end,
                age: 0.0,
                live: true,
            };
            bite(fx, end, feet + Vec3::Y);
        }
        sim::card::REWIND => rewind(fx, feet, part == 2, own),
        sim::card::SHOCK => shock(fx, ground, feet),
        sim::card::LEAP => {
            leap(fx, ground, feet);
            run(fx, slot, LEAP_S, false, own);
        }
        sim::card::CLOAK => run(fx, slot, CLOAK_S, true, own),
        sim::card::BIRD if !own => {
            let at = feet + Vec3::Y * 1.5;
            flare(fx, at, 0.7, FROST_CORE, FROST_EDGE);
            throw(fx, Layer::Plume, cold(), 2, at, Vec3::Y, Color::WHITE, 0.6);
        }
        _ => {}
    }
}

fn run(fx: &mut Fx, slot: u8, left: f32, cloak: bool, own: bool) {
    // Our own body is not drawn: we are behind its eyes.
    if own {
        return;
    }
    *claim(&mut fx.siege.runs, |r| r.left) = Run {
        slot,
        left,
        cloak,
        was: None,
        acc: 0.0,
    };
}

/// A hook biting at `at`: a spark and grit, thrown back toward `from`.
fn bite(fx: &mut Fx, at: Vec3, from: Vec3) {
    let back = (from - at).normalize_or(Vec3::Y);
    flare(fx, at + back * 0.05, 0.45, FROST_CORE, FROST_EDGE);
    sparks(fx, 14, at, back, 0.45, (2.0, 8.0), (0.15, 0.4), BLUE);
    fx.emit(Layer::Grit, 8, at, back, Matter::Concrete);
    fx.emit(Layer::Dust, 3, at, back, Matter::Concrete);
}

/// The rope this frame, `out` of the way there (0 to 1).
fn rope(fx: &mut Fx, from: Vec3, to: Vec3, out: f32) {
    let to = from.lerp(to, out.clamp(0.05, 1.0));
    let d = to - from;
    let len = d.length();
    if len < 0.05 {
        return;
    }
    let half = ROPE_HALF_M.max(from.lerp(to, 0.5).distance(fx.eye) * ROPE_MIN);
    fx.soft.spawn(Particle {
        left: FRAME_S,
        life: FRAME_S,
        pos: to.into(),
        vel: d.into(),
        size0: half,
        size1: half,
        c0: ROPE_DARK,
        c1: ROPE_DARK,
        cell: STREAK,
        orient: Orient::Stretch,
        stretch: 1.0,
        len_max: len,
        ..Particle::default()
    });
    // A line is dark at its tail: one each way is whole.
    line(fx, from, to, ROPE_HALF_M * 0.3, 1.2, FRAME_S, ROPE_CORE, ROPE_EDGE);
    line(fx, to, from, ROPE_HALF_M * 0.3, 1.2, FRAME_S, ROPE_CORE, ROPE_EDGE);
}

/// Time run back at `feet`: left, a body of light falls in on itself as the
/// clock under it runs back; come back to, light is drawn in from all round
/// into a body. Ours come back to is the clock alone: the rest would be in
/// our eyes.
fn rewind(fx: &mut Fx, feet: Vec3, back: bool, own: bool) {
    *claim(&mut fx.siege.clocks, |c| c.left) = Clock {
        at: feet,
        left: CLOCK_S,
        back,
    };
    fx.flash(feet + Vec3::Y * 1.2, CLOCK_FLASH);
    if own && back {
        return;
    }
    let mid = feet + Vec3::Y * GHOST_H_M * 0.55;
    for k in 0..GHOST {
        let u = (k as f32 + 0.5) / GHOST as f32;
        let t = u * TAU * 6.0;
        let shape = (u * core::f32::consts::PI).sin().max(0.35).sqrt();
        let skin = feet + Vec3::new(t.cos() * GHOST_R_M * shape, u * GHOST_H_M, t.sin() * GHOST_R_M * shape);
        // Left: from the skin in to the middle, turning. Come back to: from
        // well outside in to the skin.
        let (from, to, life) = if back {
            let far = fx.range(1.4, 2.4);
            let out = Vec3::new((t + 1.1).cos(), fx.range(-0.1, 0.25), (t + 1.1).sin());
            (skin + out * far, skin, fx.range(0.28, 0.42))
        } else {
            (skin, mid + (skin - mid) * 0.08, fx.range(0.3, 0.55))
        };
        fx.glow.spawn(Particle {
            left: life,
            life,
            pos: from.into(),
            vel: ((to - from) / life).into(),
            size0: if back { 0.012 } else { 0.075 },
            size1: if back { 0.03 } else { 0.02 },
            c0: a(CLOCK_EDGE, if back { 0.35 } else { 0.9 }, 1.0),
            c1: a(CLOCK_CORE, 0.7, if back { 1.0 } else { 0.2 }),
            cell: if back { STREAK } else { GLOW },
            orient: if back { Orient::Stretch } else { Orient::Billboard },
            stretch: 0.05,
            len_max: 0.5,
            ..Particle::default()
        });
    }
    if !back {
        flare(fx, mid, 0.7, CLOCK_CORE, CLOCK_EDGE);
    }
}

/// A clock's lines this frame: its face upright behind the body, turned to
/// us, its hands running back; a ring on the ground turning the same way.
fn clock_lines(fx: &mut Fx, c: Clock) {
    let u = 1.0 - c.left / CLOCK_S;
    let fade = (c.left / CLOCK_S * 2.5).min(1.0);
    let h = (CLOCK_CORE.map(|x| x * fade), CLOCK_EDGE.map(|x| x * fade));
    // Left, its face closes to nothing; come back to, it closes on the body.
    let r = CLOCK_R_M
        * if c.back {
            1.45 - 0.55 * u
        } else {
            (1.0 - u * u).max(0.05)
        };
    let mid = c.at + Vec3::Y * CLOCK_UP_M;
    let to = (fx.eye - mid).with_y(0.0).normalize_or(Vec3::Z);
    let right = Vec3::Y.cross(to);
    let mid = mid - to * GHOST_R_M;
    // To the eye it grows the way a clock's hands don't go.
    let on = |t: f32, r: f32| mid + (right * t.cos() + Vec3::Y * t.sin()) * r;
    let (quick, slow) = (u * CLOCK_S * CLOCK_HANDS.0 + 1.6, u * CLOCK_S * CLOCK_HANDS.1 + 0.4);
    hoop(fx, 24, 0.0, 1.0, 0.014, 2.6, h, |t| on(t, r));
    for k in 0..12 {
        let t = TAU * k as f32 / 12.0;
        let long = if k % 3 == 0 { 0.76 } else { 0.87 };
        line(fx, on(t, r * long), on(t, r * 0.96), 0.014, 2.4, FRAME_S, h.0, h.1);
    }
    line(fx, mid, on(quick, r * 0.8), 0.022, 3.4, FRAME_S, h.0, h.1);
    line(fx, mid, on(slow, r * 0.5), 0.03, 4.0, FRAME_S, h.0, h.1);
    let foot = c.at + Vec3::Y * 0.07;
    let ground = (h.0.map(|x| x * 0.6), h.1.map(|x| x * 0.8));
    // From above, a clock's hands go as this angle grows: back is it falling.
    hoop(fx, 16, -quick * 0.25, -1.0, 0.02, 3.0, ground, |t| {
        foot + Vec3::new(t.cos() * r, 0.0, t.sin() * r)
    });
}

/// A shock: a ring of force out along the ground as far as it throws
/// anyone, a shiver in the air over it, the dust it lifts.
fn shock(fx: &mut Fx, ground: &Ground, feet: Vec3) {
    let eye = fx.eye;
    fx.shock = Some(feet + Vec3::Y * 0.3);
    fx.shake
        .add_at(0.5, feet, eye, shake::BLAST_FULL_M, shake::BLAST_ZERO_M * 0.6);
    wave(fx, feet, SHOCK_S, SHOCK_RADIUS, SHOCK_CORE, SHOCK_EDGE, 1.0);
    let mid = feet + Vec3::Y * 0.7;
    for (life, k) in [(0.3, 1.0), (0.42, 0.55)] {
        *shell::claim(&mut fx.shocks) = Shock {
            at: mid,
            left: life,
            life,
            r0: 0.5,
            r1: SHOCK_RADIUS * 0.9,
            color: Vec3::new(0.42, 0.52, 0.66) * k,
        };
    }
    let k = near(fx, mid, 6.0);
    fx.glow.spawn(Particle {
        left: 0.12,
        life: 0.12,
        pos: mid.into(),
        size0: 0.5 * k,
        size1: 1.6 * k,
        c0: a(SHOCK_CORE, 0.6, 0.9),
        c1: a(SHOCK_EDGE, 0.2, 0.0),
        cell: GLOW,
        ..Particle::default()
    });
    let tint = table::dust_tint(ground.matter());
    fx.emit_tint(Layer::Grit, 14, feet + Vec3::Y * 0.1, Vec3::Y, tint, 1.5);
}

#[allow(clippy::too_many_arguments)]
fn wave(fx: &mut Fx, at: Vec3, life: f32, r1: f32, core: [f32; 3], edge: [f32; 3], dust: f32) {
    *claim(&mut fx.siege.waves, |w| w.left) = Wave {
        at,
        left: life,
        life,
        r1,
        was: 0.0,
        core,
        edge,
        dust,
    };
}

impl Wave {
    /// How far out it is: quick at first.
    fn r(&self) -> f32 {
        let u = 1.0 - self.left / self.life.max(1e-3);
        0.4 + (self.r1 - 0.4) * (1.0 - (1.0 - u) * (1.0 - u))
    }
}

/// A wave's dust between two frames: a puff every so far, all round.
const WAVE_PUFF_M: f32 = 1.3;
/// Past this reach a wave is one ring, not one within another.
const WAVE_WIDE_M: f32 = 12.0;

fn wave_dust(fx: &mut Fx, ground: &Ground, w: &Wave, from: f32, to: f32) {
    if w.dust <= 0.0 || (from / WAVE_PUFF_M).floor() == (to / WAVE_PUFF_M).floor() {
        return;
    }
    let lod = table::lod(w.at.distance(fx.eye));
    let n = ((5.0 + to * 0.9) * w.dust * lod) as usize;
    let tint = table::dust_tint(ground.matter());
    let r = Recipe {
        speed: (2.0, 4.5),
        up: 0.4,
        life: (0.6, 1.1),
        ..dust()
    };
    let turn = fx.range(0.0, TAU);
    for k in 0..n {
        let t = turn + TAU * k as f32 / n as f32;
        let out = Vec3::new(t.cos(), 0.0, t.sin());
        let p = w.at + out * to;
        let y = ground.under(p);
        if (y - w.at.y).abs() < STEP_M * 2.0 {
            let p = p.with_y(y + 0.15);
            throw(fx, Layer::Cloud, r, 1, p, out + Vec3::Y * 0.1, tint, 2.0 + 0.5 * w.dust);
        }
    }
}

fn wave_lines(fx: &mut Fx, ground: &Ground, w: &Wave) {
    let u = 1.0 - w.left / w.life.max(1e-3);
    let fade = (1.0 - u).powf(0.8);
    let r = w.r();
    let c = (w.core.map(|x| x * fade), w.edge.map(|x| x * fade));
    let n = 28;
    let mut ys = [0.0f32; 28];
    for (k, y) in ys.iter_mut().enumerate() {
        let t = TAU * k as f32 / n as f32;
        *y = ground.under(w.at + Vec3::new(t.cos(), 0.0, t.sin()) * r);
    }
    let on = |r: f32, lift: f32| {
        move |t: f32| {
            let k = (t / TAU * n as f32).round() as usize % n;
            Vec3::new(w.at.x + t.cos() * r, ys[k] + lift, w.at.z + t.sin() * r)
        }
    };
    hoop(fx, n, 0.0, 1.0, 0.07, 5.0, c, on(r, 0.14));
    // A wide one is ring enough: the lines are shared with the rounds.
    if w.r1 < WAVE_WIDE_M {
        let dim = (c.0.map(|x| x * 0.35), c.1.map(|x| x * 0.5));
        hoop(fx, n, 0.0, 1.0, 0.05, 3.0, dim, on(r * 0.86, 0.4));
    }
}

/// The kick a leap leaves: dust off the ground it left, or a ring of air
/// where there was none under it.
fn leap(fx: &mut Fx, ground: &Ground, feet: Vec3) {
    let floor = ground.under(feet);
    if feet.y - floor < 0.6 {
        let tint = table::dust_tint(ground.matter());
        let at = feet.with_y(floor);
        dust_ring(fx, 11, at, 0.3, (2.5, 5.0), 0.9, tint);
        fx.emit_tint(Layer::Grit, 14, at + Vec3::Y * 0.05, Vec3::Y, tint, 1.4);
    }
    for (size, life) in [(1.5, 0.22), (1.0, 0.3)] {
        fx.glow.spawn(Particle {
            left: life,
            life,
            pos: (feet + Vec3::Y * 0.12).into(),
            size0: 0.3,
            size1: size,
            c0: a(SHOCK_CORE, 0.5, 0.8),
            c1: a(SHOCK_EDGE, 0.2, 0.0),
            cell: RING,
            orient: Orient::Flat,
            ..Particle::default()
        });
    }
}

// ── Generators and cores ─────────────────────────────────────────────────

/// How high a generator's and a core's works stand, and how wide: where
/// their arcs start.
const GEN_WORKS: (f32, f32) = (2.2, 0.55);
const CORE_WORKS: (f32, f32) = (3.4, 1.0);
/// Bursts of sparks and arcs a second, at the start of an overload and at
/// its end.
const LOAD_SPARKS_HZ: (f32, f32) = (3.0, 24.0);
const LOAD_ARCS_HZ: (f32, f32) = (2.5, 20.0);
/// Held up by a defender, it stutters: this much of either.
const LOAD_HELD: f32 = 0.4;
/// Past this load it smokes.
const LOAD_SMOKES: f32 = 0.6;
/// Further than this nothing of an overload is drawn, metres.
const LOAD_FAR_M: f32 = 110.0;

/// A ring being overloaded this frame: arcs crawling down its works to the
/// ground and sparks off them, few at first and thick near the end.
#[allow(clippy::too_many_arguments)]
pub fn overload(
    fx: &mut Fx,
    ground: &Ground,
    n: usize,
    foot: Vec3,
    side: u8,
    core: bool,
    load: f32,
    held: bool,
    dt: f32,
) {
    let far = foot.distance(fx.eye);
    if far > LOAD_FAR_M {
        return;
    }
    let k = if held { LOAD_HELD } else { 1.0 } * if far > LOAD_FAR_M * 0.5 { 0.5 } else { 1.0 };
    let at = |(lo, hi): (f32, f32)| (lo + (hi - lo) * load * load.sqrt()) * k * dt;
    let (tall, wide) = if core { CORE_WORKS } else { GEN_WORKS };
    let h = hue(side);
    let (mut s, mut c) = fx.siege.owes[n];
    s += at(LOAD_SPARKS_HZ);
    c += at(LOAD_ARCS_HZ);
    while s >= 1.0 {
        s -= 1.0;
        let t = fx.range(0.0, TAU);
        let out = Vec3::new(t.cos(), 0.0, t.sin());
        let p = foot + out * wide + Vec3::Y * fx.range(0.5, tall);
        sparks(
            fx,
            4 + (4.0 * load) as usize,
            p,
            out + Vec3::Y * 0.5,
            0.4,
            (1.5, 6.0),
            (0.3, 0.8),
            h,
        );
        fx.glow.spawn(blip(p, 0.12 + 0.12 * load, 0.06, h));
        if load > LOAD_SMOKES && fx.rand() < 0.4 {
            fx.emit_tint(Layer::Wisp, 1, p, Vec3::Y, Color::WHITE, 3.5);
        }
    }
    while c >= 1.0 {
        c -= 1.0;
        let t = fx.range(0.0, TAU);
        let out = Vec3::new(t.cos(), 0.0, t.sin());
        let from = foot + out * wide + Vec3::Y * fx.range(tall * 0.5, tall);
        // To the ground out in the ring, further as it climbs, or over to
        // another side of the works.
        if fx.rand() < 0.65 {
            let r = fx.range(1.2, 1.6 + (NODE_REACH - 1.8) * load);
            let to = foot + Vec3::new((t + 0.5).cos(), 0.0, (t + 0.5).sin()) * r;
            let to = to.with_y(ground.under(to) + 0.03);
            bolt(fx, from, to, 0.13, 0.018, 0.16, h);
            fx.glow.spawn(blip(to + Vec3::Y * 0.05, 0.2, 0.1, h));
            sparks(fx, 3, to, Vec3::Y, 0.5, (1.0, 3.5), (0.15, 0.35), h);
        } else {
            let t = t + fx.range(0.8, 1.8);
            let to = foot + Vec3::new(t.cos() * wide, fx.range(0.4, tall), t.sin() * wide);
            bolt(fx, from, to, 0.25, 0.016, 0.13, h);
        }
        fx.glow.spawn(blip(from, 0.22, 0.08, h));
    }
    fx.siege.owes[n] = (s, c);
}

/// A point of light in a side's colour.
fn blip(at: Vec3, size: f32, life: f32, h: Hue) -> Particle {
    Particle {
        left: life,
        life,
        pos: at.into(),
        size0: size,
        size1: size * 0.6,
        c0: a(h.core, 0.5, 1.0),
        c1: a(h.edge, 0.2, 0.0),
        cell: GLOW,
        ..Particle::default()
    }
}

/// Where a generator breaks: this far over its foot.
const GEN_UP_M: f32 = 2.0;
const GEN_FLASH: FlashDef = FlashDef {
    lumens: 5_500_000.0,
    range: 24.0,
    life: 0.4,
    color: [1.0; 3],
};
const GEN_SMOKE_S: f32 = 9.0;
const CORE_SMOKE_S: f32 = 11.0;
/// Puffs a second of a column of smoke.
const SMOKE_HZ: f32 = 7.0;
const SMOKE: Color = Color::srgb(0.24, 0.23, 0.23);

/// A generator breaking: a hard flash in its side's colour, lightning out
/// of it to the ground, its parts and its sparks flung, fire that turns to
/// a column of smoke.
pub fn broken(fx: &mut Fx, ground: &Ground, foot: Vec3, side: u8) {
    let h = hue(side);
    let at = foot + Vec3::Y * GEN_UP_M;
    let eye = fx.eye;
    let lod = table::lod_far(at.distance(eye));
    fx.shake
        .add_at(1.0, at, eye, shake::BLAST_FULL_M * 1.5, shake::BLAST_ZERO_M * 1.4);
    fx.flash(
        at + Vec3::Y * 0.5,
        FlashDef {
            color: h.light,
            ..GEN_FLASH
        },
    );
    burst(fx, ground, at, side, 1.0);
    *shell::claim(&mut fx.shocks) = Shock {
        at,
        left: 0.32,
        life: 0.32,
        r0: 0.5,
        r1: 5.5,
        color: Vec3::from(h.light) * 1.3,
    };
    for k in 0..some(9, lod) {
        let t = TAU * k as f32 / 9.0 + fx.range(-0.3, 0.3);
        let r = fx.range(2.0, NODE_REACH + 0.8);
        let to = foot + Vec3::new(t.cos(), 0.0, t.sin()) * r;
        let to = to.with_y(ground.under(to) + 0.03);
        let life = fx.range(0.12, 0.28);
        bolt(fx, at, to, 0.14, 0.028, life, h);
        fx.glow.spawn(blip(to, 0.35, life, h));
    }
    wave(fx, foot, 0.35, NODE_REACH + 1.0, h.core, h.edge, 0.7);
    ground.mark(fx, marks::Kind::Scorch, 3.2, foot);
    *claim(&mut fx.siege.columns, |c| c.left) = Column {
        // Out through the roof, if it is under one.
        at: ground.roof(foot).unwrap_or(at),
        left: GEN_SMOKE_S,
        big: 1.0,
        acc: 0.0,
    };
    // It spits twice more as it dies.
    for (in_s, up) in [(0.35, 0.4), (0.8, -0.6)] {
        later(fx, at + Vec3::Y * up, in_s, side, 0.32);
    }
}

fn later(fx: &mut Fx, at: Vec3, in_s: f32, side: u8, big: f32) {
    *claim(&mut fx.siege.laters, |l| if l.live { 1.0 + l.in_s } else { 0.0 }) = Later {
        at,
        in_s,
        side,
        big,
        live: true,
    };
}

/// A machine's burst, `big` times a generator's: the flash, baked fire on
/// its side's ramp, sparks, embers and parts.
fn burst(fx: &mut Fx, ground: &Ground, at: Vec3, side: u8, big: f32) {
    let h = hue(side);
    let lod = table::lod_far(at.distance(fx.eye));
    let n = |k: usize| some(k, lod * big.min(1.6));
    flare(fx, at, 3.0 * big, h.core, h.edge);
    let fire = Recipe {
        tone: h.tone,
        glow: 4.5,
        life: (0.8, 1.05),
        ..table::recipe(Layer::Boom)
    };
    // Up out of the top of it, and smaller to an eye right beside it.
    let up = at + Vec3::Y * 0.8 * big;
    let fits = near(fx, up, 7.0 * big).max(0.55);
    throw(fx, Layer::Boom, fire, 1, up, Vec3::Y, Color::WHITE, 1.35 * big * fits);
    let flung = Recipe {
        tone: h.tone,
        life: (0.55, 0.85),
        ..table::recipe(Layer::Fireballs)
    };
    throw(fx, Layer::Fireballs, flung, n(4), at, Vec3::Y, Color::WHITE, 0.95 * big);
    let k = big.sqrt();
    sparks(fx, n(44), at, Vec3::Y, 0.22, (5.0 * k, 15.0 * k), (0.35, 0.95), h);
    let embers = Recipe {
        c0: a(h.core, 0.8, 1.0),
        c1: a(h.edge, 0.25, 0.0),
        tinted: false,
        ..table::recipe(Layer::Embers)
    };
    throw(
        fx,
        Layer::Embers,
        embers,
        n(20),
        at,
        Vec3::Y,
        Color::WHITE,
        big.max(0.7),
    );
    let floor = ground.under(at);
    fx.chips.parts(
        at,
        n(18),
        STEEL,
        floor,
        (0.07, 0.2 * k.min(1.3)),
        (4.0 * k, 10.0 * k),
        1.7,
    );
    fx.chips.parts(
        at,
        n(9),
        h.paint,
        floor,
        (0.08, 0.22 * k.min(1.3)),
        (4.0 * k, 9.0 * k),
        1.9,
    );
    for _ in 0..n(4) {
        let d = (Vec3::Y * 0.9 + fx.unit()).normalize_or(Vec3::Y);
        let speed = fx.range(6.0, 12.0) * k;
        blast::launch(fx, at, d * speed, floor);
    }
}

/// The dome over a core (`nodes.rs`): its middle over the core's foot, its
/// radius and how much taller it is than wide.
const DOME_UP_M: f32 = 1.6;
const DOME_R_M: f32 = 2.4;
const DOME_TALL: f32 = 1.4;

/// A core's shield falling: its shell bursting outward in pieces, the ring
/// of it going out over the ground.
pub fn shield_falls(fx: &mut Fx, foot: Vec3, side: u8) {
    let h = hue(side);
    let mid = foot + Vec3::Y * DOME_UP_M;
    let eye = fx.eye;
    let lod = table::lod_far(mid.distance(eye));
    fx.shake
        .add_at(0.6, mid, eye, shake::BLAST_FULL_M, shake::BLAST_ZERO_M * 1.3);
    fx.flash(
        mid + Vec3::Y * 1.5,
        FlashDef {
            lumens: 3_500_000.0,
            range: 24.0,
            life: 0.4,
            color: h.light,
        },
    );
    for (r1, life, k) in [(7.0, 0.4, 1.5), (10.0, 0.6, 0.7)] {
        *shell::claim(&mut fx.shocks) = Shock {
            at: mid,
            left: life,
            life,
            r0: DOME_R_M,
            r1,
            color: Vec3::from(h.light) * k,
        };
    }
    let n = some(70, lod);
    for k in 0..n {
        // Even over the dome's upper half (a sunflower's turn).
        let y = 1.0 - (k as f32 + 0.5) / n as f32 * 1.15;
        let t = k as f32 * 2.399_963;
        let r = (1.0 - y * y).max(0.0).sqrt();
        let d = Vec3::new(t.cos() * r, y, t.sin() * r);
        let p = mid + d * DOME_R_M * Vec3::new(1.0, DOME_TALL, 1.0);
        let (life, speed) = (fx.range(0.5, 1.15), fx.range(3.0, 9.0));
        let w = fx.range(0.09, 0.2);
        let v = d * speed + fx.unit() * 1.2;
        fx.glow.spawn(Particle {
            left: life,
            life,
            pos: p.into(),
            vel: v.into(),
            gravity: 5.0,
            drag: 1.0,
            size0: w,
            size1: w * 0.4,
            c0: a(h.core, 0.55, 1.0),
            c1: a(h.edge, 0.12, 0.0),
            cell: SHARD,
            orient: Orient::Stretch,
            stretch: 0.09,
            len_max: 0.9,
            ..Particle::default()
        });
        if k % 7 == 0 {
            // Cracks of light across it as it goes.
            let q = mid + (d + fx.unit() * 0.7).normalize_or(d) * DOME_R_M * Vec3::new(1.0, DOME_TALL, 1.0);
            bolt(fx, p, q, 0.12, 0.024, 0.16, h);
        }
    }
    wave(fx, foot, 0.5, 9.0, h.core, h.edge, 0.4);
}

/// A core breaking stands up a column of light this tall (metres), this
/// long (seconds): what the other end of the map sees.
const CORE_BEAM_M: f32 = 90.0;
const CORE_BEAM_S: f32 = 1.5;
/// Its ring over the ground, and its light.
const CORE_WAVE_M: f32 = 22.0;
const CORE_WAVE_S: f32 = 0.95;
const CORE_FLASH: FlashDef = FlashDef {
    lumens: 16_000_000.0,
    range: 55.0,
    life: 0.9,
    color: [1.0; 3],
};
/// The blasts after the first: when, how far out, how big.
const CORE_LATERS: [(f32, f32, f32); 6] = [
    (0.16, 1.8, 1.1),
    (0.34, 3.0, 1.3),
    (0.55, 1.2, 1.8),
    (0.85, 3.4, 1.0),
    (1.2, 1.6, 1.2),
    (1.6, 2.2, 0.7),
];

/// A core breaking: the end of the match, and the biggest thing in the
/// game. Its light goes up over the map, its ring out over the ground, and
/// it goes on breaking for a second and a half.
pub fn core_breaks(fx: &mut Fx, ground: &Ground, foot: Vec3, side: u8) {
    let h = hue(side);
    let at = foot + Vec3::Y * 2.4;
    let eye = fx.eye;
    fx.shock = Some(foot);
    fx.shake
        .add_at(1.0, at, eye, shake::BLAST_FULL_M * 5.0, shake::BLAST_ZERO_M * 4.0);
    fx.flash(
        at + Vec3::Y * 2.0,
        FlashDef {
            color: h.light,
            ..CORE_FLASH
        },
    );
    *claim(&mut fx.siege.pillars, |p| p.left) = Pillar {
        foot,
        left: CORE_BEAM_S,
        side,
    };
    burst(fx, ground, at, side, 3.0);
    for (r1, life, k) in [(12.0, 0.45, 1.6), (20.0, 0.8, 0.9)] {
        *shell::claim(&mut fx.shocks) = Shock {
            at,
            left: life,
            life,
            r0: 1.0,
            r1,
            color: Vec3::from(h.light) * k,
        };
    }
    for k in 0..11 {
        let t = TAU * k as f32 / 11.0 + fx.range(-0.2, 0.2);
        let r = fx.range(3.5, 9.0);
        let to = foot + Vec3::new(t.cos(), 0.0, t.sin()) * r;
        let to = to.with_y(ground.under(to) + 0.03);
        let life = fx.range(0.2, 0.45);
        bolt(fx, at, to, 0.12, 0.05, life, h);
        fx.glow.spawn(blip(to, 0.6, life, h));
    }
    wave(fx, foot, CORE_WAVE_S, CORE_WAVE_M, h.core, h.edge, 1.0);
    ground.mark(fx, marks::Kind::Scorch, 6.0, foot);
    for (in_s, out, big) in CORE_LATERS {
        let t = fx.range(0.0, TAU);
        let up = fx.range(0.6, 3.4);
        later(fx, foot + Vec3::new(t.cos() * out, up, t.sin() * out), in_s, side, big);
    }
    // Under a roof it comes out through it too: the whole map is to see it.
    let roof = ground.roof(foot);
    if let Some(top) = roof {
        later(fx, top + Vec3::Y * 1.5, 0.1, side, 1.8);
        later(fx, top + Vec3::Y * 0.5, 0.7, side, 1.2);
    }
    *claim(&mut fx.siege.columns, |c| c.left) = Column {
        at: roof.unwrap_or(at),
        left: CORE_SMOKE_S,
        big: 2.0,
        acc: 0.0,
    };
}

/// A core's light this frame: wide, and a hard line in it, brightest at its
/// foot and gone in the sky; drawn anew each frame, so no storm of rounds
/// takes its place among the lines.
fn pillar(fx: &mut Fx, p: Pillar) {
    let h = hue(p.side);
    let k = (p.left / CORE_BEAM_S).clamp(0.0, 1.0);
    let bright = k * k.sqrt();
    let fits = near(fx, p.foot, 16.0);
    let (top, base) = (p.foot + Vec3::Y * CORE_BEAM_M, p.foot + Vec3::Y * 0.5);
    let soft = h.edge.map(|x| x * 0.13 * bright);
    line(fx, top, base, 1.3 * (0.4 + 0.6 * k), 60.0 * fits, FRAME_S, soft, soft);
    let (core, edge) = (h.core.map(|x| x * bright), h.edge.map(|x| x * bright));
    line(fx, top, base, 0.4 * k, 22.0 * fits, FRAME_S, core, edge);
}

/// How long after a thing breaks its column still pours sparks, seconds.
const POUR_S: f32 = 1.6;

fn column(fx: &mut Fx, i: usize, dt: f32) {
    let mut c = fx.siege.columns[i];
    if c.left <= 0.0 {
        return;
    }
    let whole = if c.big > 1.0 { CORE_SMOKE_S } else { GEN_SMOKE_S };
    c.left -= dt;
    c.acc += dt * SMOKE_HZ;
    let fade = (c.left / whole).clamp(0.0, 1.0);
    while c.acc >= 1.0 {
        c.acc -= 1.0;
        let off = Vec3::new(fx.range(-0.4, 0.4), fx.range(-0.6, 0.2), fx.range(-0.4, 0.4)) * c.big;
        let r = Recipe {
            speed: (0.5, 1.3),
            spray: 0.8,
            up: 0.8,
            gravity: -0.6,
            drag: 0.5,
            life: (2.6, 4.2),
            ..table::recipe(Layer::Cloud)
        };
        throw(
            fx,
            Layer::Cloud,
            r,
            1,
            c.at + off,
            Vec3::Y,
            SMOKE,
            (1.2 + 0.8 * fade) * c.big.powf(0.8),
        );
        if whole - c.left < POUR_S {
            fx.emit_tint(Layer::Embers, 2, c.at, Vec3::Y, Color::srgb(1.0, 0.5, 0.2), c.big);
        }
    }
    fx.siege.columns[i] = c;
}

// ── Minions ──────────────────────────────────────────────────────────────

/// A minion killed at `feet`: a pop, and it is in pieces.
pub fn minion_dies(fx: &mut Fx, ground: &Ground, feet: Vec3, side: u8) {
    let h = hue(side);
    let at = feet + Vec3::Y * 0.7;
    let lod = table::lod(at.distance(fx.eye));
    if lod <= 0.0 {
        return;
    }
    flare(fx, at, 0.75, h.core, h.edge);
    fx.flash(
        at,
        FlashDef {
            lumens: 160_000.0,
            range: 6.0,
            life: 0.12,
            color: h.light,
        },
    );
    sparks(fx, some(16, lod), at, Vec3::Y, 0.25, (2.5, 8.0), (0.2, 0.5), h);
    let floor = ground.under(at);
    fx.chips
        .parts(at, some(7, lod), STEEL, floor, (0.05, 0.13), (2.5, 6.0), 1.1);
    fx.chips
        .parts(at, some(6, lod), h.paint, floor, (0.06, 0.15), (2.5, 6.0), 1.3);
    for _ in 0..2 {
        let d = fx.unit();
        let to = at + d * 0.9;
        bolt(fx, at, to, 0.25, 0.014, 0.1, h);
    }
    let smoke = Recipe {
        life: (0.6, 1.1),
        c0: [0.55, 0.55, 0.55, 0.7],
        ..table::recipe(Layer::Cloud)
    };
    throw(fx, Layer::Cloud, smoke, 2, at, Vec3::Y, SMOKE, 0.7);
}

/// A minion come out of its base at `feet`: a glint, a ring at its feet.
pub fn minion_out(fx: &mut Fx, feet: Vec3, side: u8) {
    let h = hue(side);
    if table::lod(feet.distance(fx.eye)) <= 0.0 {
        return;
    }
    flare(fx, feet + Vec3::Y * 1.1, 0.5, h.core, h.edge);
    fx.glow.spawn(Particle {
        left: 0.45,
        life: 0.45,
        pos: (feet + Vec3::Y * 0.06).into(),
        size0: 1.1,
        size1: 0.35,
        c0: a(h.edge, 0.5, 0.9),
        c1: a(h.edge, 0.1, 0.0),
        cell: RING,
        orient: Orient::Flat,
        ..Particle::default()
    });
    for _ in 0..10 {
        let t = fx.range(0.0, TAU);
        let life = fx.range(0.35, 0.7);
        let p = feet + Vec3::new(t.cos() * 0.4, fx.range(0.0, 0.4), t.sin() * 0.4);
        let up = fx.range(1.2, 2.6);
        fx.glow.spawn(Particle {
            left: life,
            life,
            pos: p.into(),
            vel: [0.0, up, 0.0],
            size0: 0.05,
            size1: 0.01,
            c0: a(h.core, 0.6, 1.0),
            c1: a(h.edge, 0.2, 0.0),
            cell: GLOW,
            ..Particle::default()
        });
    }
}

/// A minion's event: its slot `b` says whose it was.
pub fn minion(fx: &mut Fx, scene: &Scene, e: &EventState) {
    let feet = Vec3::new(e.pos.x, e.pos.y, e.pos.z);
    let side = (e.b as usize / MINION_SIDE) as u8;
    match e.part {
        0 => minion_dies(fx, &Ground::Map(scene.map), feet, side),
        2 => minion_out(fx, feet, side),
        _ => {}
    }
}

// ── Each frame ───────────────────────────────────────────────────────────

/// What Siege has going this frame: what the rings' cues set off, and all
/// that lasts. After the camera is placed and the rings are read, before the
/// pools are written.
pub fn drive(
    link: NonSend<crate::LinkRes>,
    siege: Res<Siege>,
    seen: Res<crate::Seen>,
    time: Res<Time>,
    film: Option<Res<crate::film::Film>>,
    cams: Query<&Transform, With<crate::look::rig::EyeCam>>,
    mut fx: ResMut<Fx>,
) {
    let core = &link.0.session().core;
    let fx = &mut *fx;
    let dt = time.delta_secs().min(0.1);
    let ground = match fx.siege.flat {
        Some(y) => Ground::Flat(y),
        None => Ground::Map(&core.map),
    };
    rings(fx, &ground, &siege, dt);
    // Our own rope, off our own fighter as we predict it. A film's camera
    // off the eye sees us as anyone (`happened`).
    let (f, _) = core.own();
    let hooked = f.hooked > 0 && f.alive && !film.is_some_and(|f| f.third());
    fx.siege.lit = dt > 0.0 || fx.siege.owed;
    fx.siege.owed = dt > 0.0;
    if hooked {
        let to = Vec3::new(f.hook.x, f.hook.y, f.hook.z);
        if let Ok(cam) = cams.single() {
            let from = cam.transform_point(OWN_HAND);
            if !fx.siege.hooked {
                bite(fx, to, from);
            }
            rope(fx, from, to, 1.0);
        }
    }
    fx.siege.hooked = hooked;
    step(fx, &ground, &seen.others, dt);
}

/// The rings: what their cues set off, and the arcs at those being
/// overloaded.
fn rings(fx: &mut Fx, ground: &Ground, siege: &Siege, dt: f32) {
    if !siege.on {
        fx.siege.shielded = [false; SIEGE_NODES];
        return;
    }
    let foot = |r: &Ring| Vec3::new(r.at.x, r.at.y, r.at.z);
    for c in &siege.cues {
        match *c {
            Cue::Broken(n) => {
                let r = siege.rings[n as usize];
                if r.core {
                    core_breaks(fx, ground, foot(&r), r.side);
                } else {
                    broken(fx, ground, foot(&r), r.side);
                }
            }
            Cue::Open(n) => {
                let r = siege.rings[n as usize];
                shield_falls(fx, foot(&r), r.side);
            }
            // The clock is out: each shield still up falls now.
            Cue::Sudden => {
                for (n, r) in siege.rings.iter().enumerate() {
                    if r.core && fx.siege.shielded[n] && !r.shielded && !r.broken {
                        shield_falls(fx, foot(r), r.side);
                    }
                }
            }
            Cue::Attacked(_) => {}
        }
    }
    for (n, r) in siege.rings.iter().enumerate() {
        fx.siege.shielded[n] = r.shielded;
        if r.attacked() && matches!(r.held, NODE_RISING | NODE_CONTESTED) {
            let held = r.held == NODE_CONTESTED;
            overload(fx, ground, n, foot(r), r.side, r.core, r.load, held, dt);
        }
    }
}

/// All that lasts, on by `dt`, and its lines this frame.
fn step(fx: &mut Fx, ground: &Ground, others: &[Drawn], dt: f32) {
    let lit = fx.siege.lit;
    let body = |fx: &Fx, slot: u8| {
        fx.siege
            .staged
            .into_iter()
            .flatten()
            .find(|d| d.slot == slot)
            .or_else(|| others.iter().find(|d| d.slot == slot && d.alive).copied())
    };
    for i in 0..fx.siege.ropes.len() {
        let mut r = fx.siege.ropes[i];
        if !r.live {
            continue;
        }
        r.age += dt;
        let d = body(fx, r.slot);
        // Until they are there, or stopped, or are out of our sight.
        r.live = r.age < HOOK_MAX_S && d.is_some();
        if let Some(d) = d {
            let feet = Vec3::new(d.pos.x, d.pos.y, d.pos.z);
            let vel = Vec3::new(d.vel.x, d.vel.y, d.vel.z);
            let mid = feet + Vec3::Y * sim::consts::GRAPPLE_MID;
            let way = (r.to - mid).normalize_or(Vec3::Y);
            if mid.distance(r.to) < HOOK_DONE_M || (r.age > HOOK_SETTLE_S && vel.dot(way) < HOOK_MIN_MPS) {
                r.live = false;
            }
            if r.live && lit {
                let hand = feet + Vec3::Y * HAND_UP_M + way * HAND_OUT_M;
                rope(fx, hand, r.to, r.age / HOOK_S);
            }
        }
        fx.siege.ropes[i] = r;
    }
    for i in 0..fx.siege.waves.len() {
        let mut w = fx.siege.waves[i];
        if w.left <= 0.0 {
            continue;
        }
        w.left -= dt;
        if w.left > 0.0 {
            let r = w.r();
            wave_dust(fx, ground, &w, w.was, r);
            w.was = r;
            if lit {
                wave_lines(fx, ground, &w);
            }
        }
        fx.siege.waves[i] = w;
    }
    for i in 0..fx.siege.clocks.len() {
        let mut c = fx.siege.clocks[i];
        if c.left <= 0.0 {
            continue;
        }
        c.left -= dt;
        if c.left > 0.0 && lit {
            clock_lines(fx, c);
        }
        fx.siege.clocks[i] = c;
    }
    for i in 0..fx.siege.runs.len() {
        let mut r = fx.siege.runs[i];
        if r.left <= 0.0 {
            continue;
        }
        r.left -= dt;
        if let Some(d) = body(fx, r.slot) {
            let feet = Vec3::new(d.pos.x, d.pos.y, d.pos.z);
            if r.cloak {
                shimmer(fx, feet, 1.0 - r.left / CLOAK_S, &mut r.acc, dt);
            } else if dt > 0.0 {
                streaks(fx, r.was, feet);
            }
            r.was = Some(feet);
        }
        fx.siege.runs[i] = r;
    }
    for i in 0..fx.siege.laters.len() {
        let l = &mut fx.siege.laters[i];
        if !l.live {
            continue;
        }
        l.in_s -= dt;
        if l.in_s <= 0.0 {
            l.live = false;
            let l = *l;
            burst(fx, ground, l.at, l.side, l.big);
            fx.flash(
                l.at,
                FlashDef {
                    lumens: GEN_FLASH.lumens * l.big,
                    color: hue(l.side).light,
                    ..GEN_FLASH
                },
            );
        }
    }
    for i in 0..fx.siege.pillars.len() {
        fx.siege.pillars[i].left -= dt;
        let p = fx.siege.pillars[i];
        if p.left > 0.0 && lit {
            pillar(fx, p);
        }
    }
    for i in 0..fx.siege.columns.len() {
        column(fx, i, dt);
    }
}

/// A leap's streaks: three lines of air off the body, from where it was.
fn streaks(fx: &mut Fx, was: Option<Vec3>, feet: Vec3) {
    let Some(was) = was.filter(|w| w.distance(feet) < 3.0) else {
        return;
    };
    let across = (feet - was).with_y(0.0).normalize_or(Vec3::X).cross(Vec3::Y);
    for (x, y) in [(-0.22, 0.35), (0.22, 0.35), (0.0, 1.1)] {
        let off = across * x + Vec3::Y * y;
        line(
            fx,
            was + off,
            feet + off,
            0.03,
            4.0,
            0.42,
            [2.2, 2.6, 3.0],
            [0.6, 0.85, 1.2],
        );
    }
}

/// A cloak going on: a hoop of light up the body from its feet, and what it
/// leaves glinting behind it.
fn shimmer(fx: &mut Fx, feet: Vec3, u: f32, acc: &mut f32, dt: f32) {
    let r_at = |y: f32| 0.3 + 0.14 * (y / GHOST_H_M * core::f32::consts::PI).sin();
    if fx.siege.lit {
        for (lag, k) in [(0.0, 1.0), (0.05, 0.45), (0.1, 0.3), (0.22, 0.6), (0.27, 0.25)] {
            let v = (u - lag) * 1.35;
            if (0.0..1.0).contains(&v) {
                let y = v * GHOST_H_M;
                let r = r_at(y);
                let c = (CLOAK_CORE.map(|x| x * k), CLOAK_EDGE.map(|x| x * k));
                hoop(fx, 18, u * 9.0, 1.0, 0.01, 1.8, c, |t| {
                    feet + Vec3::new(t.cos() * r, y, t.sin() * r)
                });
            }
        }
    }
    *acc += dt * 110.0;
    while *acc >= 1.0 {
        *acc -= 1.0;
        let y = (u * 1.35).min(1.0) * GHOST_H_M * fx.range(0.75, 1.0);
        let t = fx.range(0.0, TAU);
        let r = r_at(y);
        let life = fx.range(0.15, 0.4);
        fx.glow.spawn(Particle {
            left: life,
            life,
            pos: (feet + Vec3::new(t.cos() * r, y, t.sin() * r)).into(),
            vel: [0.0, 0.5, 0.0],
            size0: 0.04,
            size1: 0.01,
            c0: a(CLOAK_CORE, 0.9, 1.0),
            c1: a(CLOAK_EDGE, 0.2, 0.0),
            cell: GLOW,
            ..Particle::default()
        });
    }
}
