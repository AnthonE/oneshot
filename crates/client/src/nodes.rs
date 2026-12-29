//! Siege's machines (docs/DESIGN.md §18): the generators and the cores where
//! they stand, their rings on the ground, and the minions. Read off
//! `siege::Siege` and the snapshot; what a node does is the sim's
//! (`World::nodes_tick`).
//!
//! Made in pieces by rule (`tools/models/siege.py`, `models/siege/`), shared
//! by all eight nodes: a leg stands three times, a rib four. A node is whole
//! or a wreck, the same pieces lying otherwise. **Nothing here is solid** in
//! the sim, so a node stands open at a body's height and carries what matters
//! over its head.
//!
//! Two materials draw all of it, the steel (`siege_steel.wgsl`) and the light
//! (`siege_energy.wgsl`), and neither is written once made: how a node is
//! rides in each piece's `MeshTag` ([`steel`], [`energy`]), so one that is
//! quiet costs its cell's turn a frame and no upload.
//!
//! What a node looks like, from across the map: whole, its cell burns steady
//! in its side's colour; attacked, it beats, quicker as the overload climbs,
//! its cell sinking and its ring filling round; contested, it flickers and
//! the fill stands in bars; broken, it is dark, its cell gone and its head
//! down. A core's shield stands round it while it is shut.

use bevy::asset::RenderAssetUsages;
use bevy::gltf::GltfAssetLabel;
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::mesh::{Indices, MeshTag, MeshVertexBufferLayoutRef, PrimitiveTopology};
use bevy::pbr::{ExtendedMaterial, Material, MaterialExtension, MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, Face, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError,
};
use bevy::shader::ShaderRef;
use sim::consts::{MAX_MINIONS, MINION_SIDE, NODE_REACH, SIEGE_GENS, SIEGE_NODES, STEP};
use sim::geom::V3;
use sim::world::{World, NODE_CONTESTED, NODE_FALLING, NODE_QUIET, NODE_RISING};

use crate::look::prewarm::{SceneDone, Warming, WARM_FRAMES};
use crate::siege::Ring;

// ------------------------------------------------------------- the numbers

/// The generator's cell and the core's ball over their feet, metres
/// (`siege.py`), and the ball's radius: where they arc and burst from too
/// (`look/fx/siege.rs`).
pub(crate) const CELL_Y: f32 = 2.34;
pub(crate) const BALL_Y: f32 = 3.1;
pub(crate) const BALL_R: f32 = 0.6;
/// The core's shield: its half width and half height, and its middle over
/// the core's foot. It clears the ribs.
pub(crate) const SHIELD: Vec3 = Vec3::new(2.62, 3.05, 2.62);
pub(crate) const SHIELD_Y: f32 = 1.75;
/// The glow round a cell and round a core's ball, metres out.
const HALO_R: (f32, f32) = (1.15, 2.0);
/// The thread of light from a foot up to a cell: its radius, and from where
/// to where, metres.
const THREAD: (f32, f32, f32) = (0.055, 0.14, 1.70);
const CORE_THREAD: (f32, f32, f32) = (0.10, 0.16, 2.56);
/// The light it throws up while it is fought over, seen over the ground
/// between: how wide, how high, from how far up (a generator, a core).
const BEACON: (f32, f32, f32) = (0.34, 8.0, 3.15);
const CORE_BEACON: (f32, f32, f32) = (0.5, 11.0, 4.55);
/// How much wider its glow is at a pulse's top, a share for each step of
/// brightness over a quiet one's.
const HALO_BEAT: f32 = 0.22;

/// What a tag's 8 bits of glow run to (both shaders' `GLOW_MAX`).
const GLOW_MAX: f32 = 4.0;
/// How bright a quiet one burns; one being wound back; the dips and the tops
/// of a pulse; and of a contested one's flicker.
const GLOW: f32 = 1.0;
const GLOW_WOUND: (f32, f32) = (0.45, 0.8);
const PULSE: (f32, f32) = (0.5, 3.0);
const FLICKER: (f32, f32) = (0.12, 1.9);
/// Pulses a second as an overload begins, and as it ends; one wound back
/// breathes at `WOUND_HZ`, and a contested one is thrown about at `FLICKER_HZ`.
const PULSE_HZ: (f32, f32) = (1.0, 4.5);
const WOUND_HZ: f32 = 0.6;
const FLICKER_HZ: f32 = 17.0;
/// How fast a quiet cell turns, rad/s, and how much faster at full load.
const TURN: (f32, f32) = (0.7, 7.0);
/// How far a cell sinks by full load, how far it shudders, and how far a
/// core's split ring is pulled apart, metres.
const SINK_M: f32 = 0.13;
const SHUDDER_M: f32 = 0.022;
const PART_M: f32 = 0.16;
/// The split ring's tilt, radians, and how fast that goes round.
const TILT: (f32, f32) = (0.16, 0.5);
/// How fast what is drawn of an overload closes on the snapshot's, 1/s.
const LOAD_EASE: f32 = 6.0;

/// The ring on the ground: cuts round it, how far out its strips meet (the
/// first is the foot's edge), how far it lies over the ground, metres, and
/// how much further where that is steep (a share of the slope): the ground
/// is planes a metre and two across, and the ring's own cuts miss their
/// creases.
const RING_CUTS: usize = 144;
const RING_OUT: [f32; 13] = [
    0.95,
    1.3,
    1.65,
    2.0,
    2.35,
    2.7,
    3.05,
    3.35,
    3.55,
    3.72,
    3.86,
    NODE_REACH - 0.07,
    NODE_REACH + 0.03,
];
const CORE_RING_IN: f32 = 1.72;
const RING_LIFT: f32 = 0.035;
const RING_STEEP: f32 = 0.09;
/// Past this slope it is a step it lies across (a dais's edge), not a hill:
/// the ring is cut there, and goes on below.
const RING_STEP: f32 = 3.0;
/// A generator's foot lies along ground that rises or falls more than
/// `SLOPE_M` within `FOOT_M` of its middle, its legs as long as that wants;
/// from `LEVEL_Y` up it stands level whatever is under it.
const SLOPE_M: f32 = 0.05;
const FOOT_M: f32 = 1.4;
const LEVEL_Y: (f32, f32) = (0.3, 1.7);
/// A roof is looked for this far up.
const ROOF_M: f32 = 30.0;
/// A plate of a shell is a cell of an icosahedron cut this fine: the
/// shield's, the ball's.
const SHIELD_CUT: usize = 6;
const BALL_CUT: usize = 3;

/// Each side's paint, linear, and its light, HDR: red's, blue's. A light's
/// strongest colour is let past white and its others kept low, or the tone
/// curve bleaches it.
const PAINT: [Vec4; 2] = [Vec4::new(0.58, 0.020, 0.015, 1.0), Vec4::new(0.022, 0.15, 0.82, 1.0)];
const LIGHT: [Vec4; 2] = [Vec4::new(2.3, 0.16, 0.09, 1.0), Vec4::new(0.12, 0.62, 2.7, 1.0)];
/// The energy's: in its depths, in its body, in its heart.
const DEEP: [Vec4; 2] = [Vec4::new(0.20, 0.004, 0.004, 1.0), Vec4::new(0.004, 0.03, 0.26, 1.0)];
const MID: [Vec4; 2] = [Vec4::new(1.45, 0.07, 0.035, 1.0), Vec4::new(0.05, 0.34, 1.75, 1.0)];
const HOT: [Vec4; 2] = [Vec4::new(3.0, 1.15, 0.65, 1.0), Vec4::new(0.8, 1.9, 3.4, 1.0)];
/// What the map lays on them, linear, and how much: a canyon's dust, snow.
const DUST: Vec4 = Vec4::new(0.24, 0.125, 0.07, 0.9);
const DUST_SNOW: Vec4 = Vec4::new(0.72, 0.78, 0.86, 1.0);

// ----------------------------------------------------------- the materials

/// The steel's uniform; each lane is named in `siege_steel.wgsl`.
#[derive(Clone, Copy, Debug, PartialEq, ShaderType)]
pub struct SteelParams {
    paint: [Vec4; 2],
    light: [Vec4; 2],
    dust: Vec4,
}

/// Everything here that is not light: one material, over the standard one.
#[derive(Asset, AsBindGroup, TypePath, Clone, Debug)]
pub struct Steel {
    #[uniform(100)]
    params: SteelParams,
}

pub type SteelMaterial = ExtendedMaterial<StandardMaterial, Steel>;

impl MaterialExtension for Steel {
    fn fragment_shader() -> ShaderRef {
        "shaders/siege_steel.wgsl".into()
    }
    /// Forward only: this client never runs deferred.
    fn deferred_fragment_shader() -> ShaderRef {
        ShaderRef::Default
    }
}

/// The light's uniform; each lane is named in `siege_energy.wgsl`.
#[derive(Clone, Copy, Debug, PartialEq, ShaderType)]
pub struct EnergyParams {
    deep: [Vec4; 2],
    mid: [Vec4; 2],
    hot: [Vec4; 2],
}

/// How a thing of light is laid over the frame: solid, over it from both its
/// sides, over it by its far side alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Laid {
    Solid,
    Both,
    Far,
}

/// Their light: the cells, the balls, the shields, the rings, the glow.
#[derive(Asset, AsBindGroup, TypePath, Clone, Debug)]
#[bind_group_data(Laid)]
pub struct Energy {
    #[uniform(0)]
    params: EnergyParams,
    laid: Laid,
}

impl From<&Energy> for Laid {
    fn from(e: &Energy) -> Laid {
        e.laid
    }
}

impl Material for Energy {
    fn vertex_shader() -> ShaderRef {
        "shaders/siege_energy.wgsl".into()
    }

    fn fragment_shader() -> ShaderRef {
        "shaders/siege_energy.wgsl".into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        match self.laid {
            Laid::Solid => AlphaMode::Opaque,
            _ => AlphaMode::Premultiplied,
        }
    }

    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }

    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = match key.bind_group_data {
            Laid::Solid => Some(Face::Back),
            Laid::Both => None,
            Laid::Far => Some(Face::Front),
        };
        Ok(())
    }
}

/// The part of the light a piece is (`siege_energy.wgsl`'s, in its order).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Cell,
    Ball,
    Shield,
    Ring,
    Halo,
    Thread,
    Beacon,
}

/// Which machine a piece of steel is on, for what its cell lights.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Machine {
    Minion,
    Gen,
    Core,
}

fn eighth(x: f32) -> u32 {
    (x.clamp(0.0, 1.0) * 255.0).round() as u32
}

/// A piece of steel's tag: its side, whether it is a wreck, its machine,
/// whether it stands under a roof (no snow lies on it), how bright its lights
/// burn.
fn steel(side: u8, broken: bool, on: Machine, roofed: bool, glow: f32) -> MeshTag {
    MeshTag(
        (side as u32 & 1)
            | (broken as u32) << 1
            | (on as u32) << 2
            | (roofed as u32) << 4
            | eighth(glow / GLOW_MAX) << 8,
    )
}

/// A piece of light's: its side, broken, shut behind a shield, its part, how
/// bright, how far overloaded and by whom held.
fn energy(r: &Ring, part: Part, glow: f32, load: f32) -> MeshTag {
    MeshTag(
        (r.side as u32 & 1)
            | (r.broken as u32) << 1
            | (r.shielded as u32) << 2
            | (part as u32) << 4
            | eighth(glow / GLOW_MAX) << 8
            | eighth(load) << 16
            | (r.held as u32 & 3) << 24,
    )
}

pub fn plugin(app: &mut App) {
    app.add_plugins((
        MaterialPlugin::<SteelMaterial>::default(),
        MaterialPlugin::<Energy>::default(),
    ))
    .init_resource::<Nodes>()
    .init_resource::<Minions>()
    .add_systems(Startup, kit);
}

// --------------------------------------------------------------- the pieces

/// The files, by [`Kit::files`]'s order.
const FILES: [&str; 11] = [
    "gen_leg",
    "gen_body",
    "gen_head",
    "gen_cell",
    "gen_shards",
    "core_rib",
    "core_body",
    "core_crown",
    "core_half",
    "core_husk",
    "minion",
];
const GEN_LEG: usize = 0;
const GEN_BODY: usize = 1;
const GEN_HEAD: usize = 2;
const GEN_CELL: usize = 3;
const GEN_SHARDS: usize = 4;
const CORE_RIB: usize = 5;
const CORE_BODY: usize = 6;
const CORE_CROWN: usize = 7;
const CORE_HALF: usize = 8;
const CORE_HUSK: usize = 9;
const MINION: usize = 10;

fn path(name: &str) -> String {
    format!("models/siege/{name}.glb")
}

/// Every file a Siege match draws from, its map aside (`stages.rs`).
pub fn files() -> impl Iterator<Item = std::path::PathBuf> {
    FILES.iter().map(|n| path(n).into())
}

/// The meshes and materials every node and minion shares.
#[derive(Resource)]
pub struct Kit {
    files: Vec<Handle<Mesh>>,
    ball: Handle<Mesh>,
    shield: Handle<Mesh>,
    halo: Handle<Mesh>,
    thread: Handle<Mesh>,
    steel: Handle<SteelMaterial>,
    solid: Handle<Energy>,
    over: Handle<Energy>,
    far: Handle<Energy>,
}

fn kit(
    mut commands: Commands,
    server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut steels: ResMut<Assets<SteelMaterial>>,
    mut energies: ResMut<Assets<Energy>>,
) {
    let mut light = |laid| {
        energies.add(Energy {
            params: EnergyParams {
                deep: DEEP,
                mid: MID,
                hot: HOT,
            },
            laid,
        })
    };
    let (solid, over, far) = (light(Laid::Solid), light(Laid::Both), light(Laid::Far));
    commands.insert_resource(Kit {
        files: FILES
            .iter()
            .map(|n| server.load(GltfAssetLabel::Primitive { mesh: 0, primitive: 0 }.from_asset(path(n))))
            .collect(),
        ball: meshes.add(plated(BALL_CUT)),
        shield: meshes.add(plated(SHIELD_CUT)),
        halo: meshes.add(Sphere::new(1.0).mesh().ico(3).expect("a small icosphere")),
        thread: meshes.add(Cylinder::new(1.0, 1.0).mesh().resolution(12).without_caps()),
        steel: steels.add(SteelMaterial {
            base: StandardMaterial {
                reflectance: crate::look::fresnel::DIELECTRIC,
                ..default()
            },
            extension: Steel {
                params: SteelParams {
                    paint: PAINT,
                    light: LIGHT,
                    dust: DUST,
                },
            },
        }),
        solid,
        over,
        far,
    });
}

/// A unit sphere cut into the plates of an icosahedron whose edges are cut
/// `n` ways: 12 pentagons and the rest hexagons. A corner's UV is how far in
/// from its plate's edge it is, and the plate's own number.
fn plated(n: usize) -> Mesh {
    // The plates' middles, and the triangles between them.
    let g = (1.0 + 5f32.sqrt()) / 2.0;
    let mut corners = Vec::with_capacity(12);
    for a in [-1.0, 1.0] {
        for b in [-g, g] {
            corners.extend([Vec3::new(0.0, a, b), Vec3::new(a, b, 0.0), Vec3::new(b, 0.0, a)]);
        }
    }
    // Its edges are 2 long; the next nearest corners are further.
    let edge = |a: Vec3, b: Vec3| a.distance(b) < 2.1;
    let mut mids: Vec<Vec3> = Vec::new();
    let mut tris: Vec<[usize; 3]> = Vec::new();
    for (i, &a) in corners.iter().enumerate() {
        for (j, &b) in corners.iter().enumerate().skip(i + 1) {
            for &c in corners.iter().skip(j + 1) {
                if !(edge(a, b) && edge(b, c) && edge(a, c)) {
                    continue;
                }
                let mut at = |u: usize, v: usize| {
                    let p = (a * u as f32 + b * v as f32 + c * (n - u - v) as f32).normalize();
                    mids.iter().position(|q| q.distance(p) < 1e-3).unwrap_or_else(|| {
                        mids.push(p);
                        mids.len() - 1
                    })
                };
                for u in 0..n {
                    for v in 0..n - u {
                        let (p, q, r) = (at(u, v), at(u + 1, v), at(u, v + 1));
                        tris.push([p, q, r]);
                        if u + v + 2 <= n {
                            tris.push([q, at(u + 1, v + 1), r]);
                        }
                    }
                }
            }
        }
    }
    // Between two plates, a seam from one triangle's middle to the next's.
    let mut seams: std::collections::BTreeMap<(usize, usize), Vec<Vec3>> = Default::default();
    for t in &tris {
        let g = t.iter().map(|&i| mids[i]).sum::<Vec3>().normalize();
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            seams.entry((a.min(b), a.max(b))).or_default().push(g);
        }
    }
    let mut own = 0x2545_f491u32;
    let ids: Vec<f32> = mids
        .iter()
        .map(|_| {
            own ^= own << 13;
            own ^= own >> 17;
            own ^= own << 5;
            (own >> 8) as f32 / (1u32 << 24) as f32
        })
        .collect();
    let (mut pos, mut uv) = (Vec::new(), Vec::new());
    for ((a, b), ends) in &seams {
        let &[p, q] = &ends[..] else { continue };
        for &m in [a, b] {
            let mid = mids[m];
            // Out of the sphere, whichever way round its seam came.
            let (p, q) = if (p - mid).cross(q - mid).dot(mid) > 0.0 {
                (p, q)
            } else {
                (q, p)
            };
            pos.extend([mid, p, q].map(|v| v.to_array()));
            uv.extend([[1.0, ids[m]], [0.0, ids[m]], [0.0, ids[m]]]);
        }
    }
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, pos.clone())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
}

/// How far what there is to stand on lies over `foot`, by how far from it.
fn under(map: &sim::map::Map, foot: V3) -> impl Fn(f32, f32) -> f32 + '_ {
    move |x, z| map.floor(foot.x + x, foot.z + z, 0.0, foot.y + STEP) - foot.y
}

/// A generator's legs and foot as one mesh, laid along the ground under it:
/// none where that is level enough for the shared ones.
fn on_a_slope(map: &sim::map::Map, foot: V3, leg: &Mesh, body: &Mesh) -> Option<Mesh> {
    use bevy::mesh::VertexAttributeValues::Float32x3;
    let ground = under(map, foot);
    let steep = (0..24).any(|i| {
        let (s, c) = (i as f32 / 24.0 * std::f32::consts::TAU).sin_cos();
        ground(FOOT_M * s, FOOT_M * c).abs() > SLOPE_M
    });
    if !steep {
        return None;
    }
    let mut m = body.clone();
    for k in 0..3 {
        m.merge(&leg.clone().transformed_by(round(120.0 * k as f32))).ok()?;
    }
    let Some(Float32x3(mut pos)) = m.remove_attribute(Mesh::ATTRIBUTE_POSITION) else {
        return None;
    };
    let Some(Float32x3(mut nrm)) = m.remove_attribute(Mesh::ATTRIBUTE_NORMAL) else {
        return None;
    };
    for (p, n) in pos.iter_mut().zip(&mut nrm) {
        let k = ((p[1] - LEVEL_Y.0) / (LEVEL_Y.1 - LEVEL_Y.0)).clamp(0.0, 1.0);
        let k = 1.0 - k * k * (3.0 - 2.0 * k);
        let h = ground(p[0], p[2]);
        let (dx, dz) = (ground(p[0] + 0.1, p[2]) - h, ground(p[0], p[2] + 0.1) - h);
        *n = Vec3::new(n[0] - n[1] * k * dx * 10.0, n[1], n[2] - n[1] * k * dz * 10.0)
            .normalize_or(Vec3::Y)
            .to_array();
        p[1] += h * k;
    }
    m.insert_attribute(Mesh::ATTRIBUTE_POSITION, pos);
    m.insert_attribute(Mesh::ATTRIBUTE_NORMAL, nrm);
    Some(m)
}

/// A ring's mesh about `foot`, laid on what is there to stand on: strips
/// from its foot's edge out past its reach, each corner's UV how far round it
/// is and how far out, metres.
fn ring_mesh(map: &sim::map::Map, foot: V3, core: bool) -> Mesh {
    let ground = under(map, foot);
    let (mut pos, mut nrm, mut uv, mut idx) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let rows = RING_OUT.len();
    for i in 0..=RING_CUTS {
        let a = i as f32 / RING_CUTS as f32;
        let (s, c) = (a * std::f32::consts::TAU).sin_cos();
        for r in RING_OUT {
            let r = if core { r.max(CORE_RING_IN) } else { r };
            let (x, z) = (r * s, -r * c);
            let y = ground(x, z);
            // Along the ring and out from it, whichever is steeper.
            let out = (ground(x * 1.03, z * 1.03) - y).abs() / (r * 0.03);
            let on = (ground(x - z * 0.03, z + x * 0.03) - y).abs() / (r * 0.03);
            let slope = Some(out.max(on)).filter(|s| *s < RING_STEP).unwrap_or(0.0);
            pos.push([x, y + RING_LIFT + RING_STEEP * slope, z]);
            nrm.push([0.0, 1.0, 0.0]);
            uv.push([a, r]);
        }
    }
    for i in 0..RING_CUTS {
        for j in 0..rows - 1 {
            let a = (i * rows + j) as u32;
            let (b, c) = (a + 1, a + rows as u32);
            for t in [[a, b, c], [b, c + 1, c]] {
                let at: [Vec3; 3] = t.map(|i| Vec3::from(pos[i as usize]));
                let n = (at[1] - at[0]).cross(at[2] - at[0]).normalize_or(Vec3::Y);
                if n.with_y(0.0).length() < n.y.abs() * RING_STEP {
                    idx.extend(t);
                }
            }
        }
    }
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, nrm)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
        .with_inserted_indices(Indices::U32(idx))
}

/// How a rigid piece of a node lies while it is whole, and once it is a
/// wreck: not drawn where it has no place.
struct Piece {
    mesh: usize,
    whole: Option<Transform>,
    wreck: Option<Transform>,
}

/// Turned `deg` about `axis` through `at`, then moved by `to` (`siege.py`'s
/// `_hang`, in the game's axes).
fn fallen(at: Vec3, axis: Vec3, deg: f32, to: Vec3) -> Transform {
    let q = Quat::from_axis_angle(axis.normalize(), deg.to_radians());
    Transform::from_translation(to + at - q * at).with_rotation(q)
}

fn round(deg: f32) -> Transform {
    Transform::from_rotation(Quat::from_rotation_y(deg.to_radians()))
}

/// A generator's: its head slumped over its second leg once it is broken,
/// what is left of its cell standing in the lower collar.
fn gen_pieces() -> Vec<Piece> {
    let still = |mesh, at: Transform| Piece {
        mesh,
        whole: Some(at),
        wreck: Some(at),
    };
    let slump = fallen(Vec3::Y * 2.8, Vec3::NEG_Z, 58.0, Vec3::new(0.36, -0.27, 0.0));
    let mut p: Vec<Piece> = (0..3).map(|k| still(GEN_LEG, round(120.0 * k as f32))).collect();
    p.push(still(GEN_BODY, Transform::IDENTITY));
    p.push(Piece {
        mesh: GEN_HEAD,
        whole: Some(Transform::IDENTITY),
        wreck: Some(round(120.0) * slump * round(-120.0)),
    });
    p.push(Piece {
        mesh: GEN_SHARDS,
        whole: None,
        wreck: Some(Transform::IDENTITY),
    });
    p
}

/// A core's: two of its ribs leaned out once it is broken, its crown down
/// between them on the ball's burst bowl, its split ring thrown.
fn core_pieces() -> Vec<Piece> {
    let lean = |deg| fallen(Vec3::new(1.9, 0.1, 0.0), Vec3::NEG_Z, deg, Vec3::ZERO);
    let mut p: Vec<Piece> = [0.0, 15.0, 0.0, 7.0]
        .iter()
        .enumerate()
        .map(|(k, &deg)| {
            let at = round(90.0 * k as f32);
            Piece {
                mesh: CORE_RIB,
                whole: Some(at),
                wreck: Some(at * lean(deg)),
            }
        })
        .collect();
    p.push(Piece {
        mesh: CORE_BODY,
        whole: Some(Transform::IDENTITY),
        wreck: Some(Transform::IDENTITY),
    });
    p.push(Piece {
        mesh: CORE_CROWN,
        whole: Some(Transform::IDENTITY),
        wreck: Some(fallen(Vec3::Y * 4.2, Vec3::X, 38.0, Vec3::new(0.0, -0.62, -0.25))),
    });
    p.push(Piece {
        mesh: CORE_HUSK,
        whole: None,
        wreck: Some(Transform::IDENTITY),
    });
    p
}

/// Where a broken core's split ring lies, a half each.
fn thrown(k: usize) -> Transform {
    if k == 0 {
        fallen(Vec3::ZERO, Vec3::new(0.2, 0.0, -1.0), 14.0, Vec3::new(1.15, 0.42, -0.9))
    } else {
        fallen(Vec3::ZERO, Vec3::new(1.0, 0.0, -0.4), 62.0, Vec3::new(-0.2, 0.75, 1.35))
    }
}

/// What lies about a cell and moves with how its node is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mover {
    /// The cell, or the core's ball.
    Cell,
    /// Half of the core's split ring.
    Half(usize),
    Halo,
    Thread,
    Beacon,
    Shield,
    Ring,
}

/// One node: its rigid pieces, what moves on it, and how it is drawn as.
struct One {
    foot: Vec3,
    core: bool,
    roofed: bool,
    pieces: Vec<(Entity, Piece)>,
    movers: Vec<(Entity, Mover)>,
    /// Whether its pieces lie as a wreck's (none yet: not placed).
    laid: Option<bool>,
    /// Its overload, eased; its pulse's and its cell's turns so far, cycles
    /// and radians.
    load: f32,
    beat: f32,
    turn: f32,
}

#[derive(Resource, Default)]
pub struct Nodes {
    /// The level they were made with (`Built`): two Siege matches running are
    /// both on welcome 1.
    built: crate::Built,
    ones: Vec<One>,
    /// Its files were in: its generators' feet laid, its pipelines warmed.
    ready: bool,
}

/// What a node's state reads as: whether its core's shield is up, from its
/// side's generators (all broken) or sudden death (the clock out while
/// playing), as the sim's `World::core_open`.
pub fn shielded(snap: &proto::Snapshot, n: usize) -> bool {
    if !World::is_core(n) {
        return false;
    }
    let first = World::node_side(n) * (SIEGE_GENS + 1);
    let gens_down = snap.nodes()[first..first + SIEGE_GENS].iter().all(|g| g.broken);
    let sudden = snap.phase == sim::world::Phase::Playing as u8 && snap.clock == 0;
    !(gens_down || sudden)
}

fn v3(p: V3) -> Vec3 {
    Vec3::new(p.x, p.y, p.z)
}

impl One {
    fn spawn(commands: &mut Commands, meshes: &mut Assets<Mesh>, kit: &Kit, map: &sim::map::Map, ring: &Ring) -> One {
        let foot = v3(ring.at);
        let core = ring.core;
        let on = if core { Machine::Core } else { Machine::Gen };
        let over = ring.at + V3::new(0.0, 1.0, 0.0);
        let roofed = map.ray(over, V3::new(0.0, 1.0, 0.0), ROOF_M) < ROOF_M;
        let root = commands
            .spawn((
                crate::level::LevelPart,
                Transform::from_translation(foot),
                Visibility::default(),
            ))
            .id();
        let pieces = if core { core_pieces() } else { gen_pieces() }
            .into_iter()
            .map(|p| {
                let e = commands
                    .spawn((
                        Mesh3d(kit.files[p.mesh].clone()),
                        MeshMaterial3d(kit.steel.clone()),
                        steel(ring.side, false, on, roofed, GLOW),
                        Transform::default(),
                        Visibility::Hidden,
                        ChildOf(root),
                    ))
                    .id();
                (e, p)
            })
            .collect();
        let mut light = |mesh: &Handle<Mesh>, mat: &Handle<Energy>, at: Transform, part: Part, m: Mover| {
            let e = commands
                .spawn((
                    Mesh3d(mesh.clone()),
                    MeshMaterial3d(mat.clone()),
                    energy(ring, part, GLOW, 0.0),
                    at,
                    Visibility::Inherited,
                    NotShadowCaster,
                    NotShadowReceiver,
                    ChildOf(root),
                ))
                .id();
            (e, m)
        };
        let (cell_y, halo, thread, beacon) = if core {
            (BALL_Y, HALO_R.1, CORE_THREAD, CORE_BEACON)
        } else {
            (CELL_Y, HALO_R.0, THREAD, BEACON)
        };
        let up = Transform::from_xyz(0.0, cell_y, 0.0);
        let mut movers = vec![
            if core {
                let at = up.with_scale(Vec3::splat(BALL_R));
                light(&kit.ball, &kit.solid, at, Part::Ball, Mover::Cell)
            } else {
                light(&kit.files[GEN_CELL], &kit.solid, up, Part::Cell, Mover::Cell)
            },
            light(
                &kit.halo,
                &kit.far,
                up.with_scale(Vec3::splat(halo)),
                Part::Halo,
                Mover::Halo,
            ),
            light(
                &kit.thread,
                &kit.over,
                Transform::from_xyz(0.0, (thread.1 + thread.2) / 2.0, 0.0).with_scale(Vec3::new(
                    thread.0,
                    thread.2 - thread.1,
                    thread.0,
                )),
                Part::Thread,
                Mover::Thread,
            ),
            light(
                &kit.thread,
                &kit.over,
                Transform::from_xyz(0.0, beacon.2 + beacon.1 / 2.0, 0.0)
                    .with_scale(Vec3::new(beacon.0, beacon.1, beacon.0)),
                Part::Beacon,
                Mover::Beacon,
            ),
            light(
                &meshes.add(ring_mesh(map, ring.at, core)),
                &kit.over,
                Transform::default(),
                Part::Ring,
                Mover::Ring,
            ),
        ];
        if core {
            let at = Transform::from_xyz(0.0, SHIELD_Y, 0.0).with_scale(SHIELD);
            movers.push(light(&kit.shield, &kit.over, at, Part::Shield, Mover::Shield));
            for k in 0..2 {
                let e = commands
                    .spawn((
                        Mesh3d(kit.files[CORE_HALF].clone()),
                        MeshMaterial3d(kit.steel.clone()),
                        steel(ring.side, false, Machine::Minion, roofed, GLOW),
                        Transform::default(),
                        Visibility::Inherited,
                        ChildOf(root),
                    ))
                    .id();
                movers.push((e, Mover::Half(k)));
            }
        }
        One {
            foot,
            core,
            roofed,
            pieces,
            movers,
            laid: None,
            load: ring.load,
            beat: 0.0,
            // No two turn together.
            turn: foot.x + foot.z,
        }
    }

    /// Its foot and legs, as `mesh`, in place of the shared ones.
    fn stand_on(&mut self, commands: &mut Commands, mesh: Handle<Mesh>) {
        self.pieces.retain(|(e, p)| {
            if p.mesh == GEN_LEG {
                commands.entity(*e).despawn();
            } else if p.mesh == GEN_BODY {
                commands.entity(*e).insert(Mesh3d(mesh.clone()));
            }
            p.mesh != GEN_LEG
        });
    }

    /// How bright it burns now, from how it is (`ring`), `dt` on.
    fn burn(&mut self, ring: &Ring, t: f32, dt: f32) -> f32 {
        if ring.broken {
            return 0.0;
        }
        let lerp = |(a, b): (f32, f32), k: f32| a + (b - a) * k;
        let hz = match ring.held {
            NODE_RISING => lerp(PULSE_HZ, self.load),
            NODE_FALLING => WOUND_HZ,
            _ => 0.0,
        };
        // Its phase is carried, so a pulse that quickens never jumps; from
        // the top of one, so an attack begins on a flash.
        self.beat = if hz > 0.0 { (self.beat + dt * hz).fract() } else { 0.0 };
        let wave = 0.5 + 0.5 * (self.beat * std::f32::consts::TAU).cos();
        match ring.held {
            // Up at once and dying away: a heart, not a tide.
            NODE_RISING => lerp(PULSE, wave * wave),
            NODE_CONTESTED => {
                let k = (t * FLICKER_HZ).floor();
                let n = (k * 12.9898 + self.foot.x).sin() * 43_758.547;
                lerp(FLICKER, n - n.floor())
            }
            NODE_FALLING => lerp(GLOW_WOUND, wave),
            _ => GLOW,
        }
    }
}

type Drawn = (
    &'static mut Transform,
    &'static mut Visibility,
    Option<&'static mut MeshTag>,
);

/// Makes the nodes with the level, and draws them as they are.
#[allow(clippy::too_many_arguments)]
pub fn draw(
    link: NonSend<crate::LinkRes>,
    siege: Res<crate::siege::Siege>,
    posed: Option<Res<crate::pose::Pose>>,
    (kit, mood): (Option<Res<Kit>>, Res<crate::look::mood::MoodNow>),
    mut nodes: ResMut<Nodes>,
    mut commands: Commands,
    (mut meshes, mut steels): (ResMut<Assets<Mesh>>, ResMut<Assets<SteelMaterial>>),
    mut drawn: Query<Drawn>,
    eye: Query<Entity, With<crate::Eye>>,
    time: Res<Time>,
    (gen, level): (Option<Res<crate::front::LinkGen>>, Res<crate::Built>),
) {
    let s = link.0.session();
    let (Some(kit), true) = (kit, s.ready && level.is(gen.as_deref(), s.welcomes)) else {
        return;
    };
    let map = &s.core.map;
    let rings = match posed.as_ref().and_then(|p| p.2.siege.as_ref()) {
        Some(x) => x.rings(map),
        None if siege.on => siege.rings,
        None => return,
    };
    let nodes = &mut *nodes;
    if nodes.built != *level {
        // The level's parts go with the level (`level::build`).
        nodes.built = *level;
        nodes.ready = false;
        let dust = if mood.mood.snow { DUST_SNOW } else { DUST };
        if steels.get(&kit.steel).is_some_and(|m| m.extension.params.dust != dust) {
            if let Some(m) = steels.get_mut(&kit.steel) {
                m.extension.params.dust = dust;
            }
        }
        nodes.ones = rings
            .iter()
            .map(|r| One::spawn(&mut commands, &mut meshes, &kit, map, r))
            .collect();
        return;
    }
    if !nodes.ready && kit.files.iter().all(|h| meshes.get(h).is_some()) {
        nodes.ready = true;
        if let Ok(eye) = eye.single() {
            warm(&mut commands, &kit, eye);
        }
        for (one, r) in nodes.ones.iter_mut().zip(&rings).filter(|(o, _)| !o.core) {
            let laid = match (meshes.get(&kit.files[GEN_LEG]), meshes.get(&kit.files[GEN_BODY])) {
                (Some(leg), Some(body)) => on_a_slope(map, r.at, leg, body),
                _ => None,
            };
            if let Some(m) = laid {
                one.stand_on(&mut commands, meshes.add(m));
            }
        }
        return;
    }
    let (t, dt) = (time.elapsed_secs(), time.delta_secs());
    for (one, r) in nodes.ones.iter_mut().zip(&rings) {
        one.load += (r.load - one.load) * (1.0 - (-LOAD_EASE * dt).exp());
        if (r.load - one.load).abs() < 0.002 {
            one.load = r.load;
        }
        let glow = one.burn(r, t, dt);
        let strained = matches!(r.held, NODE_RISING | NODE_CONTESTED) && !r.broken;
        let on = if one.core { Machine::Core } else { Machine::Gen };
        let tag = steel(r.side, r.broken, on, one.roofed, glow);
        for (e, p) in &one.pieces {
            let Ok((mut tr, mut vis, held)) = drawn.get_mut(*e) else {
                continue;
            };
            if let Some(mut h) = held {
                h.set_if_neq(MeshTag(tag.0));
            }
            if one.laid == Some(r.broken) {
                continue;
            }
            let at = if r.broken { p.wreck } else { p.whole };
            vis.set_if_neq(shown(at.is_some()));
            if let Some(at) = at {
                *tr = at;
            }
        }
        // Its cell: turning, sunk and shaken by what is done to it.
        one.turn = (one.turn + dt * (TURN.0 + TURN.1 * one.load * one.load)) % (std::f32::consts::TAU * 100.0);
        let shake = if strained {
            let k = SHUDDER_M * (0.3 + one.load);
            Vec3::new((t * 61.0).sin(), (t * 47.0).sin() * 0.6, (t * 53.0).cos()) * k
        } else {
            Vec3::ZERO
        };
        let cell_y = if one.core { BALL_Y } else { CELL_Y };
        let cell = Vec3::Y * (cell_y - SINK_M * one.load) + shake;
        for (e, m) in &one.movers {
            let Ok((mut tr, mut vis, held)) = drawn.get_mut(*e) else {
                continue;
            };
            let (there, tag) = match m {
                Mover::Cell => {
                    let part = if one.core { Part::Ball } else { Part::Cell };
                    (!r.broken, energy(r, part, glow, one.load))
                }
                Mover::Half(_) => (true, steel(r.side, r.broken, Machine::Minion, one.roofed, glow)),
                Mover::Halo => (!r.broken, energy(r, Part::Halo, glow, one.load)),
                Mover::Thread => (!r.broken, energy(r, Part::Thread, glow, one.load)),
                Mover::Beacon => (strained, energy(r, Part::Beacon, glow, one.load)),
                Mover::Shield => (r.shielded && !r.broken, energy(r, Part::Shield, glow, one.load)),
                Mover::Ring => (true, energy(r, Part::Ring, glow, one.load)),
            };
            vis.set_if_neq(shown(there));
            if !there {
                continue;
            }
            if let Some(mut h) = held {
                h.set_if_neq(tag);
            }
            match m {
                Mover::Cell => {
                    tr.translation = cell;
                    tr.rotation = Quat::from_rotation_y(one.turn);
                }
                Mover::Halo => {
                    let wide = if one.core { HALO_R.1 } else { HALO_R.0 };
                    let wide = Vec3::splat(wide * (1.0 + HALO_BEAT * (glow - GLOW).max(0.0)));
                    if tr.translation != cell || tr.scale != wide {
                        (tr.translation, tr.scale) = (cell, wide);
                    }
                }
                Mover::Half(k) if r.broken => {
                    if one.laid != Some(true) {
                        *tr = thrown(*k);
                    }
                }
                Mover::Half(k) => {
                    // Against the ball's turn, tipped, its tip going round.
                    let tip = one.turn * TILT.1;
                    let axis = Vec3::new(tip.cos(), 0.0, tip.sin());
                    let q = Quat::from_axis_angle(axis, TILT.0)
                        * Quat::from_rotation_y(-one.turn * 0.6 + *k as f32 * std::f32::consts::PI);
                    tr.rotation = q;
                    tr.translation = cell + q * Vec3::X * (PART_M * one.load);
                }
                _ => {}
            }
        }
        one.laid = Some(r.broken);
    }
}

fn shown(yes: bool) -> Visibility {
    if yes {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    }
}

/// Draws each kind of piece once too small to see, so no pipeline is built
/// in a fight (`prewarm.rs`).
fn warm(commands: &mut Commands, kit: &Kit, eye: Entity) {
    let at = Transform::from_xyz(0.0, 0.0, -0.5).with_scale(Vec3::splat(2e-6));
    commands.entity(eye).with_child((
        Warming(WARM_FRAMES),
        SceneDone,
        Mesh3d(kit.files[MINION].clone()),
        MeshMaterial3d(kit.steel.clone()),
        MeshTag(0),
        at,
    ));
    for (mesh, mat) in [
        (&kit.files[GEN_CELL], &kit.solid),
        (&kit.ball, &kit.solid),
        (&kit.shield, &kit.over),
        (&kit.halo, &kit.far),
    ] {
        commands.entity(eye).with_child((
            Warming(WARM_FRAMES),
            SceneDone,
            Mesh3d(mesh.clone()),
            MeshMaterial3d(mat.clone()),
            MeshTag(0),
            at,
        ));
    }
}

// -------------------------------------------------------------- the minions

/// How fast a drawn minion closes on where the snapshot puts it (1/s), and
/// past how far it is put there at once.
const MINION_EASE: f32 = 14.0;
const MINION_SNAP_M: f32 = 4.0;
/// It hovers: how far it rides up and down (metres, cycles a second), and
/// how far it leans into its going (radians a metre a second, and at most:
/// more would carry its top out of what a round must meet to hit it), about
/// a point this far up.
const BOB: (f32, f32) = (0.028, 0.45);
const LEAN: (f32, f32) = (0.022, 0.085);
const LEAN_Y: f32 = 0.8;
/// How fast its lean follows (1/s), and how bright its lights burn.
const LEAN_EASE: f32 = 5.0;
const MINION_GLOW: f32 = 1.3;

/// The minions' bodies, one a slot, made with the level.
#[derive(Resource, Default)]
pub struct Minions {
    built: crate::Built,
    bodies: Vec<Body>,
}

/// A drawn one: where its feet are drawn, which way it faces, its lean ahead
/// and to its right.
struct Body {
    e: Entity,
    at: Vec3,
    face: Quat,
    lean: Vec2,
}

#[allow(clippy::too_many_arguments)]
pub fn draw_minions(
    link: NonSend<crate::LinkRes>,
    siege: Res<crate::siege::Siege>,
    posed: Option<Res<crate::pose::Pose>>,
    kit: Option<Res<Kit>>,
    mut minions: ResMut<Minions>,
    mut commands: Commands,
    mut placed: Query<(&mut Transform, &mut Visibility)>,
    time: Res<Time>,
    (gen, level): (Option<Res<crate::front::LinkGen>>, Res<crate::Built>),
) {
    let s = link.0.session();
    let (Some(kit), true) = (kit, s.ready && level.is(gen.as_deref(), s.welcomes)) else {
        return;
    };
    let stood = posed.as_ref().and_then(|p| p.2.siege.as_ref());
    if !siege.on && stood.is_none() {
        return;
    }
    if minions.built != *level {
        minions.built = *level;
        minions.bodies = (0..MAX_MINIONS)
            .map(|i| Body {
                e: commands
                    .spawn((
                        crate::level::LevelPart,
                        Transform::default(),
                        Visibility::Hidden,
                        Mesh3d(kit.files[MINION].clone()),
                        MeshMaterial3d(kit.steel.clone()),
                        steel((i / MINION_SIDE) as u8, false, Machine::Minion, false, MINION_GLOW),
                    ))
                    .id(),
                at: Vec3::ZERO,
                face: Quat::IDENTITY,
                lean: Vec2::ZERO,
            })
            .collect();
        return;
    }
    let mut there: [Option<(V3, f32)>; MAX_MINIONS] = [None; MAX_MINIONS];
    match stood {
        Some(x) => x.minions(&s.core.map, &mut there),
        None => {
            for m in s.core.latest().minions() {
                if let Some(x) = there.get_mut(m.slot as usize) {
                    *x = Some((m.pos, m.yaw as f32 * (std::f32::consts::TAU / 64.0)));
                }
            }
        }
    }
    let (t, dt) = (time.elapsed_secs(), time.delta_secs());
    let k = 1.0 - (-MINION_EASE * dt).exp();
    for (i, b) in minions.bodies.iter_mut().enumerate() {
        let Ok((mut tr, mut vis)) = placed.get_mut(b.e) else {
            continue;
        };
        let Some((pos, yaw)) = there[i] else {
            vis.set_if_neq(Visibility::Hidden);
            continue;
        };
        let (to, face) = (v3(pos), Quat::from_rotation_y(-yaw));
        let was = b.at;
        if *vis == Visibility::Hidden || b.at.distance(to) > MINION_SNAP_M {
            (b.at, b.face, b.lean) = (to, face, Vec2::ZERO);
        } else {
            b.at = b.at.lerp(to, k);
            b.face = b.face.slerp(face, k);
            if dt > 0.0 {
                let going = b.face.inverse() * ((b.at - was) / dt);
                let want = (Vec2::new(going.x, going.z) * LEAN.0).clamp_length_max(LEAN.1);
                b.lean = b.lean.lerp(want, 1.0 - (-LEAN_EASE * dt).exp());
            }
        }
        // No two ride together.
        let ride = ((t * BOB.1 + i as f32 * 0.37) * std::f32::consts::TAU).sin();
        let lean = Quat::from_rotation_z(-b.lean.x) * Quat::from_rotation_x(b.lean.y + ride * 0.012);
        let up = Vec3::Y * LEAN_Y;
        tr.rotation = b.face * lean;
        tr.translation = b.at + up + Vec3::Y * (BOB.0 * ride) - tr.rotation * up;
        vis.set_if_neq(Visibility::Inherited);
    }
}

// ------------------------------------------------------------- for a picture

/// Siege's machines stood for a picture (`pose.rs`), with no match: how each
/// node is, where they stand if not at their own places, and the minions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Posed {
    pub states: [u8; SIEGE_NODES],
    pub load: f32,
    /// All in a row from here along this, instead.
    pub row: Option<(Vec3, Vec3)>,
    /// A wave of each side's, side by side about here, and their yaw.
    pub wave: Option<(Vec3, f32)>,
}

impl Posed {
    /// A letter a node, red's generators and core, then blue's: `w` whole,
    /// `a` attacked, `c` contested, `f` wound back, `b` broken; a core that is
    /// `w` is behind its shield, `o` one that is open. `1`, or a letter
    /// missing: whole.
    pub fn parse(states: &str, load: f32) -> Posed {
        let mut x = [b'w'; SIEGE_NODES];
        for (x, c) in x.iter_mut().zip(states.bytes()) {
            *x = c;
        }
        Posed {
            states: x,
            load,
            row: None,
            wave: None,
        }
    }

    pub fn rings(&self, map: &sim::map::Map) -> [Ring; SIEGE_NODES] {
        core::array::from_fn(|n| {
            let at = match (self.row, map.siege) {
                (Some((from, step)), _) => {
                    let p = from + step * n as f32;
                    V3::new(p.x, map.floor(p.x, p.z, 0.0, 1e3), p.z)
                }
                (None, Some(at)) => at[n],
                (None, None) => V3::ZERO,
            };
            let c = self.states[n];
            let held = match c {
                b'a' => NODE_RISING,
                b'c' => NODE_CONTESTED,
                b'f' => NODE_FALLING,
                _ => NODE_QUIET,
            };
            Ring {
                at,
                side: World::node_side(n) as u8,
                ours: n > SIEGE_GENS,
                core: World::is_core(n),
                broken: c == b'b',
                shielded: World::is_core(n) && !matches!(c, b'a' | b'c' | b'f' | b'b' | b'o'),
                load: if held == NODE_QUIET { 0.0 } else { self.load },
                held,
                here: false,
            }
        })
    }

    fn minions(&self, map: &sim::map::Map, out: &mut [Option<(V3, f32)>; MAX_MINIONS]) {
        let Some((at, yaw)) = self.wave else { return };
        let right = Vec3::new(-yaw.sin(), 0.0, yaw.cos());
        for k in 0..6 {
            let p = at + right * (k as f32 - 2.5) * 1.3;
            let slot = if k < 3 { k } else { MINION_SIDE + k - 3 };
            out[slot] = Some((V3::new(p.x, map.floor(p.x, p.z, 0.0, 1e3), p.z), yaw));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A shell's plates close: every triangle faces out, and there are as
    /// many plates as the cut makes.
    #[test]
    fn a_shell_is_closed_and_faces_out() {
        for n in [BALL_CUT, SHIELD_CUT] {
            let m = plated(n);
            let Some(bevy::mesh::VertexAttributeValues::Float32x3(p)) = m.attribute(Mesh::ATTRIBUTE_POSITION) else {
                panic!("no corners");
            };
            // A pentagon or a hexagon each: five or six triangles.
            assert_eq!(p.len() / 3, 2 * 30 * n * n, "two to each edge");
            for t in p.chunks(3) {
                let [a, b, c] = [t[0], t[1], t[2]].map(Vec3::from);
                assert!((b - a).cross(c - a).dot(a) > 0.0);
            }
        }
    }

    /// The tags hold what the shaders read back out of them.
    #[test]
    fn a_tag_keeps_its_lanes() {
        let r = Ring {
            side: 1,
            shielded: true,
            held: NODE_FALLING,
            ..Ring::default()
        };
        let MeshTag(x) = energy(&r, Part::Thread, GLOW_MAX, 1.0);
        assert_eq!(
            (x & 1, x >> 1 & 1, x >> 2 & 1, x >> 4 & 7, x >> 8 & 255, x >> 16 & 255),
            (1, 0, 1, 5, 255, 255)
        );
        assert_eq!(x >> 24, NODE_FALLING as u32);
        let MeshTag(x) = steel(0, true, Machine::Core, true, GLOW_MAX * 2.0);
        assert_eq!((x & 1, x >> 1 & 1, x >> 2 & 3, x >> 4 & 1, x >> 8), (0, 1, 2, 1, 255));
    }

    #[test]
    #[ignore = "prints the ground under each node"]
    fn the_ground_under_them() {
        for d in sim::maps::ALL {
            let map = d.build();
            for (n, p) in map.siege.iter().flatten().enumerate() {
                let at = |r: f32| {
                    let h = (0..64).map(|i| {
                        let (s, c) = (i as f32 / 64.0 * std::f32::consts::TAU).sin_cos();
                        map.floor(p.x + r * s, p.z + r * c, 0.0, p.y + STEP) - p.y
                    });
                    (h.clone().fold(9.0, f32::min), h.fold(-9.0, f32::max))
                };
                let up = map.ray(V3::new(p.x, p.y + 1.0, p.z), V3::new(0.0, 1.0, 0.0), 40.0) + 1.0;
                println!(
                    "{} {n} y {} foot {:?} ring {:?} roof {up}",
                    d.name,
                    p.y,
                    at(1.4),
                    at(4.0)
                );
            }
        }
    }
}
