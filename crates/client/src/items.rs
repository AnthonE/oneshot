//! What lies about the map for the taking: each pad's gun lying on the
//! ground where it spawns (or its power-up: an orb in its rings hovering
//! over it, `look/powerup.rs`), gone while the pad waits
//! (the snapshot's `empty_s`); the guns and grenades on the floor that the
//! snapshot names, each as its model came (no glow laid over it); and the
//! line that says what USE would take here. All read from the session; what
//! USE takes is the sim's (`World::pickup`).

use bevy::prelude::*;
use client_net::core::NetCore;
use sim::arms::{arm, NONE};
use sim::consts::{DROP_REACH, FLAG_REACH, FLAG_RISE, MAX_DROPS, PAD_REACH};
use sim::fighter::Fighter;
use sim::geom::V3;
use sim::vehicle::DRIVER;
use sim::world::Phase;

use crate::look::guns::{self, Models};

/// How far a power-up's orb swells and shrinks, how fast.
const ORB_PULSE: f32 = 0.08;
const ORB_HZ: f32 = 1.3;

/// Frags on a pad: how far apart they lie.
const PAD_FRAG_APART_M: f32 = 0.14;
/// A gun on the floor lies on its side this high (its half thickness).
const LIE_Y: f32 = 0.05;
/// A gun lying for the taking is drawn this much bigger than in a hand, to
/// be seen on the floor from head height (reach is the sim's: unchanged);
/// and lies as much higher.
const LYING_SCALE: f32 = 1.4;
const GUN_LIE_Y: f32 = LIE_Y * LYING_SCALE;
/// A floor only drawn (`Def::dress`: a bath house's paving) up to this far
/// over the one stood on is what lies there lies on: a gun sank in it.
const PAVED_M: f32 = 0.12;
/// A drop thrown by a blast: how fast the drawn one follows where the
/// snapshot says it is (1/s), how fast it tumbles for its speed (radians a
/// metre), and how fast it settles flat on landing (1/s). Further than
/// [`DROP_SNAP_M`] in one frame is another drop in the same slot: put down
/// there, not flown to.
const DROP_FOLLOW: f32 = 30.0;
const TUMBLE_PER_M: f32 = 2.2;
const SETTLE: f32 = 12.0;
const DROP_SNAP_M: f32 = 3.0;

/// A drop drawn in its slot: its entity and gun, where the snapshot puts
/// it and where it is drawn, and its tumble.
#[derive(Clone, Copy)]
struct Lying {
    e: Entity,
    arm: u8,
    to: Vec3,
    at: Vec3,
    /// Its turn on the floor (each slot its own) and the tumble on top.
    turn: Quat,
    spin: Quat,
}

/// Pad `i`'s gun.
#[derive(Component)]
pub struct PadGun(pub usize);

/// The link (`front::LinkGen`) and welcome the pads' guns were made for,
/// and the drop drawn in each drop slot: its entity, gun and where it lies.
#[derive(Resource, Default)]
pub struct Items {
    built: Option<(u32, u32)>,
    drops: [Option<Lying>; MAX_DROPS],
    /// Drops picked up, hidden, by arm: a gun of that arm put down again
    /// shows one rather than load its scene anew (the oldest go past
    /// [`SPARE`]).
    spare: Vec<(u8, Entity)>,
    /// The floors only drawn: x and z from, x and z to, and the top.
    paving: Vec<[f32; 5]>,
}

/// The floors of map `map` that are only drawn, just over the one stood on.
fn paving(map: &sim::map::Map) -> Vec<[f32; 5]> {
    let def = sim::maps::ALL.iter().find(|d| d.id == map.id);
    def.map_or(&[][..], |d| d.dress)
        .iter()
        .map(|&([x0, _, z0, x1, top, z1], _)| [x0, z0, x1, z1, top])
        .filter(|&[x0, z0, x1, z1, top]| {
            let over = top - map.floor((x0 + x1) * 0.5, (z0 + z1) * 0.5, 0.0, top);
            (x1 - x0).min(z1 - z0) > 0.3 && (0.0..PAVED_M).contains(&over)
        })
        .collect()
}

/// How far over the floor at `at` the highest of `paving` there is.
fn paved(paving: &[[f32; 5]], at: Vec3) -> f32 {
    paving
        .iter()
        .filter(|&&[x0, z0, x1, z1, _]| (x0..=x1).contains(&at.x) && (z0..=z1).contains(&at.z))
        .map(|p| p[4] - at.y)
        .filter(|over| (0.0..PAVED_M).contains(over))
        .fold(0.0, f32::max)
}

/// Drops kept hidden for the next of their arm.
const SPARE: usize = 8;

/// Whether pad `i` holds its gun, as the last snapshot says.
fn loaded(core: &NetCore, i: usize) -> bool {
    core.latest().pads().get(i).is_none_or(|p| p.empty_s == 0)
}

/// Grenades lying under `root`, at `at`.
fn frag(commands: &mut Commands, models: &Models, at: Transform, root: Entity) {
    commands.spawn((SceneRoot(models.frag.clone()), at, ChildOf(root)));
}

/// `arm`'s gun under `root`, turned about its middle rather than its grip,
/// drawn [`LYING_SCALE`] big.
fn posed(commands: &mut Commands, models: &Models, arm: u8, basis: Quat, root: Entity) {
    if let (Some(g), Some((pivot, scene))) = (guns::gun(arm), guns::spawn_posed(commands, models, arm, basis, root)) {
        crate::look::blade::light(commands, scene, arm);
        let half = g.height * g.scale * (0.5 - g.grip) * LYING_SCALE;
        commands.entity(pivot).insert(Transform {
            translation: basis * Vec3::new(0.0, -half, 0.0),
            rotation: basis,
            scale: Vec3::splat(LYING_SCALE),
        });
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw(
    link: NonSend<crate::LinkRes>,
    mut items: ResMut<Items>,
    mut commands: Commands,
    models: Res<Models>,
    time: Res<Time>,
    mut held: Query<(&PadGun, &mut Transform, &mut Visibility)>,
    mut placed: Query<&mut Transform, Without<PadGun>>,
    plasma: Option<Res<crate::look::fx::plasma::Kit>>,
    powerup: Option<Res<crate::look::powerup::Kit>>,
    gen: Option<Res<crate::front::LinkGen>>,
    (level, in_match): (Res<crate::Built>, Option<Res<crate::front::InMatch>>),
) {
    let s = link.0.session();
    if !s.ready || !level.is(gen.as_deref(), s.welcomes) {
        return;
    }
    let core = &s.core;
    // Keyed as the level is (`Built`): the title's stand-in and a match's
    // first welcome are both welcome 1.
    let key = Some((gen.map_or(0, |g| g.0), s.welcomes));
    if key != items.built {
        // The level's parts go with the level (`level::build`).
        items.built = key;
        let titled = in_match.is_some_and(|m| !m.0);
        items.drops = [None; MAX_DROPS];
        items.spare.clear();
        items.paving = paving(&core.map);
        for (i, p) in core.map.pads.iter().enumerate() {
            // On the floor under where it spawns, each pad turned its own
            // way; an orb hovering clear of it, its halo and all.
            let orb = sim::arms::power(p.arm);
            let lift = match p.arm {
                _ if orb => crate::look::powerup::REACH_M * (1.0 + ORB_PULSE),
                sim::arms::STICKIES => crate::look::fx::plasma::RADIUS_M,
                sim::arms::FRAGS => LIE_Y,
                _ => GUN_LIE_Y,
            };
            let y = core.map.floor(p.pos.x, p.pos.z, 0.0, p.pos.y + 0.5);
            let y = y + paved(&items.paving, Vec3::new(p.pos.x, y, p.pos.z));
            let root = commands
                .spawn((
                    crate::level::LevelPart,
                    PadGun(i),
                    Transform::from_xyz(p.pos.x, y + lift, p.pos.z)
                        .with_rotation(Quat::from_rotation_y(i as f32 * 2.4 + 0.7)),
                    Visibility::Hidden,
                ))
                .id();
            if titled && !orb && p.arm != sim::arms::STICKIES {
                // The guns come in behind the title (`stages.rs`): none is
                // laid on its backdrop, a few pixels each, to pop in.
            } else if p.arm == sim::arms::FRAGS {
                for side in [-1.0, 1.0] {
                    let at = Transform::from_xyz(side * PAD_FRAG_APART_M * 0.5, 0.0, 0.0);
                    frag(&mut commands, &models, at, root);
                }
            } else if p.arm == sim::arms::STICKIES {
                if let Some(kit) = &plasma {
                    commands
                        .entity(root)
                        .with_children(|c| crate::look::fx::plasma::spawn_lying(c, kit));
                }
            } else if let Some(kind) = crate::look::powerup::Kind::of(p.arm) {
                if let Some(kit) = &powerup {
                    commands
                        .entity(root)
                        .with_children(|c| crate::look::powerup::spawn(c, kit, kind));
                }
            } else {
                let side = Quat::from_rotation_x(core::f32::consts::FRAC_PI_2);
                posed(&mut commands, &models, p.arm, side * guns::body_basis(), root);
            }
        }
        return;
    }
    let t = time.elapsed_secs();
    for (pad, mut tr, mut vis) in held.iter_mut() {
        let Some(def) = core.map.pads.get(pad.0) else {
            continue;
        };
        let on = loaded(core, pad.0);
        let want = if on { Visibility::Inherited } else { Visibility::Hidden };
        if *vis != want {
            *vis = want;
        }
        // A gun lies still: no write to turn its scene over. An orb
        // breathes, each a little out of step with the next.
        if on && sim::arms::power(def.arm) {
            let phase = pad.0 as f32 * 1.7;
            tr.scale = Vec3::splat(1.0 + ORB_PULSE * (t * ORB_HZ * core::f32::consts::TAU + phase).sin());
        }
    }
    // The floor as the last snapshot names it: a slot gone or holding
    // another gun is taken down, a new one put down, one that moved (a blast
    // threw it) followed, tumbling while it flies and settling flat.
    let dt = time.delta_secs();
    let mut want = [None; MAX_DROPS];
    for d in core.latest().drops() {
        if let Some(w) = want.get_mut(d.slot as usize) {
            // Grenades (no arm) as they are, a gun as big as it is drawn.
            let lie = if d.arm == NONE { LIE_Y } else { GUN_LIE_Y };
            let at = Vec3::new(d.pos.x, d.pos.y, d.pos.z);
            let lie = lie + paved(&items.paving, at);
            *w = Some((d.arm, at + Vec3::Y * lie));
        }
    }
    let Items { drops, spare, .. } = &mut *items;
    for (slot, (have, want)) in drops.iter_mut().zip(want).enumerate() {
        if let (Some(l), Some((a, p))) = (have.as_mut(), want) {
            if l.arm == a && l.to.distance(p) < DROP_SNAP_M {
                l.to = p;
                fly(l, dt);
                // Settled, it stays put: no write to turn its scene over.
                let rot = l.spin * l.turn;
                if let Ok(mut tr) = placed.get_mut(l.e) {
                    if tr.translation != l.at || tr.rotation != rot {
                        tr.translation = l.at;
                        tr.rotation = rot;
                    }
                }
                continue;
            }
        }
        if let Some(l) = have.take() {
            commands.entity(l.e).insert(Visibility::Hidden);
            if spare.len() >= SPARE {
                commands.entity(spare.remove(0).1).despawn();
            }
            spare.push((l.arm, l.e));
        }
        let Some((a, p)) = want else {
            continue;
        };
        // On its side, each slot turned its own way.
        let turn = Quat::from_rotation_y(slot as f32 * 2.4);
        let at = Transform::from_translation(p).with_rotation(turn);
        let root = if let Some(i) = spare.iter().position(|s| s.0 == a) {
            let (_, e) = spare.remove(i);
            commands.entity(e).insert((at, Visibility::Inherited));
            e
        } else {
            let root = commands
                .spawn((crate::level::LevelPart, at, Visibility::default()))
                .id();
            if a == NONE {
                frag(&mut commands, &models, Transform::default(), root);
            } else {
                let side = Quat::from_rotation_x(core::f32::consts::FRAC_PI_2);
                posed(&mut commands, &models, a, side * guns::body_basis(), root);
            }
            root
        };
        *have = Some(Lying {
            e: root,
            arm: a,
            to: p,
            at: p,
            turn,
            spin: Quat::IDENTITY,
        });
    }
}

/// One frame of a drop drawn toward where it is: tumbling end over end
/// about the level line across its travel while it moves, and, still,
/// turned the short way back onto whichever side is nearer the floor.
fn fly(l: &mut Lying, dt: f32) {
    let was = l.at;
    l.at += (l.to - l.at) * (1.0 - (-DROP_FOLLOW * dt).exp());
    let step = l.at - was;
    let across = Vec3::new(step.z, 0.0, -step.x);
    let m = across.length();
    if m > 1e-4 {
        l.spin = (Quat::from_axis_angle(across / m, -m * TUMBLE_PER_M) * l.spin).normalize();
    }
    if m < dt * 0.5 {
        let up = l.spin * Vec3::Y;
        let flat = if up.y >= 0.0 { Vec3::Y } else { Vec3::NEG_Y };
        let to = (Quat::from_rotation_arc(up, flat) * l.spin).normalize();
        l.spin = l.spin.slerp(to, 1.0 - (-SETTLE * dt).exp());
    }
}

/// What USE would do for `f` standing here, as `World::pickup` would take
/// it: a vehicle in reach with a seat free first, then the nearest pad
/// holding its gun or gun on the floor. None for nothing (or not on foot
/// and alive in play).
pub fn offer(core: &NetCore, vehicles: &[client_net::core::DrawnVehicle]) -> Option<Offer> {
    let f: &Fighter = core.own().0;
    if !f.alive || f.riding().is_some() || core.phase() != Phase::Playing {
        return None;
    }
    let at = f.body.pos;
    // A seat free: a one-seater's only one.
    let free = |v: &client_net::core::DrawnVehicle| match sim::vehicle::spec(v.kind).seats {
        1 => v.seats[DRIVER] == 0,
        _ => v.seats.contains(&0),
    };
    let car = vehicles
        .iter()
        .filter(|v| free(v) && sim::vehicle::in_reach(&core.map, v.kind, v.pos, at))
        .min_by(|a, b| (a.pos - at).flat().len().total_cmp(&(b.pos - at).flat().len()));
    if let Some(v) = car {
        // The seat the sim would give us from here (`vehicle::boards`).
        let turret = core.map.vehicles.get(v.slot as usize).map_or(0, |d| d.turret);
        let ahead = (at.x - v.pos.x) * v.yaw.cos() + (at.z - v.pos.z) * v.yaw.sin();
        if let Some(seat) = sim::vehicle::boards(v.kind, turret, v.seats, ahead, f.flag) {
            let verb = match seat {
                DRIVER if v.kind == sim::vehicle::FLIER => "fly",
                DRIVER => "drive",
                _ if turret != sim::vehicle::NO_TURRET => "gun",
                _ => "ride",
            };
            return Some(Offer { verb, gun: "" });
        }
    }
    if core.rules.gun_game {
        return None;
    }
    let near = |p: V3, r: f32| near(p, at, r);
    let pads = core
        .map
        .pads
        .iter()
        .enumerate()
        .filter(|&(i, p)| loaded(core, i) && !sim::arms::power(p.arm))
        .filter_map(|(_, p)| near(p.pos, PAD_REACH).map(|d| (d, p.arm, true)));
    let drops = core
        .latest()
        .drops()
        .iter()
        .filter(|d| d.arm != NONE)
        .filter_map(|d| near(d.pos, DROP_REACH).map(|r| (r, d.arm, false)));
    let (_, id, pad) = pads.chain(drops).min_by(|a, b| a.0.total_cmp(&b.0))?;
    take(f, id, pad)
}

/// How far a gun at `p` is from us at `at`, where it is within reach `r`.
fn near(p: V3, at: V3, r: f32) -> Option<f32> {
    let d = p - at;
    (d.x.abs() < r && d.z.abs() < r && d.y.abs() < 1.5).then(|| d.flat().len())
}

/// The enemy's flag at our feet, on the floor or at its base, for USE to
/// take.
pub fn flag_here(core: &NetCore) -> bool {
    let (f, at) = core.own();
    !f.flag
        && f.alive
        && f.riding().is_none()
        && core
            .latest()
            .flags()
            .get((core.team as usize & 1) ^ 1)
            .is_some_and(|fl| {
                let d = fl.pos - at;
                fl.state != sim::world::FLAG_HELD && d.flat().len() < FLAG_REACH && d.y.abs() < FLAG_RISE
            })
}

/// Whether USE would do anything for us here: out of a ride, the enemy's
/// flag, an [`offer`], or a gun on the floor of a kind we carry, which no
/// prompt offers and which may be the fuller of the two (`World::pickup`).
pub fn usable(core: &NetCore, vehicles: &[client_net::core::DrawnVehicle]) -> bool {
    let f = core.own().0;
    let dropped = || {
        let mut drops = core.latest().drops().iter().filter(|d| d.arm != NONE);
        !core.rules.gun_game && drops.any(|d| near(d.pos, f.body.pos, DROP_REACH).is_some())
    };
    f.alive && (f.riding().is_some() || flag_here(core) || offer(core, vehicles).is_some() || dropped())
}

/// How taking `id` would land, in pickup's words. A gun of a kind carried,
/// from the floor, is no offer: walking over took its rounds.
fn take(f: &Fighter, id: u8, pad: bool) -> Option<Offer> {
    let a = arm(id);
    let verb = if a.dual && arm(f.gun().arm).dual {
        "dual wield"
    } else if f.guns.iter().any(|g| g.arm == id) {
        if !pad {
            return None;
        }
        "refill"
    } else {
        "pick up"
    };
    Some(Offer { verb, gun: a.name })
}

/// What USE would do ([`offer`]): "drive", "gun", "ride", or "pick up" and the gun's
/// name. Nothing made to hold it: the prompt writes it when it changes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Offer {
    pub verb: &'static str,
    pub gun: &'static str,
}

impl std::fmt::Display for Offer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.verb)?;
        if !self.gun.is_empty() {
            write!(f, " {}", self.gun)?;
        }
        Ok(())
    }
}
