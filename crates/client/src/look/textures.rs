//! The texture sets the level is dressed in (CC0, from Gates:
//! `tools/assets.mjs`), with their mip chains built here on the CPU
//! as Gates' `render/mipmap.rs` does: Bevy uploads a JPG with one level,
//! and a tiled ground with one level shimmers. Albedo is filtered in linear
//! light (sRGB-correct); normals are averaged and renormalised.
//!
//! The ground's four sets go into two texture arrays (albedo, normal), as
//! Gates' `stack_ground` packs them: WebGL2 allows 16 textures a draw, and
//! a splat of four sets in separate textures beside the PBR's own would
//! pass it.
//!
//! Each set is made ready as its photographs come in, one a frame, and a
//! ground's go into their layers of the arrays on the GPU
//! ([`write_layers`]): a map waits for its own, never for another's.

use std::path::PathBuf;
use std::sync::OnceLock;

use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageLoaderSettings, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::{
    Extent3d, Origin3d, TexelCopyBufferLayout, TexelCopyTextureInfo, TextureAspect, TextureDimension, TextureFormat,
    TextureViewDescriptor, TextureViewDimension,
};
use bevy::render::renderer::RenderQueue;
use bevy::render::texture::GpuImage;
use bevy::render::{ExtractSchedule, MainWorld, Render, RenderApp, RenderSystems};

/// The ground's sets in splat order, and how many metres each repeats
/// over (Gates' `GROUND_TILE_M`): the soils at the size they were
/// photographed (`tools/ground.sh`), the rock at five times its own, so a
/// bed of its strata is a metre thick and reads from the canyon floor
/// (a centimetre a texel, still finer than anyone stands to a cliff);
/// at its own 1.8 m a 45 m wall was one flat value, and at 4 m a striped
/// cloth.
pub const GROUND: [&str; 7] = ["sand", "grass", "gravel", "rock", "isle_rock", "drift", "ice_rock"];
/// An island's rock (`level::Land::Isle`): the layer it reads in place of a
/// canyon's, and the size it is drawn at, m: a bed about a metre thick.
pub const ISLE_ROCK_LAYER: f32 = 4.0;
pub const ISLE_ROCK_TILE_M: f32 = 13.0;
/// An island under snow (its mood's `snow`): the trodden snow it reads in
/// place of sand, at the size it was shot, and the cold rock in place of
/// sandstone, drawn large enough that its fractures read from the floor.
pub const DRIFT_LAYER: f32 = 5.0;
pub const DRIFT_TILE_M: f32 = 2.6;
pub const ICE_ROCK_LAYER: f32 = 6.0;
pub const ICE_ROCK_TILE_M: f32 = 11.0;
pub const GROUND_TILE_M: [f32; 4] = [2.48, 2.51, 2.0, 9.6];
/// The boxes' sets: a base's metal and dressed stone the last three
/// (`tools/ground.sh`).
pub const BOXES: [&str; 12] = [
    "concrete", "metal", "rock", "steel", "tread", "stone", "brick", "marble", "road", "blast", "snow", "rust",
];

/// The grass cards' atlas (a cutout).
pub const GRASS_CARD: &str = "textures/grass_card_albedo.png";

/// The layers of [`GROUND`] a terrain's ground reads: an island's sand and
/// its rock, drifts and cold rock under snow (`ground::material`), else a
/// canyon's four. The two lanes the others lack never weigh there.
pub const fn layers(isle: bool, snow: bool) -> &'static [usize] {
    if snow {
        &[DRIFT_LAYER as usize, ICE_ROCK_LAYER as usize]
    } else if isle {
        &[0, ISLE_ROCK_LAYER as usize]
    } else {
        &[0, 1, 2, 3]
    }
}

/// A set's photographs: its colour and relief, and a box's roughness and
/// occlusion.
pub fn files(set: &str) -> impl Iterator<Item = PathBuf> + '_ {
    let kinds: &[&str] = if BOXES.contains(&set) {
        &["albedo", "normal", "rough", "ao"]
    } else {
        &["albedo", "normal"]
    };
    kinds.iter().map(move |k| format!("textures/{set}_{k}.jpg").into())
}

/// Every photographed set.
pub fn photographed() -> impl Iterator<Item = &'static str> {
    GROUND
        .into_iter()
        .chain(BOXES.into_iter().filter(|b| !GROUND.contains(b)))
}

/// A set whose photographs are on their way.
struct Loading {
    name: &'static str,
    albedo: Handle<Image>,
    normal: Handle<Image>,
    /// A box's roughness and occlusion.
    orm: Option<(Handle<Image>, Handle<Image>)>,
}

#[derive(Resource, Default)]
pub struct Textures {
    loading: Vec<Loading>,
    /// The boxes' sets, mipped, by name.
    pub sets: Vec<(&'static str, Handle<Image>, Handle<Image>)>,
    /// The ground's arrays, once one of its sets is in, and which are.
    arrays: Option<(Handle<Image>, Handle<Image>)>,
    laid: [bool; GROUND.len()],
    /// The grass cards' atlas, once mipped.
    pub grass: Option<Handle<Image>>,
    grass_loading: Option<Handle<Image>>,
    /// Each box set's occlusion, roughness and metal in one map, glTF's
    /// packing (R occlusion, G roughness, B metal, full: the material's
    /// numbers scale it), as Bevy's two slots read it.
    pub orm: Vec<(&'static str, Handle<Image>)>,
    /// Sets that glow in places: the glow's mask, by set.
    pub emissive: Vec<(&'static str, Handle<Image>)>,
}

impl Textures {
    /// The ground's arrays (colour, relief), once every layer of them that
    /// this ground reads ([`layers`]) is in.
    pub fn ground(&self, isle: bool, snow: bool) -> Option<(Handle<Image>, Handle<Image>)> {
        layers(isle, snow)
            .iter()
            .all(|&l| self.laid[l])
            .then(|| self.arrays.clone())
            .flatten()
    }

    /// A set's glow mask, when it glows.
    pub fn emissive(&self, name: &str) -> Option<Handle<Image>> {
        self.emissive.iter().find(|s| s.0 == name).map(|s| s.1.clone())
    }

    /// A box set's packed occlusion-roughness-metal map, when it has one.
    pub fn orm(&self, name: &str) -> Option<Handle<Image>> {
        self.orm.iter().find(|s| s.0 == name).map(|s| s.1.clone())
    }

    pub fn set(&self, name: &str) -> Option<(Handle<Image>, Handle<Image>)> {
        self.sets
            .iter()
            .find(|s| s.0 == name)
            .map(|s| (s.1.clone(), s.2.clone()))
    }
}

/// How far a sampler follows a surface seen edge on: Gates' 4 for WebGL2's
/// integrated GPUs; the desktop's 16 wherever the desktop's frame is drawn
/// (the WebGPU module too).
const ANISOTROPY: u16 = if cfg!(webgl2) { 4 } else { 16 };

pub(crate) fn repeat() -> ImageSamplerDescriptor {
    ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        anisotropy_clamp: ANISOTROPY,
        ..default()
    }
}

/// Asks for every set.
pub fn load(mut t: ResMut<Textures>, assets: Res<AssetServer>) {
    let map = |file: PathBuf, srgb: bool| {
        assets.load_with_settings(file, move |s: &mut ImageLoaderSettings| {
            s.is_srgb = srgb;
            s.sampler = ImageSampler::Descriptor(repeat());
        })
    };
    for name in photographed() {
        let mut maps = files(name).enumerate().map(|(i, file)| map(file, i == 0));
        let (Some(albedo), Some(normal)) = (maps.next(), maps.next()) else {
            continue;
        };
        t.loading.push(Loading {
            name,
            albedo,
            normal,
            orm: maps.next().zip(maps.next()),
        });
    }
    t.grass_loading = Some(assets.load_with_settings(GRASS_CARD, |s: &mut ImageLoaderSettings| {
        s.is_srgb = true;
        s.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
            address_mode_u: ImageAddressMode::ClampToEdge,
            address_mode_v: ImageAddressMode::ClampToEdge,
            ..repeat()
        });
    }));
}

/// The sets nobody photographed, the first frame; then each photographed one
/// as it comes in, one a frame: its mips, and a ground's layers.
pub fn prepare(mut t: ResMut<Textures>, mut images: ResMut<Assets<Image>>, mut ground: ResMut<Laying>) {
    if t.set("panel").is_none() {
        by_rule(&mut t, &mut images);
        return;
    }
    if let Some(g) = t.grass_loading.take_if(|g| images.contains(&*g)) {
        if let Some(img) = images.get_mut(&g) {
            mip_cutout_in_place(img);
        }
        t.grass = Some(g);
    }
    let here = |h: &Handle<Image>| images.contains(h);
    let Some(i) = t
        .loading
        .iter()
        .position(|s| here(&s.albedo) && here(&s.normal) && s.orm.as_ref().is_none_or(|(r, a)| here(r) && here(a)))
    else {
        return;
    };
    let set = t.loading.swap_remove(i);
    if let Some((r, a)) = &set.orm {
        let packed = match (images.get(r).and_then(channel0), images.get(a).and_then(channel0)) {
            (Some(r), Some(a)) => pack_orm(&r, &a),
            _ => None,
        };
        if let Some(img) = packed {
            t.orm.push((set.name, images.add(img)));
        }
        images.remove(r);
        images.remove(a);
    }
    for (h, normal) in [(&set.albedo, false), (&set.normal, true)] {
        if let Some(img) = images.get_mut(h) {
            mip_in_place(img, normal);
        }
    }
    let box_set = BOXES.contains(&set.name);
    if let Some(layer) = GROUND.iter().position(|g| *g == set.name) {
        // A ground set that is no box's is drawn from the arrays alone
        // (`set` is asked for a box's): its own pair would be the same pixels
        // on the GPU a second time, 64 MB of them.
        let mut take = |h: &Handle<Image>| match box_set {
            true => images.get(h).cloned(),
            false => images.remove(h),
        };
        let (Some(albedo), Some(normal)) = (take(&set.albedo), take(&set.normal)) else {
            return;
        };
        let (a, n) = t
            .arrays
            .get_or_insert_with(|| (images.add(array(&albedo)), images.add(array(&normal))))
            .clone();
        for (h, img) in [(&a, albedo), (&n, normal)] {
            let same = images.get(h).is_some_and(|of| {
                let (of, d) = (&of.texture_descriptor, &img.texture_descriptor);
                (of.size.width, of.size.height, of.format) == (d.size.width, d.size.height, d.format)
            });
            match img.data.filter(|_| same) {
                Some(data) => ground.0.push(Layer {
                    of: h.id(),
                    layer: layer as u32,
                    data,
                }),
                None => {
                    warn!("the ground's {} is not its array's size: no ground wears it", set.name);
                    return;
                }
            }
        }
        t.laid[layer] = true;
    }
    if !box_set {
        return;
    }
    for h in [&set.albedo, &set.normal] {
        // The GPU's from here, as the models' maps are (`mip_models`):
        // nothing reads a set back, and kept they were 200 MB of a browser
        // module's memory for as long as it ran.
        if let Some(img) = images.get_mut(h) {
            img.asset_usage = RenderAssetUsages::RENDER_WORLD;
        }
    }
    t.sets.push((set.name, set.albedo, set.normal));
}

/// The sets drawn here, not photographed.
fn by_rule(t: &mut Textures, images: &mut Assets<Image>) {
    // The plating.
    let (albedo, normal, orm) = panel_images(PANEL_PX);
    let (a, n, o) = (images.add(albedo), images.add(normal), images.add(orm));
    t.sets.push(("panel", a, n));
    t.orm.push(("panel", o));
    // The ship's surfaces (`ship.rs`): the hull's plates, the deck's
    // grating, the windows' honeycomb.
    for (name, [albedo, normal, orm, glow]) in [
        ("alien", super::ship::hull_images(super::ship::HULL_PX)),
        ("deck", super::ship::deck_images(super::ship::DECK_PX)),
        ("gold", super::ship::gold_images(PANEL_PX)),
    ] {
        let (a, n, o) = (images.add(albedo), images.add(normal), images.add(orm));
        t.sets.push((name, a, n));
        t.orm.push((name, o));
        t.emissive.push((name, images.add(glow)));
    }
}

/// The ground's layers on their way to the GPU.
#[derive(Resource, Default)]
pub struct Laying(Vec<Layer>);

/// One layer of one of the ground's arrays: its mip chain.
struct Layer {
    of: AssetId<Image>,
    layer: u32,
    data: Vec<u8>,
}

pub fn plugin(app: &mut App) {
    app.init_resource::<Textures>().init_resource::<Laying>();
    if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
        render_app
            .init_resource::<Laying>()
            .add_systems(ExtractSchedule, take_layers)
            .add_systems(Render, write_layers.in_set(RenderSystems::PrepareResources));
    }
}

fn take_layers(mut world: ResMut<MainWorld>, mut ours: ResMut<Laying>) {
    ours.0.append(&mut world.resource_mut::<Laying>().0);
}

/// Each layer into its array, in place: the grounds already drawn with it go
/// on, and a session never holds two copies of every ground there is.
fn write_layers(mut laying: ResMut<Laying>, images: Res<RenderAssets<GpuImage>>, queue: Res<RenderQueue>) {
    laying.0.retain(|l| {
        let Some(img) = images.get(l.of) else {
            return true;
        };
        let (mut w, mut h, mut at) = (img.size.width, img.size.height, 0);
        for mip_level in 0..img.mip_level_count {
            let bytes = (w * h * 4) as usize;
            let Some(texels) = l.data.get(at..at + bytes) else {
                break;
            };
            queue.write_texture(
                TexelCopyTextureInfo {
                    texture: &img.texture,
                    mip_level,
                    origin: Origin3d { x: 0, y: 0, z: l.layer },
                    aspect: TextureAspect::All,
                },
                texels,
                TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(w * 4),
                    rows_per_image: None,
                },
                Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
            at += bytes;
            (w, h) = ((w / 2).max(1), (h / 2).max(1));
        }
        false
    });
}

/// What one texel of a baked set is, besides its height: its colour
/// (linear), occlusion, roughness, metal and glow.
pub(crate) struct Texel {
    pub albedo: [f32; 3],
    pub ao: f32,
    pub rough: f32,
    pub metal: f32,
    pub glow: f32,
}

/// A procedural set over a seamless n × n tile: `height` (0..1, for the
/// normal map, its slope scaled by `k`) and `texel` (given the height)
/// baked into albedo (sRGB), normal, occlusion-roughness-metal and the glow
/// mask (sRGB), each with its mip chain.
pub(crate) fn bake(
    n: usize,
    k: f32,
    height: &dyn Fn(usize, usize) -> f32,
    texel: &dyn Fn(usize, usize, f32) -> Texel,
) -> [Image; 4] {
    let hs: Vec<f32> = (0..n * n).map(|i| height(i % n, i / n)).collect();
    let h = |x: isize, y: isize| hs[(y.rem_euclid(n as isize) as usize) * n + x.rem_euclid(n as isize) as usize];
    let (mut albedo, mut normal, mut orm, mut glow) = (
        vec![0u8; n * n * 4],
        vec![0u8; n * n * 4],
        vec![0u8; n * n * 4],
        vec![0u8; n * n * 4],
    );
    for y in 0..n {
        for x in 0..n {
            let i = (y * n + x) * 4;
            let hv = hs[y * n + x];
            let (xi, yi) = (x as isize, y as isize);
            let nv = Vec3::new(
                (h(xi - 1, yi) - h(xi + 1, yi)) * k,
                (h(xi, yi - 1) - h(xi, yi + 1)) * k,
                1.0,
            )
            .normalize();
            for (c, v) in [nv.x, nv.y, nv.z].into_iter().enumerate() {
                normal[i + c] = ((v * 0.5 + 0.5) * 255.0).round() as u8;
            }
            normal[i + 3] = 255;
            let t = texel(x, y, hv);
            for (c, v) in t.albedo.into_iter().enumerate() {
                albedo[i + c] = linear_to_srgb(v);
            }
            albedo[i + 3] = 255;
            orm[i] = (t.ao.clamp(0.0, 1.0) * 255.0).round() as u8;
            orm[i + 1] = (t.rough.clamp(0.0, 1.0) * 255.0).round() as u8;
            orm[i + 2] = (t.metal.clamp(0.0, 1.0) * 255.0).round() as u8;
            orm[i + 3] = 255;
            let g = linear_to_srgb(t.glow);
            glow[i..i + 3].copy_from_slice(&[g, g, g]);
            glow[i + 3] = 255;
        }
    }
    [
        baked_image(albedo, n, true, false),
        baked_image(normal, n, false, true),
        baked_image(orm, n, false, false),
        baked_image(glow, n, true, false),
    ]
}

/// A square RGBA8 level 0 as a repeating, mipped image.
pub(crate) fn baked_image(data: Vec<u8>, n: usize, srgb: bool, normal: bool) -> Image {
    let (all, levels) = chain(&data, n, n, srgb, normal);
    let mut img = mipped(
        Extent3d {
            width: n as u32,
            height: n as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        all,
        if srgb {
            TextureFormat::Rgba8UnormSrgb
        } else {
            TextureFormat::Rgba8Unorm
        },
        RenderAssetUsages::RENDER_WORLD,
    );
    img.texture_descriptor.mip_level_count = levels;
    img.sampler = ImageSampler::Descriptor(repeat());
    img
}

/// A hash in 0..1 of a lattice point and a key.
pub(crate) fn hash2(x: usize, y: usize, k: u32) -> f32 {
    let mut h =
        (x as u32).wrapping_mul(0x8da6_b343) ^ (y as u32).wrapping_mul(0xd816_3841) ^ k.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1_e995);
    h ^= h >> 15;
    (h & 0xffff) as f32 / 65535.0
}

/// The plating's texels a side; one tile is [`PANEL_PLATES`] plates square.
pub const PANEL_PX: usize = 512;
pub const PANEL_PLATES: usize = 2;

/// Hull plating, ours and procedural: plates with a groove between them, a
/// bevelled inset panel in each and a few bolts, the plates each a little
/// lighter or darker and faintly mottled. Near-white (the look's tint is
/// the colour). Albedo (sRGB), normal and occlusion-roughness-metal, each
/// with its mip chain.
pub fn panel_images(n: usize) -> (Image, Image, Image) {
    let plate = n / PANEL_PLATES;
    let px = |v: f32| v * plate as f32;
    // The height at a texel: 0 in a seam, up to 1 on a plate's face, the
    // inset's lip a step down.
    let height = |x: usize, y: usize| -> f32 {
        let (u, v) = ((x % plate) as f32, (y % plate) as f32);
        let p = plate as f32;
        let edge = u.min(v).min(p - 1.0 - u).min(p - 1.0 - v);
        let seam = ((edge - px(0.006)) / px(0.012)).clamp(0.0, 1.0);
        let inset = {
            let d = edge - px(0.12);
            // A groove a few texels wide at the inset's border.
            1.0 - 0.35 * (1.0 - (d.abs() / px(0.008)).min(1.0))
        };
        // Bolts in the plate's corners, just inside the seam.
        let b = px(0.055);
        let mut bolt = 0.0f32;
        for (cx, cy) in [(b, b), (p - b, b), (b, p - b), (p - b, p - b)] {
            let r = ((u - cx).powi(2) + (v - cy).powi(2)).sqrt();
            bolt = bolt.max((1.0 - r / px(0.018)).clamp(0.0, 1.0));
        }
        seam * inset + 0.25 * bolt
    };
    let noise = hash2;
    // Soft mottling: noise on a coarse lattice, bilinear.
    let mottle = |x: usize, y: usize| -> f32 {
        let cell = 32usize;
        let (gx, gy) = (x / cell, y / cell);
        let (fx, fy) = ((x % cell) as f32 / cell as f32, (y % cell) as f32 / cell as f32);
        let g = n / cell;
        let at = |i: usize, j: usize| noise(i % g, j % g, 7);
        let top = at(gx, gy) * (1.0 - fx) + at(gx + 1, gy) * fx;
        let bot = at(gx, gy + 1) * (1.0 - fx) + at(gx + 1, gy + 1) * fx;
        top * (1.0 - fy) + bot * fy
    };
    let hs: Vec<f32> = (0..n * n).map(|i| height(i % n, i / n)).collect();
    let h = |x: isize, y: isize| hs[(y.rem_euclid(n as isize) as usize) * n + x.rem_euclid(n as isize) as usize];
    let (mut albedo, mut normal, mut orm) = (vec![0u8; n * n * 4], vec![0u8; n * n * 4], vec![0u8; n * n * 4]);
    for y in 0..n {
        for x in 0..n {
            let i = (y * n + x) * 4;
            let hv = hs[y * n + x];
            let (xi, yi) = (x as isize, y as isize);
            // The groove is a couple of millimetres deep over a plate's
            // metre: steep enough to catch the light.
            let k = 3.0;
            let nx = (h(xi - 1, yi) - h(xi + 1, yi)) * k;
            let ny = (h(xi, yi - 1) - h(xi, yi + 1)) * k;
            let nv = Vec3::new(nx, ny, 1.0).normalize();
            for (c, v) in [nv.x, nv.y, nv.z].into_iter().enumerate() {
                normal[i + c] = ((v * 0.5 + 0.5) * 255.0).round() as u8;
            }
            normal[i + 3] = 255;
            let plate_shade = 0.9 + 0.1 * noise(x / plate, y / plate, 3);
            let grain = 0.94 + 0.06 * mottle(x, y) + 0.02 * (noise(x, y, 5) - 0.5);
            let seam_dark = 0.45 + 0.55 * hv.min(1.0);
            let lin = (0.82 * plate_shade * grain * seam_dark).clamp(0.0, 1.0);
            let sv = linear_to_srgb(lin);
            albedo[i..i + 3].copy_from_slice(&[sv, sv, sv]);
            albedo[i + 3] = 255;
            let ao = 0.55 + 0.45 * hv.min(1.0);
            let rough = 0.55 + 0.25 * (1.0 - hv.min(1.0)) + 0.1 * (mottle(x, y) - 0.5);
            orm[i] = (ao * 255.0).round() as u8;
            orm[i + 1] = (rough.clamp(0.0, 1.0) * 255.0).round() as u8;
            orm[i + 2] = 255;
            orm[i + 3] = 255;
        }
    }
    let image = |data: Vec<u8>, srgb: bool, normal: bool| {
        let (all, levels) = chain(&data, n, n, srgb, normal);
        let mut img = mipped(
            Extent3d {
                width: n as u32,
                height: n as u32,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            all,
            if srgb {
                TextureFormat::Rgba8UnormSrgb
            } else {
                TextureFormat::Rgba8Unorm
            },
            RenderAssetUsages::RENDER_WORLD,
        );
        img.texture_descriptor.mip_level_count = levels;
        img.sampler = ImageSampler::Descriptor(repeat());
        img
    };
    (
        image(albedo, true, false),
        image(normal, false, true),
        image(orm, false, false),
    )
}

/// Steps of [`linear_to_srgb`]'s table: fine enough to bring every byte back.
const LINEAR_STEPS: usize = 4096;

// sRGB's curve as tables: a gun's colour map is millions of texels, on the
// page's one thread.
fn srgb_to_linear(v: u8) -> f32 {
    static TABLE: OnceLock<[f32; 256]> = OnceLock::new();
    TABLE.get_or_init(|| std::array::from_fn(|i| super::fill::srgb_to_linear(i as f32 / 255.0)))[v as usize]
}

fn linear_to_srgb(v: f32) -> u8 {
    static TABLE: OnceLock<[u8; LINEAR_STEPS]> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        std::array::from_fn(|i| {
            (super::fill::linear_to_srgb(i as f32 / (LINEAR_STEPS - 1) as f32) * 255.0).round() as u8
        })
    });
    table[(v.clamp(0.0, 1.0) * (LINEAR_STEPS - 1) as f32).round() as usize]
}

/// One level down, box-filtered: in linear light for colour, renormalised
/// for a normal map.
fn halve(src: &[u8], w: usize, h: usize, srgb: bool, normal: bool) -> Vec<u8> {
    let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
    let mut out = vec![0u8; nw * nh * 4];
    for y in 0..nh {
        for x in 0..nw {
            let mut acc = [0f32; 4];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (sx, sy) = ((2 * x + dx).min(w - 1), (2 * y + dy).min(h - 1));
                let i = (sy * w + sx) * 4;
                for c in 0..4 {
                    let v = src[i + c];
                    acc[c] += if srgb && c < 3 {
                        srgb_to_linear(v)
                    } else {
                        v as f32 / 255.0
                    };
                }
            }
            let o = (y * nw + x) * 4;
            if normal {
                let v = Vec3::new(
                    acc[0] / 4.0 * 2.0 - 1.0,
                    acc[1] / 4.0 * 2.0 - 1.0,
                    acc[2] / 4.0 * 2.0 - 1.0,
                )
                .normalize_or(Vec3::Z);
                for (c, n) in [v.x, v.y, v.z].into_iter().enumerate() {
                    out[o + c] = ((n * 0.5 + 0.5) * 255.0).round() as u8;
                }
                out[o + 3] = 255;
            } else {
                for c in 0..4 {
                    let m = acc[c] / 4.0;
                    out[o + c] = if srgb && c < 3 {
                        linear_to_srgb(m)
                    } else {
                        (m * 255.0).round() as u8
                    };
                }
            }
        }
    }
    out
}

/// The full chain from an RGBA8 level 0: the levels one after another.
fn chain(level0: &[u8], w: usize, h: usize, srgb: bool, normal: bool) -> (Vec<u8>, u32) {
    let mut out = level0.to_vec();
    let (mut cur, mut cw, mut ch, mut n) = (level0.to_vec(), w, h, 1u32);
    while cw > 1 || ch > 1 {
        cur = halve(&cur, cw, ch, srgb, normal);
        cw = (cw / 2).max(1);
        ch = (ch / 2).max(1);
        out.extend_from_slice(&cur);
        n += 1;
    }
    (out, n)
}

fn rgba8(img: &Image) -> Option<(Vec<u8>, usize, usize, bool)> {
    let size = img.texture_descriptor.size;
    let srgb = match img.texture_descriptor.format {
        TextureFormat::Rgba8UnormSrgb => true,
        TextureFormat::Rgba8Unorm => false,
        _ => return None,
    };
    let (w, h) = (size.width as usize, size.height as usize);
    let data = img.data.as_ref()?;
    (data.len() >= w * h * 4).then(|| (data[..w * h * 4].to_vec(), w, h, srgb))
}

/// A loaded 8-bit image's first channel and its size: a greyscale map
/// whichever way the loader stored it (one, two or four bytes a texel).
fn channel0(img: &Image) -> Option<(Vec<u8>, usize, usize)> {
    let size = img.texture_descriptor.size;
    let (w, h) = (size.width as usize, size.height as usize);
    let data = img.data.as_ref()?;
    let bpp = match img.texture_descriptor.format {
        TextureFormat::R8Unorm => 1,
        TextureFormat::Rg8Unorm => 2,
        TextureFormat::Rgba8Unorm | TextureFormat::Rgba8UnormSrgb => 4,
        _ => return None,
    };
    (data.len() >= w * h * bpp).then(|| ((0..w * h).map(|i| data[i * bpp]).collect(), w, h))
}

/// Roughness and occlusion (same size) as one mipped linear RGBA8 map:
/// R occlusion, G roughness, B and A full.
fn pack_orm(rough: &(Vec<u8>, usize, usize), ao: &(Vec<u8>, usize, usize)) -> Option<Image> {
    let ((r, w, h), (a, aw, ah)) = (rough, ao);
    if (w, h) != (aw, ah) {
        return None;
    }
    let mut l0 = vec![255u8; w * h * 4];
    for (i, px) in l0.chunks_mut(4).enumerate() {
        px[0] = a[i];
        px[1] = r[i];
    }
    let (all, n) = chain(&l0, *w, *h, false, false);
    let mut img = mipped(
        Extent3d {
            width: *w as u32,
            height: *h as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        all,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    img.texture_descriptor.mip_level_count = n;
    img.sampler = ImageSampler::Descriptor(repeat());
    Some(img)
}

/// The models' maps (`models/*.glb`, a JPEG level each): their chains as
/// the level's get theirs, filtered between levels. A linear map (normal,
/// roughness) is averaged as data.
pub fn mip_models(
    mut events: MessageReader<AssetEvent<Image>>,
    mut images: ResMut<Assets<Image>>,
    assets: Res<AssetServer>,
    tier: Res<super::quality::Tier>,
) {
    // A rung on a small shadow map starts from half a gun's maps: a quarter
    // of its memory (`quality::Tier::half_maps`).
    let half = tier.half_maps();
    for ev in events.read() {
        let AssetEvent::LoadedWithDependencies { id } = ev else {
            continue;
        };
        let Some(path) = assets.get_path(*id).filter(|p| p.path().starts_with("models")) else {
            continue;
        };
        let Some(img) = images.get_mut(*id) else {
            continue;
        };
        let stem = path.path().file_stem().and_then(|s| s.to_str()).unwrap_or("");
        if half && (super::guns::GUNS.iter().any(|(_, g)| g.file == stem) || super::guns::is_gear_file(stem)) {
            halve_in_place(img);
        }
        mip_in_place(img, false);
        // The GPU's from here: a gun's maps are tens of MB, and nothing reads
        // them back.
        img.asset_usage = RenderAssetUsages::RENDER_WORLD;
        let mut d = match &img.sampler {
            ImageSampler::Descriptor(d) => d.clone(),
            ImageSampler::Default => ImageSamplerDescriptor::linear(),
        };
        d.mipmap_filter = ImageFilterMode::Linear;
        d.min_filter = ImageFilterMode::Linear;
        d.mag_filter = ImageFilterMode::Linear;
        // The gun in our own view is seen along its length, its top and its
        // side running away from the eye: without this a chain's blur takes
        // its maps down to a smear there, and a 2048 map reads as a 256.
        d.anisotropy_clamp = ANISOTROPY;
        img.sampler = ImageSampler::Descriptor(d);
    }
}

/// A loaded RGBA8 image, before its chain, at half its size.
fn halve_in_place(img: &mut Image) {
    if img.texture_descriptor.mip_level_count > 1 {
        return;
    }
    let Some((data, w, h, srgb)) = rgba8(img) else {
        return;
    };
    img.data = Some(halve(&data, w, h, srgb, false));
    img.texture_descriptor.size.width = (w as u32 / 2).max(1);
    img.texture_descriptor.size.height = (h as u32 / 2).max(1);
}

/// Gives a loaded RGBA8 image its whole mip chain.
pub(crate) fn mip_in_place(img: &mut Image, normal: bool) {
    if img.texture_descriptor.mip_level_count > 1 {
        return;
    }
    let Some((data, w, h, srgb)) = rgba8(img) else {
        return;
    };
    let (all, n) = chain(&data, w, h, srgb, normal);
    img.data = Some(all);
    img.texture_descriptor.mip_level_count = n;
}

/// The fraction of texels a cutout keeps at the 0.5 test.
fn coverage(level: &[u8]) -> f32 {
    let n = level.len() / 4;
    level.chunks(4).filter(|p| p[3] >= 128).count() as f32 / n.max(1) as f32
}

/// A cutout's chain, each level's alpha scaled so it keeps level 0's
/// coverage at the 0.5 test (Gates' `mipmap.rs`): averaged alone, a tuft
/// thins to nothing a few levels down.
fn mip_cutout_in_place(img: &mut Image) {
    if img.texture_descriptor.mip_level_count > 1 {
        return;
    }
    let Some((data, w, h, srgb)) = rgba8(img) else {
        return;
    };
    let want = coverage(&data);
    let mut out = data.clone();
    let (mut cur, mut cw, mut ch, mut n) = (data, w, h, 1u32);
    while cw > 1 || ch > 1 {
        cur = halve(&cur, cw, ch, srgb, false);
        cw = (cw / 2).max(1);
        ch = (ch / 2).max(1);
        // The scale that brings coverage back, by bisection.
        let (mut lo, mut hi) = (0.25f32, 8.0f32);
        for _ in 0..16 {
            let k = (lo + hi) * 0.5;
            let c = cur.chunks(4).filter(|p| (p[3] as f32 * k) >= 128.0).count() as f32 / (cw * ch) as f32;
            if c < want {
                lo = k;
            } else {
                hi = k;
            }
        }
        let k = (lo + hi) * 0.5;
        for p in cur.chunks_mut(4) {
            p[3] = (p[3] as f32 * k).min(255.0) as u8;
        }
        out.extend_from_slice(&cur);
        n += 1;
    }
    img.data = Some(out);
    img.texture_descriptor.mip_level_count = n;
}

/// An empty array with a layer for each of [`GROUND`], each `like` this one
/// (already mipped).
fn array(like: &Image) -> Image {
    let d = &like.texture_descriptor;
    let mut img = Image::new_uninit(
        Extent3d {
            depth_or_array_layers: GROUND.len() as u32,
            ..d.size
        },
        TextureDimension::D2,
        d.format,
        RenderAssetUsages::RENDER_WORLD,
    );
    img.texture_descriptor.mip_level_count = d.mip_level_count;
    img.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2Array),
        ..default()
    });
    img.sampler = ImageSampler::Descriptor(repeat());
    img
}

/// An image whose data is its whole mip chain. `Image::new` checks the
/// data against the first level only (in a debug build, where a chain
/// panicked it): made from that, then given the chain.
fn mipped(
    size: Extent3d,
    dim: TextureDimension,
    data: Vec<u8>,
    format: TextureFormat,
    usage: RenderAssetUsages,
) -> Image {
    use bevy::image::TextureFormatPixelInfo;
    let texels = size.width as usize * size.height as usize * size.depth_or_array_layers as usize;
    let first = (texels * format.pixel_size().unwrap_or(4)).min(data.len());
    let mut img = Image::new(size, dim, data[..first].to_vec(), format, usage);
    img.data = Some(data);
    img
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curves_tables_bring_every_byte_back() {
        for v in 0..=255u8 {
            assert_eq!(linear_to_srgb(srgb_to_linear(v)), v);
        }
    }

    #[test]
    fn half_a_map_is_half_its_size_and_still_gets_its_chain() {
        let mut img = Image::new(
            Extent3d {
                width: 8,
                height: 8,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            vec![90; 8 * 8 * 4],
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::default(),
        );
        halve_in_place(&mut img);
        mip_in_place(&mut img, false);
        assert_eq!(img.texture_descriptor.size.width, 4);
        assert_eq!(img.texture_descriptor.mip_level_count, 3);
        assert_eq!(img.data.as_ref().map(Vec::len), Some((16 + 4 + 1) * 4));
    }

    #[test]
    fn the_ships_surfaces_tile_and_glow_only_in_their_lights() {
        // Each set, and how much of it may glow: the hull's seams a
        // little, the windows' glass most of them, the deck's grates.
        for (name, [a, _, _, g], most) in [
            ("hull", crate::look::ship::hull_images(64), 0.25),
            ("deck", crate::look::ship::deck_images(64), 0.2),
            ("gold", crate::look::ship::gold_images(64), 0.9),
        ] {
            assert_eq!(a.texture_descriptor.mip_level_count, 7, "{name}");
            let g = g.data.unwrap();
            let lit = (0..64 * 64).filter(|i| g[i * 4] > 128).count() as f32 / (64.0 * 64.0);
            if most > 0.0 {
                assert!(lit > 0.0 && lit < most, "{name}: {lit} of it glows");
            } else {
                assert_eq!(lit, 0.0, "{name} glows");
            }
        }
    }

    #[test]
    fn the_plating_tiles_and_has_its_seams() {
        let (a, n, o) = panel_images(64);
        for img in [&a, &n, &o] {
            assert_eq!(img.texture_descriptor.mip_level_count, 7);
        }
        let a = a.data.unwrap();
        // A seam (the tile's edge) is darker than a plate's middle.
        let at = |x: usize, y: usize| a[(y * 64 + x) * 4];
        assert!(at(0, 16) < at(16, 16), "{} {}", at(0, 16), at(16, 16));
    }

    #[test]
    fn a_chain_runs_to_one_texel_and_keeps_its_light() {
        // A 4 × 4 of half-and-half black and white averages to linear mid
        // grey, not sRGB 128.
        let mut l0 = vec![0u8; 4 * 4 * 4];
        for (i, px) in l0.chunks_mut(4).enumerate() {
            let v = if i % 2 == 0 { 255 } else { 0 };
            px.copy_from_slice(&[v, v, v, 255]);
        }
        let (all, n) = chain(&l0, 4, 4, true, false);
        assert_eq!(n, 3);
        assert_eq!(all.len(), (16 + 4 + 1) * 4);
        let last = &all[all.len() - 4..];
        assert!((last[0] as i32 - 188).abs() <= 1, "linear 0.5 is sRGB 188: {last:?}");
    }
}
