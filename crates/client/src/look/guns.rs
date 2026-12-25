//! The models: Triple T (`assets/models`, from Gates' GLB by `tools/glb`,
//! through `tools/assets.mjs`) and the guns, ours, each commissioned from
//! Meshy and cut by a Blender script in `tools/models` (its numbers here
//! are what `finish` printed: `traces/guns/<name>.json`),
//! and how each gun is held, after the three.js page's `art.ts`'s `GUNS`.

use std::path::PathBuf;

use bevy::prelude::*;
use sim::arms;

/// One gun's model and how it sits in a hand. Each model stands barrel up
/// (+Y), top toward +Z, stock at y = 0; the axis it is held by (x = z = 0)
/// runs just over the fist on its grip.
pub struct Gun {
    pub file: &'static str,
    /// The model's length, stock to muzzle, in its own units.
    pub height: f32,
    /// Where the grip is, as a fraction of `height` from the stock.
    pub grip: f32,
    /// The muzzle's height over the axis (the model's +Z), in its own units.
    pub rise: f32,
    /// A long gun's other hand: how far up the barrel from the grip (a share
    /// of the barrel's length past it), and how far under the axis the
    /// belly it cups is there.
    pub fore: f32,
    pub under: f32,
    pub scale: f32,
    /// A long gun (two hands) or a pistol.
    pub long: bool,
    pub sound: &'static str,
    pub takes: u8,
    pub far: &'static str,
    pub reload: &'static str,
}

#[allow(clippy::too_many_arguments)] // a table row
const fn g(
    file: &'static str,
    height: f32,
    grip: f32,
    rise: f32,
    fore: f32,
    under: f32,
    scale: f32,
    long: bool,
    sound: &'static str,
    takes: u8,
    far: &'static str,
    reload: &'static str,
) -> Gun {
    Gun {
        file,
        height,
        grip,
        rise,
        fore,
        under,
        scale,
        long,
        sound,
        takes,
        far,
        reload,
    }
}

/// By arm id (`sim::arms`), from 1.
pub const GUNS: [(u8, Gun); 15] = [
    (
        arms::AR,
        g(
            "ar",
            0.78,
            0.4487,
            0.0397,
            0.3721,
            0.0516,
            1.0,
            true,
            "shot_rifle",
            3,
            "shot_rifle_far",
            "reload_rifle_0",
        ),
    ),
    (
        arms::BR,
        g(
            "br",
            0.88,
            0.2898,
            0.0294,
            0.6,
            -0.0096,
            1.0,
            true,
            "shot_br",
            3,
            "shot_br_far",
            "reload_br_0",
        ),
    ),
    (
        arms::MAGNUM,
        g(
            "magnum",
            0.305,
            0.1705,
            0.0404,
            0.6,
            -0.0044,
            1.0,
            false,
            "shot_magnum",
            3,
            "shot_magnum_far",
            "reload_magnum_0",
        ),
    ),
    (
        arms::SNIPER,
        g(
            "sniper",
            1.25,
            0.24,
            0.0446,
            0.6,
            0.0127,
            0.72,
            true,
            "shot_sniper",
            3,
            "shot_sniper_far",
            "reload_sniper_0",
        ),
    ),
    (
        arms::SHOTGUN,
        g(
            "shotgun",
            0.95,
            0.2947,
            0.0643,
            0.6,
            0.0109,
            0.96,
            true,
            "shot_shotgun",
            3,
            "shot_shotgun_far",
            "reload_shotgun_0",
        ),
    ),
    (
        arms::ROCKET,
        g(
            "rocket-launcher",
            1.054,
            0.4317,
            0.104,
            0.4541,
            0.03,
            0.96,
            true,
            "shot_rocket",
            3,
            "shot_rocket_far",
            "reload_rocket_0",
        ),
    ),
    (
        arms::SMG,
        g(
            "smg",
            0.55,
            0.4182,
            0.0471,
            0.6,
            0.0128,
            1.0,
            true,
            "shot_smg",
            3,
            "shot_smg_far",
            "reload_smg_0",
        ),
    ),
    // The ship's line (`tools/models`: the Veil guns), each with its own
    // model.
    (
        arms::SWORD,
        g(
            "sword",
            1.068,
            0.0861,
            0.0349,
            0.6,
            0.0727,
            1.0,
            false,
            "sword_swing",
            2,
            "sword_swing",
            "sword_on_0",
        ),
    ),
    (
        arms::CARBINE,
        g(
            "carbine",
            0.954,
            0.304,
            0.0498,
            0.6,
            0.0736,
            1.0,
            true,
            "shot_carbine",
            3,
            "shot_carbine_far",
            "reload_carbine_0",
        ),
    ),
    (
        arms::BEAM_RIFLE,
        g(
            "beam-rifle",
            1.3,
            0.4,
            0.073,
            0.6,
            -0.0212,
            0.82,
            true,
            "shot_beam",
            3,
            "shot_beam_far",
            "vent_0",
        ),
    ),
    (
        arms::ION_RIFLE,
        g(
            "ion-rifle",
            0.616,
            0.3701,
            0.0547,
            0.6,
            0.0329,
            1.0,
            true,
            "shot_ion",
            3,
            "shot_ion_far",
            "vent_0",
        ),
    ),
    (
        arms::ION_PISTOL,
        g(
            "ion-pistol",
            0.366,
            0.123,
            0.0312,
            0.6,
            0.0284,
            1.0,
            false,
            "shot_ionp",
            3,
            "shot_ionp_far",
            "vent_0",
        ),
    ),
    (
        arms::SHARDS,
        g(
            "shards",
            0.577,
            0.5806,
            0.0327,
            0.6,
            0.0291,
            0.7,
            false,
            "shot_shards",
            3,
            "shot_shards_far",
            "reload_shards_0",
        ),
    ),
    (
        arms::LAUNCHER,
        g(
            "launcher",
            0.905,
            0.3503,
            0.0882,
            0.4133,
            0.0563,
            1.0,
            true,
            "shot_launcher",
            3,
            "shot_launcher_far",
            "reload_launcher_0",
        ),
    ),
    (
        arms::CANNON,
        g(
            "cannon",
            1.25,
            0.44,
            0.1085,
            0.4143,
            0.03,
            0.84,
            true,
            "shot_cannon",
            3,
            "shot_cannon_far",
            "reload_cannon_0",
        ),
    ),
];

pub fn gun(arm: u8) -> Option<&'static Gun> {
    GUNS.iter().find(|(a, _)| *a == arm).map(|(_, g)| g)
}

/// The gun whose sound a shot carrying `c` (an arm id, or a turret's
/// cause: `sim::arms::fired`) is heard with: a truck's minigun has the rifle's
/// row, and its own shot (`sound::events`).
pub fn heard_as(c: u16) -> Option<&'static Gun> {
    if c == sim::events::Cause::Minigun as u16 {
        return gun(arms::AR);
    }
    // A one-seater's bolts sound as the ion pistol's plasma.
    if c == sim::events::Cause::Bolts as u16 || c == sim::events::Cause::WingBolts as u16 {
        return gun(arms::ION_PISTOL);
    }
    (c < arms::COUNT as u16).then(|| gun(c as u8)).flatten()
}

/// Model axes onto a holder's: barrel (+Y) along its forward, top (+Z) up.
/// A body faces +X.
pub fn body_basis() -> Quat {
    Quat::from_mat3(&Mat3::from_cols(Vec3::Z, Vec3::X, Vec3::Y))
}

/// The same for a camera, which faces −Z.
pub fn view_basis() -> Quat {
    Quat::from_mat3(&Mat3::from_cols(Vec3::X, Vec3::NEG_Z, Vec3::Y))
}

/// Every model, asked for at startup, and fetched in its turn
/// (`stages.rs`).
#[derive(Resource)]
pub struct Models {
    /// Triple T's file, whole: its clips and, once it is in, its scene
    /// (`bodies::stand_up`). Never asked for by the scene's label as well:
    /// that reads the file twice, and the second read respawns every body
    /// already standing, and the gun in its hand with it.
    pub body: Handle<bevy::gltf::Gltf>,
    /// The hands in view (`hands.rs`).
    pub hand: Handle<Scene>,
    pub hand_left: Handle<Scene>,
    /// The right again, for a sword's hilt.
    pub hand_sword: Handle<Scene>,
    /// By arm id; index 0 (no gun) is unused.
    pub guns: Vec<Option<Handle<Scene>>>,
    pub rocket: Handle<Scene>,
    pub frag: Handle<Scene>,
    /// A vehicle's hull (`look/truck.rs`).
    pub truck: Handle<Scene>,
    /// A truck's minigun (`look/turret.rs`): its cradle and its barrels.
    pub turret: Handle<Scene>,
    pub turret_barrels: Handle<Scene>,
    /// The one-seaters (`look/craft.rs`).
    pub skimmer: Handle<Scene>,
    pub flier: Handle<Scene>,
    /// Gear on a body (`bodies.rs`), by its id; index 0 (no gear) is unused:
    /// a piece of headwear (`proto::HEADWEAR`), a left and a right boot
    /// (`proto::FOOTWEAR`).
    pub headwear: Vec<Option<Handle<Scene>>>,
    pub boots: Vec<Option<[Handle<Scene>; 2]>>,
}

/// Triple T's model.
pub const BODY: &str = "triple-t";

/// A left boot, a right boot: `Models::boots`' order.
pub const LEFT: usize = 0;
pub const RIGHT: usize = 1;

impl Models {
    /// Headwear `g`, none for no gear. Gear is fetched once it is asked for
    /// here: nobody else ever wears most of it.
    pub fn head_scene(&self, g: u8) -> Option<Handle<Scene>> {
        crate::asset_fetch::first(headwear_file(g));
        self.headwear.get(g as usize).cloned().flatten()
    }

    /// Footwear `g`'s boot for `side`, none for no gear.
    pub fn boot_scene(&self, g: u8, side: usize) -> Option<Handle<Scene>> {
        crate::asset_fetch::first(footwear_files(g));
        self.boots.get(g as usize)?.as_ref().map(|b| b[side].clone())
    }
}

/// Model `name`'s file.
pub fn file(name: &str) -> PathBuf {
    format!("models/{name}.glb").into()
}

/// Headwear `g`'s file, none for no gear.
pub fn headwear_file(g: u8) -> Option<PathBuf> {
    proto::HEADWEAR[1..]
        .get((g as usize).wrapping_sub(1))
        .map(|name| file(name))
}

/// Footwear `g`'s two, none for no gear.
pub fn footwear_files(g: u8) -> impl Iterator<Item = PathBuf> {
    let name = proto::FOOTWEAR[1..].get((g as usize).wrapping_sub(1));
    name.into_iter()
        .flat_map(|name| ["left", "right"].map(|side| file(&format!("{name}-{side}"))))
}

/// A model's file is a piece of gear's (`models/<name>.glb`, or its boots',
/// `<name>-left.glb` and `<name>-right.glb`).
pub fn is_gear_file(stem: &str) -> bool {
    let name = stem
        .strip_suffix("-left")
        .or_else(|| stem.strip_suffix("-right"))
        .unwrap_or(stem);
    proto::HEADWEAR[1..].contains(&name) || proto::FOOTWEAR[1..].contains(&name)
}

pub fn load(mut commands: Commands, assets: Res<AssetServer>) {
    let scene = |f: &str| assets.load(GltfAssetLabel::Scene(0).from_asset(file(f)));
    let mut guns = vec![None; arms::COUNT];
    for (arm, g) in &GUNS {
        guns[*arm as usize] = Some(scene(g.file));
    }
    commands.insert_resource(Models {
        body: assets.load(file(BODY)),
        hand: scene("hand"),
        hand_left: scene("hand-left"),
        hand_sword: scene("hand-sword"),
        guns,
        rocket: scene("rocket"),
        frag: scene("frag"),
        truck: scene("truck"),
        turret: scene("turret"),
        turret_barrels: scene("turret-barrels"),
        skimmer: scene("skimmer"),
        flier: scene("flier"),
        headwear: core::iter::once(None)
            .chain(proto::HEADWEAR[1..].iter().map(|name| Some(scene(name))))
            .collect(),
        boots: core::iter::once(None)
            .chain(
                proto::FOOTWEAR[1..]
                    .iter()
                    .map(|name| Some([scene(&format!("{name}-left")), scene(&format!("{name}-right"))])),
            )
            .collect(),
    });
}

/// The left wrist on a body's long gun, in the gun's holder's frame
/// (`bodies::HELD_AT`; metres, along the barrel, up, right). `Rifle_Hold_Loop`
/// is baked with it at [`WRIST_ON_AR`] for every gun (`tools/models/triple-t.py`).
/// This is `k` of the way along the barrel from there (0) to `g`'s own
/// fore-end (1), always at `g`'s own depth under its axis: the clip's arm is
/// nearly straight on the rifle, so a longer gun's hand goes as far up its
/// barrel as the arm reaches (`ik::furthest_in_reach`), and no further.
pub fn left_wrist(g: &Gun, k: f32) -> Vec3 {
    let ar: &Gun = match gun(arms::AR) {
        Some(ar) => ar,
        None => g,
    };
    let (along, down) = (
        fore_along(g) - fore_along(ar),
        (g.under * g.scale) - (ar.under * ar.scale),
    );
    WRIST_ON_AR + Vec3::new(along * k, -down, 0.0)
}

/// `tools/models/triple-t.py`'s `WRIST` (right, along, up) in the holder's
/// axes: where the clip puts the left wrist, which is on the rifle's fore-end.
pub const WRIST_ON_AR: Vec3 = Vec3::new(0.07, -0.09, -0.045);

/// How far up the barrel a body's other hand goes, most, metres: past it the
/// arm would be out straight.
pub const BODY_FORE_MAX_M: f32 = 0.3;

/// Where a long gun's fore-end is, metres up the barrel from the grip.
fn fore_along(g: &Gun) -> f32 {
    (g.height * (1.0 - g.grip) * g.scale * g.fore).min(BODY_FORE_MAX_M)
}

/// Where a posed gun's muzzle is, in its pivot's frame (for the flash and
/// the tracer's start).
#[derive(Component)]
pub struct Muzzle;

/// `arm`'s gun posed so its grip sits at the returned pivot's origin,
/// turned by `basis`, as a child of `parent`: `(pivot, scene)`. None for no
/// gun.
pub fn spawn_posed(
    commands: &mut Commands,
    models: &Models,
    arm: u8,
    basis: Quat,
    parent: Entity,
) -> Option<(Entity, Entity)> {
    let g = gun(arm)?;
    let scene = models.guns.get(arm as usize)?.clone()?;
    let pivot = commands
        .spawn((Transform::from_rotation(basis), Visibility::default(), ChildOf(parent)))
        .id();
    let scaler = commands
        .spawn((
            Transform::from_scale(Vec3::splat(g.scale)),
            Visibility::default(),
            ChildOf(pivot),
        ))
        .id();
    let scene = commands
        .spawn((
            SceneRoot(scene),
            Transform::from_xyz(0.0, -g.height * g.grip, 0.0),
            ChildOf(scaler),
        ))
        .id();
    commands.spawn((
        Muzzle,
        Transform::from_xyz(0.0, g.height * (1.0 - g.grip), g.rise),
        Visibility::default(),
        ChildOf(scaler),
    ));
    Some((pivot, scene))
}
