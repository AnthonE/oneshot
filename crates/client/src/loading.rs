//! Whether what the camera sees is all there yet, and the screen a match
//! opens under while it isn't: after Gates' `client/src/render/loading.rs`
//! (MIT), trimmed to an arena's wait.
//!
//! **The wait is on state, never on a clock.** [`Settle`] counts what a
//! level is made of: the files this screen draws from loaded, and no others
//! (`stages.rs`), the level built for this link (`front::LinkGen`), every
//! ground, box and grass part in its textures, a match's models drawn warm
//! (`look/prewarm.rs`) and its icons made (`look/icons.rs`), and no render
//! pipeline still compiling (`look/pipelines.rs`), held [`DONE_FRAMES`]
//! because the pipeline count is the render world's and arrives a frame
//! late. The title's curtain
//! (`front.rs`), this overlay, the `--shot` capture (`look/shot.rs`) and the
//! browser's `__oneshot.ready` all read it.
//!
//! **The server waits for it.** Once the level is there the session says so
//! (`Msg::Loaded`), and the room holds its countdown at its start until
//! everyone seated has (at most `room::LOAD_WAIT_MS`), so nobody's countdown
//! is spent under this screen. The match is still live the moment the
//! welcome lands (`front::poll`): the session runs, the controls send, Esc
//! opens the menu over it. The overlay covers the frames a level spends
//! arriving (pieces in grey, models popping in, on the desktop a skipped
//! draw while its pipeline compiles) and the announcer waits under it
//! ([`Cover`]). It waits as long as the load is moving, however slow the
//! line or the machine: it lifts whatever is still missing only once nothing
//! has moved, not a byte of a file, for [`STUCK_S`] (and [`STUCK_FRAMES`]),
//! or its files are in and [`GIVE_UP_S`] have gone by, so a load that never
//! finishes shows a level dressing in rather than a wall; over a match
//! already being played (a casual join mid-match) once only shaders are
//! left, after [`LIVE_GUARD_S`] of them.
//!
//! **The title waits too.** The same overlay is over the whole title, its
//! menus with it, until the backdrop is there; the title takes no clicks,
//! keys or pad under it, and the page's splash stays up over it until it
//! lifts (`window.__oneshot.loaded`, `web/boot.js`).
//!
//! The same on the desktop and in a browser: one camera, so the overlay is
//! drawn with the UI pipeline every screen before it already built (Gates
//! needed a camera of its own for its loading screen only because its world
//! camera's UI pass was compiled first there).

use bevy::prelude::*;

use crate::asset_fetch::{self, Tally};
use crate::front::{Front, InMatch, LinkGen};
use crate::level::{BoxLook, ClutterPart, Dressed, GrassPart, GroundMesh, LevelPart};
use crate::look::pipelines::PipelineBacklog;
use crate::look::prewarm::{Unwarmed, Warming};
use crate::look::{boulders, built, icons};
use crate::stages::Wants;
use crate::{ui, LinkRes};

/// Frames everything must read done before it counts.
pub const DONE_FRAMES: u32 = 3;
/// Frames with nothing but pipelines left and their count not moving before
/// it counts anyway: a shader that never loads is a bug, but it mustn't
/// keep a screen up.
pub const PIPELINE_STALL_FRAMES: u32 = 300;
/// The overlay lifts whatever is still arriving once no count has moved for
/// this many seconds and this many frames (a load that is stuck, not slow:
/// a software GPU takes seconds a frame and a minute a level)…
pub const STUCK_S: f64 = 20.0;
pub const STUCK_FRAMES: u32 = 60;
/// …or this many seconds after its files are all in, moving or not.
pub const GIVE_UP_S: f64 = 120.0;
/// Over a match already being played (a casual join takes a seat
/// mid-match and spawns at once), with nothing left but shaders, after this
/// many: whoever is there can shoot, so a piece still coming in beats a wall
/// the player can't see past.
pub const LIVE_GUARD_S: f64 = 1.5;
/// The bar's share that is a cold load's files, and of that how much is
/// their bytes coming, the rest their loading: most of a stranger's wait.
const FILES_SHARE: f32 = 0.7;
const BYTES_SHARE: f32 = 0.7;
/// How long the overlay takes to fade into the match.
const FADE_S: f32 = 0.35;
/// The bar, in pixels at 1280 by 720 (the title's panel is 380 wide).
const BAR_W: f32 = 520.0;
const BAR_H: f32 = 8.0;
/// The map's name, and under it whose it is on a map somebody sent us: on a
/// phone as large as it takes to be read, never larger than the map's.
const NAME_PX: f32 = 18.0;
const BY_PX: f32 = 14.0;
/// The sweep along the bar while something has no count to show (shaders
/// compiling): its width as a share of the bar, and seconds a pass. The
/// page's splash bar moves the same way (`web/index.html`).
const SWEEP_W: f32 = 22.0;
const SWEEP_S: f32 = 1.2;
/// Above the HUD, under the Esc menu and the settings (both 10).
const Z: i32 = 9;

/// The clear colour once a level is spawned: where a sky isn't drawn yet
/// (its pipeline still compiling) it is a sky's colour, not a hole.
pub const SKY_CLEAR: Color = Color::srgb(0.62, 0.77, 0.91);

/// What a level is made of, counted this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Progress {
    /// The files it draws from: loaded (or lost for good), and their bytes
    /// here, each of how many.
    pub files: Tally,
    /// The level is spawned for this link.
    pub built: bool,
    /// Its parts in their textures, of all its parts.
    pub parts: (usize, usize),
    /// Warm draws and icons still out, and still to be made.
    pub warming: usize,
    /// Render pipelines still compiling.
    pub pipelines: u32,
}

impl Progress {
    fn loaded(&self) -> bool {
        self.files.files.0 >= self.files.files.1
    }

    /// Everything but the pipelines.
    pub fn built(&self) -> bool {
        self.loaded() && self.built && self.parts.0 >= self.parts.1 && self.warming == 0
    }

    pub fn done(&self) -> bool {
        self.built() && self.pipelines == 0
    }

    /// The bar: its files as their bytes come and as they are loaded, on a
    /// load that had some to fetch (`cold`); then four equal steps, the
    /// parts' counted as they dress.
    pub fn fraction(&self, cold: bool) -> f32 {
        let of = |(d, n): (usize, usize)| if n == 0 { 1.0 } else { (d as f32 / n as f32).min(1.0) };
        let step = |done: bool| if done { 1.0 } else { 0.0 };
        let files = of(self.files.bytes) * BYTES_SHARE + of(self.files.files) * (1.0 - BYTES_SHARE);
        let parts = if self.built { of(self.parts) } else { 0.0 };
        let steps = (step(self.built) + parts + step(self.loaded() && self.warming == 0) + step(self.done())) / 4.0;
        if cold {
            files * FILES_SHARE + steps * (1.0 - FILES_SHARE)
        } else {
            steps
        }
    }

    /// The line over the bar.
    pub fn stage(&self) -> String {
        let (here, all) = self.files.bytes;
        if here < all {
            const MB: f32 = 1e6;
            format!("LOADING · {:.1} OF {:.1} MB", here as f32 / MB, all as f32 / MB)
        } else if !self.loaded() {
            format!("UNPACKING · {} OF {}", self.files.files.0, self.files.files.1)
        } else if !self.built {
            "BUILDING THE LEVEL".into()
        } else if self.parts.0 < self.parts.1 {
            format!("DRESSING THE LEVEL · {} OF {}", self.parts.0, self.parts.1)
        } else if self.warming > 0 {
            "WARMING THE MODELS".into()
        } else if self.pipelines > 0 {
            format!("COMPILING SHADERS · {}", self.pipelines)
        } else {
            "READY".into()
        }
    }
}

/// A loading overlay is up (not fading): the title takes no input and the
/// announcer waits. Up from the first frame, until there is nothing to
/// cover or it lifts.
#[derive(Resource)]
pub struct Cover {
    pub up: bool,
}

impl Default for Cover {
    fn default() -> Self {
        Cover { up: true }
    }
}

/// Not under a loading overlay (a run condition).
pub fn uncovered(cover: Res<Cover>) -> bool {
    !cover.up
}

/// Whether the current link's level is all there.
#[derive(Resource, Default)]
pub struct Settle {
    /// The link (`LinkGen`) these counts are about.
    gen: Option<u32>,
    /// And its welcome: a cup's next heat comes on the same link, and its
    /// level is built again (`crate::Built`).
    welcomes: u32,
    /// When that link came (real seconds), when its files were all in, and
    /// since when only shaders are left.
    since: f64,
    loaded_at: Option<f64>,
    built_at: Option<f64>,
    /// It had files to fetch; and how far the bar has gone, which never goes
    /// back (a file's size is a guess till its answer comes).
    cold: bool,
    far: f32,
    /// When a count last moved, and frames since; and the most bytes there
    /// have been, as a file that breaks part way and is asked for again
    /// counts down and up, and is no nearer.
    moved: (f64, u32),
    most: usize,
    held: u32,
    /// The pipeline count last frame, and frames it hasn't moved.
    stall: (u32, u32),
    ready: bool,
    /// Ready, and nothing over it: no curtain, no loading overlay
    /// ([`shown`]).
    shown: bool,
    pub now: Progress,
}

impl Settle {
    /// Everything there (latched for the link: a pipeline compiled later,
    /// for a rocket's first flight, doesn't bring a screen back).
    pub fn ready(&self) -> bool {
        self.ready
    }

    /// Ready, and on screen with nothing over it.
    pub fn shown(&self) -> bool {
        self.shown
    }

    pub fn gen(&self) -> Option<u32> {
        self.gen
    }

    /// Seconds since this link came.
    pub fn age(&self, now: f64) -> f64 {
        now - self.since
    }

    /// How far the bar is, 0 to 1.
    pub fn fraction(&self) -> f32 {
        self.far
    }

    /// Past waiting for: stuck ([`STUCK_S`], [`STUCK_FRAMES`]) or past
    /// [`GIVE_UP_S`]. The title's (`title`) counts only once its level is
    /// built.
    pub fn given_up(&self, now: f64, title: bool) -> bool {
        if title && !self.now.built {
            return false;
        }
        let (at, frames) = self.moved;
        let long = self.loaded_at.is_some_and(|t| now - t >= GIVE_UP_S);
        (now - at >= STUCK_S && frames >= STUCK_FRAMES) || long
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<Settle>()
        .init_resource::<Cover>()
        .add_plugins(crate::look::pipelines::plugin)
        .add_systems(
            Update,
            (settle, start, update, fade)
                .chain()
                .after(crate::level::dress_level)
                .after(crate::look::prewarm::retire),
        )
        .add_systems(PostUpdate, shown);
}

/// A level's parts that wait for their textures, and whether each has them.
type Parts<'w, 's> = Query<
    'w,
    's,
    Has<Dressed>,
    (
        With<LevelPart>,
        Or<(
            With<GroundMesh>,
            With<BoxLook>,
            With<GrassPart>,
            With<ClutterPart>,
            // Scenery out of reach (`look/boulders.rs`).
            With<boulders::Stone>,
            // A hall's floors, until they are laid (`look/floor_shade.rs`).
            With<crate::look::floor_shade::Waits>,
        )>,
    ),
>;

/// An arena's built things, there once their meshes are.
type Pieces<'w, 's> = (
    Query<'w, 's, &'static Mesh3d, With<built::Piece>>,
    Res<'w, Assets<Mesh>>,
    Res<'w, AssetServer>,
);

/// A match's models being drawn warm, and its icons.
type Drawing<'w, 's> = (
    Query<'w, 's, (), Or<(With<Warming>, With<icons::Sitter>)>>,
    Option<Res<'w, Unwarmed>>,
    Option<Res<'w, icons::GunIcons>>,
);

/// This frame's counts, and whether they add up to a level.
#[allow(clippy::too_many_arguments)]
pub(crate) fn settle(
    mut s: ResMut<Settle>,
    built: Res<crate::Built>,
    gen: Option<Res<LinkGen>>,
    backlog: Res<PipelineBacklog>,
    wants: Res<Wants>,
    parts: Parts,
    (pieces, meshes, server): Pieces,
    (drawing, unwarmed, drawn): Drawing,
    time: Res<Time<Real>>,
    mut clear: ResMut<ClearColor>,
    mut link: NonSendMut<LinkRes>,
) {
    let now = time.elapsed_secs_f64();
    let g = gen.map_or(0, |g| g.0);
    let welcomes = link.0.session().welcomes;
    if s.gen != Some(g) || s.welcomes != welcomes {
        *s = Settle {
            gen: Some(g),
            welcomes,
            since: now,
            moved: (now, 0),
            ..default()
        };
    }
    // Latched for the link: nothing left to count (every part, every file)
    // until the next one.
    if s.ready || !wants.about(g, welcomes) {
        return;
    }
    let there = pieces
        .iter()
        .map(|m| meshes.contains(&m.0) || server.load_state(&m.0).is_failed());
    let undrawn = unwarmed.map_or(0, |u| u.0) + usize::from(wants.matched && drawn.is_none());
    let p = Progress {
        files: asset_fetch::tally(&wants.files),
        built: built.0 == Some((g, welcomes)),
        parts: parts
            .iter()
            .chain(there)
            .fold((0, 0), |(d, n), dressed| (d + dressed as usize, n + 1)),
        warming: drawing.iter().count() + undrawn,
        pipelines: backlog.pending(),
    };
    s.cold |= !p.loaded();
    s.far = s.far.max(p.fraction(s.cold));
    s.loaded_at = p.loaded().then(|| s.loaded_at.unwrap_or(now));
    s.built_at = p.built().then(|| s.built_at.unwrap_or(now));
    let bytes = p.files.bytes.0;
    let mut was = s.now;
    was.files.bytes.0 = bytes;
    s.moved = if p != was || bytes > s.most {
        (now, 0)
    } else {
        (s.moved.0, s.moved.1 + 1)
    };
    s.most = s.most.max(bytes);
    s.now = p;
    if p.built && clear.0 != SKY_CLEAR {
        clear.0 = SKY_CLEAR;
    }
    s.held = if p.done() { s.held + 1 } else { 0 };
    let (last, frames) = s.stall;
    s.stall = (
        p.pipelines,
        if p.built() && p.pipelines > 0 && p.pipelines == last {
            frames + 1
        } else {
            0
        },
    );
    let stalled = s.stall.1 >= PIPELINE_STALL_FRAMES;
    if stalled {
        warn!(
            "oneshot: {} pipelines still compiling after {PIPELINE_STALL_FRAMES} frames; counting the level as there",
            p.pipelines
        );
    }
    if s.held >= DONE_FRAMES || stalled {
        s.ready = true;
        // The server's countdown stops waiting for us (a match's link).
        link.0.session_mut().loaded();
        info!(
            "oneshot: the level is there after {:.1} s ({} parts, link {g})",
            s.age(now),
            p.parts.1
        );
    }
}

/// The overlay over a new match.
#[derive(Component)]
pub struct LoadingRoot {
    gen: u32,
    /// Over the title (else a match).
    title: bool,
    /// Over a match already being played as it came (a casual join).
    live: bool,
}

#[derive(Component)]
struct Bar;

#[derive(Component)]
struct Sweep;

#[derive(Component)]
struct Stage;

/// On its way out: alpha from 1 to 0 over [`FADE_S`], then despawned.
#[derive(Component)]
struct Fading {
    t: f32,
    /// The factor applied so far, so each frame scales by the ratio.
    k: f32,
}

/// A new match (a link swapped in by the welcome), or the title on a new
/// backdrop: the overlay over it, until its level is there. No title (a
/// picture, the pose mode), none.
#[allow(clippy::too_many_arguments)]
fn start(
    mut commands: Commands,
    in_match: Option<Res<InMatch>>,
    gen: Option<Res<LinkGen>>,
    front: Option<Res<Front>>,
    link: NonSend<LinkRes>,
    settle: Res<Settle>,
    (hands, scale): (crate::words::Hands, Res<UiScale>),
    roots: Query<(Entity, &LoadingRoot)>,
    mut shown_for: Local<Option<(u32, u32, bool)>>,
) {
    let (Some(in_match), Some(gen)) = (in_match, gen) else {
        return;
    };
    // A new link, or a new welcome on it (a cup's next heat), or the
    // title after a match.
    let key = (gen.0, link.0.session().welcomes, in_match.0);
    if *shown_for == Some(key) {
        return;
    }
    *shown_for = Some(key);
    for (e, _) in &roots {
        commands.entity(e).despawn();
    }
    if !in_match.0 {
        // Already there (the title's backdrop built again as it was): no
        // flash of a loading screen.
        if !(settle.ready() && settle.gen() == Some(gen.0)) {
            commands
                .spawn((
                    LoadingRoot {
                        gen: gen.0,
                        title: true,
                        live: false,
                    },
                    ui::screen(ui::BG),
                ))
                .insert(GlobalZIndex(Z))
                .with_children(|p| {
                    p.spawn(ui::wordmark_at("ARENA SLAYER", AlignItems::Center));
                    p.spawn((
                        ui::strong("LOADING", 18.0, ui::TEXT_COLOR),
                        Node {
                            margin: UiRect::top(Val::Px(22.0)),
                            ..default()
                        },
                    ));
                    loading_bar(p);
                });
        }
        return;
    }
    let map_id = link.0.session().map_id;
    // A casual join mid-match is into a match already being played.
    let live = link.0.session().core.phase() == sim::world::Phase::Playing;
    let foot = if !live {
        "The match starts once everyone has loaded"
    } else {
        "The match has started"
    };
    // A phone has no Esc.
    let esc = hands
        .menu()
        .map_or_else(String::new, |k| format!(" · {k} opens the menu"));
    let def = sim::maps::ALL.iter().find(|d| d.id == map_id);
    let map = def.map_or("THE MAP", |d| d.name);
    // Whose it is, a contributor's (CONTRIBUTING.md): none on ours.
    let by = def.map_or("", |d| d.by);
    let mode = front.map_or("", |f| crate::front::mode_name(f.mode));
    commands
        .spawn((
            LoadingRoot {
                gen: gen.0,
                title: false,
                live,
            },
            ui::screen(ui::BG),
        ))
        .insert(GlobalZIndex(Z))
        .with_children(|p| {
            p.spawn(ui::wordmark_at(&mode.to_uppercase(), AlignItems::Center));
            // The side, the goal and the keys, while there is time to read.
            crate::words::brief(p, link.0.session(), &hands, scale.0);
            p.spawn((
                ui::strong(format!("LOADING {}", map.to_uppercase()), NAME_PX, ui::TEXT_COLOR),
                Node {
                    margin: UiRect::top(Val::Px(22.0)),
                    ..default()
                },
            ));
            if !by.is_empty() {
                // The name as they write it, close under the map's.
                let px = crate::words::legible(BY_PX, scale.0).min(NAME_PX);
                p.spawn((
                    ui::label(format!("by {by}"), px, ui::DIM),
                    Node {
                        margin: UiRect::top(Val::Px(-6.0)),
                        ..default()
                    },
                ));
            }
            loading_bar(p);
            p.spawn(ui::label(format!("{foot}{esc}"), 12.0, ui::FAINT));
        });
}

/// The line naming what is left, and the bar under it.
fn loading_bar(p: &mut ChildSpawnerCommands) {
    p.spawn((Stage, ui::strong(Progress::default().stage(), 12.0, ui::FAINT)));
    p.spawn((
        Node {
            width: Val::Px(BAR_W),
            height: Val::Px(BAR_H),
            margin: UiRect::vertical(Val::Px(6.0)),
            border: UiRect::all(Val::Px(1.0)),
            overflow: Overflow::clip(),
            ..default()
        },
        BackgroundColor(ui::ROW_IDLE),
        BorderColor::all(ui::RULE),
    ))
    .with_children(|track| {
        track.spawn((
            Bar,
            Node {
                width: Val::Percent(0.0),
                height: Val::Percent(100.0),
                ..default()
            },
            BackgroundColor(ui::MARK),
        ));
        track.spawn((
            Sweep,
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(SWEEP_W),
                height: Val::Percent(100.0),
                left: Val::Percent(-SWEEP_W),
                ..default()
            },
            BackgroundColor(ui::MARK.with_alpha(0.55)),
        ));
    });
}

/// The bar and its line; lifted once the level is there, or the guard is up.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn update(
    mut commands: Commands,
    settle: Res<Settle>,
    mut cover: ResMut<Cover>,
    time: Res<Time<Real>>,
    roots: Query<(Entity, &LoadingRoot), Without<Fading>>,
    mut bar: Query<&mut Node, (With<Bar>, Without<Sweep>)>,
    mut sweep: Query<&mut Node, (With<Sweep>, Without<Bar>)>,
    mut stage: Query<&mut Text, With<Stage>>,
    mut link: NonSendMut<LinkRes>,
) {
    let now = time.elapsed_secs_f64();
    let p = settle.now;
    let mut up = false;
    for (e, root) in &roots {
        let ours = settle.gen() == Some(root.gen);
        let live = root.live && settle.built_at.is_some_and(|t| now - t >= LIVE_GUARD_S);
        let guard = live || settle.given_up(now, root.title);
        if ours && (settle.ready() || guard) {
            if !settle.ready() {
                warn!("oneshot: the loading overlay lifted at its guard, at {}", p.stage());
                // We are there all the same, and the match is not to wait on.
                if !root.title {
                    link.0.session_mut().loaded();
                }
            }
            commands.entity(e).insert(Fading { t: 0.0, k: 1.0 });
        } else {
            up = true;
        }
    }
    if cover.up != up {
        cover.up = up;
    }
    for mut n in &mut bar {
        let w = Val::Percent(settle.fraction() * 100.0);
        if n.width != w {
            n.width = w;
        }
    }
    for mut n in &mut sweep {
        let busy = p.built() && p.pipelines > 0;
        n.display = if busy { Display::Flex } else { Display::None };
        if busy {
            let t = (time.elapsed_secs() / SWEEP_S).fract();
            n.left = Val::Percent(-SWEEP_W + t * (100.0 + SWEEP_W));
        }
    }
    for mut t in &mut stage {
        let line = p.stage();
        if t.0 != line {
            t.0 = line;
        }
    }
}

/// Fades whatever is fading. Bevy's UI has no group opacity, so every
/// colour under the root is scaled by the same factor (Gates' `fade`).
#[allow(clippy::type_complexity)]
fn fade(
    mut commands: Commands,
    time: Res<Time<Real>>,
    mut roots: Query<(Entity, &mut Fading)>,
    children: Query<&Children>,
    mut colours: Query<(
        Option<&mut BackgroundColor>,
        Option<&mut BorderColor>,
        Option<&mut TextColor>,
        Option<&mut TextShadow>,
    )>,
) {
    for (root, mut f) in &mut roots {
        f.t += time.delta_secs();
        let k = (1.0 - f.t / FADE_S).max(0.0);
        if k <= 0.0 {
            commands.entity(root).despawn();
            continue;
        }
        let r = k / f.k;
        f.k = k;
        let scale = |c: &mut Color| {
            let a = c.alpha();
            c.set_alpha(a * r);
        };
        for e in std::iter::once(root).chain(children.iter_descendants(root)) {
            let Ok((bg, border, text, shadow)) = colours.get_mut(e) else {
                continue;
            };
            if let Some(mut c) = bg {
                scale(&mut c.0);
            }
            if let Some(mut c) = border {
                scale(&mut c.top);
                scale(&mut c.right);
                scale(&mut c.bottom);
                scale(&mut c.left);
            }
            if let Some(mut c) = text {
                scale(&mut c.0);
            }
            if let Some(mut c) = shadow {
                scale(&mut c.color);
            }
        }
    }
}

/// Ready, and nothing over it: no curtain still up and no overlay.
pub(crate) fn shown(
    mut settle: ResMut<Settle>,
    curtains: Query<&BackgroundColor, With<crate::front::Curtain>>,
    overlays: Query<(), With<LoadingRoot>>,
) {
    let clear = curtains.iter().all(|c| c.0.alpha() <= 0.0) && overlays.is_empty();
    let want = settle.ready && clear;
    if settle.shown != want {
        settle.shown = want;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Its files all in.
    fn p(built: bool, parts: (usize, usize), warming: usize, pipelines: u32) -> Progress {
        Progress {
            files: Tally {
                files: (3, 3),
                bytes: (900, 900),
            },
            built,
            parts,
            warming,
            pipelines,
        }
    }

    /// Nothing built yet, its files on their way.
    fn coming(files: usize, bytes: usize) -> Progress {
        Progress {
            files: Tally {
                files: (files, 4),
                bytes: (bytes, 8_000_000),
            },
            ..default()
        }
    }

    #[test]
    fn done_needs_every_count_and_the_bar_says_how_far() {
        assert_eq!(coming(0, 0).fraction(true), 0.0);
        assert!(!p(true, (3, 4), 0, 0).done());
        assert!(!p(true, (4, 4), 2, 0).done());
        assert!(!p(true, (4, 4), 0, 5).done());
        assert!(p(true, (4, 4), 0, 5).built());
        assert!(p(true, (4, 4), 0, 0).done());
        // A full bar is a level that's there, and not before.
        for cold in [false, true] {
            assert_eq!(p(true, (4, 4), 0, 0).fraction(cold), 1.0);
            assert!(p(true, (4, 4), 0, 5).fraction(cold) < 1.0);
            assert!(p(true, (2, 4), 1, 0).fraction(cold) > p(true, (0, 4), 1, 0).fraction(cold));
        }
        // It moves with the bytes that come, and with each file loaded, and a
        // level all dressed but for a file is not there.
        let bar = [
            coming(0, 0),
            coming(0, 4_000_000),
            coming(0, 8_000_000),
            coming(3, 8_000_000),
        ];
        assert!(bar.is_sorted_by(|a, b| a.fraction(true) < b.fraction(true)));
        let missing = Progress {
            files: coming(3, 8_000_000).files,
            ..p(true, (4, 4), 0, 0)
        };
        assert!(!missing.done() && missing.fraction(true) < 1.0);
    }

    #[test]
    fn the_line_names_what_is_left() {
        assert_eq!(coming(1, 2_500_000).stage(), "LOADING · 2.5 OF 8.0 MB");
        assert_eq!(coming(1, 8_000_000).stage(), "UNPACKING · 1 OF 4");
        assert_eq!(p(false, (0, 0), 0, 0).stage(), "BUILDING THE LEVEL");
        assert_eq!(p(true, (1, 3), 0, 0).stage(), "DRESSING THE LEVEL · 1 OF 3");
        assert_eq!(p(true, (3, 3), 1, 0).stage(), "WARMING THE MODELS");
        assert_eq!(p(true, (3, 3), 0, 7).stage(), "COMPILING SHADERS · 7");
        assert_eq!(p(true, (3, 3), 0, 0).stage(), "READY");
    }
}
