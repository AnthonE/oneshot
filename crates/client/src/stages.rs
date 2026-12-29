//! What each screen draws from files, and the order the rest come in behind
//! the title (`asset_fetch.rs` keeps the line).
//!
//! The art is a hundred megabytes and a stranger's first screen is the title,
//! which draws a tenth of it. So that is all it waits for: its backdrop's
//! own, Triple T and what he holds, the menus' sounds. Behind it comes what
//! any match draws (every gun, our hands, the effects, the sounds), then what
//! PLAY opens on (Big Team's vehicles, both its maps, Siege's machines), then
//! the rest of the photographs and rocks. Gear comes when somebody wears it or the armory
//! shows it (`guns::Models::head_scene`), and an arena's built things with
//! their arena (`look/built.rs`), as they always have.
//!
//! **A match waits for its own**: that kit, its map's files, its vehicles and
//! the gear of whoever is in it. Its loading screen (`loading.rs`) asks for
//! those ahead of everything and is over it till they are in and drawn warm
//! (`look/prewarm.rs`). Nothing of the background's is decoded into a match.

use std::path::PathBuf;

use bevy::prelude::*;
use sim::map::Def;
use sim::vehicle;

use crate::front::{InMatch, LinkGen, BACKDROP};
use crate::look::{bark, boulders, built, fx::sheets, guns, prewarm, rock, textures};
use crate::{asset_fetch, cards, level, nodes, sound, LinkRes};

fn def(id: u8) -> Option<&'static Def> {
    sim::maps::ALL.iter().find(|d| d.id == id).copied()
}

/// The title: Triple T and his rifle, the backdrop, the menus' sounds.
fn title() -> Vec<PathBuf> {
    let him = [guns::BODY, "ar"].map(guns::file);
    let heard = sound::cuts().into_iter().filter(|c| sound::MENUS.contains(&c.as_str()));
    him.into_iter()
        .chain(def(BACKDROP).map(level::files).unwrap_or_default())
        .chain(heard.map(|c| sound::file(&c)))
        .collect()
}

/// What any match draws and plays, whichever map it is on.
fn kit() -> Vec<PathBuf> {
    let arms = guns::GUNS.iter().map(|(_, g)| g.file);
    let held = [guns::BODY, "hand", "hand-left", "hand-sword", "rocket", "frag"];
    sound::cuts()
        .iter()
        .map(|c| sound::file(c))
        .chain(arms.chain(held).chain(prewarm::WARM_GEAR).map(guns::file))
        .chain(sheets::FILES.concat().into_iter().chain(bark::FILES).map(PathBuf::from))
        .collect()
}

/// A truck and its gun, the skimmer, the flier: those `def` parks.
fn vehicles(def: &Def) -> Vec<PathBuf> {
    let parked = |k: u8| def.vehicles.iter().filter(move |v| v.4 == k);
    let armed = parked(vehicle::TRUCK).any(|v| v.3 != vehicle::NO_TURRET);
    [
        ("truck", parked(vehicle::TRUCK).next().is_some()),
        ("turret", armed),
        ("turret-barrels", armed),
        ("skimmer", parked(vehicle::SKIMMER).next().is_some()),
        ("flier", parked(vehicle::FLIER).next().is_some()),
    ]
    .into_iter()
    .filter(|(_, there)| *there)
    .map(|(name, _)| guns::file(name))
    .collect()
}

/// Everything a match on map `id` draws and plays, whoever is in it.
fn a_match(id: u8) -> Vec<PathBuf> {
    let mut files = kit();
    if let Some(def) = def(id) {
        files.extend(vehicles(def));
        files.extend(level::files(def));
        files.extend(built::files(id));
    }
    files
}

/// Behind the title, in order.
fn later() -> Vec<PathBuf> {
    let big = || sim::maps::ALL.into_iter().filter(|d| d.plays(sim::map::ROT_BIG_TEAM));
    let mut files = kit();
    files.extend(big().flat_map(vehicles));
    files.extend(big().flat_map(level::files));
    files.extend(nodes::files());
    files.extend(textures::photographed().flat_map(textures::files));
    files.push(textures::GRASS_CARD.into());
    files.extend(boulders::GLB.iter().chain(&rock::PIECE_GLB).map(PathBuf::from));
    let mut seen = std::collections::BTreeSet::new();
    files.retain(|f| seen.insert(f.clone()));
    files
}

/// Every piece of gear there is.
fn gear() -> Vec<PathBuf> {
    let head = (0..proto::HEADWEAR.len() as u8).filter_map(guns::headwear_file);
    head.chain((0..proto::FOOTWEAR.len() as u8).flat_map(guns::footwear_files))
        .filter(|f| !prewarm::WARM_GEAR.map(guns::file).contains(f))
        .collect()
}

/// Whether what any match draws is in; fetched first from here on.
pub fn kit_in() -> bool {
    let kit = kit();
    let t = asset_fetch::tally(&kit).files;
    asset_fetch::first(kit);
    t.0 == t.1
}

/// How much of it is here, 0 to 1.
pub fn kit_share() -> f32 {
    let (here, all) = asset_fetch::tally(&kit()).bytes;
    here as f32 / all.max(1) as f32
}

/// The files of the gear in `look`.
fn worn(look: proto::Look) -> impl Iterator<Item = PathBuf> {
    guns::headwear_file(look.headwear)
        .into_iter()
        .chain(guns::footwear_files(look.footwear))
}

/// What the screen we are on waits for.
#[derive(Resource, Default)]
pub struct Wants {
    /// What it is about: a match or the title, the link, its welcome and its
    /// map (none till there is one).
    of: Option<(bool, u32, u32, Option<u8>)>,
    /// The files it draws from.
    pub files: Vec<PathBuf>,
    /// The looks of its players whose gear is among them.
    worn: Vec<proto::Look>,
    /// A match, or a picture of one (a film, a pose), and its loading screen
    /// is still over it: where its models are drawn warm.
    pub matched: bool,
    pub match_covered: bool,
}

impl Wants {
    /// Whether it has caught up with this link and welcome.
    pub fn about(&self, gen: u32, welcomes: u32) -> bool {
        self.of.is_some_and(|(_, g, w, _)| (g, w) == (gen, welcomes))
    }
}

/// Before the app is made, and anything asked for.
pub fn plan() {
    asset_fetch::plan(later(), gear());
}

/// The shaders of what is made before its pictures are in. Bevy asks for a
/// material's shader again every frame it waits for a picture, and lets go of
/// it between: with nobody holding it, a fetch a frame till the picture's turn.
#[derive(Resource)]
struct Shaders {
    _held: [Handle<bevy::shader::Shader>; 2],
}

fn hold_shaders(mut commands: Commands, assets: Res<AssetServer>) {
    commands.insert_resource(Shaders {
        _held: [sheets::SHADER, bark::SHADER].map(|s| assets.load(s)),
    });
}

pub fn plugin(app: &mut App) {
    app.init_resource::<Wants>()
        .add_systems(PreStartup, hold_shaders)
        .add_systems(Update, ask.before(crate::loading::settle));
}

/// The screen's files ahead of the rest, as it changes, and its players'
/// gear as they are named.
fn ask(
    link: NonSend<LinkRes>,
    in_match: Option<Res<InMatch>>,
    gen: Option<Res<LinkGen>>,
    st: Res<crate::hud::HudState>,
    player: Res<crate::settings::Player>,
    cover: Res<crate::loading::Cover>,
    mut wants: ResMut<Wants>,
) {
    let s = link.0.session();
    let titled = in_match.as_ref().is_some_and(|m| !m.0);
    let map = s.ready.then_some(s.map_id);
    let of = Some((!titled, gen.map_or(0, |g| g.0), s.welcomes, map));
    let wants = &mut *wants;
    if wants.of != of {
        let mut files = match map {
            // On the way straight into a match (`Start::Join`).
            None => kit(),
            Some(_) if titled => title(),
            Some(id) => a_match(id),
        };
        if s.core.rules.siege && !titled {
            files.extend(nodes::files());
        }
        if titled {
            files.extend(worn(player.look()));
        }
        // Siege's cards, for a match that deals them.
        if !titled && map.is_some() && s.core.rules.siege {
            files.extend(cards::files());
        }
        // A picture may be of anything (`pose.rs`).
        if in_match.is_none() {
            files.extend(sim::maps::ALL.into_iter().flat_map(vehicles));
            files.extend(nodes::files());
        }
        files.sort_unstable();
        files.dedup();
        asset_fetch::first(files.iter().cloned());
        *wants = Wants {
            of,
            files,
            matched: !titled,
            ..default()
        };
    }
    if wants.matched {
        for (&slot, _) in st.names() {
            let look = st.look(slot);
            if wants.worn.contains(&look) {
                continue;
            }
            wants.worn.push(look);
            asset_fetch::first(worn(look));
            wants.files.extend(worn(look));
        }
    }
    // With no title there is no loading screen, and nobody looking on.
    let covered = cover.up || in_match.is_none();
    wants.match_covered = wants.matched && covered;
    asset_fetch::screen(covered, titled && !cover.up);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn megabytes(files: &[PathBuf]) -> f32 {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        let size = |f: &PathBuf| {
            std::fs::metadata(root.join(f))
                .unwrap_or_else(|e| panic!("{f:?}: {e}"))
                .len()
        };
        files.iter().map(size).sum::<u64>() as f32 / 1e6
    }

    /// Every file a stage names is there, and the title's are a tenth of the
    /// first match's.
    #[test]
    fn the_stages_name_files_there_are() {
        let title = megabytes(&title());
        assert!(title < 9.0, "the title waits for {title} MB");
        for d in sim::maps::ALL {
            let all = megabytes(&a_match(d.id));
            assert!(all > 2.0 * title, "{}: {all} MB", d.name);
        }
        megabytes(&later());
        assert!(megabytes(&cards::files().collect::<Vec<_>>()) < 0.5);
        megabytes(&gear());
    }

    /// What each level waits for once it is built is what its map's list
    /// named before it was: a file left out would never come, and the match
    /// would open on a grey box.
    #[test]
    fn a_maps_files_are_what_its_level_waits_for() {
        use crate::level::{BoxLook, GrassPart, GroundMesh, LevelPart};
        use bevy::ecs::system::RunSystemOnce;
        use boulders::{Boulder, Pylon, Stone, GLB};
        for d in sim::maps::ALL {
            let mut world = World::new();
            world.init_resource::<Assets<Mesh>>();
            world.init_resource::<Assets<Image>>();
            world.init_resource::<Assets<StandardMaterial>>();
            world.init_resource::<Assets<crate::look::water::WaterMaterial>>();
            world.init_resource::<Assets<crate::look::cloud_sea::CloudSeaMaterial>>();
            world.init_resource::<crate::look::trees::TreeCards>();
            let id = d.id;
            let built = world.run_system_once(
                move |mut commands: Commands,
                      mut meshes: ResMut<Assets<Mesh>>,
                      mut mats: ResMut<Assets<StandardMaterial>>,
                      mut water: ResMut<Assets<crate::look::water::WaterMaterial>>,
                      mut cloud: ResMut<Assets<crate::look::cloud_sea::CloudSeaMaterial>>,
                      mut images: ResMut<Assets<Image>>,
                      mut cards: ResMut<crate::look::trees::TreeCards>,
                      old: Query<Entity, With<LevelPart>>| {
                    level::build(
                        &mut commands,
                        &mut meshes,
                        &mut mats,
                        &mut water,
                        &mut cloud,
                        &mut images,
                        &mut cards,
                        &old,
                        id,
                    );
                },
            );
            assert!(built.is_ok());
            let mut want: std::collections::BTreeSet<PathBuf> = Default::default();
            let mut set = |name: &str| {
                if textures::photographed().any(|p| p == name) {
                    want.extend(textures::files(name));
                }
            };
            let snow = crate::look::mood::of(id).snow;
            for g in world.query::<&GroundMesh>().iter(&world) {
                textures::layers(g.isle, snow)
                    .iter()
                    .for_each(|&l| set(textures::GROUND[l]));
            }
            for l in world.query::<&BoxLook>().iter(&world) {
                level::set_of(l.0).into_iter().for_each(&mut set);
            }
            built::looks(id).filter_map(level::set_of).for_each(&mut set);
            if world.query::<&GrassPart>().iter(&world).next().is_some() {
                want.insert(textures::GRASS_CARD.into());
            }
            if world.query::<&rock::Mass>().iter(&world).next().is_some() {
                want.extend(rock::PIECE_GLB.map(PathBuf::from));
            }
            let block = |b: &Boulder| {
                let fit = if b.pale { boulders::fit_isle } else { boulders::fit };
                fit(b.max - b.min, b.key).map(|(model, _)| model)
            };
            let mut models: Vec<usize> = world.query::<&Boulder>().iter(&world).filter_map(block).collect();
            models.extend(world.query::<&Pylon>().iter(&world).map(|p| p.model));
            models.extend(world.query::<&Stone>().iter(&world).map(|s| s.model));
            want.extend(models.into_iter().map(|m| PathBuf::from(GLB[m])));
            let named: std::collections::BTreeSet<PathBuf> = level::files(d).into_iter().collect();
            let missed: Vec<_> = want.difference(&named).collect();
            assert!(missed.is_empty(), "{}: never fetched: {missed:?}", d.name);
            // And hardly more: a rock block no box took, the masses' pieces.
            let spare: Vec<_> = named
                .difference(&want)
                .filter(|f| !f.starts_with("models/rock"))
                .collect();
            assert!(spare.is_empty(), "{}: fetched for nothing: {spare:?}", d.name);
        }
    }
}
