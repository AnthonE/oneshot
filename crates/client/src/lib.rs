//! The game client: Bevy on the desktop and in the browser
//! (docs/DESIGN.md §2, §16 milestone 12). **It draws, it never decides**:
//! everything it shows comes from client-net's session (the server's
//! snapshots and the prediction of our own fighter and vehicle), and all it
//! sends back is the controls.
//!
//! The level from the sim's map in Gates' light, sky, ground and grass
//! (docs/RIP.md §9); Triple T bodies with guns in hand; the gun in view,
//! effects and sound; a first-person camera (a chase camera at the wheel,
//! the death cam over your own body when dead); the three.js page's
//! controls; the HUD; and the game's own screens in Gates' style: the
//! title (`front`), the Esc menu (`pause`) and the settings (`options`),
//! the same on the desktop and in a browser, where the page
//! (`crates/client/web/index.html`) only finds the server and signs in, and
//! calls `launch()`.

pub mod asset_fetch;
pub mod binds;
pub mod cards;
pub mod challenges;
pub mod clip;
pub mod config;
#[cfg(not(target_arch = "wasm32"))]
pub mod crash;
pub mod display;
pub mod door;
#[cfg(not(target_arch = "wasm32"))]
pub mod elo;
pub mod film;
pub mod flags;
pub mod front;
pub mod hints;
pub mod hud;
pub mod items;
pub mod level;
pub mod link;
pub mod loading;
pub mod look;
pub mod marks;
pub mod medals;
pub mod moments;
pub mod night;
pub mod nodes;
pub mod options;
pub mod pad;
pub mod party;
pub mod pause;
pub mod plate;
pub mod pointer;
pub mod pose;
pub mod scope;
pub mod scores;
pub mod settings;
pub mod shot;
pub mod siege;
pub mod sound;
pub mod stages;
pub mod sticks;
pub mod tags;
pub mod tally;
pub mod touch;
pub mod ui;
pub mod visor;
#[cfg(not(target_arch = "wasm32"))]
pub mod window_icon;
pub mod words;

use std::collections::BTreeMap;

use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll};
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use sim::consts::PITCH_MAX;
use sim::input::*;

use crate::link::Link;

/// The connection, on the app's own thread (a browser's isn't `Send`).
pub struct LinkRes(pub Box<dyn Link>);

/// Where we look, in radians: ours, never the server's (aim is drawn with
/// no round trip).
#[derive(Resource, Default)]
pub struct Look {
    yaw: f32,
    pitch: f32,
    /// Scoped in (`level` > 0, on a gun that has a scope).
    pub zoom: bool,
    /// The scope's level: 0 off, 1, 2 (the snipers' second). A click steps
    /// it, a hold lets go of it on release; a hit, a reload, a melee, a
    /// throw or another gun takes it off, as Halo 2's.
    pub level: u8,
    /// When the right button last went down (ms, the link's clock).
    scope_down: f64,
    /// Our own fighter last frame, to see what knocks the scope off.
    scope_was: Option<ScopeWas>,
    /// The trigger counts: not still held from the click that took the
    /// mouse (that click only takes it, as on the page).
    armed: bool,
    /// The scope's magnification as drawn: eased toward
    /// [`Look::magnification`] at [`ZOOM_RATE`] (`view`). The view narrows
    /// by it and the mouse slows by it; 0 until the first frame (read as 1).
    mag: f32,
    /// The link (`front::LinkGen`) and welcome, and whether our fighter was
    /// alive last frame: a spawn turns us the way it faces (`face_spawn`).
    lived: Option<((u32, u32), bool)>,
    /// Our seat was a bot's a moment ago (`Session::awaited`): where its
    /// fighter was last seen, and the tick then ([`face_spawn`]).
    handed: Option<(sim::geom::V3, u32)>,
}

/// How fast a scope comes up and goes down: `1 − exp(−k·dt)` a frame
/// (Gates' `VIEWMODEL_RAISE_RATE`): halfway to a 2x in 50 ms.
const ZOOM_RATE: f32 = 14.0;

/// What [`Look::level`] watches on our own fighter from frame to frame.
#[derive(Clone, Copy, PartialEq, Eq)]
struct ScopeWas {
    arm: u8,
    cur: u8,
    vitals: i32,
    reloading: bool,
    meleeing: bool,
    throwing: bool,
}

/// A press held longer than this is a hold: the scope goes on release.
const SCOPE_HOLD_MS: f64 = 300.0;

impl Look {
    /// The magnification drawn: 1 unscoped.
    pub fn magnification(&self, arm: &sim::arms::Arm) -> f32 {
        if self.zoom {
            arm.zoom_at(self.level) as f32
        } else {
            1.0
        }
    }

    /// The magnification as drawn, eased (`mag`): what the view, the
    /// mouse and everything shown behind a scope go by.
    pub fn drawn_mag(&self) -> f32 {
        self.mag.max(1.0)
    }

    /// Behind the scope, as drawn: the eased zoom halfway to `arm`'s
    /// first level. The gun goes and the scope's ring comes together.
    pub fn scoped(&self, arm: &sim::arms::Arm) -> bool {
        let first = arm.zoom_at(1) as f32;
        first > 1.0 && self.drawn_mag() >= 1.0 + (first - 1.0) * 0.5
    }

    /// One frame's ease toward what `f` is: scoped (`level`). The crouch
    /// is the sim's own, over `CROUCH_TICKS` (`Body::eye_h`).
    fn ease(&mut self, f: &sim::fighter::Fighter, dt: f32) {
        let want = if f.alive {
            self.magnification(sim::arms::arm(f.gun().arm))
        } else {
            1.0
        };
        let mag = self.drawn_mag();
        self.mag = mag + (want - mag) * (1.0 - (-ZOOM_RATE * dt).exp());
        // A hair from there is there: no tail of 1.0001 a scope never
        // leaves.
        if (self.mag - want).abs() < 0.005 {
            self.mag = want;
        }
    }

    /// Out of the scope at once, no ease (a film's cut).
    pub fn unscope(&mut self) {
        self.zoom = false;
        self.level = 0;
        self.mag = 1.0;
    }
}

/// The link (by `front::LinkGen`) and welcome this level was built for.
#[derive(Resource, Clone, Copy, Default, PartialEq, Eq)]
pub struct Built(Option<(u32, u32)>);

impl Built {
    /// Whether the level for this link and welcome is up. What hangs its
    /// own parts on a level (the pads' guns, the flags, Siege's nodes)
    /// waits for it: parts made a frame before `rebuild` saw the welcome
    /// went down with the old level and were never made again.
    pub fn is(&self, gen: Option<&front::LinkGen>, welcomes: u32) -> bool {
        self.0 == Some((gen.map_or(0, |g| g.0), welcomes))
    }
}

/// Drawn things by their slot (a fighter with the side and look its body
/// was made in, a hull with the kind and turret it was made as). Made once
/// and kept: fog hiding someone hides their body or hull, it doesn't throw
/// it away, so their coming back costs nothing (a skinned scene, its
/// materials and shield shells, made mid-fight, was a hitch).
#[derive(Resource, Default)]
struct Drawn {
    fighters: BTreeMap<u8, (Entity, u8, proto::Look)>,
    vehicles: BTreeMap<u8, (Entity, u8, u8)>,
}

#[derive(Component)]
pub struct Eye;

/// What has the mouse: the title, the match, the Esc menu, or the settings.
#[derive(States, Default, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Screen {
    Title,
    #[default]
    Playing,
    Paused,
    Settings,
    /// The last match's kills, from the title (`moments.rs`).
    Kills,
}

/// A fighter's body or a vehicle's hull, shown or hidden by `Drawn`.
#[derive(Component)]
struct Kept;

/// The kept entities' visibility (never a shield shell's).
type KeptVis<'w, 's> = Query<
    'w,
    's,
    &'static mut Visibility,
    (
        With<Kept>,
        Without<look::shield::ShellPart>,
        Without<look::bodies::BodyPart>,
    ),
>;

/// What `draw_fighters` reads beside the bodies: the clock, whose feet
/// press the grass and stand on the floor (`look/foliage.rs`,
/// `look/shade.rs`), a film, and who is seen.
type FighterParts<'w> = (
    Res<'w, Time>,
    ResMut<'w, look::foliage::Walkers>,
    Option<Res<'w, film::Film>>,
    Res<'w, Seen>,
    ResMut<'w, look::shade::Under>,
);

/// What a body is made of, and the kept ones' visibility.
type BodyParts<'w, 's> = (
    ResMut<'w, Assets<Mesh>>,
    ResMut<'w, Assets<StandardMaterial>>,
    KeptVis<'w, 's>,
);

/// Shows or hides a kept entity, writing only on a change; whether it
/// changed.
fn show(vis: &mut KeptVis, e: Entity, on: bool) -> bool {
    let Ok(mut v) = vis.get_mut(e) else {
        return false;
    };
    let want = if on { Visibility::Inherited } else { Visibility::Hidden };
    let changed = *v != want;
    if changed {
        *v = want;
    }
    changed
}

/// Test driving, inputs only (`?autoplay=1`, `--autoplay`): walk the map's
/// roam route until fog shows an enemy, then close in, aim and fire. After
/// the three.js page's autopilot; it sends what a player's hands could.
#[derive(Resource, Default)]
pub struct Autoplay {
    pub on: bool,
    /// Holds the scope the whole way (`--scope`): a picture of one.
    pub scope: bool,
    leg: usize,
    frames: u64,
    /// Where we were at the last check, and when (ms): pushing ahead and
    /// not getting anywhere is stuck.
    was: (f32, f32),
    checked: f64,
    /// Walking on: the next roam point at this time (ms).
    next_leg: f64,
    /// Stuck chasing someone fog shows behind a wall: the route instead
    /// until this time (ms).
    detour: f64,
    /// The range drill instead of a fight (`--drill`, `tools/reel.sh`):
    /// stand off a wall and work the gun through its beats, [`drill`].
    pub drill: bool,
    /// When the drill took its stand (ms; 0: still walking up), and when
    /// it began to.
    stood: f64,
    walking: f64,
}

/// How often the autopilot checks it is getting somewhere, how far counts,
/// how long it walks the route when it isn't, and how long a leg may take.
const AUTO_CHECK_MS: f64 = 1500.0;
const AUTO_MOVED_M: f32 = 1.0;
const AUTO_DETOUR_MS: f64 = 4000.0;
const AUTO_LEG_MS: f64 = 20000.0;
/// Where the autopilot walks on a map with no roam points (Proving Grounds):
/// round its open lanes, as the three.js page's did.
const AUTO_LANES: [(f32, f32); 6] = [
    (-15.0, 8.0),
    (15.0, 8.0),
    (21.0, 0.0),
    (15.0, -8.0),
    (-15.0, -8.0),
    (-21.0, 0.0),
];

/// Stream messages that came before the app ran (the page waited for the
/// welcome): the HUD reads them first.
#[derive(Resource, Default)]
pub struct Early(pub Vec<proto::Msg>);

/// Radians per pixel of mouse at sensitivity 1 (`settings::SENS_DEG`).
/// Scoped, divided by the scope's zoom: the view narrows by it, so the
/// world moves under the crosshair at one speed (Gates' `input.rs`).
const SENS: f32 = settings::SENS_DEG * core::f32::consts::PI / 180.0;

/// Radians per logical px of a finger's drag at the default sensitivity
/// (`touch.rs`): about half a turn across a phone's half.
const TOUCH_SENS: f32 = 0.4 * core::f32::consts::PI / 180.0;

/// The bound actions that are plain buttons (the player's keys,
/// `binds.rs`); fire, the scope and the left trigger are `pump`'s own.
const BUTTONS: [(binds::Action, u16); 12] = [
    (binds::Action::Jump, JUMP),
    (binds::Action::Crouch, CROUCH),
    (binds::Action::Melee, MELEE),
    (binds::Action::Grenade, GRENADE),
    (binds::Action::Reload, RELOAD),
    (binds::Action::Swap, SWAP),
    (binds::Action::Use, USE),
    (binds::Action::GrenSwitch, GREN_SWITCH),
    (binds::Action::CardA, CARD_A),
    (binds::Action::CardB, CARD_B),
    (binds::Action::PickA, PICK_A),
    (binds::Action::PickB, PICK_B),
];

/// How the app runs: `autoplay` drives it (tests); `lite` draws POTATO
/// for this run, keeping the player's own rung for the file (the browser
/// gates on SwiftShader; the page also halves its canvas); `fxdemo` stages
/// the effects in front of the camera (drawing only, `look/fx/demo.rs`).
#[derive(Clone, Copy, Default, Resource)]
pub struct Opts {
    pub autoplay: bool,
    pub lite: bool,
    /// `potato` (`?potato`, `--potato`): POTATO whatever was chosen, and
    /// kept (`look/potato.rs`).
    pub potato: bool,
    /// `softgpu`: the page found its WebGPU adapter a software one, which
    /// wgpu's WebGPU backend doesn't say (`look/potato.rs`).
    pub softgpu: bool,
    /// `quality=<name>` (`?quality=`, `--quality`): that rung for this run
    /// only, and no picking for the machine: what a picture of a rung asks.
    pub quality: Option<look::quality::Quality>,
    pub fxdemo: bool,
    /// `fxstage<N>`: the demo plays only its stage `N` (`demo.rs`).
    pub fxstage: Option<u32>,
    /// No server: one fighter posed for a picture (`pose::Pose`).
    pub pose: Option<pose::Pose>,
    /// Everyone else as a capsule in the side's colour, not Triple T: a
    /// software GPU can't skin a room of them (the gate, eight seats on).
    pub capsules: bool,
    /// Open the match on the Esc menu (`menu`) or the settings
    /// (`settings`): for pictures of them (`ci/client_shot.mjs ... menu=1`).
    /// On the title, `settings` opens the settings over it.
    pub open: Screen,
    /// `graphics`: the settings, on their GRAPHICS tab.
    pub graphics: bool,
    /// The title, or straight into a mode, or neither (a picture).
    pub front: front::Start,
    /// A party a link asked for (`party=CODE`, `--party CODE`): joined.
    pub party: u32,
    /// The desktop's window stays a window this run, whatever FULLSCREEN
    /// says (`--windowed`; a picture, a film): `display::RunWindowed`.
    pub windowed: bool,
    /// `watch` / `watch=CODE` (`?watch=`, `--mode watch [--party CODE]`):
    /// straight into WATCH, following any public match (0) or that party's,
    /// a little behind (`room::spectate`).
    pub watch: Option<u32>,
    /// `streamer` (`?streamer=1`, `--streamer`): streamer mode this run,
    /// whatever the setting says (`settings::Settings::streamer`).
    pub streamer: bool,
    /// `touch` (`?touch=1`, or a page on a phone): the touch controls on
    /// from the start, not from the first finger (`touch.rs`).
    pub touch: bool,
    /// For a picture of a match: `click` puts CLICK TO PLAY up where the
    /// mouse is never free (`words::click`); `hints` tells the hints at
    /// once, the autopilot playing, and learns nothing (`hints.rs`).
    pub click: bool,
    pub hints: bool,
    /// `over`: the page's player lies over the game as it starts
    /// (`moments.rs`).
    pub over: bool,
}

/// `links=<address>` among the page's words: where kill links open.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn links_in(opts: &str) -> Option<String> {
    let mut words = opts.split([',', ' ']);
    words.find_map(|w| w.strip_prefix("links=")).map(str::to_string)
}

impl Opts {
    /// From a comma list, as the page and the command line give it.
    pub fn parse(s: &str) -> Opts {
        let has = |k: &str| s.split([',', ' ']).any(|w| w == k);
        Opts {
            autoplay: has("autoplay"),
            lite: has("lite"),
            potato: has("potato"),
            softgpu: has("softgpu"),
            quality: s
                .split([',', ' '])
                .find_map(|w| w.strip_prefix("quality=").and_then(look::quality::Quality::from_name)),
            fxdemo: has("fxdemo") || s.contains("fxstage"),
            fxstage: s
                .split([',', ' '])
                .find_map(|w| w.strip_prefix("fxstage").and_then(|n| n.parse().ok())),
            pose: None,
            capsules: has("capsules"),
            party: s
                .split([',', ' '])
                .find_map(|w| w.strip_prefix("party="))
                .and_then(proto::party::code_parse)
                .unwrap_or(0),
            front: front::Start::Off,
            graphics: has("graphics"),
            windowed: has("windowed"),
            watch: s.split([',', ' ']).find_map(|w| match w {
                "watch" => Some(0),
                w => w
                    .strip_prefix("watch=")
                    .map(|c| proto::party::code_parse(c).unwrap_or(0)),
            }),
            streamer: has("streamer"),
            touch: has("touch"),
            click: has("click"),
            hints: has("hints"),
            over: has("over"),
            open: if has("settings") || has("graphics") {
                Screen::Settings
            } else if has("menu") {
                Screen::Paused
            } else {
                Screen::Playing
            },
        }
    }
}

/// The game: the title (or straight into a mode, `opts.front`) on `door`.
pub fn game(door: door::Door, opts: Opts) -> App {
    let (link, first): (Box<dyn Link>, Screen) = match opts.front {
        // Nothing behind it: the match's level is the first built.
        front::Start::Join(_) | front::Start::Off => (Box::new(link::Still::idle()), Screen::Title),
        front::Start::Title | front::Start::Pick(_) if opts.open == Screen::Settings => {
            (front::backdrop(), Screen::Settings)
        }
        front::Start::Title | front::Start::Pick(_) => (front::backdrop(), Screen::Title),
    };
    let mut app = app_on(link, opts, first);
    front::install(&mut app, door, opts.front, opts.open);
    party::install(&mut app, opts.party);
    app
}

/// Switch off `bevy_render`'s `present_frames` span, the one span Bevy opens
/// every frame without its `trace` feature (Gates' `client-web`). In a
/// browser the logger answers a span with `performance.mark` and
/// `performance.measure`: two calls into JS a frame, and two User Timing
/// entries a frame that nothing clears, ~430,000 an hour, held by the tab.
/// A layer not interested in a callsite disables it for every layer, so the
/// span is never built at all.
fn quiet_frame_span(_: &mut App) -> Option<bevy::log::BoxedLayer> {
    use bevy::log::tracing::{subscriber::Interest, Metadata, Subscriber};
    use bevy::log::tracing_subscriber::layer::{Context, Layer};

    struct Quiet;
    fn frame_span(m: &Metadata<'_>) -> bool {
        m.is_span() && m.name() == "present_frames"
    }
    impl<S: Subscriber> Layer<S> for Quiet {
        fn register_callsite(&self, m: &'static Metadata<'static>) -> Interest {
            if frame_span(m) {
                Interest::never()
            } else {
                Interest::always()
            }
        }
        fn enabled(&self, m: &Metadata<'_>, _: Context<'_, S>) -> bool {
            !frame_span(m)
        }
    }
    Some(Box::new(Quiet))
}

/// The client on `link` with no title: a picture (`pose`), or the fx stage.
pub fn app(link: Box<dyn Link>, opts: Opts) -> App {
    app_on(link, opts, opts.open)
}

fn app_on(link: Box<dyn Link>, opts: Opts, first: Screen) -> App {
    // The asset loader's threads get a deep stack (Gates' `bin/gates.rs`):
    // `bevy_gltf` blocks on a scope while a model's textures load, and the
    // waiting IO thread runs the next queued load inside it, one nest of
    // frames per model in flight; Gates' boot overflowed the default 2 MiB
    // on a busy 4-core box. Same thread count Bevy picks; `TaskPoolPlugin`
    // keeps a pool that already exists. A browser has one thread and no pool.
    #[cfg(not(target_arch = "wasm32"))]
    bevy::tasks::IoTaskPool::get_or_init(|| {
        bevy::tasks::TaskPoolBuilder::default()
            .num_threads((bevy::tasks::available_parallelism() / 4).clamp(1, 4))
            .stack_size(32 << 20)
            .thread_name("IO Task Pool".to_string())
            .build()
    });
    let mut app = App::new();
    // A command on something already gone is logged as an error, which fails
    // e2e, and doesn't crash a player's match.
    app.set_error_handler(bevy::ecs::error::error);
    // Before `AssetPlugin`, which keeps a source already registered: this one
    // lets each file go in its turn (`asset_fetch.rs`), as the screens want
    // them (`stages.rs`).
    stages::plan();
    app.register_asset_source(bevy::asset::io::AssetSourceId::Default, asset_fetch::source("assets"))
        .add_systems(First, asset_fetch::frame.after(bevy::time::TimeSystems))
        .add_plugins(stages::plugin);
    app.add_plugins(
        DefaultPlugins
            .set(bevy::log::LogPlugin {
                custom_layer: quiet_frame_span,
                ..default()
            })
            .set(WindowPlugin {
                primary_window: Some(Window {
                    title: "oneshot".into(),
                    // WM_CLASS on X11, app_id on Wayland: what a desktop entry matches.
                    name: Some("oneshot".into()),
                    canvas: Some("#game".into()),
                    fit_canvas_to_parent: true,
                    // One frame waiting on the GPU, not wgpu's two: a
                    // frame less between the hand and the screen under
                    // vsync (a shooter's choice; a GPU that can't keep up
                    // gives a little throughput for it).
                    desired_maximum_frame_latency: core::num::NonZero::new(1),
                    ..default()
                }),
                ..default()
            })
            // No `.meta` beside our assets: don't ask the server for one.
            .set(AssetPlugin {
                meta_check: bevy::asset::AssetMetaCheck::Never,
                ..default()
            }),
    )
    // What the device can bind, read before `Startup` spawns the camera.
    .add_plugins(look::gpu::GpuPlugin)
    .insert_non_send_resource(LinkRes(link))
    // The shell's ground until a level is spawned (`loading::settle` then
    // gives it the sky's): the frames before the first UI draw are the
    // title's colour, not a flash of blue.
    .insert_resource(ClearColor(ui::BG))
    .insert_resource(Autoplay {
        on: opts.autoplay,
        ..default()
    })
    .init_resource::<Look>()
    .init_resource::<Built>()
    .init_resource::<Drawn>()
    .init_resource::<hud::HudState>()
    .init_resource::<items::Items>()
    .init_resource::<flags::Flags>()
    .init_resource::<siege::Siege>()
    .init_resource::<challenges::Challenges>()
    .init_resource::<look::rag::Blows>()
    .init_resource::<look::rag::OwnRag>()
    .init_resource::<Early>()
    .init_resource::<Now>()
    .init_resource::<Seen>()
    .init_resource::<words::Seat>()
    .add_systems(First, stamp)
    .init_resource::<look::trees::TreeCards>()
    .init_resource::<look::viewmodel::ViewMuzzles>()
    .init_resource::<look::hands::Grips>()
    .add_plugins(sound::SoundPlugin)
    .add_plugins(ui::plugin)
    .add_plugins(plate::plugin)
    .add_plugins(settings::plugin)
    // The graphics ladder after the settings it reads: its tier exists
    // before anything is spawned with it.
    .add_plugins(look::quality::plugin)
    .add_plugins(look::potato::plugin)
    .add_plugins(look::render_scale::plugin)
    .add_plugins(visor::plugin)
    .insert_resource(display::RunWindowed(opts.windowed))
    .add_plugins(display::plugin)
    .insert_state(first)
    .add_plugins(pause::plugin)
    .add_plugins(options::plugin)
    .add_plugins(pad::plugin)
    .add_plugins(touch::plugin)
    .add_plugins(loading::plugin)
    .add_plugins(moments::plugin)
    .add_plugins(look::shot::plugin)
    // F9's clip of the last half minute, and `--record` (`clip.rs`).
    .add_plugins(clip::plugin)
    .add_plugins(MaterialPlugin::<look::ground::GroundMaterial>::default())
    .add_plugins(look::textures::plugin)
    // The boxes' weathering (`look/weathering.rs`).
    .add_plugins(look::weathering::plugin)
    // A truck's wear (`look/truck.rs`).
    .add_plugins(look::truck::plugin)
    .add_plugins(look::turret::plugin)
    .add_plugins(look::craft::plugin)
    // Siege's generators, cores and minions (`nodes.rs`).
    .add_plugins(nodes::plugin)
    .add_plugins(look::cloud_sea::plugin)
    .add_plugins(look::isle_stone::plugin)
    .add_plugins(look::snow_stone::plugin)
    .add_plugins(look::pool::plugin)
    // The grass's and the clutter's wind, trails and fade (`look/foliage.rs`).
    .add_plugins(look::foliage::plugin)
    .add_plugins(look::sea_motion::plugin)
    // Triple T's spray paint: the side's headband, the emblem, the trim
    // (`look/paint.rs`).
    .add_plugins(look::paint::plugin)
    .add_plugins(look::gun_skin::plugin)
    // Our own hands' bark (`look/bark.rs`).
    .add_plugins(look::bark::plugin)
    .add_plugins(MaterialPlugin::<look::blade::BladeMaterial>::default())
    .add_plugins(look::cels::plugin)
    .add_plugins(MaterialPlugin::<look::shield::ShieldMaterial>::default())
    .add_plugins(MaterialPlugin::<look::fx::sheets::SheetMaterial>::default())
    .add_plugins(MaterialPlugin::<look::fx::shell::ShockMaterial>::default())
    .add_plugins(MaterialPlugin::<look::fx::tracers::TracerMaterial>::default())
    .add_plugins(MaterialPlugin::<look::fx::plasma::PlasmaMaterial>::default())
    .add_plugins(MaterialPlugin::<look::powerup::PowerupMaterial>::default())
    // Your own body, cast in the sun's shadow and drawn by no camera
    // (`look/own_shadow.rs`).
    .add_plugins(MaterialPlugin::<look::own_shadow::ShadowOnly>::default())
    // The title's Triple T is on a layer of his own, and every node his
    // scene spawns takes it before visibility is worked out
    // (`look/portrait.rs`).
    .add_plugins(bevy::app::HierarchyPropagatePlugin::<
        bevy::camera::visibility::RenderLayers,
    >::new(PostUpdate))
    .configure_sets(
        PostUpdate,
        bevy::app::PropagateSet::<bevy::camera::visibility::RenderLayers>::default()
            .before(bevy::camera::visibility::VisibilitySystems::CheckVisibility),
    )
    // The sky (look/deck.rs and its layers) under each map's mood.
    .add_plugins(MaterialPlugin::<look::deck::CloudMaterial>::default())
    .add_plugins(MaterialPlugin::<look::deck::SkyFogMaterial>::default())
    .add_plugins(MaterialPlugin::<look::stars::StarMaterial>::default())
    .add_plugins(MaterialPlugin::<look::moon::MoonMaterial>::default())
    .add_plugins(MaterialPlugin::<look::rain::RainMaterial>::default())
    .add_plugins(MaterialPlugin::<look::rainbow::RainbowMaterial>::default())
    .init_resource::<look::mood::MoodNow>()
    .init_resource::<look::mood::SkyClock>()
    .init_resource::<look::mood::Drift>()
    .init_resource::<look::shafts::Shafts>()
    .init_resource::<look::shade::Under>()
    .init_resource::<look::fx::ambient::Ambient>()
    .init_resource::<look::shafts::WebShafts>()
    .init_resource::<look::cliffs::SkinLift>()
    // The sea (look/water.rs) and its waves.
    .add_plugins(MaterialPlugin::<look::water::WaterMaterial>::default())
    .add_systems(Update, look::water::animate.after(view))
    .add_systems(
        Startup,
        (
            setup,
            look::textures::load,
            look::rock::load,
            look::boulders::load,
            look::guns::load,
            look::viewmodel::kit,
            look::counter::setup,
            look::thumbs::setup,
            arms_setup
                .after(setup)
                .after(look::guns::load)
                .after(look::viewmodel::kit),
            look::own_shadow::setup,
            look::portrait::setup,
            (
                look::fx::setup,
                look::fx::tracers::setup,
                look::fx::plasma::setup,
                look::powerup::setup,
                look::blade::setup,
                look::cels::setup,
            ),
            look::prewarm::setup,
            (look::deck::setup, (look::stars::setup, look::moon::setup)).chain(),
            look::rain::setup,
            look::rainbow::setup,
            look::shafts::setup,
            look::shade::setup,
        ),
    )
    // The sky after the level is built for its map: the clock, the drift
    // off it, then everything drawn from the mood and the drift, each
    // written only when it moves.
    .add_systems(
        Update,
        (
            sky_clock,
            look::mood::drift,
            look::shafts::drive,
            (
                look::deck::drive,
                look::stars::drive,
                look::moon::drive,
                look::rain::drive,
                look::rainbow::drive,
                look::shafts::paint_web,
                look::cloud_shadow::drive,
                look::rig::fog,
            ),
        )
            .chain()
            .after(rebuild),
    )
    .add_systems(
        Update,
        (
            look::prewarm::warm,
            look::prewarm::warm_level,
            look::prewarm::warm_models,
            look::prewarm::retire,
            look::prewarm::bake_roster,
        )
            .chain(),
    )
    // The marks keep off what is drawn back from its box, and onto the
    // rock skin (`look/rock.rs`, `look/cliffs.rs`).
    .add_systems(
        Update,
        (look::rock::bare_marks, look::cliffs::lift_marks).after(level::dress_level),
    )
    .add_systems(PreUpdate, look::fx::retier.after(look::quality::resolve))
    .add_systems(
        Update,
        (
            grab,
            (touch::read, sticks::read.run_if(pad::ours), pump, see).chain(),
            (happened, siege::read).chain(),
            rebuild,
            look::textures::prepare,
            (look::textures::mip_models, look::fx::sheets::mip_sheets),
            (
                look::rock::dress_masses,
                look::boulders::dress,
                look::rig::grade_for,
                look::built::dress,
                look::floor_shade::lay.after(look::built::dress),
                look::built::turn,
                look::pool::dress,
            ),
            (
                level::dress_level,
                look::grass::dress,
                look::clutter::dress,
                look::foliage::warm,
            )
                .chain(),
            look::grass::cull,
            look::anim::build,
            // What presses the grass is what is drawn (`look/foliage.rs`).
            (
                draw_fighters,
                look::cels::bodies,
                draw_vehicles,
                look::truck::drive,
                look::turret::aim,
                look::truck::husks,
                look::foliage::update,
            )
                .chain(),
            items::draw,
            fly,
            // After the camera: ours is held across our view as it is now.
            (look::cels::own, view, flags::draw, nodes::draw, nodes::draw_minions).chain(),
            // The gun in view before the effects: our own flash sits on
            // its muzzle as posed this frame (`fx/shots.rs`).
            (
                draw_view,
                look::counter::draw,
                look::fx::vent::charge_up,
                look::fx::vent::heat_skin,
            )
                .chain(),
            look::viewmodel::shimmer,
            (
                look::fx::ambient::drive,
                (look::fx::siege::drive, look::fx::siege::birds).chain(),
                look::fx::draw,
                look::fx::tracers::draw,
            )
                .chain(),
            // The HUD is hidden off a match (`front::hud_shown`): nothing
            // to draw into it there.
            hud::draw.run_if(in_match),
            (hud::gear, hud::gun_icons, hud::vitals, hud::corner, scope::draw).run_if(in_match),
            hud::hurt_rim.run_if(in_match),
        )
            .chain(),
    );
    // Not gated: the medal row and the carnage report are their own roots,
    // and clear themselves once the match is left.
    app.add_systems(Update, (medals::row, medals::carnage).after(hud::draw));
    app.add_systems(Update, look::fx::vent::spawn_orbs);
    #[cfg(not(target_arch = "wasm32"))]
    app.add_systems(Update, window_icon::set);
    app.add_systems(Update, look::bodies::stand_up);
    app.add_systems(Update, (look::blade::trail, look::cels::sweep, look::cels::warm));
    app.add_systems(
        PostUpdate,
        look::blade::redrawn.after(bevy::camera::visibility::VisibilitySystems::VisibilityPropagate),
    );
    // The gun in view's own light, where it is drawn this frame.
    app.add_systems(
        PostUpdate,
        look::gun_glow::live
            .after(bevy::camera::visibility::VisibilitySystems::VisibilityPropagate)
            .after(bevy::transform::TransformSystems::Propagate),
    );
    // Your shadow and the title's Triple T are bodies too, posed beside
    // everyone else's; then every body's player is driven; then, between
    // the animation and the transforms, every spine is turned
    // (`look/anim.rs`).
    app.add_systems(
        Update,
        (
            look::own_shadow::stream.after(draw_fighters),
            look::shade::draw.after(draw_fighters),
            look::portrait::drag.before(look::portrait::stand),
            look::portrait::stand,
            look::portrait::activate,
            look::portrait::fit,
        ),
    )
    .add_systems(
        Update,
        look::bodies::drive
            .after(look::own_shadow::stream)
            .after(look::portrait::stand)
            .after(draw_fighters),
    )
    .add_systems(
        PostUpdate,
        (
            look::bodies::unpose_limbs,
            look::bodies::pose_spines,
            look::bodies::pose_limbs,
            look::rag::step,
        )
            .chain()
            .after(bevy::app::AnimationSystems)
            .before(bevy::transform::TransformSystems::Propagate),
    )
    // Our own hands in view, onto the guns as `draw_view` posed them.
    .add_systems(
        Update,
        (
            (
                look::icons::setup,
                look::icons::develop.run_if(resource_exists::<look::icons::GunIcons>),
            )
                .chain(),
            (look::thumbs::sit, look::thumbs::develop).chain(),
        ),
    )
    .add_systems(
        PostUpdate,
        look::hands::pose.before(bevy::transform::TransformSystems::Propagate),
    )
    // Names over heads, after the camera is placed (`tags.rs`).
    .add_systems(Update, tags::draw.after(view).after(hud::draw).run_if(in_match));
    #[cfg(target_arch = "wasm32")]
    app.add_systems(Update, expose.after(hud::draw))
        .add_systems(PostUpdate, pointer::follow);
    app.insert_resource(opts);
    if opts.over {
        moments::set_over(true);
    }
    app.world_mut().resource_mut::<touch::Touch>().on = opts.touch;
    if opts.graphics {
        app.world_mut().resource_mut::<options::Page>().cat = options::GRAPHICS;
    }
    if let Some(p) = opts.pose {
        app.insert_resource(p).add_systems(
            Update,
            (
                pose::aim.after(view),
                pose::fall.before(draw_fighters),
                pose::throw.after(happened).before(draw_vehicles),
                (pose::stand_orb, pose::fly.before(view).before(draw_vehicles)),
            ),
        );
    } else {
        app.add_systems(
            Startup,
            (
                hud::setup,
                medals::setup,
                scores::setup,
                scope::setup.after(hud::setup),
                visor::setup.after(hud::setup),
                cards::setup.after(hud::setup).after(scores::setup),
                words::setup.after(hud::setup),
                hints::setup.after(hud::setup),
                marks::setup.after(visor::setup),
            ),
        )
        .add_systems(
            Update,
            (
                hud::prompt,
                cards::draw,
                hud::feed,
                hud::killed_line,
                hud::reticle_tint,
                scores::board,
                scores::card,
            )
                .after(hud::draw)
                .run_if(in_match),
        )
        // Siege's rings on the screen, after the camera is placed.
        .add_systems(
            Update,
            (
                (marks::marks, marks::strip, marks::bar, marks::banner),
                (marks::paint, marks::beat),
            )
                .chain()
                .after(view)
                .after(hud::draw)
                .after(scores::board)
                .run_if(in_match),
        )
        // Not gated: they go with the match they are about.
        .add_systems(
            Update,
            (words::seat, (words::banner, words::click, hints::draw))
                .chain()
                .after(hud::draw),
        );
    }
    if opts.fxdemo {
        app.add_systems(
            Update,
            look::fx::demo::run.after(happened).before(look::fx::siege::drive),
        );
    }
    app
}

/// In a match: what the HUD and the names over heads draw for. With no title
/// screen at all (a film, a picture, the fx stage) there is nothing else to be in.
fn in_match(m: Option<Res<front::InMatch>>) -> bool {
    m.is_none_or(|m| m.0)
}

fn setup(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    mut media: ResMut<Assets<bevy::pbr::ScatteringMedium>>,
) {
    let eye = look::rig::camera(&mut commands, &mut images, &mut media, Eye);
    look::viewmodel::spawn(&mut commands, eye);
}

/// Our own hands in view, beside the gun, once the models are asked for.
fn arms_setup(
    mut commands: Commands,
    models: Res<look::guns::Models>,
    in_view: Query<Entity, With<look::viewmodel::InView>>,
) {
    if let Ok(in_view) = in_view.single() {
        look::hands::spawn(&mut commands, &models, in_view);
    }
}

/// The sky's clock (`look::mood::SkyClock`): the server's tick as this
/// client estimates it, so the deck drifts the same for everyone in a
/// match; the app's own clock where no server keeps one (the title).
fn sky_clock(link: NonSend<LinkRes>, time: Res<Time>, mut clock: ResMut<look::mood::SkyClock>) {
    let s = link.0.session();
    let tick = if s.ready {
        s.core.render_tick(link.0.now_ms())
    } else {
        0.0
    };
    clock.s = if tick > 0.0 {
        tick / f64::from(sim::consts::TICK_HZ)
    } else {
        time.elapsed_secs_f64()
    };
}

/// In a match: a click takes the mouse; Escape opens the menu (in a
/// browser the page keeps that Esc, and `pointer::follow` opens it).
fn grab(
    mut cursor: Query<&mut CursorOptions, With<PrimaryWindow>>,
    mut look: ResMut<Look>,
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    screen: Res<State<Screen>>,
    mut next: ResMut<NextState<Screen>>,
    in_match: Option<Res<front::InMatch>>,
) {
    if *screen.get() != Screen::Playing {
        return;
    }
    let Ok(mut c) = cursor.single_mut() else {
        return;
    };
    if mouse.just_pressed(MouseButton::Left) && c.grab_mode == CursorGrabMode::None {
        c.grab_mode = CursorGrabMode::Locked;
        c.visible = false;
        look.armed = false;
    }
    // Not over a match ended this frame (`front::ended` sends us to the
    // title, and the title it is).
    if keys.just_pressed(KeyCode::Escape) && !front::InMatch::just_left(&in_match) {
        next.set(Screen::Paused);
    }
}

/// How far over the stick is for JUMP to roll a flier, of 127: a third.
const ROLL_LEAN: i32 = 42;

/// The controls into an input, and the session's frame. Only with the
/// mouse taken, as the page does; a press that came and went inside one
/// frame still counts (`just_pressed` without `pressed`).
#[allow(clippy::too_many_arguments)]
fn pump(
    mut link: NonSendMut<LinkRes>,
    mut look: ResMut<Look>,
    mut auto: ResMut<Autoplay>,
    mut st: ResMut<hud::HudState>,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    cursor: Query<&CursorOptions, With<PrimaryWindow>>,
    (binds, settings, touch): (Res<binds::Binds>, Res<settings::Settings>, Res<touch::Touch>),
    gen: Option<Res<front::LinkGen>>,
) {
    face_spawn(&mut look, link.0.session(), gen.map_or(0, |g| g.0));
    // The mouse is ours only while held: on the web, the page's lock is the
    // truth (a lock asked for and not yet granted, or let go behind our
    // back, turns nothing and fires nothing). A finger or a pad needs no
    // lock: either is live on the match's screen (`touch.rs`, `sticks.rs`).
    let locked =
        cursor.single().is_ok_and(|c| c.grab_mode != CursorGrabMode::None) && pointer::pointer_locked().unwrap_or(true);
    let grabbed = touch.live || touch.pad.live || locked;
    // Watching a match: we look where the player we follow looks (their
    // snapshots' aim, as a film does), and a click or Space follows the
    // next one. Nothing we press is sent.
    if link.0.session().watch && link.0.live() {
        let key = mouse.just_pressed(MouseButton::Left) || keys.just_pressed(KeyCode::Space);
        if (grabbed && key) || touch.tapped || touch.pad.next() {
            link.0.session_mut().follow_next();
        }
        let (f, _) = link.0.session().core.own();
        let turn = core::f32::consts::TAU / 65536.0;
        look.yaw = f.yaw as f32 * turn;
        look.pitch = f.pitch as f32 * turn;
        // The wire says scoped, not how far: the first level (as a film).
        look.zoom = f.alive && f.last_buttons & ZOOM != 0 && sim::arms::arm(f.gun().arm).zoom > 1;
        look.level = look.zoom as u8;
        link.0.update(Input::default());
        return;
    }
    let c = binds::Controls::new(&keys, &mouse, scroll.delta.y).with_touch(&touch);
    let held = |a: binds::Action| grabbed && (binds.pressed(a, &c) || binds.just_pressed(a, &c));
    // A gun in each hand: ZOOM's button (Mouse 2, by default the left
    // hand's trigger too) is no scope.
    let now = link.0.now_ms();
    let (dual, arm, driving, was, bomber, pilot) = {
        let core = &link.0.session().core;
        let f = core.own().0;
        let driving = f.riding().is_some_and(|(_, s)| s == sim::vehicle::DRIVER);
        let at_controls = |kind: u8| {
            f.riding().is_some_and(|(i, s)| {
                s == sim::vehicle::DRIVER && core.map.vehicles.get(i).is_some_and(|d| d.kind == kind)
            })
        };
        // A flier's pilot drops its bomb on the left hand's trigger.
        let bomber = at_controls(sim::vehicle::FLIER);
        // A one-seater's pilot boosts on BOOST, not on crouch.
        let pilot = bomber || at_controls(sim::vehicle::SKIMMER);
        let was = ScopeWas {
            arm: f.gun().arm,
            cur: f.cur,
            vitals: f.shield + f.health,
            reloading: f.reload > 0,
            meleeing: f.melee_cool > 0,
            throwing: f.gren_cool > 0,
        };
        (
            f.dual(),
            sim::arms::arm(f.gun().arm),
            driving,
            f.alive.then_some(was),
            bomber,
            pilot,
        )
    };
    // What takes the scope off (Halo 2's): any damage, a reload (a hot
    // gun's vent), a melee, a throw, another gun, dying; and there's none
    // at the wheel (the chase camera doesn't narrow) or with a gun in each
    // hand (the right button is the left hand's trigger).
    let knocked = match (look.scope_was, was) {
        (Some(a), Some(b)) => {
            b.vitals < a.vitals
                || a.arm != b.arm
                || a.cur != b.cur
                || (b.reloading && !a.reloading)
                || (b.meleeing && !a.meleeing)
                || (b.throwing && !a.throwing)
        }
        _ => true,
    };
    look.scope_was = was;
    let levels = arm.zoom_levels();
    if knocked || dual || driving || levels == 0 {
        look.level = 0;
    }
    if auto.on {
        look.level = if auto.scope && was.is_some() && !dual && !driving {
            levels.min(1)
        } else {
            0
        };
    } else if levels > 0 && !dual && !driving && was.is_some() {
        if grabbed && binds.just_pressed(binds::Action::Zoom, &c) {
            look.level = (look.level + 1) % (levels + 1);
            look.scope_down = now;
        } else if !binds.pressed(binds::Action::Zoom, &c) && look.scope_down > 0.0 {
            if now - look.scope_down > SCOPE_HOLD_MS {
                look.level = 0;
            }
            look.scope_down = 0.0;
        }
    }
    if !binds.pressed(binds::Action::Zoom, &c) && !binds.just_pressed(binds::Action::Zoom, &c) {
        look.scope_down = 0.0;
    }
    look.zoom = look.level > 0;
    if grabbed {
        // Slowed as the view narrows, with it (`view`): the world moves
        // under the crosshair at one speed while the scope comes up.
        let base = SENS * settings.sensitivity;
        let sens = base / look.drawn_mag();
        let up = if settings.invert { -1.0 } else { 1.0 };
        // A finger's drag is in screen px, slower to the eye than a
        // mouse's counts are: its own speed, under the same slider.
        let finger = TOUCH_SENS * settings.sensitivity / settings::SENS_DEFAULT / look.drawn_mag();
        // The mouse turns only while it holds the lock: a page's winit
        // reports a finger's moves as the mouse's too.
        let mouse = if locked { motion.delta } else { Vec2::ZERO };
        let turn = mouse * sens + touch.turn * finger;
        // The pad's is a turn already, at its own speed (`sticks.rs`).
        let pad = touch.pad.turn;
        // Kept to a turn: an f32 summed without end loses the low bits a
        // slow hand moves it by.
        look.yaw = (look.yaw + turn.x + pad.x).rem_euclid(core::f32::consts::TAU);
        let max = PITCH_MAX as f32 / 65536.0 * core::f32::consts::TAU;
        look.pitch = (look.pitch - turn.y * up + pad.y).clamp(-max, max);
    }
    if grabbed && binds.just_pressed(binds::Action::NetGraph, &c) {
        st.net = !st.net;
    }
    let on = |a: binds::Action| (grabbed && binds.pressed(a, &c)) as i32;
    let axis = |plus: binds::Action, minus: binds::Action| (on(plus) - on(minus)) * 127;
    let mut buttons = BUTTONS.iter().filter(|(a, _)| held(*a)).fold(0, |b, (_, v)| b | v);
    // At a one-seater's controls the sim boosts on CROUCH: it comes from
    // BOOST (Shift) there, and crouch's own key does nothing.
    if pilot {
        buttons &= !CROUCH;
        // A pad's boost is its first card's button too, and no card is
        // played from a seat.
        if touch.pad.on {
            buttons &= !sim::input::CARD_A;
        }
        if held(binds::Action::Boost) {
            buttons |= CROUCH;
        }
    }
    // The click that took the mouse (`grab`) fires nothing until it's let go.
    if !mouse.pressed(MouseButton::Left) && !mouse.just_pressed(MouseButton::Left) {
        look.armed = true;
    }
    if look.armed && held(binds::Action::Fire) {
        buttons |= FIRE;
    }
    if look.zoom {
        buttons |= ZOOM;
    }
    if (dual || bomber) && look.armed && held(binds::Action::FireLeft) {
        buttons |= FIRE_LEFT;
    }
    let turn = core::f32::consts::TAU;
    let (mut mx, mut mz) = (
        axis(binds::Action::Right, binds::Action::Left),
        axis(binds::Action::Forward, binds::Action::Back),
    );
    // The stick where no key moves us, the finger's or the pad's (whichever
    // isn't playing is nothing): a push part way is a walk.
    if (mx, mz) == (0, 0) {
        let stick = touch.stick + touch.pad.walk;
        (mx, mz) = ((stick.x * 127.0) as i32, (stick.y * 127.0) as i32);
        // JUMP rolls a flier to the side its stick is over to, by a hair or
        // all the way (`vehicle::fly`), and no thumb pushes dead ahead: only
        // one well over means it.
        if bomber && mx != 0 && mx.abs() < ROLL_LEAN {
            buttons &= !JUMP;
        }
    }
    if auto.on {
        (buttons, mx, mz) = autopilot(&mut auto, &mut look, &link.0.session().core, link.0.now_ms());
    }
    let input = Input {
        buttons,
        yaw: ((look.yaw / turn).rem_euclid(1.0) * 65536.0) as u32 as u16,
        pitch: (look.pitch / turn * 65536.0) as i16,
        mx: mx as i8,
        mz: mz as i8,
    };
    link.0.update(input);
}

/// How near a spawn point we must be, just alive, to be turned the way it
/// faces, metres: a welcome to a match already under way finds us anywhere.
const SPAWN_NEAR_M: f32 = 2.0;
/// Further than any frame carries a fighter on foot: another place.
const LEAP_M: f32 = 3.0;

/// Our fighter just come alive (a respawn, or a new welcome): the mouse
/// starts from the way the spawn faces. The sim takes our aim from our
/// input every tick, so what we sent while dead would turn us straight
/// back; the spawn's own heading is the map's (`World::respawn`), and our
/// prediction re-ran those inputs, so `own()` alone only says where it is.
fn face_spawn(look: &mut Look, s: &client_net::session::Session, gen: u32) {
    if s.watch || !s.ready {
        return;
    }
    let key = (gen, s.welcomes);
    let (f, at) = s.core.own();
    let near = s
        .core
        .map
        .spawns
        .iter()
        .map(|sp| ((sp.pos.x - at.x).hypot(sp.pos.z - at.z), sp))
        .filter(|(d, _)| *d < SPAWN_NEAR_M)
        .min_by(|a, b| a.0.total_cmp(&b.0));
    let mut was = look.lived.filter(|(k, _)| *k == key).is_some_and(|(_, a)| a);
    look.lived = Some((key, f.alive && !s.awaited));
    // Handed our seat by the bot that played on in it, we go from its life to
    // ours with no death between, and the word of it (the stream's) and the
    // place (a snapshot's) come in either order: found at a spawn, a leap
    // away from where it was, is the start of ours.
    if s.awaited {
        look.handed = Some((at, s.core.tick()));
        return;
    }
    if let Some((from, t)) = look.handed {
        let leapt = (at.x - from.x).hypot(at.z - from.z) > LEAP_M && near.is_some();
        let late = s.core.tick().wrapping_sub(t) > sim::consts::TICK_HZ;
        look.handed = (!leapt && !late).then_some((at, t));
        was &= !leapt;
    }
    if was || !f.alive {
        return;
    }
    let turn = core::f32::consts::TAU / 65536.0;
    let (yaw, pitch) = near.map_or((f.yaw, f.pitch), |(_, sp)| (sp.yaw, 0));
    look.yaw = yaw as f32 * turn;
    look.pitch = pitch as f32 * turn;
}

/// How far inside a lunge's range the autopilot pulls a sword, metres.
const AUTO_SWORD_MARGIN_M: f32 = 1.0;

/// One frame of the autopilot: buttons and the two axes, and where to look.
fn autopilot(auto: &mut Autoplay, look: &mut Look, core: &client_net::core::NetCore, now: f64) -> (u16, i32, i32) {
    auto.frames += 1;
    if auto.drill {
        return drill(auto, look, core, now);
    }
    let (f, me) = core.own();
    let mate = core.rules.teams.then_some(core.team);
    let best = core
        .others(now)
        .into_iter()
        .filter(|d| d.alive && Some(d.team & 1) != mate.map(|t| t & 1))
        .map(|d| ((d.pos.x - me.x).hypot(d.pos.z - me.z), d))
        .min_by(|a, b| a.0.total_cmp(&b.0));
    // Pushing ahead (roaming, or closing on someone far) and not getting
    // anywhere: on a rock, or at a wall with whoever fog shows behind it.
    let pushing = best.is_none_or(|(dist, _)| dist > 8.0);
    let mut stuck = false;
    if now - auto.checked >= AUTO_CHECK_MS {
        stuck = pushing && f.alive && (me.x - auto.was.0).hypot(me.z - auto.was.1) < AUTO_MOVED_M;
        auto.was = (me.x, me.z);
        auto.checked = now;
    }
    if stuck && best.is_some() {
        auto.detour = now + AUTO_DETOUR_MS;
    }
    let best = best.filter(|_| now >= auto.detour);
    let Some((dist, d)) = best else {
        // Nobody in sight (or a detour): walk the route.
        let route: Vec<(f32, f32)> = if core.map.roam.is_empty() {
            AUTO_LANES.to_vec()
        } else {
            core.map.roam.iter().map(|p| (p.x, p.z)).collect()
        };
        let mut t = route[auto.leg % route.len()];
        if (t.0 - me.x).hypot(t.1 - me.z) < 2.0 || stuck || now >= auto.next_leg {
            auto.leg += 1;
            auto.next_leg = now + AUTO_LEG_MS;
            t = route[auto.leg % route.len()];
        }
        let t = Vec2::new(t.0, t.1);
        look.yaw = (t.y - me.z).atan2(t.x - me.x);
        look.pitch = 0.0;
        return (0, 0, 127);
    };
    let eye = f.body.eye_h();
    let (dx, dz) = (d.pos.x - me.x, d.pos.z - me.z);
    look.yaw = dz.atan2(dx);
    look.pitch = (d.pos.y + 1.3 - (me.y + eye)).atan2(dx.hypot(dz));
    // Tap by tick, not by frame: down if the last tick had it up. Frames
    // outnumbering ticks would otherwise hold it down for good.
    let fire = if f.last_buttons & FIRE == 0 { FIRE } else { 0 };
    let strafe = if (auto.frames >> 6) & 1 == 1 { 60 } else { -60 };
    // A sword closes to its lunge and pulls only there.
    if sim::arms::arm(f.gun().arm).kind == sim::arms::Kind::Sword {
        let lunge = sim::consts::LUNGE_RANGE - AUTO_SWORD_MARGIN_M;
        return (
            if dist < lunge { fire } else { 0 },
            0,
            if dist > lunge { 127 } else { 0 },
        );
    }
    (fire, strafe, if dist > 8.0 { 127 } else { 0 })
}

/// The drill's beats, seconds from when it took its stand: a burst at the
/// wall, a burst into the floor, a melee, a walk backward, a frag at the wall
/// from there, a reload; then the other gun, from the top. `tools/reel.sh`
/// finds them in the picture by these.
pub const DRILL_BURST_S: (f64, f64) = (1.0, 2.2);
pub const DRILL_FLOOR_S: (f64, f64) = (3.4, 4.0);
pub const DRILL_MELEE_S: f64 = 5.2;
pub const DRILL_BACK_S: (f64, f64) = (5.6, 7.0);
pub const DRILL_THROW_S: f64 = 7.2;
pub const DRILL_RELOAD_S: f64 = 10.8;
pub const DRILL_LOOP_S: f64 = 14.2;
/// How far off its wall the drill stands, metres, and how much further
/// for a gun whose round blows up (times its blast's radius).
const DRILL_STAND_M: f32 = 6.0;
const DRILL_STAND_PER_RADIUS: f32 = 1.8;
/// It waits this long where it spawned before anything (the first seconds
/// of a session compile what they draw, and a film can't show a tape's
/// first three), then walks to its wall for this long at most before it
/// drills where it is, ms.
const DRILL_SETTLE_MS: f64 = 4000.0;
const DRILL_WALK_MS: f64 = 9000.0;
/// Where it aims its floor burst (radians down) and its throw (level: it
/// backs off first, or a frag off a wall this near comes straight back).
const DRILL_FLOOR_PITCH: f32 = -0.5;
const DRILL_THROW_PITCH: f32 = 0.03;

/// One frame of the range drill (`--drill`): inputs only, as the autopilot's.
/// It squares up to the wall that needs the least walking, walks until it
/// is a few metres off, stands, and works the gun in hand through the beats
/// above on the session's clock, so a tape of it shows every gun the same
/// way: at rest, firing at a wall and at the floor, a blow, a frag going
/// off against the wall, a reload.
fn drill(auto: &mut Autoplay, look: &mut Look, core: &client_net::core::NetCore, now: f64) -> (u16, i32, i32) {
    let (f, me) = core.own();
    if !f.alive {
        (auto.stood, auto.walking) = (0.0, 0.0);
        return (0, 0, 0);
    }
    let a = sim::arms::arm(f.gun().arm);
    let tap = |on: bool| if on && f.last_buttons & FIRE == 0 { FIRE } else { 0 };
    look.pitch = 0.0;
    if auto.stood == 0.0 {
        // Clear of our own blast, for a gun that has one.
        let stand = DRILL_STAND_M.max(a.radius * DRILL_STAND_PER_RADIUS + 3.0);
        let eye = sim::geom::V3::new(me.x, me.y + f.body.eye_h(), me.z);
        let wall_at = |yaw: f32| core.map.ray(eye, sim::geom::V3::new(yaw.cos(), 0.0, yaw.sin()), 200.0);
        if auto.walking == 0.0 {
            auto.walking = now;
            // Square on to a wall, of the four ways: the nearest that is
            // far enough off, or failing that the furthest.
            let ways = [0.0, 1.0, 2.0, 3.0].map(|k: f32| k * core::f32::consts::FRAC_PI_2);
            let far_enough = ways
                .iter()
                .filter(|y| wall_at(**y) >= stand)
                .min_by(|a, b| wall_at(**a).total_cmp(&wall_at(**b)));
            let furthest = ways.iter().max_by(|a, b| wall_at(**a).total_cmp(&wall_at(**b)));
            if let Some(yaw) = far_enough.or(furthest) {
                look.yaw = *yaw;
            }
        }
        let since = now - auto.walking;
        if since < DRILL_SETTLE_MS {
            return (0, 0, 0);
        }
        let wall = wall_at(look.yaw);
        if since < DRILL_SETTLE_MS + DRILL_WALK_MS {
            if wall > stand + 0.4 {
                return (0, 0, 127);
            }
            if wall < stand - 1.5 {
                return (0, 0, -127);
            }
        }
        auto.stood = now;
        info!("oneshot: drill stands at {now:.0} ms with the {}", a.name);
    }
    let t = (now - auto.stood) / 1000.0;
    let within = |(from, to): (f64, f64)| (from..to).contains(&t);
    // An automatic holds its trigger, and a gun that charges, to let go a
    // charged round; anything else is pulled again and again, by tick (as the
    // autopilot's).
    let fire = |on: bool| {
        if (a.auto || a.charge_ms > 0) && on {
            FIRE
        } else {
            tap(on)
        }
    };
    // An automatic that heats holds on through the floor, until it vents.
    let held = if a.auto && a.hot() {
        (DRILL_BURST_S.0, DRILL_MELEE_S)
    } else {
        DRILL_BURST_S
    };
    let mut buttons = fire(within(held));
    // Into the floor three metres ahead: never with a round that blows up.
    if within(DRILL_FLOOR_S) && a.radius == 0.0 {
        look.pitch = DRILL_FLOOR_PITCH;
        // The first tenth only turns the view down.
        buttons |= fire(t > DRILL_FLOOR_S.0 + 0.1);
    }
    if within((DRILL_MELEE_S, DRILL_MELEE_S + 0.05)) {
        buttons |= MELEE;
    }
    if within((DRILL_THROW_S - 0.2, DRILL_THROW_S + 0.3)) {
        look.pitch = DRILL_THROW_PITCH;
    }
    if within((DRILL_THROW_S, DRILL_THROW_S + 0.05)) {
        buttons |= GRENADE;
    }
    if within((DRILL_RELOAD_S, DRILL_RELOAD_S + 0.05)) {
        buttons |= RELOAD;
    }
    if t >= DRILL_LOOP_S {
        (auto.stood, auto.walking) = (0.0, 0.0);
        buttons |= SWAP;
    }
    (buttons, 0, if within(DRILL_BACK_S) { -127 } else { 0 })
}

/// A new welcome: the map it names. (Bevy hands a system its world in
/// pieces; this one needs fifteen.)
#[allow(clippy::too_many_arguments)]
fn rebuild(
    link: NonSend<LinkRes>,
    mut built: ResMut<Built>,
    gen: Option<Res<front::LinkGen>>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut water_mats: ResMut<Assets<look::water::WaterMaterial>>,
    mut cloud_mats: ResMut<Assets<look::cloud_sea::CloudSeaMaterial>>,
    mut cards: ResMut<look::trees::TreeCards>,
    old: Query<Entity, With<level::LevelPart>>,
    mut eye: Query<
        (
            &mut bevy::camera::Exposure,
            &mut bevy::light::EnvironmentMapLight,
            &look::rig::Fills,
        ),
        With<Eye>,
    >,
    mut shade: ResMut<look::quality::MapShade>,
    mut mood: ResMut<look::mood::MoodNow>,
    fx: Option<ResMut<look::fx::Fx>>,
) {
    let s = link.0.session();
    let now = Some((gen.map_or(0, |g| g.0), s.welcomes));
    if !s.ready || built.0 == now {
        return;
    }
    built.0 = now;
    // The last level's marks and debris were fitted to its faces: a cup's
    // next heat on the same link may be another map.
    if let Some(mut fx) = fx {
        fx.marks.clear();
        fx.chips.clear();
        // Nor does a broken generator smoke on over the next one.
        fx.siege.clear();
    }
    // The map's mood first: the level's sun and its wet are the mood's.
    look::mood::set(&mut mood, s.map_id);
    level::build(
        &mut commands,
        &mut meshes,
        &mut mats,
        &mut water_mats,
        &mut cloud_mats,
        &mut images,
        &mut cards,
        &old,
        s.map_id,
    );
    if let Ok((mut exposure, mut env, fills)) = eye.single_mut() {
        if let Some(d) = sim::maps::ALL.iter().find(|d| d.id == s.map_id) {
            let snowed = level::Land::of(d) == level::Land::Alpine;
            look::rig::expose_for(&d.light, &mood.mood, snowed, fills, &mut exposure, &mut env);
        }
    }
    // Every rung's shade reaches across this map (`look/quality.rs`).
    if let Some(d) = sim::maps::ALL.iter().find(|d| d.id == s.map_id) {
        shade.set_if_neq(look::quality::MapShade::of(d));
    }
}

/// The effects' share of drawing bodies: the shield's flare and shells.
type ShieldParts<'w, 's> = (
    ResMut<'w, look::fx::Fx>,
    look::bodies::Tags<'w, 's>,
    look::bodies::Parts<'w, 's>,
);

/// Everyone else, where client-net interpolated them.
#[allow(clippy::too_many_arguments)]
fn draw_fighters(
    link: NonSend<LinkRes>,
    mut drawn: ResMut<Drawn>,
    mut commands: Commands,
    models: Res<look::guns::Models>,
    st: Res<hud::HudState>,
    posed: Option<Res<pose::Pose>>,
    opts: Res<Opts>,
    (mut meshes, mut mats, mut vis): BodyParts,
    mut bodies: Query<&mut look::bodies::Body>,
    mut at: Query<&mut Transform>,
    (mut fx, mut tags, mut shells): ShieldParts,
    (time, mut walkers, film, seen, mut under): FighterParts,
    crafts: Query<&look::craft::Craft>,
    mut scratch: Local<FighterScratch>,
) {
    let core = &link.0.session().core;
    // A film's camera off the player's eye sees the player's own body
    // (`film.rs`); so does the camera behind a skimmer (`view`), whose
    // rider sits out in the open on it.
    let astride = core.own().0.alive
        && core.own().0.riding().is_some_and(|(_, s)| s == sim::vehicle::DRIVER)
        && core
            .own_vehicle()
            .is_some_and(|(v, ..)| v.kind == sim::vehicle::SKIMMER);
    let third = film.is_some_and(|f| f.third()) || astride;
    let FighterScratch { others, hulls, shown } = &mut *scratch;
    others.clear();
    let live = match &posed {
        Some(p) => {
            others.extend(p.2.fighter.then_some(p.0));
            false
        }
        None => {
            others.extend_from_slice(&seen.others);
            true
        }
    };
    if third && link.0.session().ready {
        others.push(core.own_drawn());
    }
    hulls.clear();
    hulls.extend_from_slice(&seen.vehicles);
    // Our own seat, when a film draws us in it.
    if let (true, Some((veh, at, yaw)), Some((i, seat))) = (third, core.own_vehicle(), core.own().0.riding()) {
        let mut seats = [0; 2];
        seats[seat.min(1)] = core.slot + 1;
        hulls.push(client_net::core::DrawnVehicle {
            slot: i as u8,
            pos: at,
            yaw,
            seats,
            kind: veh.kind,
            ..client_net::core::DrawnVehicle::default()
        });
    }
    // The pose mode's truck, with its fighter in the seat it was given.
    if let Some((slot, (at, yaw), seat)) = posed.as_ref().and_then(|p| Some((p.0.slot, p.2.truck?, p.2.seat?))) {
        let mut seats = [0; 2];
        seats[seat] = slot + 1;
        hulls.push(client_net::core::DrawnVehicle {
            pos: sim::geom::V3::new(at.x, at.y, at.z),
            yaw,
            seats,
            ..client_net::core::DrawnVehicle::default()
        });
    }
    // The pose mode's one-seater, its fighter at its controls (where the
    // sim mounts one, on the ground under the hull).
    if let Some((slot, (at, yaw, kind, ..))) = posed
        .as_ref()
        .filter(|p| p.2.craft_seat)
        .and_then(|p| Some((p.0.slot, p.2.craft?)))
    {
        let pos = sim::geom::V3::new(at.x, at.y + core.map.ground(at.x, at.z), at.z);
        let hull = sim::vehicle::Vehicle::new_kind(pos, sim::geom::rad_to_yaw(yaw), 0, 0, kind);
        for d in others.iter_mut().filter(|d| d.slot == slot) {
            d.pos = hull.mount(sim::vehicle::DRIVER);
        }
        hulls.push(client_net::core::DrawnVehicle {
            slot: 1,
            pos,
            yaw,
            seats: [slot + 1, 0],
            kind,
            ..client_net::core::DrawnVehicle::default()
        });
    }
    let seats = look::bodies::seats(hulls);
    look::fx::bodies::watch(&mut fx, others, time.delta_secs(), time.elapsed_secs());
    let (f, p) = core.own();
    // The grass flattens under the feet this client draws on the ground,
    // ours first: never a seat.
    walkers.feet.clear();
    if live && !third && f.alive && f.body.grounded && f.riding().is_none() {
        walkers.fighter(Vec3::new(p.x, p.y, p.z));
    }
    if live {
        for d in others
            .iter()
            .filter(|d| d.alive && d.grounded && seats.get(d.slot as usize).is_none_or(|s| s.is_none()))
        {
            walkers.fighter(Vec3::new(d.pos.x, d.pos.y, d.pos.z));
        }
    }
    // The shade under everyone on their feet or in the air, ours too
    // (`look/shade.rs`): never a seat, never a corpse.
    under.0.clear();
    if live && !third && f.alive && f.riding().is_none() {
        under.0.push((Vec3::new(p.x, p.y, p.z), 1.0 - core.own_drawn().cloak));
    }
    for d in others
        .iter()
        .filter(|d| d.alive && seats.get(d.slot as usize).is_none_or(|s| s.is_none()))
    {
        under.0.push((Vec3::new(d.pos.x, d.pos.y, d.pos.z), 1.0 - d.cloak));
    }
    look::fx::bodies::watch_own(
        &mut fx,
        core.slot,
        Vec3::new(p.x, p.y, p.z),
        f.body.vel.y,
        f.body.grounded && f.alive && f.riding().is_none(),
        f.alive.then(|| core.own_drawn().shield),
        time.elapsed_secs(),
    );
    let t = time.elapsed_secs();
    let mut kept = |d: &client_net::core::Drawn, look: proto::Look| match drawn.fighters.get(&d.slot) {
        Some(&(e, team, l)) if team == d.team && l == look => e,
        had => {
            if let Some(&(old, ..)) = had {
                commands.entity(old).despawn();
            }
            let e = if opts.capsules {
                look::bodies::spawn_capsule(&mut commands, &mut meshes, &mut mats, d.team)
            } else {
                look::bodies::spawn(&mut commands, d.team, look)
            };
            commands.entity(e).insert(Kept);
            drawn.fighters.insert(d.slot, (e, d.team, look));
            e
        }
    };
    // Our own body, posed every frame where we stand and hidden while we
    // are in it, so the frame we die it is shown and goes limp from the
    // pose we died in (`rag.rs`), flying as the blow throws it, for the
    // death cam (`view`) to watch until we respawn.
    let own = (live && !third && link.0.session().ready).then(|| {
        let d = core.own_drawn();
        (d, kept(&d, st.look(d.slot)))
    });
    shown.clear();
    shown.extend(
        others
            .iter()
            .map(|d| (*d, kept(d, posed.as_ref().map_or_else(|| st.look(d.slot), |p| p.1)))),
    );
    if let Some((d, e)) = own {
        let _ = show(&mut vis, e, !d.alive);
        shown.push((d, e));
    }
    for (d, e) in shown.iter() {
        let (d, e) = (d, *e);
        if Some(d.slot) != own.map(|(o, _)| o.slot) {
            let _ = show(&mut vis, e, true);
        }
        if opts.capsules {
            look::bodies::pose_capsule(d, e, &mut at);
            continue;
        }
        let seat = seats.get(d.slot as usize).copied().flatten();
        // A flier's pilot is down under its canopy, unseen.
        if seat.is_some_and(|(v, _)| v.kind == sim::vehicle::FLIER) {
            let _ = show(&mut vis, e, false);
            continue;
        }
        // On a turret: the bed of a hull that carries one (the pose's truck
        // carries what the pose says).
        let gunning = seat.is_some_and(|(v, k)| {
            let turret = match posed.as_ref() {
                Some(p) => p.2.truck_turret,
                None => core.map.vehicles.get(v.slot as usize).map_or(0, |d| d.turret),
            };
            k == sim::vehicle::PASSENGER && turret != sim::vehicle::NO_TURRET
        });
        look::bodies::pose(
            &mut commands,
            &models,
            d,
            seat.map(|(v, k)| (v.yaw, k)),
            gunning,
            e,
            &mut bodies,
            &mut at,
            time.delta_secs(),
        );
        // Astride a skimmer, its hands are on its grips, wherever they lean.
        let grips = seat
            .filter(|(v, k)| v.kind == sim::vehicle::SKIMMER && *k == sim::vehicle::DRIVER)
            .and_then(|(v, _)| drawn.vehicles.get(&v.slot))
            .and_then(|hull| crafts.get(hull.0).ok());
        if let Some(craft) = grips {
            look::bodies::grip(e, craft.grips(), &mut bodies);
        }
        let glow = look::bodies::Glow {
            hit: fx.was.flare(d.slot, t),
            over: d.over && d.alive,
            cloak: if d.alive { d.cloak } else { 0.0 },
        };
        look::bodies::flare(e, glow, &mut bodies, &mut tags, &mut shells);
    }
    for (slot, (e, ..)) in &drawn.fighters {
        if !shown.iter().any(|(d, _)| d.slot == *slot) && show(&mut vis, *e, false) {
            // Shown again, it starts its clip afresh, not fading from the
            // pose it was hidden in (a corpse doesn't get up off the
            // floor).
            if let Ok(mut b) = bodies.get_mut(*e) {
                b.afresh();
            }
        }
    }
}

/// `draw_fighters`' lists, kept from frame to frame.
#[derive(Default)]
struct FighterScratch {
    others: Vec<client_net::core::Drawn>,
    hulls: Vec<client_net::core::DrawnVehicle>,
    shown: Vec<(client_net::core::Drawn, Entity)>,
}

/// How high over the ground a hull's origin may be and still have its
/// wheels on it (the sim's suspension is a few centimetres).
const WHEELS_DOWN_M: f32 = 0.3;

/// A one-seater's look as `draw_vehicles` stands it: its kind, a flier's
/// nose and roll (radians), whether it boosts.
type CraftLook = (u8, f32, f32, bool, bool);

/// The vehicles: ours as predicted, the rest interpolated; each a truck
/// (`look/truck.rs`) or a one-seater (`look/craft.rs`). The pose mode's
/// stands where it was asked to.
#[allow(clippy::too_many_arguments)]
fn draw_vehicles(
    link: NonSend<LinkRes>,
    mut drawn: ResMut<Drawn>,
    mut commands: Commands,
    (models, turrets, kit, mut meshes): (
        Res<look::guns::Models>,
        Res<look::turret::Kit>,
        Res<look::craft::Kit>,
        ResMut<Assets<Mesh>>,
    ),
    posed: Option<Res<pose::Pose>>,
    mut at: Query<&mut Transform>,
    (mut hulls, mut crafts): (Query<&mut look::truck::Hull>, Query<&mut look::craft::Craft>),
    mut vis: KeptVis,
    mut fx: ResMut<look::fx::Fx>,
    time: Res<Time>,
    mut walkers: ResMut<look::foliage::Walkers>,
    seen: Res<Seen>,
    mut list: Local<Vec<(u8, Vec3, f32, CraftLook)>>,
) {
    let core = &link.0.session().core;
    let seen = &seen.vehicles;
    list.clear();
    list.extend(seen.iter().map(|v| {
        (
            v.slot,
            Vec3::new(v.pos.x, v.pos.y, v.pos.z),
            v.yaw,
            (v.kind, v.pitch, v.roll, v.boosting, v.stalled),
        )
    }));
    if let (Some((veh, p, yaw)), Some((i, _))) = (core.own_vehicle(), core.own().0.riding()) {
        let (pitch, roll) = client_net::core::craft_look(&veh);
        list.push((
            i as u8,
            Vec3::new(p.x, p.y, p.z),
            yaw,
            (veh.kind, pitch, roll, veh.boosting, veh.stall > 0),
        ));
    }
    if let Some((p, yaw)) = posed.as_ref().and_then(|p| p.2.truck_at(time.elapsed_secs())) {
        list.push((
            0,
            p + Vec3::Y * core.map.ground(p.x, p.z),
            yaw,
            (sim::vehicle::TRUCK, 0.0, 0.0, false, false),
        ));
    }
    // The pose mode's one-seater, in the next slot.
    if let Some((p, yaw, kind, pitch, roll, boost)) = posed.as_ref().and_then(|p| p.2.craft) {
        list.push((
            1,
            p + Vec3::Y * core.map.ground(p.x, p.z),
            yaw,
            (kind, pitch, roll, boost, false),
        ));
    }
    for &(slot, p, yaw, (kind, pitch, roll, boosting, stalled)) in list.iter() {
        // What its bed carries, on this map (or the pose's).
        let turret = match posed.as_ref().map(|p| p.2.truck_turret) {
            _ if kind != sim::vehicle::TRUCK => sim::vehicle::NO_TURRET,
            Some(k) => k,
            None => core.map.vehicles.get(slot as usize).map_or(0, |d| d.turret),
        };
        // A hull made for another map's slot (another kind, another bed:
        // the next match is often on the other map) is made again.
        if let Some(&(e, k, b)) = drawn.vehicles.get(&slot) {
            if (k, b) == (kind, turret) {
                let _ = show(&mut vis, e, true);
            } else {
                commands.entity(e).despawn();
                drawn.vehicles.remove(&slot);
            }
        }
        let sent = seen.iter().find(|v| v.slot == slot);
        let health = sent.map_or(255, |v| v.health);
        let own = core
            .own_vehicle()
            .filter(|_| core.own().0.riding().is_some_and(|(i, _)| i as u8 == slot));
        let driven = match own {
            Some((veh, ..)) => veh.seats[sim::vehicle::DRIVER] != 0,
            None => sent.is_some_and(|v| v.seats[sim::vehicle::DRIVER] != 0),
        };
        let t = Transform::from_translation(p).with_rotation(Quat::from_rotation_y(-yaw));
        if kind != sim::vehicle::TRUCK {
            // A one-seater: no wheels on the grass, its nose and roll its
            // own (`look/craft.rs`).
            match drawn.vehicles.get(&slot) {
                Some(&(e, ..)) => {
                    if let Ok(mut tr) = at.get_mut(e) {
                        tr.set_if_neq(t);
                    }
                    if let Ok(mut c) = crafts.get_mut(e) {
                        (c.yaw, c.pitch, c.roll, c.boosting, c.stalled) = (yaw, pitch, roll, boosting, stalled);
                    }
                }
                None => {
                    let e = commands.spawn((t, Visibility::default(), Kept)).id();
                    look::craft::spawn(&mut commands, &mut meshes, &kit, &models, e, kind);
                    drawn.vehicles.insert(slot, (e, kind, turret));
                }
            }
            // The dust its lift blows up, and a hurt hull's smoke.
            let half = if kind == sim::vehicle::FLIER {
                (sim::consts::FLY_HALF_L, sim::consts::FLY_BODY_HALF_W)
            } else {
                (sim::consts::SKIM_HALF_L, sim::consts::SKIM_HALF_W)
            };
            look::fx::hulls::hover(&mut fx, &core.map, slot, p, yaw, half, health, time.delta_secs());
            continue;
        }
        // Only a live hull on its wheels presses the grass: not one in the
        // air over a crest, nor a wreck.
        if health > 0 && p.y - core.map.ground(p.x, p.z) < WHEELS_DOWN_M {
            walkers.hull(p, yaw, &look::truck::WHEELS);
        }
        look::fx::hulls::roll(&mut fx, slot, p, yaw, health, time.delta_secs());
        match drawn.vehicles.get(&slot) {
            Some(&(e, ..)) => {
                // A parked hull stays put: its wheels and body don't go
                // round the transforms again.
                if let Ok(mut tr) = at.get_mut(e) {
                    tr.set_if_neq(t);
                }
                if let Ok(mut hull) = hulls.get_mut(e) {
                    if hull.health != health || hull.driven != driven {
                        hull.health = health;
                        hull.driven = driven;
                    }
                }
            }
            None => {
                let hull = look::truck::Hull { slot, health, driven };
                let e = commands.spawn((t, Visibility::default(), Kept, hull)).id();
                let body = look::truck::spawn(&mut commands, &models, e);
                look::turret::spawn(&mut commands, &turrets, &models, body, slot, turret);
                drawn.vehicles.insert(slot, (e, kind, turret));
            }
        }
    }
    for (slot, (e, ..)) in &drawn.vehicles {
        if !list.iter().any(|v| v.0 == *slot) {
            let _ = show(&mut vis, *e, false);
        }
    }
}

/// The death cam (Halo 2's): how far back from our body it sits, metres,
/// how far over it it looks down (radians below where we look), how long
/// it takes to pull back out of the eye, seconds, and how near a wall or
/// the ground it may come, metres.
const DEATH_CAM_M: f32 = 3.4;
const DEATH_CAM_DOWN: f32 = 0.42;
const DEATH_CAM_POP_S: f32 = 0.55;
const DEATH_CAM_PAD_M: f32 = 0.35;
/// The chase camera at a one-seater's controls: how far back from its
/// pilot's eye and how far over, metres (a flier's farther, for its
/// span), and how far down the line of fire it looks, so the crosshair is
/// where the bolts go there.
const FLY_CAM_BACK_M: f32 = 9.0;
const FLY_CAM_UP_M: f32 = 2.4;
const SKIM_CAM_BACK_M: f32 = 5.8;
const SKIM_CAM_UP_M: f32 = 1.1;
const CRAFT_CAM_MEET_M: f32 = 45.0;

/// The chase camera at the controls of a one-seater of `kind`, its pilot's
/// `eye` looking along unit `aim`: where it wants to sit (before the walls
/// are asked) and what it looks at.
pub(crate) fn craft_chase(kind: u8, eye: Vec3, aim: Vec3) -> (Vec3, Vec3) {
    let (back, up) = if kind == sim::vehicle::FLIER {
        (FLY_CAM_BACK_M, FLY_CAM_UP_M)
    } else {
        (SKIM_CAM_BACK_M, SKIM_CAM_UP_M)
    };
    (eye + Vec3::Y * up - aim * back, eye + aim * CRAFT_CAM_MEET_M)
}
/// The death cam follows the body this fast, 1/s.
const DEATH_CAM_FOLLOW: f32 = 14.0;

/// Where the death cam started (the eye we died in), when, and what it
/// watches.
#[derive(Default)]
pub(crate) struct DeathCam {
    from: Option<(Transform, f32)>,
    at: Vec3,
}

/// From our eye, or behind our vehicle at the wheel; dead, the death cam:
/// out of the eye and back over our own body as it flies and falls, turned
/// about it by the mouse, until we respawn.
#[allow(clippy::too_many_arguments)]
pub(crate) fn view(
    link: NonSend<LinkRes>,
    mut look: ResMut<Look>,
    mut fx: ResMut<look::fx::Fx>,
    time: Res<Time>,
    opts: Res<Opts>,
    settings: Res<settings::Settings>,
    mut cam: Query<(&mut Transform, &mut Projection), With<Eye>>,
    mut demo_at: Local<Option<(u8, Transform)>>,
    (rag, mut death, lunge): (Res<look::rag::OwnRag>, Local<DeathCam>, Res<look::cels::Own>),
) {
    let Ok((mut t, mut proj)) = cam.single_mut() else {
        return;
    };
    let core = &link.0.session().core;
    let (f, p) = core.own();
    let dir = |yaw: f32, pitch: f32| Vec3::new(pitch.cos() * yaw.cos(), pitch.sin(), pitch.cos() * yaw.sin());
    let mut fov = look::rig::fov_tall(settings.fov);
    let at = Vec3::new(p.x, p.y, p.z);
    // Dead in a seat: the title's backdrop has none (no death cam there).
    let dead = f.seated && !f.alive && link.0.session().ready;
    if !dead {
        death.from = None;
    }
    // The scope, eased toward what it is.
    look.ease(f, time.delta_secs());
    if dead {
        let now = time.elapsed_secs();
        // The body: where the rag doll has it, else where we fell.
        let body = rag.0.unwrap_or(at + Vec3::Y * 0.9);
        if death.from.is_none() {
            death.from = Some((*t, now));
            death.at = body;
        }
        let (from, since) = death.from.unwrap_or((*t, now));
        let k = 1.0 - (-DEATH_CAM_FOLLOW * time.delta_secs()).exp();
        death.at = death.at.lerp(body, k);
        let aim = dir(look.yaw, (look.pitch - DEATH_CAM_DOWN).clamp(-1.3, 0.4));
        let v = |a: Vec3| sim::geom::V3::new(a.x, a.y, a.z);
        let room = core.map.ray(v(death.at), v(-aim), DEATH_CAM_M);
        let back = (room - DEATH_CAM_PAD_M).max(0.5);
        let eye = death.at - aim * back;
        let out = Transform::from_translation(eye).looking_at(death.at, Vec3::Y);
        let u = ((now - since) / DEATH_CAM_POP_S).clamp(0.0, 1.0);
        let u = u * u * (3.0 - 2.0 * u);
        *t = Transform {
            translation: from.translation.lerp(out.translation, u),
            rotation: from.rotation.slerp(out.rotation, u),
            ..*t
        };
    } else if let Some((v, ..)) = core
        .own_vehicle()
        .filter(|(v, ..)| v.kind != sim::vehicle::TRUCK && f.riding().is_some_and(|(_, s)| s == sim::vehicle::DRIVER))
    {
        // At a one-seater's controls: behind and over its pilot's eye, out
        // of the ground and the walls, looking down the pilot's line of
        // fire to where the crosshair meets it.
        let eye = at + Vec3::Y * f.body.eye_h();
        let (want, meet) = craft_chase(v.kind, eye, dir(look.yaw, look.pitch));
        let off = want - eye;
        let (len, way) = (off.length(), off.normalize_or(Vec3::Y));
        let v3 = |a: Vec3| sim::geom::V3::new(a.x, a.y, a.z);
        let room = core.map.ray(v3(eye), v3(way), len);
        let cam = eye + way * (room - DEATH_CAM_PAD_M).max(0.5);
        *t = Transform::from_translation(cam).looking_at(meet, Vec3::Y);
    } else if f.riding().is_some_and(|(_, seat)| seat == sim::vehicle::DRIVER) {
        let eye = at - dir(look.yaw, look.pitch) * 7.5 + Vec3::Y * (sim::consts::VEH_H + 2.2);
        *t = Transform::from_translation(eye).looking_at(at + Vec3::Y * sim::consts::VEH_H, Vec3::Y);
    } else {
        // The sim's eye: a crouch already goes down over a moment there
        // (`sim::movement::Body::duck`), and a tuck in the air keeps it.
        // A lunge is drawn in steps (`look/cels.rs`), the aim as it is.
        let eye = lunge.held.unwrap_or(at) + Vec3::Y * f.body.eye_h();
        *t = Transform::from_translation(eye).looking_at(eye + dir(look.yaw, look.pitch), Vec3::Y);
        fov = lunge.widen(fov / look.drawn_mag());
    }
    // The effects demo stands its camera in one place (drawing only).
    // Worked out once a map, not every frame.
    if opts.fxdemo {
        let id = link.0.session().map_id;
        if demo_at.is_none_or(|(m, _)| m != id) {
            *demo_at = Some((id, look::fx::demo::pose(&core.map, opts.fxstage)));
        }
        if let Some((_, at)) = *demo_at {
            *t = at;
        }
    }
    // Shake and kick: the drawn camera only, never the aim we send.
    let o = fx.shake.step(time.delta_secs());
    look::shake::apply(&mut t, o);
    if let Projection::Perspective(pp) = &mut *proj {
        pp.fov = fov.to_radians();
    }
}

/// The gun in our view: hidden dead, at the wheel and behind a scope; a
/// passenger, who fights from the seat in first person, holds it.
#[allow(clippy::too_many_arguments)]
fn draw_view(
    link: NonSend<LinkRes>,
    look: Res<Look>,
    (lunge, seen): (Res<look::cels::Own>, Res<Seen>),
    st: Res<hud::HudState>,
    time: Res<Time>,
    models: Res<look::guns::Models>,
    mut commands: Commands,
    mut motion: Local<look::viewmodel::Motion>,
    mut muzzles: ResMut<look::viewmodel::ViewMuzzles>,
    mut hold: look::viewmodel::Hands,
    mut flash: look::viewmodel::FlashLight,
    film: Option<Res<film::Film>>,
    mut grips: ResMut<look::hands::Grips>,
    mut lag: ResMut<visor::HudLag>,
) {
    grips.team = link.0.session().core.team;
    let (f, p) = link.0.session().core.own();
    // The gun goes once the scope is halfway up.
    let scoped = look.scoped(sim::arms::arm(f.gun().arm));
    let seat = f.riding().map(|(_, seat)| seat);
    let own = look::viewmodel::Own {
        skin: st.look(link.0.session().core.slot).skin,
        f,
        at: Vec3::new(p.x, p.y, p.z),
        yaw: look.yaw,
        pitch: look.pitch,
        riding: seat.is_some() || lunge.on,
        lunging: lunge.on,
        lunge_ahead: seen.lunge_ahead,
        // Carrying the flag, both hands are on it (`flags.rs` draws it).
        // Gunning a turret, the hands are on its grips (`look/turret.rs`).
        shown: f.alive
            && seat != Some(sim::vehicle::DRIVER)
            && f.gunning(&link.0.session().core.map) == sim::vehicle::NO_TURRET
            && !scoped
            && !f.flag
            && !film.is_some_and(|f| f.third()),
    };
    look::viewmodel::update(
        &mut commands,
        &models,
        &mut grips,
        own,
        time.delta_secs(),
        &mut motion,
        &mut muzzles,
        &mut hold,
        &mut flash,
    );
    let (trail, heave) = motion.trail();
    *lag = visor::HudLag { trail, heave };
}

/// What the session queued for us this frame: events become effects and
/// HUD marks, stream messages names and the feed.
/// The netcode's clock for this frame, read once: what is drawn at the
/// render tick and the events played on it agree to the frame (a round
/// goes the frame its blast plays).
#[derive(Resource, Default)]
pub(crate) struct Now(pub f64);

fn stamp(link: NonSend<LinkRes>, mut now: ResMut<Now>) {
    now.0 = link.0.now_ms();
}

/// Everyone else, the hulls and the rounds in flight as drawn this frame:
/// interpolated once, at [`Now`], once the frame's snapshots are in
/// (`pump`), for every system that draws, tags, aims at or hears them. Its
/// Vecs are kept and refilled: nothing is made again a frame.
#[derive(Resource, Default)]
pub struct Seen {
    pub others: Vec<client_net::core::Drawn>,
    pub vehicles: Vec<client_net::core::DrawnVehicle>,
    pub projectiles: Vec<client_net::core::DrawnProj>,
    /// Our aim is on an enemy in reach (`hud::on_target`): the red reticle,
    /// the scope's ring.
    pub on_target: bool,
    /// A sword's press now would lunge (`hud::lunge_ahead`).
    pub lunge_ahead: bool,
}

fn see(link: NonSend<LinkRes>, now: Res<Now>, mut seen: ResMut<Seen>) {
    let s = link.0.session();
    let seen = &mut *seen;
    s.core.others_into(now.0, &mut seen.others);
    s.core.vehicles_into(now.0, &mut seen.vehicles);
    s.core.projectiles_into(now.0, &mut seen.projectiles);
    seen.on_target = s.ready && hud::on_target(&s.core, &seen.others);
    seen.lunge_ahead = s.ready && hud::lunge_ahead(&s.core, &seen.others);
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn happened(
    mut link: NonSendMut<LinkRes>,
    mut heard: ResMut<sound::Heard>,
    look: Res<Look>,
    time: Res<Time>,
    mut fx: ResMut<look::fx::Fx>,
    mut st: ResMut<hud::HudState>,
    mut early: ResMut<Early>,
    muzzles: Res<look::viewmodel::ViewMuzzles>,
    film: Option<Res<film::Film>>,
    (mut blows, now, seen, mut others): (
        ResMut<look::rag::Blows>,
        Res<Now>,
        Res<Seen>,
        Local<Vec<client_net::core::Drawn>>,
    ),
    mut kills: ResMut<moments::Kills>,
) {
    let now_ms = now.0;
    let s = link.0.session_mut();
    // Into the Vec the sounds read this frame (`sound::Heard`), kept.
    let heard = &mut heard.0;
    s.core.drain_events_into(now_ms, heard);
    let events = &*heard;
    let mut msgs = core::mem::take(&mut early.0);
    msgs.extend(s.take_messages());
    // A film's camera off the eye sees our shots as anyone's: from the
    // drawn body, not the gun in view (`film.rs`).
    let third = film.is_some_and(|f| f.third());
    {
        others.clear();
        others.extend_from_slice(&seen.others);
        if third {
            others.push(s.core.own_drawn());
        }
        let others = &*others;
        let vehicles = &seen.vehicles;
        let dir = Vec3::new(
            look.pitch.cos() * look.yaw.cos(),
            look.pitch.sin(),
            look.pitch.cos() * look.yaw.sin(),
        );
        fx.own_swing(s.core.own().0.melee_cool, dir);
        let scene = look::fx::Scene {
            map: &s.core.map,
            others,
            vehicles,
            me: if third { u8::MAX } else { s.core.slot },
            aim: dir,
            t: time.elapsed_secs(),
            on_body: if third { None } else { hud::round_on(&s.core, others) },
            arm: s.core.own().0.gun().arm,
        };
        look::fx::on_events(&mut fx, &scene, events);
        let (mf, me) = s.core.own();
        let mv = mf.body.vel;
        look::rag::on_events(
            &mut blows,
            events,
            others,
            (s.core.slot, Vec3::new(me.x, me.y, me.z), Vec3::new(mv.x, mv.y, mv.z)),
            time.elapsed_secs(),
        );
        // Our own gun, drawn the frame it fires, down where we look.
        let (f, p) = s.core.own();
        // From the eye as drawn, as the camera is.
        let eye = Vec3::new(p.x, p.y + f.body.eye_h(), p.z);
        let cam = Transform::from_translation(eye).looking_at(eye + dir, Vec3::Y).rotation;
        if third {
            look::fx::shots::own_unseen(&mut fx, f);
        } else {
            look::fx::shots::own(&mut fx, &scene, f, eye, cam, muzzles.0);
            look::fx::vent::own(&mut fx, f, eye, cam, muzzles.0, time.delta_secs());
        }
    }
    hud::on_events(&mut st, s, &seen.others, events, &msgs, time.elapsed_secs(), look.yaw);
    kills.hear(s, &st, &seen.others, (events, &msgs), time.elapsed_secs());
}

/// `expose` writes every frame for this many, then once in this long.
#[cfg(target_arch = "wasm32")]
const EXPOSE_EVERY_FRAME: u32 = 8;
#[cfg(target_arch = "wasm32")]
const EXPOSE_EVERY_S: f64 = 0.1;

/// For the browser gate (`ci/e2e.mjs`): `window.__oneshot`, as the
/// three.js page has it, and where the title's controls are (`ui`: a tag's
/// centre and size in the page's pixels, for a click).
#[cfg(target_arch = "wasm32")]
#[allow(clippy::too_many_arguments)]
fn expose(
    link: NonSend<LinkRes>,
    st: Res<hud::HudState>,
    in_match: Option<Res<front::InMatch>>,
    screen: Res<State<Screen>>,
    tags: Query<(
        &front::Tag,
        &ComputedNode,
        &bevy::ui::UiGlobalTransform,
        &InheritedVisibility,
    )>,
    windows: Query<&Window, With<PrimaryWindow>>,
    settle: Res<loading::Settle>,
    cover: Res<loading::Cover>,
    tier: Res<look::quality::Tier>,
    mood: Res<look::mood::MoodNow>,
    party: Option<Res<party::PartyView>>,
    (ear, siege): (Res<sound::Ear>, Res<siege::Siege>),
    real: Res<Time<Real>>,
    (look, touch, pad): (Res<Look>, Res<touch::Touch>, Res<pad::Pad>),
    (again, front, kill): (Option<Res<front::Again>>, Option<Res<front::Front>>, moments::Shown),
    (mut frames, mut described, mut wrote): (Local<u32>, Local<Option<String>>, Local<f64>),
) {
    use wasm_bindgen::JsValue;
    *frames += 1;
    // A hundred-odd calls into JS and a fresh JS string for every key: the
    // page's gates poll it, so every frame for the splash, then a few times a
    // second, not every frame of a match.
    let now = real.elapsed_secs_f64();
    if *frames > EXPOSE_EVERY_FRAME && now - *wrote < EXPOSE_EVERY_S {
        return;
    }
    *wrote = now;
    // Written again only when the tier moves (a row, the frame-rate watch).
    if tier.is_changed() || described.is_none() {
        *described = Some(tier.describe());
    }
    let Some(w) = web_sys::window() else {
        return;
    };
    let s = link.0.session();
    let o = js_sys::Object::new();
    let set = |o: &js_sys::Object, k: &str, v: JsValue| {
        let _ = js_sys::Reflect::set(o, &JsValue::from_str(k), &v);
    };
    let matched = in_match.as_ref().is_some_and(|m| m.0);
    let live = link.0.live() && (in_match.is_none() || matched);
    set(&o, "connected", (live && s.ready).into());
    set(&o, "frames", (*frames).into());
    set(&o, "kills", st.kills.into());
    set(&o, "deaths", st.deaths.into());
    set(&o, "assists", st.assists.into());
    // Our medals this match, by name, and the carnage report's rows.
    let medals = js_sys::Object::new();
    for (&id, &n) in &st.earned {
        let _ = js_sys::Reflect::set(&medals, &JsValue::from_str(proto::medal::info(id).name), &n.into());
    }
    set(&o, "medals", medals.into());
    set(&o, "carnage", st.carnage.len().into());
    set(&o, "alive", s.core.own().0.alive.into());
    set(&o, "slot", s.core.slot.into());
    set(&o, "team", s.core.team.into());
    // Who sits where, by name: a party's page sees its members (ci/party.mjs).
    let names = js_sys::Array::new();
    for (_, n) in st.names() {
        names.push(&JsValue::from_str(n));
    }
    set(&o, "names", names.into());
    let (f, p) = s.core.own();
    set(
        &o,
        "pos",
        js_sys::Array::of3(&p.x.into(), &p.y.into(), &p.z.into()).into(),
    );
    set(&o, "health", f.health.into());
    // Where we look, radians, whether a finger plays (`touch.rs`) or a pad
    // (`sticks.rs`), and the rounds we have fired.
    set(&o, "yaw", look.yaw.into());
    set(&o, "touch", touch.on.into());
    set(&o, "pad", touch.pad.on.into());
    set(&o, "shots", f.shots.into());
    set(&o, "killcam", s.core.killcam(link.0.now_ms()).is_some().into());
    let name = match screen.get() {
        Screen::Title => "title",
        Screen::Playing => "playing",
        Screen::Paused => "paused",
        Screen::Settings => "settings",
        Screen::Kills => "kills",
    };
    set(&o, "screen", name.into());
    // The mixer: clips decoded, still loading, and commands sent it; and
    // the lines about the match the announcer has said.
    let (decoded, loading, sent, said) = ear.stats();
    set(
        &o,
        "sound",
        js_sys::Array::of4(&decoded.into(), &loading.into(), &sent.into(), &said.into()).into(),
    );
    set(&o, "in_match", matched.into());
    // The next match on its way, as the report says it (`front::Again`).
    set(
        &o,
        "next",
        again.as_ref().map_or_else(String::new, |a| a.line.clone()).into(),
    );
    // Siege: each ring as the HUD reads it, [ours, load, state, x, y, z]; our
    // two cards and their cools, the offer open and its ticks left.
    if siege.on {
        let so = js_sys::Object::new();
        let rings = js_sys::Array::new();
        for r in &siege.rings {
            let state = match (r.broken, r.shielded, r.attacked()) {
                (true, ..) => "broken",
                (_, true, _) => "shielded",
                (.., true) => "attacked",
                _ => "whole",
            };
            let row = js_sys::Array::of3(&r.ours.into(), &r.load.into(), &state.into());
            for x in [r.at.x, r.at.y, r.at.z] {
                row.push(&x.into());
            }
            rings.push(&row);
        }
        set(&so, "rings", rings.into());
        let hand = |k: usize| js_sys::Array::of2(&f.cards[k].into(), &f.card_cool[k].into());
        set(&so, "hands", js_sys::Array::of2(&hand(0), &hand(1)).into());
        let [a, b] = f.offer;
        set(
            &so,
            "offer",
            js_sys::Array::of3(&a.into(), &b.into(), &f.offer_left.into()).into(),
        );
        set(&o, "siege", so.into());
    }
    // Watching one (`MODE_WATCH`), in nobody's seat.
    set(&o, "watching", (matched && s.watch).into());
    // The party as this page sees it (ci/party.mjs).
    if let Some(p) = party {
        let po = js_sys::Object::new();
        set(&po, "connected", p.connected.into());
        set(&po, "code", p.code_text().into());
        set(&po, "n", (p.members().len() as u32).into());
        set(&po, "leads", p.leads().into());
        // The map its private match is set to.
        set(&po, "map", p.custom.map.into());
        let names = js_sys::Array::new();
        for m in p.members() {
            names.push(&JsValue::from_str(m.name.as_str()));
        }
        set(&po, "names", names.into());
        let (heard, sent) = party::voice_counts();
        set(&po, "heard", heard.into());
        set(&po, "sent", sent.into());
        set(&o, "party", po.into());
    }
    // Which module this is and what it draws (`look/gpu.rs`).
    set(&o, "gfx", look::gpu::api().into());
    set(&o, "tier", described.as_deref().unwrap_or_default().into());
    // The map's sky (`look/mood.rs`).
    set(&o, "sky", mood.mood.name.into());
    set(
        &o,
        "quality",
        tier.preset.map_or("custom", look::quality::Quality::name).into(),
    );
    // The screen's level is there with nothing over it (`loading::Settle`):
    // what `ci/client_shot.mjs` waits for before its seconds.
    set(&o, "ready", settle.shown().into());
    set(&o, "stage", settle.now.stage().into());
    // No loading overlay up: the page's splash goes (`web/boot.js`), the
    // title takes clicks.
    set(&o, "loaded", (!cover.up).into());
    set(&o, "progress", settle.fraction().into());
    // What the stream last said, and whether it's over; off a match, the
    // title's line (looking for one, or why not), and whether it is bad news.
    let line = front.as_ref().filter(|_| !matched);
    // Under the page's player, the next match on its way.
    let next = again.as_ref().filter(|a| matched && a.asking());
    let words = next.map(|a| a.line.as_str()).or(line.map(|f| f.says()));
    set(&o, "status", words.unwrap_or(&st.status).into());
    set(&o, "bad", line.is_some_and(|f| f.refused().is_some()).into());
    // The report's kill: its link, which of how many, and whether it is held.
    if let Some((url, at, of, held)) = kill.now(real.elapsed_secs()) {
        let k = js_sys::Object::new();
        set(&k, "link", url.into());
        set(&k, "at", (at as u32).into());
        set(&k, "of", (of as u32).into());
        set(&k, "held", held.into());
        set(&o, "kill", k.into());
    }
    set(&o, "cup", st.cup.as_str().into());
    set(&o, "bye", st.ended.into());
    set(&o, "ended", (st.ended || (live && link.0.closed())).into());
    // Why it closed, as the HUD says it (`Link::ended_why`).
    if live && link.0.closed() {
        set(&o, "reason", link.0.ended_why().unwrap_or_default().into());
    }
    // For a bug report (boot.js): which match (its salt's commitment,
    // which the server's review files carry), where and when in it, on
    // which wire and build.
    set(&o, "map", s.map_id.into());
    set(&o, "tick", s.core.tick().into());
    set(&o, "proto", proto::PROTO_VER.into());
    set(&o, "version", env!("CARGO_PKG_VERSION").into());
    if live && s.ready {
        use std::fmt::Write as _;
        let mut hex = String::with_capacity(64);
        for b in s.core.salt_commit {
            let _ = write!(hex, "{b:02x}");
        }
        set(&o, "match", hex.into());
    }
    // The netcode's health, as the three.js page gave it: snapshots,
    // confirmed predictions, corrected ones.
    let n = s.core.stats;
    let stats = js_sys::Array::of3(&n.snapshots.into(), &n.confirmations.into(), &n.corrections.into());
    set(&o, "stats", stats.into());
    let ui = js_sys::Object::new();
    let k = windows.single().map_or(1.0, |w| w.scale_factor());
    for (t, node, at, vis) in &tags {
        // Under the loading overlay nothing is there to click.
        if !vis.get() || cover.up {
            continue;
        }
        let (c, size) = (at.translation / k, node.size() / k);
        let r = [c.x, c.y, size.x, size.y].map(JsValue::from);
        set(&ui, t.0, js_sys::Array::of4(&r[0], &r[1], &r[2], &r[3]).into());
    }
    set(&o, "ui", ui.into());
    // The control a pad is on (`pad.rs`), its centre, as `ui`'s are.
    if let Some(at) = pad.focused() {
        let at = at / k;
        set(&o, "focus", js_sys::Array::of2(&at.x.into(), &at.y.into()).into());
    }
    let _ = js_sys::Reflect::set(&w, &JsValue::from_str("__oneshot"), &o);
}

/// Rockets and frags in flight.
#[allow(clippy::too_many_arguments)]
fn fly(
    link: NonSend<LinkRes>,
    models: Res<look::guns::Models>,
    time: Res<Time>,
    seen: Res<Seen>,
    mut fx: ResMut<look::fx::Fx>,
    mut commands: Commands,
    mut have: Query<(Entity, &mut look::fx::flying::Flying, &mut Transform, &mut Visibility)>,
    mut parts: look::fx::flying::BallParts,
    kit: Option<Res<look::fx::plasma::Kit>>,
) {
    let core = &link.0.session().core;
    // On the render tick, with the bodies that fired them (`core.rs`).
    look::fx::flying::projectiles(
        &mut commands,
        &mut fx,
        &models,
        &core.map,
        &seen.projectiles,
        &seen.others,
        time.elapsed_secs(),
        time.delta_secs(),
        &mut have,
        &mut parts,
        kit.as_deref(),
    );
}

#[cfg(target_arch = "wasm32")]
mod web_start {
    use wasm_bindgen::prelude::*;

    /// The page's entry: the game, on the title (or straight into `mode`
    /// with `autoplay`, `fxdemo` or `fxstage` in `opts`, a comma list: see
    /// `Opts`). `addr` and `hash` are `server.json`'s game server (no hash
    /// with a CA's certificate: checked by the browser, never pinned);
    /// `follow()` resolves to the live server's `[addr, hash]` when this one
    /// is on its way down (or null); `signin()` opens Elo Pros' popup and
    /// resolves to `{pass, wallet}`, or is null with `off` saying why.
    /// `name`, if not empty, is the name for this run.
    #[allow(clippy::too_many_arguments)]
    #[wasm_bindgen]
    pub fn launch(
        addr: String,
        hash: String,
        opts: String,
        name: String,
        mode: u8,
        signin: JsValue,
        off: String,
        follow: js_sys::Function,
    ) {
        let mut o = super::Opts::parse(&opts);
        super::moments::set_links(super::links_in(&opts));
        o.front = if o.autoplay || o.fxdemo {
            super::front::Start::Join(mode)
        } else if o.watch.is_some() {
            // `?watch=`: watching, with no click.
            super::front::Start::Join(proto::MODE_WATCH)
        } else if proto::party::shared(mode) {
            // `?mode=`: a link to it, picked on the title.
            super::front::Start::Pick(mode)
        } else {
            super::front::Start::Title
        };
        let door = super::door::Door::new(addr, hash, follow, signin, off);
        let mut app = super::game(door, o);
        super::look::gpu::hook_panics();
        // `?name=`: this run's, the stored settings keeping the player's own.
        if !name.is_empty() {
            super::settings::run_as(app.world_mut(), |p| p.name = super::settings::Player::clean(&name));
        }
        app.run();
    }

    /// A clip drawn into `canvas` and handed to `sink` as it is drawn: the
    /// page's `oneshot --clip` (`web/clip.js`, `film/`). `tape` is what the
    /// clip key gave the page (`window.__oneshotClip`, `clip.rs`); `style`
    /// one of `clip::STYLES`, or a whole shot list as JSON (`at` from the
    /// end when negative). The canvas is the list's size in CSS pixels at a
    /// scale of one: the page shrinks its box for a preview, never the
    /// canvas.
    ///
    /// `sink` is an object the film calls as it goes:
    /// `shot(i, name, drawnW, drawnH, outW, outH, fps, still)`,
    /// `frame(i, n, rgba, w, h)` in order, `audio(i, pcm)` (interleaved
    /// stereo at 48 kHz, a frame's worth a call), `shotEnd(i, frames)`,
    /// `progress(f, i)`, then `done()` or `fail(why)`. Like `launch`, it
    /// doesn't return: a page holds one Bevy app, so a clip draws in a
    /// frame of its own.
    #[wasm_bindgen]
    pub fn film(tape: Vec<u8>, style: String, canvas: String, sink: JsValue, quality: String) -> Result<(), JsValue> {
        use super::{clip, film};
        let tape = client_net::tape::read(&tape).map_err(|e| JsValue::from_str(&format!("not a clip: {e}")))?;
        let json = if style.trim_start().starts_with('{') {
            style
        } else {
            clip::script(style.trim()).ok_or_else(|| {
                JsValue::from_str(&format!("no clip style {style:?}: one of {}", clip::STYLES.join(", ")))
            })?
        };
        let mut script = film::Script::parse(&json).map_err(|e| JsValue::from_str(&format!("shot list: {e}")))?;
        // The player's rung, from the page (`clip::take`): a film beside a
        // match draws no more than the match does.
        if let Some(q) = super::look::quality::Quality::from_name(quality.trim()) {
            script.quality = q.name().into();
        }
        script.anchor(tape.end_ms() / 1000.0);
        let mut app = film::app(script, tape, Some(canvas)).map_err(|e| JsValue::from_str(&e))?;
        app.insert_non_send_resource(film::encode::Sink(sink));
        super::look::gpu::hook_panics();
        app.run();
        Ok(())
    }

    /// What came of the page's `__oneshotShare`: the link is on the clipboard
    /// (or handed to the phone's own share sheet), or it isn't.
    #[wasm_bindgen]
    pub fn moment_shared(ok: bool) {
        super::moments::set_shared(ok);
    }

    /// The page's player opened over the game, or closed (`web/moment.js`):
    /// while it is open the game takes no press and makes no sound.
    #[wasm_bindgen]
    pub fn moment_over(open: bool) {
        super::moments::set_over(open);
    }

    /// The player's gold button: PLAY, from the title; on a report, what Enter
    /// does. What comes of it is `__oneshot.status`.
    #[wasm_bindgen]
    pub fn moment_play() {
        super::moments::ask_play();
    }

    /// The clip styles a page may offer (`clip::STYLES`).
    #[wasm_bindgen]
    pub fn clip_styles() -> Vec<String> {
        super::clip::STYLES.iter().map(|s| s.to_string()).collect()
    }

    /// The styles a clip may take while its match is still on
    /// (`clip::LIVE_STYLES`): the page offers only these then.
    #[wasm_bindgen]
    pub fn clip_live_styles() -> Vec<String> {
        super::clip::LIVE_STYLES.iter().map(|s| s.to_string()).collect()
    }

    /// The film's mix rate (`film::script::FILM_RATE`), which the clip
    /// page encodes its audio at.
    #[wasm_bindgen]
    pub fn film_rate() -> u32 {
        super::film::script::FILM_RATE
    }

    /// The page's `?pose`: no server, one fighter for a picture (`pose.rs`;
    /// `query` is the page's, as `?yaw=1.57&arm=3`), or with `fx=<name>`
    /// one effect on the fx stage (`look/fx/stage.rs`, `tools/fx.sh`).
    #[wasm_bindgen]
    pub fn pose(query: String, opts: String) {
        let pose = super::pose::Pose::parse(&query);
        let opts = super::Opts {
            pose: Some(pose),
            ..super::Opts::parse(&opts)
        };
        let stage = super::look::fx::stage::Stage::parse(&query);
        let mut app = super::app(Box::new(super::link::Still::on(pose.2.map)), opts);
        super::look::gpu::hook_panics();
        // `fx=<name>`: the fx stage instead of a fighter (`look/fx/stage.rs`).
        if let Some(s) = stage {
            super::look::fx::stage::install(&mut app, s);
        }
        app.run();
    }
}

#[cfg(test)]
mod tests {
    use client_net::session::Session;
    use proto::{Msg, Name, Snapshot};
    use sim::fighter::Fighter;
    use sim::movement::Body;

    use super::{face_spawn, Look, Opts};

    /// Taking the seat of a bot that played on in it while we loaded, we
    /// look the way our own spawn faces, not the way it was looking, whether
    /// the word of it or the place of it comes first; and from there the
    /// view is ours.
    #[test]
    fn a_seat_handed_over_faces_its_spawn() {
        let turn = core::f32::consts::TAU / 65536.0;
        let seat = |bot| Msg::Seat {
            slot: 2,
            team: 0,
            bot,
            name: Name::new("us"),
            skin: 0,
            emblem: 0,
            headwear: 0,
            footwear: 0,
        };
        for word_first in [true, false] {
            let mut s = Session::new();
            s.on_msg(Msg::Welcome {
                slot: 2,
                team: 0,
                tick: 0,
                tick_hz: 128,
                map: 0,
                rules: sim::world::Rules::ffa(),
                salt_commit: [0; 32],
            });
            s.on_msg(seat(true));
            let sp = s.core.map.spawns[3];
            let mut look = Look::default();
            let at = |s: &mut Session, look: &mut Look, tick: u32, pos, yaw| {
                let own = Fighter {
                    seated: true,
                    alive: true,
                    body: Body { pos, ..Body::default() },
                    yaw,
                    ..Fighter::default()
                };
                s.core.on_snapshot(
                    tick as f64 * 1000.0 / 128.0,
                    &Snapshot {
                        tick,
                        own,
                        ..Snapshot::default()
                    },
                );
                face_spawn(look, s, 1);
            };
            let away = sim::geom::V3::new(sp.pos.x + 9.0, sp.pos.y, sp.pos.z + 9.0);
            at(&mut s, &mut look, 10, away, 12_345);
            assert_eq!(look.yaw, 0.0, "the bot's way isn't ours");
            if word_first {
                s.on_msg(seat(false));
                face_spawn(&mut look, &s, 1);
                at(&mut s, &mut look, 14, sp.pos, sp.yaw);
            } else {
                at(&mut s, &mut look, 14, sp.pos, sp.yaw);
                s.on_msg(seat(false));
                face_spawn(&mut look, &s, 1);
            }
            assert!(
                (look.yaw - sp.yaw as f32 * turn).abs() < 1e-3,
                "{word_first}: {}",
                look.yaw
            );
            look.yaw = 1.0;
            for tick in [18, 22, 26] {
                at(&mut s, &mut look, tick, sp.pos, sp.yaw);
                assert_eq!(look.yaw, 1.0, "ours from here");
            }
        }
    }

    /// The page's and the command line's words for a stream: `watch` (any
    /// public match), `watch=CODE` (a party's; a code that doesn't read is
    /// any), and `streamer`.
    #[test]
    fn the_watch_and_streamer_words_parse() {
        let o = Opts::parse("lite,watch=ABCDEF,streamer");
        assert_eq!(o.watch, proto::party::code_parse("ABCDEF"));
        assert!(o.watch.is_some_and(|c| c != 0));
        assert!(o.streamer && o.lite && !o.over);
        assert_eq!(Opts::parse("watch").watch, Some(0));
        assert_eq!(Opts::parse("watch=0O").watch, Some(0));
        let plain = Opts::parse("autoplay");
        assert_eq!(plain.watch, None);
        assert!(!plain.streamer);
    }
}
