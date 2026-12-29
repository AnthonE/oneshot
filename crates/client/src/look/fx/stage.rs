//! The fx stage (`?pose=1&fx=<name>`, `tools/fx.sh`, the `fx` skill): one
//! effect staged alone, fired at once in front of a dark card and a light
//! card high above the map, on a clock that steps 1/60 s and holds where the
//! page asks (`window.__fxStep`), so `tools/fxstrip.mjs` shoots it frame by
//! frame. What it fires is the game's own (`Fx::impact`, `shots::flash`,
//! `blast::blast`, `bodies::pop`, Siege's in `siege.rs`), so a strip is what the game throws.
//!
//! `knobs=Sparks.speed=8,16;…` retunes layers (`table::set_knobs`) and
//! `seed=N` rolls the pools differently; `window.__fx` says where it stands.
//! The contract is the shared crate's (`fx::stage`).
//!
//! `map=3&eye=…&look=…&ground=x,y,z` stages it once on that map's own
//! ground instead, seen by the pose's camera, on the same clock
//! (`node tools/fxstrip.mjs page OUT --serve DIST --query …`): how it sits in
//! the world. The strip's numbers mean nothing there.

use ::fx::stage::{Clock, Framing, Tick};
use bevy::prelude::*;
use bevy::time::{TimeSystems, TimeUpdateStrategy};
use sim::arms::{
    AR, BEAM_RIFLE, BR, CANNON, CARBINE, ION_PISTOL, ION_RIFLE, LAUNCHER, MAGNUM, ROCKET, SHARDS, SHOTGUN, SMG, SNIPER,
};
use sim::events::Cause;

use super::table::{self, Matter, Weapon};
use super::{blast, bodies, shots, siege, Fx, Scene};
use crate::{Eye, LinkRes};

/// Where the stage stands: high over the map, so nothing of it is in view.
const ORIGIN: Vec3 = Vec3::new(0.0, 80.0, 0.0);

/// The cards' sRGB greys, tuned under our exposure and tonemap until the
/// plate reads the stage's ~25 and ~185 (`fxstrip.mjs` says `plate … ok`).
const CARDS: [f32; 2] = [::fx::stage::DARK_SRGB, 0.86];

/// What an effect is fired by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fire {
    /// A blow: `Fx::impact`.
    Hit(Weapon, Matter),
    /// A gun's muzzle: `shots::flash` with its look (`table::gun`).
    Muzzle(u8),
    /// A one-seater's guns' muzzle: `shots::flash` with `table::BOLTS`.
    Bolts,
    /// An explosion: `blast::blast` with its cause (a grenade, a gun's id).
    Blast(u16),
    /// A shield breaking on a fighter: `bodies::pop`.
    Pop,
    /// A vehicle blowing up and burning: `blast::wreck`.
    Wreck,
    /// One of Siege's (`siege.rs`), on a level floor under the cards' middle.
    Siege(Siege),
}

/// Siege's effects as the stage fires them; a side is 0 red, 1 blue.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Siege {
    /// The frost bird's burst, and the bird on the wing, round and round.
    Frost,
    Bird,
    /// A card played: its id, and an event's part.
    Card(u8, u8),
    /// A ring overloaded from nothing to all over the strip.
    Overload(u8),
    Breaks(u8),
    ShieldFalls(u8),
    Core(u8),
    MinionDies(u8),
    MinionOut(u8),
}

/// One effect the stage can fire.
#[derive(Clone, Debug)]
pub struct Staged {
    pub name: String,
    pub what: String,
    /// Roughly how far it reaches, metres: the stage frames it by this.
    pub radius: f32,
    /// How long it lasts, seconds: a strip's frames span this.
    pub span_s: f32,
    pub fire: Fire,
}

const WEAPONS: [(Weapon, &str); 8] = [
    (Weapon::Bullet, "bullet"),
    (Weapon::Pellet, "pellet"),
    (Weapon::Sniper, "sniper"),
    (Weapon::Melee, "melee"),
    (Weapon::Blade, "blade"),
    (Weapon::Carbine, "carbine"),
    (Weapon::Beam, "beam"),
    (Weapon::Bolt, "bolt"),
];

const MATTERS: [(Matter, &str); 6] = [
    (Matter::Concrete, "concrete"),
    (Matter::Metal, "metal"),
    (Matter::Dirt, "dirt"),
    (Matter::Shield, "shield"),
    (Matter::Flesh, "flesh"),
    (Matter::Hull, "hull"),
];

/// Every effect the stage can fire, in a stable order.
pub fn list() -> Vec<Staged> {
    let mut out = Vec::new();
    let s = |name: &str, what: &str, radius: f32, span_s: f32, fire: Fire| Staged {
        name: name.into(),
        what: what.into(),
        radius,
        span_s,
        fire,
    };
    for (w, wn) in WEAPONS {
        for (m, mn) in MATTERS {
            out.push(s(
                &format!("hit-{wn}-{mn}"),
                &format!("{wn} on {mn}"),
                0.35,
                1.2,
                Fire::Hit(w, m),
            ));
        }
    }
    for (arm, n) in [
        (AR, "rifle"),
        (BR, "br"),
        (MAGNUM, "magnum"),
        (SMG, "smg"),
        (SHOTGUN, "shotgun"),
        (SNIPER, "sniper"),
        (ROCKET, "rocket"),
        (LAUNCHER, "launcher"),
        (CARBINE, "carbine"),
        (BEAM_RIFLE, "beam"),
        (ION_RIFLE, "ion"),
        (ION_PISTOL, "pistol"),
        (SHARDS, "shards"),
        (CANNON, "cannon"),
    ] {
        out.push(s(
            &format!("muzzle-{n}"),
            &format!("the {n}'s muzzle flash"),
            0.3,
            0.6,
            Fire::Muzzle(arm),
        ));
    }
    out.push(s(
        "muzzle-bolts",
        "a skimmer's or a flier's guns' muzzle flash",
        0.3,
        0.6,
        Fire::Bolts,
    ));
    out.push(s(
        "grenade",
        "a frag going off",
        2.2,
        2.5,
        Fire::Blast(Cause::Grenade as u16),
    ));
    out.push(s("rocket", "a rocket going off", 2.4, 2.5, Fire::Blast(ROCKET as u16)));
    out.push(s(
        "sticky",
        "a sticky going off",
        2.0,
        1.6,
        Fire::Blast(Cause::Sticky as u16),
    ));
    out.push(s("wreck", "a vehicle blowing up and burning", 3.2, 4.0, Fire::Wreck));
    out.push(s(
        "cannon",
        "the ion cannon's ball bursting",
        1.6,
        1.2,
        Fire::Blast(sim::arms::CANNON as u16),
    ));
    out.push(s(
        "shards",
        "the SHARD GUN's shards going off together",
        1.2,
        1.2,
        Fire::Blast(sim::arms::SHARDS as u16),
    ));
    out.push(s("shield-pop", "a shield breaking on a fighter", 1.2, 1.0, Fire::Pop));
    use sim::card::{CLOAK, GRAPPLE, LEAP, REWIND, SHOCK};
    for (n, what, radius, span_s, k) in [
        ("frost-bird", "the frost bird going off", 3.4, 2.6, Siege::Frost),
        ("bird", "the frost bird on the wing", 1.5, 2.0, Siege::Bird),
        (
            "grapple",
            "a grapple: the bite and the rope",
            3.0,
            0.9,
            Siege::Card(GRAPPLE, 0),
        ),
        (
            "rewind-left",
            "a rewind: the place left",
            1.5,
            0.9,
            Siege::Card(REWIND, 0),
        ),
        (
            "rewind-back",
            "a rewind: the place come back to",
            1.5,
            0.9,
            Siege::Card(REWIND, 2),
        ),
        ("shock", "a shock's ring", 7.0, 1.2, Siege::Card(SHOCK, 0)),
        ("leap", "a leap's kick and streaks", 2.4, 1.0, Siege::Card(LEAP, 0)),
        ("cloak", "a cloak going on", 1.4, 1.1, Siege::Card(CLOAK, 0)),
        (
            "overload-red",
            "a red ring overloaded, start to end",
            3.4,
            6.0,
            Siege::Overload(0),
        ),
        (
            "overload-blue",
            "a blue ring overloaded, start to end",
            3.4,
            6.0,
            Siege::Overload(1),
        ),
        ("generator-red", "a red generator breaking", 5.0, 5.0, Siege::Breaks(0)),
        (
            "generator-blue",
            "a blue generator breaking",
            5.0,
            5.0,
            Siege::Breaks(1),
        ),
        (
            "core-shield",
            "a core's shield falling",
            6.0,
            1.5,
            Siege::ShieldFalls(1),
        ),
        ("core-red", "a red core breaking", 11.0, 4.0, Siege::Core(0)),
        ("core-blue", "a blue core breaking", 11.0, 4.0, Siege::Core(1)),
        ("minion-pop", "a minion killed", 1.5, 1.4, Siege::MinionDies(0)),
        (
            "minion-out",
            "a minion come out of its base",
            1.4,
            0.9,
            Siege::MinionOut(1),
        ),
    ] {
        out.push(s(n, what, radius, span_s, Fire::Siege(k)));
    }
    out
}

pub fn find(name: &str) -> Option<Staged> {
    list().into_iter().find(|s| s.name == name)
}

/// The stage as the page asked for it.
#[derive(Resource)]
pub struct Stage {
    pub staged: Staged,
    pub framing: Framing,
    pub clock: Clock,
    pub tick: Tick,
    pub knobs: String,
    pub seed: u32,
    /// Where on the map's ground it goes off, with no cards.
    pub ground: Option<Vec3>,
}

/// Where the stage fires an effect: in the air and on the floor, and the
/// slot its stand-in body has.
struct Spot {
    at: Vec3,
    foot: Vec3,
    slot: u8,
}

impl Stage {
    /// In front of each card, or once on the map's ground.
    fn spots(&self, map: &sim::map::Map) -> [Option<Spot>; 2] {
        let slot = |i: usize| STAND_IN + i as u8;
        if let Some(p) = self.ground {
            // The floor there, however roughly its height was given.
            let foot = p.with_y(map.floor(p.x, p.z, 0.1, p.y + ROUGH_M));
            let at = foot + Vec3::Y * GROUND_UP_M;
            return [
                Some(Spot {
                    at,
                    foot,
                    slot: slot(0),
                }),
                None,
            ];
        }
        let r = self.staged.radius;
        core::array::from_fn(|i| {
            let at = ORIGIN + Vec3::from(self.framing.anchors[i]);
            Some(Spot {
                at,
                foot: at + Vec3::new(0.0, -FLOOR_DOWN * r, FLOOR_OUT * r),
                slot: slot(i),
            })
        })
    }

    /// From the page's query (`fx=hit-bullet-metal&knobs=…&seed=3`), if it
    /// names an effect. A bad name or knob is an error on the console.
    pub fn parse(q: &str) -> Option<Stage> {
        let get = |k: &str| {
            q.trim_start_matches('?')
                .split('&')
                .filter_map(|kv| kv.split_once('='))
                .find(|(key, _)| *key == k)
                .map(|(_, v)| decode(v))
        };
        let name = get("fx")?;
        let Some(staged) = find(&name) else {
            error!("fx stage: no effect `{name}`");
            return None;
        };
        let knobs = get("knobs").unwrap_or_default();
        if !knobs.is_empty() {
            if let Err(e) = table::set_knobs(&knobs) {
                error!("fx stage: {e}");
            }
        }
        Some(Stage {
            framing: Framing::new(staged.radius),
            // A person watching (no shooter driving it) sees it again and
            // again, with a breath between.
            clock: Clock::looping((staged.span_s * ::fx::stage::HZ as f32) as u32 + 30),
            tick: Tick {
                dt: 0.0,
                step: 0,
                fire: false,
                clear: false,
            },
            staged,
            knobs,
            seed: get("seed").and_then(|s| s.parse().ok()).unwrap_or(0),
            ground: get("ground").and_then(|s| {
                let v: Vec<f32> = s.split(',').filter_map(|x| x.parse().ok()).collect();
                (v.len() == 3).then(|| Vec3::from_slice(&v))
            }),
        })
    }
}

/// `%2C` and friends, as a page's query carries them.
fn decode(v: &str) -> String {
    let b = v.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = v.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok());
        match (b[i], hex) {
            (b'%', Some(x)) => {
                out.push(x);
                i += 3;
                continue;
            }
            (b'+', _) => out.push(b' '),
            (c, _) => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The stage's systems, on an app already built for `?pose`.
pub fn install(app: &mut App, stage: Stage) {
    if let Some(mut p) = app.world_mut().get_resource_mut::<crate::pose::Pose>() {
        p.2.fighter = false;
    }
    app.insert_resource(stage)
        .insert_resource(TimeUpdateStrategy::ManualDuration(core::time::Duration::ZERO))
        .add_systems(Startup, cards)
        .add_systems(First, clock.before(TimeSystems))
        .add_systems(
            Update,
            (
                (fire, lasts).chain().after(crate::see).before(siege::drive),
                // Before the lines are written: they are cut at the eye's plane.
                aim.after(crate::pose::aim).before(siege::drive),
            ),
        );
    #[cfg(target_arch = "wasm32")]
    app.add_systems(Update, expose.after(super::draw));
}

/// The step the page asks for, if a shooter drives it.
fn want() -> Option<u32> {
    #[cfg(target_arch = "wasm32")]
    {
        let w = web_sys::window()?;
        let v = js_sys::Reflect::get(&w, &wasm_bindgen::JsValue::from_str("__fxStep")).ok()?;
        v.as_f64().map(|f| f.max(0.0) as u32)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        None
    }
}

/// Before time moves: this frame is a step or a hold.
fn clock(mut stage: ResMut<Stage>, mut strategy: ResMut<TimeUpdateStrategy>) {
    let tick = stage.clock.frame(want());
    stage.tick = tick;
    *strategy = TimeUpdateStrategy::ManualDuration(core::time::Duration::from_secs_f32(tick.dt));
}

/// The two cards, behind where the effects fire.
fn cards(
    stage: Res<Stage>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    if stage.ground.is_some() {
        return;
    }
    let quad = meshes.add(Rectangle::new(1.0, 1.0));
    for (c, g) in stage.framing.cards.iter().zip(CARDS) {
        commands.spawn((
            Mesh3d(quad.clone()),
            MeshMaterial3d(materials.add(StandardMaterial {
                base_color: Color::srgb(g, g, g),
                unlit: true,
                ..default()
            })),
            Transform::from_translation(ORIGIN + Vec3::from(c.centre) - Vec3::Z * 0.002).with_scale(Vec3::new(
                c.half[0] * 2.0,
                c.half[1] * 2.0,
                1.0,
            )),
        ));
    }
}

/// The camera the stage frames, over the pose's.
fn aim(stage: Res<Stage>, mut cam: Query<(&mut Transform, &mut Projection), With<Eye>>) {
    if stage.ground.is_some() {
        return;
    }
    let f = &stage.framing;
    if let Ok((mut t, mut proj)) = cam.single_mut() {
        *t = Transform::from_translation(ORIGIN + Vec3::from(f.eye)).looking_at(ORIGIN + Vec3::from(f.look), Vec3::Y);
        if let Projection::Perspective(pp) = &mut *proj {
            pp.fov = f.fov_y;
        }
    }
}

/// Fire on step 1 at both anchors; clear when the loop starts over.
fn fire(link: NonSend<LinkRes>, stage: Res<Stage>, time: Res<Time>, mut fx: ResMut<Fx>) {
    let tick = stage.tick;
    if tick.clear || (tick.fire && tick.step == 1) {
        fx.glow.clear();
        fx.tracers.clear();
        fx.soft.clear();
        fx.cloud.clear();
        fx.boom.clear();
        fx.chips.clear();
        fx.siege.clear();
        fx.shocks = [super::shell::Shock::default(); super::shell::SHELLS];
        fx.glow.seed(stage.seed);
        fx.soft.seed(stage.seed.wrapping_mul(0x9E37_79B9));
        fx.cloud.seed(stage.seed.wrapping_mul(0x85EB_CA6B));
        fx.boom.seed(stage.seed.wrapping_mul(0xC2B2_AE35));
        fx.chips.seed(stage.seed);
    }
    if !tick.fire {
        return;
    }
    let core = &link.0.session().core;
    let scene = Scene {
        map: &core.map,
        others: &[],
        vehicles: &[],
        me: core.slot,
        aim: Vec3::from(stage.framing.dir),
        t: time.elapsed_secs(),
        on_body: None,
        arm: sim::arms::NONE,
    };
    let f = &stage.framing;
    let dir = if stage.ground.is_some() {
        Vec3::Y
    } else {
        Vec3::from(f.dir)
    };
    // A blast goes off in the air in front of its card, a quarter of its
    // radius out: on the card's face, what a blast throws every way is
    // half born behind the card and never seen (a wall hides the same in
    // the game, but a blast sits on a floor, not in a wall).
    let standoff = dir * (0.25 * stage.staged.radius);
    for Spot { at, foot, slot } in stage.spots(&core.map).into_iter().flatten() {
        match stage.staged.fire {
            // The mark flat on the card's plane: no map is drawn here.
            Fire::Hit(w, m) => {
                fx.impact(w, m, at, dir, f32::NEG_INFINITY);
                if let Some((k, size)) = super::marks::kind(w, m) {
                    fx.marks.place(k, size, at, dir, m);
                }
            }
            Fire::Muzzle(arm) => shots::flash(&mut fx, at, dir, &table::gun(arm)),
            Fire::Bolts => shots::flash(&mut fx, at, dir, &table::BOLTS),
            Fire::Blast(c) => blast::blast(&mut fx, &scene, at + standoff, c, false),
            Fire::Wreck => blast::wreck(&mut fx, &scene, at + standoff - Vec3::Y * 0.8),
            Fire::Pop => bodies::pop(&mut fx, at - Vec3::Y * 1.0),
            Fire::Siege(k) => {
                fx.siege.flat = stage.ground.is_none().then_some(foot.y);
                let ground = match fx.siege.flat {
                    Some(y) => siege::Ground::Flat(y),
                    None => siege::Ground::Map(&core.map),
                };
                match k {
                    Siege::Frost => siege::frost(&mut fx, &ground, foot + Vec3::Y * 0.6),
                    Siege::Card(c, part) => {
                        let end = foot + HOOKED;
                        siege::card(&mut fx, &ground, c, slot, part, foot, end, false);
                    }
                    Siege::Breaks(side) => siege::broken(&mut fx, &ground, foot, side),
                    Siege::ShieldFalls(side) => siege::shield_falls(&mut fx, foot, side),
                    Siege::Core(side) => siege::core_breaks(&mut fx, &ground, foot, side),
                    Siege::MinionDies(side) => siege::minion_dies(&mut fx, &ground, foot, side),
                    Siege::MinionOut(side) => siege::minion_out(&mut fx, foot, side),
                    Siege::Bird | Siege::Overload(_) => {}
                }
            }
        }
    }
}

/// The stage's floor for Siege's effects: this far under the cards' middle
/// and out of their face, of the effect's radius.
const FLOOR_DOWN: f32 = 0.75;
const FLOOR_OUT: f32 = 0.6;
/// A blow or a blast staged on a map's ground is this far over it.
const GROUND_UP_M: f32 = 0.3;
/// How far over the height it was given a map's floor is looked for.
const ROUGH_M: f32 = 1.5;
/// The first of the two slots its stand-in bodies have (no fighter's), and
/// where a stand-in's hook bites, off its feet.
const STAND_IN: u8 = 200;
const HOOKED: Vec3 = Vec3::new(2.4, 4.2, -0.8);

/// What goes on after an effect of Siege's is fired: its bird flies, its
/// ring loads up, its stand-in body goes where the card takes it.
fn lasts(link: NonSend<LinkRes>, stage: Res<Stage>, mut fx: ResMut<Fx>, mut seen: ResMut<crate::Seen>) {
    let Fire::Siege(k) = stage.staged.fire else {
        return;
    };
    let step = stage.tick.step;
    if step == 0 {
        return;
    }
    let t = step as f32 * ::fx::stage::DT;
    let r = stage.staged.radius;
    let v3 = |v: Vec3| sim::geom::V3::new(v.x, v.y, v.z);
    let map = &link.0.session().core.map;
    for (i, spot) in stage.spots(map).into_iter().flatten().enumerate() {
        let foot = spot.foot;
        let at = foot + Vec3::Y * FLOOR_DOWN * r;
        let ground = match stage.ground {
            Some(_) => siege::Ground::Map(map),
            None => siege::Ground::Flat(foot.y),
        };
        match k {
            Siege::Bird => {
                let turn = 1.0 + t * 1.8;
                let (s, c) = turn.sin_cos();
                seen.projectiles.push(client_net::core::DrawnProj {
                    id: STAND_IN as u16 + i as u16,
                    kind: super::flying::BIRD,
                    owner: STAND_IN,
                    pos: v3(at + Vec3::new(c, 0.1 * s, s) * 0.5 * r),
                    vel: v3(Vec3::new(-s, 0.1 * c, c) * sim::consts::BIRD_SPEED),
                });
            }
            Siege::Overload(side) => {
                let load = (t / stage.staged.span_s).min(1.0);
                siege::overload(&mut fx, &ground, i, foot, side, false, load, false, stage.tick.dt);
            }
            Siege::Card(c, _) => {
                let to = HOOKED - Vec3::Y * sim::consts::GRAPPLE_MID;
                let vel = match c {
                    sim::card::GRAPPLE => to.normalize() * 5.0,
                    sim::card::LEAP => Vec3::new(3.0, 5.0 - 9.0 * t, 0.0),
                    _ => Vec3::ZERO,
                };
                let gone = match c {
                    sim::card::LEAP => Vec3::new(3.0 * t, 5.0 * t - 4.5 * t * t, 0.0),
                    _ => vel * t,
                };
                fx.siege.staged[i] = Some(client_net::core::Drawn {
                    slot: STAND_IN + i as u8,
                    alive: true,
                    pos: v3(foot + gone),
                    vel: v3(vel),
                    ..default()
                });
            }
            _ => {}
        }
    }
}

/// `window.__fx`: where the stage stands, for `fxstrip.mjs`.
#[cfg(target_arch = "wasm32")]
fn expose(stage: Res<Stage>, fx: Res<Fx>) {
    use wasm_bindgen::JsValue;
    let Some(w) = web_sys::window() else {
        return;
    };
    let o = js_sys::Object::new();
    let set = |k: &str, v: JsValue| {
        let _ = js_sys::Reflect::set(&o, &JsValue::from_str(k), &v);
    };
    set("game", "oneshot".into());
    set("name", stage.staged.name.as_str().into());
    set("what", stage.staged.what.as_str().into());
    set("span", stage.staged.span_s.into());
    set("step", stage.clock.step().into());
    set("ready", stage.clock.ready().into());
    set("held", stage.clock.held().into());
    set("seed", stage.seed.into());
    set("knobs", stage.knobs.as_str().into());
    set(
        "live",
        js_sys::Array::of4(
            &(fx.glow.live() as u32).into(),
            &(fx.soft.live() as u32).into(),
            &(fx.cloud.live() as u32).into(),
            &(fx.boom.live() as u32).into(),
        )
        .into(),
    );
    let recipes = js_sys::Object::new();
    for l in table::Layer::ALL {
        let _ = js_sys::Reflect::set(
            &recipes,
            &JsValue::from_str(l.name()),
            &table::recipe(l).to_string().into(),
        );
    }
    set("recipes", recipes.into());
    let _ = js_sys::Reflect::set(&w, &JsValue::from_str("__fx"), &o);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_query_names_an_effect_and_its_knobs() {
        assert!(Stage::parse("?yaw=1").is_none());
        assert!(Stage::parse("fx=nothing-here").is_none());
        let s = Stage::parse("?pose=1&fx=hit-bullet-metal&seed=3").expect("a stage");
        assert_eq!(s.staged.fire, Fire::Hit(Weapon::Bullet, Matter::Metal));
        assert_eq!(s.seed, 3);
        assert_eq!(
            decode("Sparks.speed%3D8%2C16%3BFlash.life%3D0.04"),
            "Sparks.speed=8,16;Flash.life=0.04"
        );
        let names: Vec<_> = list().into_iter().map(|s| s.name).collect();
        let mut sorted = names.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), names.len(), "names are unique");
    }
}
