//! The title screen, after Gates' front end (`render/menu.rs`, the shell in
//! `render/ui.rs`, and the page it was drawn from,
//! `client-web/web/index.html`): the wordmark top-left, a nav column whose
//! type is its own button, and beside it the play panel (who you are, which
//! mode, PLAY) and an open stage: Triple T in the skin picked
//! (`look/portrait.rs`), and what the picked mode is. Behind
//! it all one of our maps, live, under Gates' wash, with the camera drifting
//! (Gates plays footage; we have the level).
//!
//! **Connecting is a state of this screen** (`door.rs`), as in Gates: PLAY
//! knocks, the status line says what the stream says while it waits (the
//! queue, a cup, a refusal), and the welcome swaps the link in and the match
//! starts. A refusal or a dead server lands back here with the reason. When
//! the match ends, or the Esc menu leaves it, the link goes back to the
//! backdrop and the title comes back.
//!
//! Bevy still doesn't decide: this owns a name, a skin, a picked mode and a
//! line of text, and hands the session to the app the moment there is one.

use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input::ButtonState;
use bevy::post_process::dof::{DepthOfField, DepthOfFieldMode};
use bevy::prelude::*;
use bevy::window::{CursorOptions, PrimaryWindow};

use crate::binds::Action;
use crate::door::{self, Ask, Door, News, SignIn};
use crate::party::{self, Do, Friend, Mic, PartyAsks, PartyView, TalkLight};
use crate::settings::{Player, NAME_MAX};
use crate::{hud, link, ui, LinkRes, Screen};
use proto::party as pp;

/// How the app starts: no title (a picture), the title, or straight into a
/// mode (the autopilot, the effects demo).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Start {
    #[default]
    Off,
    Title,
    /// The title, with this mode picked (a link's `?mode=`).
    Pick(u8),
    Join(u8),
}

/// The map behind the title: Chrysalis, its hall under the lamps.
pub const BACKDROP: u8 = 6;
/// Where the title's camera stands on it, and what it looks at; it drifts
/// [`SWAY`] metres either side over [`DRIFT_S`] (the hall is 58 m across).
const SHOT_EYE: Vec3 = Vec3::new(-12.0, 10.0, -16.0);
const SHOT_LOOK: Vec3 = Vec3::new(6.0, 7.5, 6.0);
const SWAY: f32 = 2.5;
const DRIFT_S: f32 = 70.0;
/// The backdrop is out of focus behind the title ([`backdrop_focus`]): the
/// lens set this near, metres, and this wide open, so the whole hall is
/// past its far limit and blurs the same; and the widest that blur is
/// drawn, pixels across on a 1080-line window.
const FOCUS_M: f32 = 1.5;
const FOCUS_F_STOPS: f32 = 1.0;
const FOCUS_BLUR_PX: f32 = 14.0;
/// The curtain over the backdrop until its level is there
/// (`loading::Settle`), then how long it holds and how fast it lifts; its
/// guard is the title's loading overlay's (`Settle::given_up`), which lifts
/// with it.
const CURTAIN_HOLD_S: f64 = 0.15;
const CURTAIN_FADE_S: f64 = 0.9;
/// PLAY, pressed again this soon after it knocked, isn't a cancel.
const CANCEL_AFTER_S: f32 = 0.6;
/// A party leader's PLAY, again this soon after it asked the party to
/// start, asks nothing (a double click starts one match, not two).
const START_AGAIN_S: f32 = 5.0;
/// What the title says from then on, till the party's match comes.
const STARTING: &str = "Starting for the party...";
/// A party's start held while the page first loaded (`page_cmds`) this long
/// is let go if by then nobody of the party is in a match.
const HELD_STALE_S: f32 = 10.0;
/// The match over: this long on the HUD's banner, then the title.
const END_HOLD_S: f32 = 3.5;
/// The next match asked for and nothing heard back this long: the title.
const AGAIN_GIVE_UP_S: f32 = 15.0;
/// No press on the report asks for the next match before it has been up this
/// long: a pad's A is JUMP too, and the last fight is still in the thumbs.
const REPORT_S: f32 = 2.0;
/// PLAY held on the title for its files ([`Front::held`]) goes without them
/// once no byte of them has come for this long.
const HELD_STUCK_S: f32 = 20.0;
/// And waits this long at most for word of what is on ([`unheard`]).
const HEAR_S: f32 = 3.0;

/// The link the title sits on: the backdrop, ready, that nothing reaches.
pub fn backdrop() -> Box<dyn link::Link> {
    Box::new(link::Still::on(BACKDROP))
}

/// In a match (the link is a real one): the HUD shows, Settings goes back
/// to the Esc menu.
#[derive(Resource, Default)]
pub struct InMatch(pub bool);

/// Leave the match for the title, saying why (the Esc menu's Leave).
#[derive(Resource, Default)]
pub struct Leaving(pub Option<String>);

/// The next match, by itself: ours decided, its report stays up the ten
/// seconds the server keeps it, then we knock again for the same mode, as
/// PLAY would, and stay on the report till the welcome puts us in the next.
/// The title is never between and the mouse is never let go.
#[derive(Resource, Default)]
pub struct Again {
    /// Since when ours is decided, as we saw it (real time, s).
    over: Option<f32>,
    /// Whoever plays did something in it, or it ended before they were in it:
    /// one who walked away is let go to the title, not put in match after
    /// match.
    here: bool,
    /// The next one is ours to ask for (a party's is its leader's).
    on: bool,
    /// When we asked for it (the game's time: a tab out of sight asks and
    /// waits, it doesn't give up).
    asked: Option<f32>,
    /// It didn't let us in: the title says why, in red.
    failed: bool,
    /// What the HUD says of it, under the result.
    pub line: String,
}

impl Again {
    /// Ours is decided, so another's welcome may take its place.
    pub fn over(&self) -> bool {
        self.over.is_some()
    }

    /// The next match is asked for: `line` says how that goes.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn asking(&self) -> bool {
        self.asked.is_some()
    }
}

/// Bumped on every link swap, so the level is built for the new link even
/// when it has had as many welcomes as the last.
#[derive(Resource, Default)]
pub struct LinkGen(pub u32);

impl InMatch {
    /// The match ended (or was left) this frame, as a system running after
    /// [`ended`] sees it: what it would set the screen to, the title has
    /// already taken. No title at all (a picture): never.
    pub fn just_left(m: &Option<Res<InMatch>>) -> bool {
        m.as_ref().is_some_and(|m| m.is_changed() && !m.0)
    }
}

/// A control the browser gate finds by name (`expose`, `ci/e2e.mjs`).
#[derive(Component)]
pub struct Tag(pub &'static str);

/// One mode as the play panel offers it.
struct Mode {
    id: u8,
    name: &'static str,
    short: &'static str,
    about: &'static str,
    ranked: bool,
    tag: &'static str,
}

/// What the play panel offers, in its order: Big Team, the pick it opens
/// on (a match of bots to walk into with nobody online), Team Slayer on the
/// arenas (the fight is seconds away), Siege, and free for all. The rest of
/// [`MODES`] are held off the list while the game is young (a link,
/// `--mode`, a party's room and a friend's match still find them), the 1v1s
/// among them: the bot duel and the rated one.
const LISTED: [u8; 4] = [
    proto::MODE_BIG_TEAM,
    proto::MODE_TEAM_SLAYER,
    proto::MODE_SIEGE,
    proto::MODE_FFA,
];
/// The mode the title opens on, and the one picked when the server shuts
/// the one that was (the server plays a shut mode as this: its hub).
const DEFAULT_MODE: u8 = proto::MODE_BIG_TEAM;

/// Every mode the title can name (a friend's match, a party's, a link's).
const MODES: [Mode; 11] = [
    Mode {
        id: proto::MODE_CASUAL,
        name: "VS THE BOT",
        short: "1V1 · A BOT",
        about: "A duel with a bot, unrated. Learn the maps and the guns.",
        ranked: false,
        tag: "mode0",
    },
    Mode {
        id: proto::MODE_FFA,
        name: "FREE FOR ALL",
        short: "8 PLAYERS",
        about: "Everyone for themselves. Bots fill the empty seats.",
        ranked: false,
        tag: "mode3",
    },
    Mode {
        id: proto::MODE_GUN_GAME,
        name: "GUN GAME",
        short: "A GUN A KILL",
        about: "A new gun with every kill, the power weapons first. A kill with the last one wins.",
        ranked: false,
        tag: "mode4",
    },
    Mode {
        id: proto::MODE_BIG_TEAM,
        name: "BIG TEAM",
        short: "8V8 · VEHICLES",
        about: "Eight a side on terrain, with vehicles. First side to 50 kills. Bots fill the empty seats.",
        ranked: false,
        tag: "mode6",
    },
    Mode {
        id: proto::MODE_TEAM_SLAYER,
        name: "TEAM SLAYER",
        short: "4V4 · ARENAS",
        about: "Four a side on the arenas, battle rifles. First side to 50 kills. Bots fill the empty seats.",
        ranked: false,
        tag: "mode11",
    },
    Mode {
        id: proto::MODE_CTF,
        name: "CAPTURE THE FLAG",
        short: "4V4 · FLAGS",
        about:
            "Take their flag and bring it to yours while yours is home. First to 3 captures. Bots fill the empty seats.",
        ranked: false,
        tag: "mode8",
    },
    Mode {
        id: proto::MODE_SIEGE,
        name: "SIEGE",
        short: "8V8 · GENERATORS",
        about: "Stand in their three generators' rings to break them, then in their core's to win. They shoot back: go in behind your minions, and play the cards you earn. Bots fill the empty seats.",
        ranked: false,
        tag: "mode10",
    },
    Mode {
        id: proto::MODE_WATCH,
        name: "WATCH",
        short: "A LIVE MATCH",
        about: "Watch a live match through one of its players' eyes, a little behind. Click for the next player.",
        ranked: false,
        tag: "mode9",
    },
    Mode {
        id: proto::MODE_DUEL,
        name: "DUEL",
        short: "1V1 · RATED",
        about: "1v1 Slayer: first to 15 kills or 10 minutes. Rated.",
        ranked: true,
        tag: "mode1",
    },
    Mode {
        id: proto::MODE_DOUBLES,
        name: "DOUBLES",
        short: "2V2 · RATED",
        about: "2v2 Team Slayer: first to 30 or 12 minutes. Rated.",
        ranked: true,
        tag: "mode2",
    },
    Mode {
        id: proto::MODE_CUP,
        name: "CUP",
        short: "HEATS OF 8",
        about: "Free for all heats of eight, points for placing; the top seats play a final.",
        ranked: true,
        tag: "mode5",
    },
];

fn mode(id: u8) -> &'static Mode {
    MODES.iter().find(|m| m.id == id).unwrap_or(&MODES[0])
}

/// A mode's name as the play panel says it.
pub(crate) fn mode_name(id: u8) -> &'static str {
    mode(id).name
}

/// Whether a mode is rated, or one nobody told us of: the pad's help with
/// the aim (`sticks.rs`) and a newcomer's hints (`hints.rs`) stay out of it.
pub(crate) fn rated(id: u8) -> bool {
    MODES.iter().find(|m| m.id == id).is_none_or(|m| m.ranked)
}

/// What the panel beside the nav shows: what to play, the party, friends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Tab {
    #[default]
    Play,
    /// What you wear: the skin, the gear, the emblem.
    Armory,
    Party,
    Friends,
    Challenges,
}

/// The title's own state.
#[derive(Resource)]
pub(crate) struct Front {
    /// The panel beside the nav.
    tab: Tab,
    /// The party's state as last drawn (`PartyView::gen`).
    drawn_party: u32,
    /// The challenges as last drawn (`Challenges::gen`).
    drawn_challenges: u32,
    /// The mode PLAY asks for.
    pub(crate) mode: u8,
    /// When the player last picked one themselves (unix s; 0: they haven't):
    /// a match night picks its own for those who haven't since its doors
    /// opened (`night.rs`).
    picked: u64,
    /// The line over PLAY: what the stream said, or why we're back.
    status: String,
    bad: bool,
    /// The name field has the keys.
    editing: bool,
    dirty: bool,
    /// The sign-in as last drawn: drawn again when it moves.
    drawn: Option<SignIn>,
    /// When the match ended (s): the title a moment later.
    ended_at: Option<f32>,
    /// The screen a match opens on (`Opts::open`).
    open: Screen,
    /// Joining at once (`Start::Join`), not yet asked.
    join: Option<u8>,
    /// When PLAY last knocked (s).
    knocked_at: f32,
    /// PLAY pressed while what any match draws is still coming, with others
    /// online: it goes once that is in ([`held`]), so nobody stands behind a
    /// loading screen in a match being played.
    held: bool,
    /// While something waits on the title for them: how much of what any
    /// match draws was here at most, and since when no more has come
    /// ([`stuck`]).
    kit: (f32, f32),
    /// When a leader's PLAY last asked the party to start (s), till the
    /// server's Go comes.
    started_at: Option<f32>,
    /// How far the PLAY panel's rows are scrolled (px), kept over rebuilds.
    scroll: f32,
    /// The armory's page (`ARMORY_TABS`).
    armory: usize,
    /// Streamer mode's SHOW: the party code drawn plainly till the tab
    /// changes.
    peek_code: bool,
}

/// The title opens on a panel other than PLAY (`--tab`, for a picture of
/// it): armory (`armory:head`, `armory:emblem`: its page), party, friends
/// or challenges. False for another word.
pub fn open_tab(world: &mut World, name: &str) -> bool {
    // The armory's page too: `armory:emblem`.
    let (name, page) = name.split_once(':').unwrap_or((name, ""));
    let tab = match name {
        "armory" => {
            if !page.is_empty() {
                let Some(k) = ARMORY_TABS.iter().position(|t| t.eq_ignore_ascii_case(page)) else {
                    return false;
                };
                world.resource_mut::<Front>().armory = k;
            }
            Tab::Armory
        }
        "party" => Tab::Party,
        "friends" => Tab::Friends,
        "challenges" => Tab::Challenges,
        "play" => Tab::Play,
        _ => return false,
    };
    world.resource_mut::<Front>().tab = tab;
    true
}

impl Front {
    /// The line over PLAY, whichever screen is up: what the page's player says
    /// while it waits (`expose`).
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn says(&self) -> &str {
        &self.status
    }

    /// The line a knock was turned away with, while it shows.
    pub(crate) fn refused(&self) -> Option<&str> {
        self.bad.then_some(self.status.as_str())
    }
}

/// A connection on its way.
#[derive(Default)]
struct Knocking(Option<door::Knock>);

/// What the party asks of the door (`party.rs`): a match its leader
/// started, joined as one of it.
pub enum PageCmd {
    /// A match (name, pass or ticket, mode, skin, party).
    Knock(Ask),
}

thread_local! {
    /// The party's asks, taken each frame by `page_cmds`.
    pub static PAGE: std::cell::RefCell<Vec<PageCmd>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[derive(Component)]
struct TitleRoot;

/// The PLAY panel's rows, over PLAY: they scroll.
#[derive(Component)]
struct Rows;

/// Over the backdrop until its level is there (`loading::Settle`).
#[derive(Component)]
pub(crate) struct Curtain;

#[derive(Component)]
struct NameText;

/// What a click on the title hits.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
enum Hit {
    Options,
    Controls,
    Quit,
    Mode(u8),
    /// The game's Discord, and the match night into a calendar.
    Discord,
    Remind,
    /// A skin, by its id.
    Skin(u8),
    /// A gear slot (`GEAR_ROWS`) and what goes in it.
    Gear(usize, u8),
    /// The armory's page (`ARMORY_TABS`).
    Armory(usize),
    /// The emblem's glyph, and the shape behind it.
    Glyph(u8),
    Field(u8),
    /// The emblem's glyph's colour (0) or its shape's (1), from the palette.
    EmblemColour(usize, u8),
    Name,
    SignIn,
    Go,
    Tab(Tab),
    /// The party: hand the lead to, remove, mute a member (by tag).
    Lead(u8),
    Kick(u8),
    Mute(u8),
    /// Who may join, a step either way.
    Privacy(i8),
    CopyLink,
    CopyWatch,
    PeekCode,
    Leave,
    Alone,
    /// The party's own room: map (0), score to win (1) or clock (2), a
    /// step either way.
    Custom(u8, i8),
    Mic,
    TalkMode,
    /// Friends: join their party (its code), watch their match (the same
    /// code), invite them (their row).
    Join(u32),
    Watch(u32),
    Invite(u8),
    Friends,
    /// The last match's kills (`moments.rs`).
    Kills,
    /// The invite on the title: join, or not now.
    InviteJoin,
    InviteDismiss,
}

/// The title on `app`, from `door`, starting as `start` says.
pub fn install(app: &mut App, door: Door, start: Start, open: Screen) {
    app.insert_non_send_resource(door)
        .insert_non_send_resource(Knocking::default())
        .insert_resource(Front {
            mode: match start {
                Start::Join(m) | Start::Pick(m) => m,
                _ => DEFAULT_MODE,
            },
            // A link's mode is what it was pasted with, not what the player
            // would rather: a match night has them in its own.
            picked: 0,
            status: String::new(),
            bad: false,
            editing: false,
            dirty: true,
            drawn: None,
            ended_at: None,
            open,
            join: match start {
                Start::Join(m) => Some(m),
                _ => None,
            },
            knocked_at: 0.0,
            held: false,
            kit: (0.0, 0.0),
            started_at: None,
            scroll: 0.0,
            armory: 0,
            peek_code: false,
            tab: Tab::Play,
            drawn_party: u32::MAX,
            drawn_challenges: u32::MAX,
        })
        .init_resource::<EmblemPics>()
        .init_resource::<InMatch>()
        .init_resource::<Leaving>()
        .init_resource::<Again>()
        .init_resource::<LinkGen>()
        .add_systems(OnEnter(Screen::Title), enter)
        .add_systems(OnExit(Screen::Title), exit)
        .add_systems(
            Update,
            // Under the loading overlay the title takes nothing.
            (
                (click, typing, scroll).run_if(crate::loading::uncovered),
                night_count,
                rebuild,
                (gear_pics, peek),
                curtain,
            )
                .chain()
                .run_if(in_state(Screen::Title)),
        )
        .add_systems(
            Update,
            // After what the match said this frame: a party's next start may
            // come with the last one's end.
            (page_cmds, join, asked_play, held, again, poll, ended, hud_shown)
                .chain()
                .after(crate::pump)
                .after(crate::moments::keys),
        )
        .add_systems(Update, (fly.after(crate::view), backdrop_focus));
}

fn enter(mut cursor: Query<&mut CursorOptions, With<PrimaryWindow>>, mut front: ResMut<Front>) {
    crate::pause::free(&mut cursor);
    front.dirty = true;
}

/// The wheel scrolls the PLAY panel's rows (as `options.rs`' pane); where
/// they are scrolled to (by the wheel, or the pad bringing its focus into
/// view: `pad.rs`) is kept for a rebuild.
fn scroll(
    mut wheel: MessageReader<bevy::input::mouse::MouseWheel>,
    mut rows: Query<&mut ScrollPosition, With<Rows>>,
    mut front: ResMut<Front>,
) {
    use bevy::input::mouse::MouseScrollUnit;
    let dy: f32 = wheel
        .read()
        .map(|w| match w.unit {
            MouseScrollUnit::Line => w.y * 32.0,
            MouseScrollUnit::Pixel => w.y,
        })
        .sum();
    // Rows about to be built again (another tab) start from the scroll
    // that click set, not the old rows'.
    if front.dirty {
        return;
    }
    for mut r in &mut rows {
        if dy != 0.0 {
            r.y = (r.y - dy).max(0.0);
        }
        if r.y != front.scroll {
            front.scroll = r.y;
        }
    }
}

fn exit(mut commands: Commands, roots: Query<Entity, With<TitleRoot>>, mut front: ResMut<Front>) {
    for e in &roots {
        commands.entity(e).despawn();
    }
    front.editing = false;
}

/// The gutter either side of the shell.
const GUT: f32 = 40.0;
/// Where the top right corner starts, level with the panel's top.
const CORNER_TOP: f32 = 116.0;

#[allow(clippy::too_many_arguments)]
fn build(
    commands: &mut Commands,
    front: &Front,
    player: &Player,
    door: &Door,
    knocking: bool,
    portrait: Option<&crate::look::portrait::Portrait>,
    party: &PartyView,
    challenges: &crate::challenges::Challenges,
    pics: (&mut EmblemPics, &mut Assets<Image>),
    streamer: bool,
    kills: Option<(&'static str, String)>,
) {
    let signin = door.signin();
    commands
        .spawn((TitleRoot, ui::shell(), GlobalZIndex(5)))
        .with_children(|root| {
            root.spawn((
                Curtain,
                Node {
                    position_type: PositionType::Absolute,
                    width: Val::Percent(100.0),
                    height: Val::Percent(100.0),
                    ..default()
                },
                BackgroundColor(ui::BG),
                ZIndex(-2),
            ));
            root.spawn(ui::scrim());
            // The top: the wordmark, the account.
            root.spawn(Node {
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::SpaceBetween,
                padding: UiRect::new(Val::Px(GUT), Val::Px(GUT), Val::Px(24.0), Val::Px(14.0)),
                ..default()
            })
            .with_children(|top| {
                top.spawn(ui::wordmark("ARENA SLAYER"));
                account(top, &signin, streamer);
            });
            // The body: the nav, the panel, the stage.
            root.spawn(Node {
                flex_direction: FlexDirection::Row,
                flex_grow: 1.0,
                min_height: Val::Px(0.0),
                padding: UiRect::horizontal(Val::Px(GUT)),
                ..default()
            })
            .with_children(|body| {
                nav(body, door.quits(), front.tab, party);
                match front.tab {
                    Tab::Play => panel(body, front, player, &signin, knocking, party, kills),
                    Tab::Armory => armory_panel(body, front, player, knocking, party, pics),
                    Tab::Party => with_play(body, front, party, knocking, |p| {
                        party_panel(p, party, front.mode, streamer, front.peek_code)
                    }),
                    Tab::Friends => with_play(body, front, party, knocking, |p| friends_panel(p, party, &signin)),
                    Tab::Challenges => with_play(body, front, party, knocking, |p| {
                        challenges_panel(p, challenges, &signin)
                    }),
                }
                let words = match front.tab {
                    Tab::Armory => armory_words(player, front.armory),
                    _ => {
                        let m = mode(front.mode);
                        (m.short.to_string(), m.name.to_string(), m.about.to_string())
                    }
                };
                stage(body, words, portrait);
            });
            if let Some((from, _)) = &party.invite {
                invite_card(root, from);
            } else {
                // In the same corner.
                let online = party.modes.map_or(0, |(_, n)| n);
                let (discord, remind) = ((Hit::Discord, Tag("discord")), (Hit::Remind, Tag("remind")));
                root.spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        right: Val::Px(GUT),
                        top: Val::Px(CORNER_TOP),
                        ..default()
                    },
                    GlobalZIndex(6),
                ))
                .with_children(|p| crate::night::corner(p, party.night, online, discord, remind));
            }
            // The foot.
            root.spawn(Node {
                flex_direction: FlexDirection::Row,
                column_gap: Val::Px(18.0),
                padding: UiRect::new(Val::Px(GUT), Val::Px(GUT), Val::Px(12.0), Val::Px(16.0)),
                ..default()
            })
            .with_children(|foot| {
                foot.spawn(ui::label(door.place(), 12.0, ui::FAINT));
                foot.spawn(Node {
                    flex_grow: 1.0,
                    ..default()
                });
                let map = sim::maps::ALL.iter().find(|d| d.id == BACKDROP).map_or("", |d| d.name);
                foot.spawn(ui::label(
                    format!("Enter plays · {}", map.to_uppercase()),
                    12.0,
                    ui::FAINT,
                ));
            });
        });
}

/// The account corner: sign in, or who is signed in.
fn account(top: &mut ChildSpawnerCommands, signin: &SignIn, streamer: bool) {
    top.spawn(Node {
        flex_direction: FlexDirection::Column,
        align_items: AlignItems::FlexEnd,
        row_gap: Val::Px(4.0),
        max_width: Val::Px(360.0),
        ..default()
    })
    .with_children(|a| match signin {
        SignIn::Off(why) => {
            a.spawn((ui::label(why.clone(), 12.5, ui::FAINT), ui::TEXT_SHADOW));
        }
        SignIn::Ready => {
            a.spawn((ui::button(220.0, false), Hit::SignIn, Tag("signin")))
                .with_child(ui::button_label("SIGN IN WITH ELO PROS"));
        }
        SignIn::Asking => {
            a.spawn(ui::label("Signing in...", 13.0, ui::DIM));
        }
        SignIn::In(p) => {
            a.spawn(ui::strong("SIGNED IN", 15.0, ui::TITLE));
            match &p.wallet {
                // Streamer mode: linked, and no more said.
                Some(_) if streamer => a.spawn(ui::label("Wallet linked", 12.5, ui::DIM)),
                Some(w) => a.spawn(ui::strong(door::short_wallet(w), 12.5, ui::ELO)),
                None => a.spawn(ui::label("Ready for ranked", 12.5, ui::DIM)),
            };
        }
        SignIn::Failed(e) => {
            a.spawn((ui::button(220.0, false), Hit::SignIn, Tag("signin")))
                .with_child(ui::button_label("SIGN IN WITH ELO PROS"));
            a.spawn(ui::label(e.clone(), 12.5, ui::BAD));
        }
    });
}

fn nav(body: &mut ChildSpawnerCommands, quits: bool, tab: Tab, party: &PartyView) {
    body.spawn(Node {
        width: Val::Px(230.0),
        flex_shrink: 0.0,
        flex_direction: FlexDirection::Column,
        padding: UiRect::new(Val::Px(15.0), Val::Px(0.0), Val::Px(4.0), Val::Px(0.0)),
        ..default()
    })
    .with_children(|n| {
        n.spawn((
            ui::nav_item("PLAY", tab == Tab::Play, 26.0),
            Hit::Tab(Tab::Play),
            Tag("nav-play"),
        ));
        n.spawn((
            ui::nav_item("ARMORY", tab == Tab::Armory, 26.0),
            Hit::Tab(Tab::Armory),
            Tag("nav-armory"),
        ));
        let size = party.size();
        let party_word = if size > 1 {
            format!("PARTY {size}")
        } else {
            "PARTY".into()
        };
        n.spawn((
            ui::nav_item(&party_word, tab == Tab::Party, 26.0),
            Hit::Tab(Tab::Party),
            Tag("nav-party"),
        ));
        n.spawn((
            ui::nav_item("FRIENDS", tab == Tab::Friends, 26.0),
            Hit::Tab(Tab::Friends),
            Tag("nav-friends"),
        ));
        n.spawn((
            ui::nav_item("CHALLENGES", tab == Tab::Challenges, 26.0),
            Hit::Tab(Tab::Challenges),
            Tag("nav-challenges"),
        ));
        n.spawn(Node {
            height: Val::Px(12.0),
            ..default()
        });
        n.spawn((ui::nav_item("OPTIONS", false, 26.0), Hit::Options, Tag("nav-options")));
        n.spawn((
            ui::nav_item("CONTROLS", false, 26.0),
            Hit::Controls,
            Tag("nav-controls"),
        ));
        if quits {
            n.spawn(Node {
                height: Val::Px(18.0),
                ..default()
            });
            n.spawn((ui::nav_item("QUIT", false, 17.0), Hit::Quit, Tag("nav-quit")));
        }
    });
}

fn panel(
    body: &mut ChildSpawnerCommands,
    front: &Front,
    player: &Player,
    signin: &SignIn,
    knocking: bool,
    party: &PartyView,
    kills: Option<(&'static str, String)>,
) {
    body.spawn(ui::panel(380.0)).with_children(|panel| {
        // The rows scroll under the wheel when the panel can't hold them;
        // PLAY stays at its foot.
        panel.spawn(rows(front.scroll)).with_children(|p| {
            p.spawn(ui::group("WHO"));
            // The name: a field that takes the keys when clicked.
            let edge = if front.editing { ui::ACCENT_HOVER } else { ui::RULE_HI };
            p.spawn((
                Button,
                Hit::Name,
                Tag("name"),
                Node {
                    height: Val::Px(32.0),
                    padding: UiRect::horizontal(Val::Px(10.0)),
                    align_items: AlignItems::Center,
                    border: UiRect::all(Val::Px(1.0)),
                    flex_shrink: 0.0,
                    border_radius: BorderRadius::all(Val::Px(2.0)),
                    ..default()
                },
                BackgroundColor(ui::WELL),
                BorderColor::all(edge),
            ))
            .with_child((
                NameText,
                ui::strong(
                    name_shown(player, front.editing, true),
                    15.0,
                    name_color(player, front.editing),
                ),
            ));
            // What you wear, at a glance: a click opens the armory.
            look_row(p, player, party.wardrobe.as_ref());
            if let Some(n) = kills {
                kills_row(p, n);
            }

            // A match night's own mode, while it is on, whether it is listed
            // or not.
            let night = party.night_mode(0);
            let extra = night.filter(|m| !LISTED.contains(m));
            // A private match may be for the flag too: some maps are made for it.
            let flag = (party.alone && extra != Some(proto::MODE_CTF)).then_some(proto::MODE_CTF);
            let listed = || extra.iter().chain(&LISTED).chain(&flag).map(|&id| mode(id));
            // The two groups are named only while there are two.
            let ranked = listed().any(|m| m.ranked);
            p.spawn(ui::group(if ranked { "CASUAL" } else { "PLAY" }));
            // With few online, the server keeps players in fewer modes.
            let shut = listed().any(|m| !m.ranked && !party.mode_open(m.id));
            if let (true, Some((_, online))) = (shut, party.modes) {
                let line = format!("{online} online: more modes open as players come.");
                p.spawn(ui::label(line, 12.0, ui::FAINT));
            }
            for m in listed().filter(|m| !m.ranked) {
                let open = party.mode_open(m.id);
                mode_row(
                    p,
                    m,
                    front.mode == m.id,
                    open,
                    match open {
                        true if night == Some(m.id) => "MATCH NIGHT",
                        true => m.short,
                        false => "MORE PLAYERS",
                    },
                );
            }
            if ranked {
                p.spawn(ui::group("RANKED"));
                let open = signin.ranked();
                if !open {
                    let why = match signin {
                        SignIn::Off(why) => why.clone(),
                        _ => "Sign in to play ranked.".into(),
                    };
                    p.spawn(ui::label(why, 12.0, ui::FAINT));
                }
                for m in listed().filter(|m| m.ranked) {
                    mode_row(p, m, front.mode == m.id, open, m.short);
                }
            }
        });
        play_foot(panel, front, party, knocking);
    });
}

/// A panel whose rows (`fill`) scroll over the status line and PLAY: so
/// PLAY is a click away whatever the panel shows.
fn with_play(
    body: &mut ChildSpawnerCommands,
    front: &Front,
    party: &PartyView,
    knocking: bool,
    fill: impl FnOnce(&mut ChildSpawnerCommands),
) {
    body.spawn(ui::panel(380.0)).with_children(|panel| {
        panel.spawn(rows(front.scroll)).with_children(|p| fill(p));
        play_foot(panel, front, party, knocking);
    });
}

/// A panel's rows, over its foot: they scroll under the wheel when the
/// panel can't hold them.
fn rows(scroll: f32) -> impl Bundle {
    (
        Rows,
        Node {
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(7.0),
            flex_grow: 1.0,
            min_height: Val::Px(0.0),
            overflow: Overflow::scroll_y(),
            ..default()
        },
        ScrollPosition(Vec2::new(0.0, scroll)),
    )
}

/// A tab's own rows inside [`rows`], which scrolls them: a list that
/// scrolled by itself in there went back to its top with every press.
fn column() -> Node {
    Node {
        flex_direction: FlexDirection::Column,
        row_gap: Val::Px(7.0),
        flex_shrink: 0.0,
        ..default()
    }
}

/// The foot of a panel: the status line and PLAY.
fn play_foot(p: &mut ChildSpawnerCommands, front: &Front, party: &PartyView, knocking: bool) {
    p.spawn((
        ui::label(front.status.clone(), 13.5, if front.bad { ui::BAD } else { ui::DIM }),
        Node {
            min_height: Val::Px(18.0),
            flex_shrink: 0.0,
            ..default()
        },
    ));
    let m = mode(front.mode);
    // In a party the leader's PLAY is everyone's; one who isn't in the
    // match the party is in walks into it.
    let size = party.size();
    let waiting = size > 1 && !party.leads();
    let going = party.going_on().filter(|_| waiting);
    let ready = !knocking && (!waiting || going.is_some());
    let ink = ui::go_ink(ready);
    let (word, sub) = if knocking {
        ("CANCEL".to_string(), "STOP LOOKING FOR A MATCH".to_string())
    } else if let Some(m) = going {
        let who = m.name.as_str().to_uppercase();
        ("JOIN".to_string(), format!("{who} IS {}", playing_words(m.playing)))
    } else if waiting {
        let who = party
            .leader()
            .map_or("THE LEADER".into(), |l| l.name.as_str().to_uppercase());
        ("WAITING".to_string(), format!("{who} PICKS THE GAME"))
    } else if size > 1 || party.alone {
        // While a friend is in a match of it still, PLAY is back into theirs.
        let back = party.others().any(|o| o.playing == m.id);
        let on = private_map(party, m.id).filter(|_| !back);
        let on = on.map_or(String::new(), |d| format!(" · {}", d.name.to_uppercase()));
        ("PLAY".to_string(), format!("PARTY OF {size} · {}{on}", m.name))
    } else {
        ("PLAY".to_string(), format!("{} · {}", m.name, m.short))
    };
    p.spawn((ui::go(ready), Hit::Go, Tag("go"))).with_children(|g| {
        g.spawn(ui::strong(word, 28.0, ink));
        g.spawn(ui::strong(sub, 11.0, ink.with_alpha(0.72)));
    });
}

/// The PLAY panel's line for what you wear: the skin's colour, what is worn,
/// and the way into the armory. What is worn is what the server will let
/// this wallet wear of the pick (`Player::worn`), as everyone in the match
/// sees it; a pick it won't is named as locked.
fn look_row(p: &mut ChildSpawnerCommands, player: &Player, wardrobe: Option<&proto::Wardrobe>) {
    let worn = player.worn(wardrobe);
    let locked = locked_words(&player.look(), &worn);
    let idle = ui::ROW_IDLE;
    p.spawn((
        Button,
        Hit::Tab(Tab::Armory),
        Tag("look"),
        Node {
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::Center,
            column_gap: Val::Px(10.0),
            min_height: Val::Px(34.0),
            flex_shrink: 0.0,
            padding: UiRect::axes(Val::Px(10.0), Val::Px(5.0)),
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::all(Val::Px(2.0)),
            ..default()
        },
        BackgroundColor(idle),
        BorderColor::all(ui::RULE),
        ui::Hover::new(idle, ui::ROW_HOVER),
    ))
    .with_children(|r| {
        r.spawn(swatch_bar(skin_colour(worn.skin), 4.0, 18.0));
        // What is worn; under it, on a line of its own, what was picked but
        // is locked.
        r.spawn(Node {
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(1.0),
            ..grow()
        })
        .with_children(|c| {
            c.spawn(ui::strong(look_words(&worn), 12.5, ui::TEXT_COLOR));
            if !locked.is_empty() {
                c.spawn(ui::strong(locked, 10.0, ui::MARK));
            }
        });
        r.spawn(Node {
            flex_shrink: 0.0,
            ..default()
        })
        .with_child(ui::strong("ARMORY  >", 11.0, ui::ACCENT_HOVER));
    });
}

/// The last match's kills, a click from their links (`moments.rs`).
fn kills_row(p: &mut ChildSpawnerCommands, (head, n): (&str, String)) {
    p.spawn((
        Button,
        Hit::Kills,
        Tag("kills"),
        Node {
            align_items: AlignItems::Center,
            column_gap: Val::Px(8.0),
            min_height: Val::Px(34.0),
            flex_shrink: 0.0,
            padding: UiRect::axes(Val::Px(10.0), Val::Px(5.0)),
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::all(Val::Px(2.0)),
            ..default()
        },
        BackgroundColor(ui::ROW_IDLE),
        BorderColor::all(ui::RULE),
        ui::Hover::default(),
    ))
    .with_children(|r| {
        r.spawn(ui::strong(format!("{head}:"), 12.5, ui::DIM));
        r.spawn((ui::strong(n, 12.5, ui::TEXT_COLOR), grow()));
        r.spawn(ui::strong("LINKS  >", 11.0, ui::ACCENT_HOVER));
    });
}

/// What is worn, in a few words: the skin, the gear, the emblem's glyph.
fn look_words(look: &proto::Look) -> String {
    let mut w = vec![skin_word(look.skin)];
    for (k, (_, slot)) in GEAR_ROWS.iter().enumerate() {
        let g = proto::gear_valid(slot, [look.headwear, look.footwear][k]);
        if g != proto::GEAR_NONE {
            w.push(slot[g as usize].to_uppercase());
        }
    }
    let (g, ..) = proto::emblem_parts(proto::emblem_valid(look.emblem));
    if g != 0 {
        w.push(proto::EMBLEM_GLYPHS[g as usize].to_uppercase());
    }
    w.join(" · ")
}

/// What was picked but won't be worn (`asked` against `worn`), named as
/// locked; nothing when it all will be.
fn locked_words(asked: &proto::Look, worn: &proto::Look) -> String {
    let mut w = Vec::new();
    if asked.skin != worn.skin {
        w.push(skin_word(asked.skin));
    }
    for (k, (_, slot)) in GEAR_ROWS.iter().enumerate() {
        let a = proto::gear_valid(slot, [asked.headwear, asked.footwear][k]);
        if a != proto::GEAR_NONE && a != [worn.headwear, worn.footwear][k] {
            w.push(slot[a as usize].to_uppercase());
        }
    }
    let (a, ..) = proto::emblem_parts(proto::emblem_valid(asked.emblem));
    let (b, ..) = proto::emblem_parts(worn.emblem);
    if a != 0 && a != b {
        w.push(proto::EMBLEM_GLYPHS[a as usize].to_uppercase());
    }
    if w.is_empty() {
        String::new()
    } else {
        format!("{} LOCKED", w.join(" · "))
    }
}

/// A skin's colour as the armory shows it: its trim, or the side's blue for
/// the standard look.
fn skin_colour(skin: u8) -> Color {
    crate::look::bodies::trim(skin).unwrap_or(ui::ACCENT)
}

/// A bar of solid colour, `w` by `h` px.
fn swatch_bar(c: Color, w: f32, h: f32) -> impl Bundle {
    (
        Node {
            width: Val::Px(w),
            height: Val::Px(h),
            flex_shrink: 0.0,
            border_radius: BorderRadius::all(Val::Px(1.0)),
            ..default()
        },
        BackgroundColor(c),
    )
}

/// The armory's inner width: the panel's, less its padding.
const ARMORY_W: f32 = 380.0 - 36.0;
const TILE_GAP: f32 = 6.0;
/// A card's width, three a row, the skin cards' colour block and the gear
/// cards' picture (`look/thumbs.rs`' at half its pixels).
const CARD_W: f32 = 110.0;
const CARD_BLOCK_H: f32 = 40.0;
const CARD_PIC_H: f32 = 56.0;
/// The emblem's own picture, px; a glyph's tile and its picture; a shape's.
const EMBLEM_BOX: f32 = 96.0;
const GLYPH_TILE: f32 = 45.0;
const GLYPH_PX: f32 = 32.0;
const FIELD_TILE: f32 = 44.0;
/// The palette's swatches.
const SWATCH: f32 = 16.0;
const SWATCH_GAP: f32 = 2.0;
/// The emblem pictures' pixels a side: the preview's and a tile's.
const EMBLEM_PX: u32 = 96;
const TILE_PX: u32 = 40;

/// The armory's pages: the skins, a page a gear slot (`GEAR_ROWS`), the
/// emblem.
const ARMORY_TABS: [&str; 4] = ["ARMOUR", "HEAD", "FEET", "EMBLEM"];
const ARMORY_EMBLEM: usize = 3;

/// A choice in the armory, `w` by `h` px: lit under the pointer, blue when
/// it's what you wear.
fn tile(w: f32, h: f32, picked: bool) -> impl Bundle {
    let (idle, over) = if picked {
        (ui::PICKED, Color::srgba(0.290, 0.580, 0.800, 0.42))
    } else {
        (ui::ROW_IDLE, ui::ROW_HOVER)
    };
    (
        Button,
        Node {
            width: Val::Px(w),
            height: Val::Px(h),
            flex_direction: FlexDirection::Column,
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            row_gap: Val::Px(3.0),
            flex_shrink: 0.0,
            overflow: Overflow::clip(),
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::all(Val::Px(2.0)),
            ..default()
        },
        BackgroundColor(idle),
        BorderColor::all(if picked { ui::ACCENT_HOVER } else { ui::RULE }),
        ui::Hover::new(idle, over),
    )
}

/// A row of tiles, wrapping.
fn tiles() -> Node {
    Node {
        flex_direction: FlexDirection::Row,
        flex_wrap: FlexWrap::Wrap,
        column_gap: Val::Px(TILE_GAP),
        row_gap: Val::Px(TILE_GAP),
        flex_shrink: 0.0,
        ..default()
    }
}

/// What an item card shows over its name: a skin's colour, or a piece of
/// gear's picture (`look/thumbs.rs`; none for no gear).
enum Face {
    Colour(Color),
    Gear(usize, u8),
}

/// An item card: its face over its name, and under it where it stands for
/// this wallet (owned, locked, its rank line). One it can't wear is dimmed.
fn card(p: &mut ChildSpawnerCommands, item: Item, picked: bool, face: Face, wardrobe: Option<&proto::Wardrobe>) {
    let stand = item.stand(wardrobe);
    let (face_h, h) = match face {
        Face::Colour(_) => (CARD_BLOCK_H, CARD_BLOCK_H + 36.0),
        Face::Gear(..) => (CARD_PIC_H, CARD_PIC_H + 36.0),
    };
    let lit = if stand.dim { 0.4 } else { 1.0 };
    p.spawn((tile(CARD_W, h, picked), item.hit())).with_children(|c| {
        let at = Node {
            width: Val::Px(CARD_W - 2.0),
            height: Val::Px(face_h),
            position_type: PositionType::Absolute,
            top: Val::Px(0.0),
            left: Val::Px(0.0),
            ..default()
        };
        match face {
            Face::Colour(colour) => {
                c.spawn((at, BackgroundColor(colour.with_alpha(0.85 * lit))));
            }
            Face::Gear(_, proto::GEAR_NONE) => {
                c.spawn((at, BackgroundColor(ui::WELL)));
            }
            Face::Gear(slot, g) => {
                c.spawn((
                    at,
                    BackgroundColor(ui::WELL),
                    GearPic(slot, g, lit),
                    // Clear till its picture is put in (`gear_pics`).
                    ImageNode::default().with_color(Color::NONE),
                ));
            }
        }
        c.spawn(Node {
            height: Val::Px(face_h - 6.0),
            ..default()
        });
        let ink = if stand.dim { ui::DIM } else { ui::TITLE };
        c.spawn(ui::strong(item.name(), 13.0, ink));
        if !stand.word.is_empty() {
            c.spawn(ui::strong(stand.word, 9.5, stand.colour));
        }
    });
}

/// A gear card's picture, filled in from the studio's (`look/thumbs.rs`)
/// once the card is up.
#[derive(Component)]
struct GearPic(usize, u8, f32);

fn gear_pics(
    mut cards: Query<(&GearPic, &mut ImageNode), Added<GearPic>>,
    pics: Option<ResMut<crate::look::thumbs::GearPics>>,
) {
    let Some(mut pics) = pics else { return };
    for (&GearPic(slot, g, lit), mut node) in &mut cards {
        if let Some(h) = pics.ask(slot, g) {
            node.image = h;
            node.color = Color::WHITE.with_alpha(lit);
        }
    }
}

/// Something the armory sells or gives: a skin, or a piece of gear in a
/// slot (`GEAR_ROWS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Item {
    Skin(u8),
    Gear(usize, u8),
}

/// Where an item stands for this wallet: a word for its card, a line for
/// the box under the cards, their colour, and whether its card is dimmed.
struct Stand {
    word: String,
    line: String,
    colour: Color,
    dim: bool,
}

impl Item {
    /// The item a card is.
    fn of(hit: Hit) -> Option<Item> {
        match hit {
            Hit::Skin(i) => Some(Item::Skin(i)),
            Hit::Gear(k, g) => Some(Item::Gear(k, g)),
            _ => None,
        }
    }

    fn hit(self) -> Hit {
        match self {
            Item::Skin(i) => Hit::Skin(i),
            Item::Gear(k, g) => Hit::Gear(k, g),
        }
    }

    /// What is worn on armory page `page` (none on the emblem's).
    fn worn(player: &Player, page: usize) -> Option<Item> {
        match page {
            0 => Some(Item::Skin(player.skin)),
            k if k <= GEAR_ROWS.len() => Some(Item::Gear(
                k - 1,
                proto::gear_valid(GEAR_ROWS[k - 1].1, player.gear(k - 1)),
            )),
            _ => None,
        }
    }

    fn name(self) -> String {
        match self {
            Item::Skin(i) => skin_word(i),
            Item::Gear(k, g) => GEAR_ROWS[k].1.get(g as usize).copied().unwrap_or("none").to_uppercase(),
        }
    }

    fn blurb(self) -> &'static str {
        let (list, i): (&[&str], u8) = match self {
            Item::Skin(i) => (&SKIN_BLURBS, i),
            Item::Gear(0, g) => (&HEAD_BLURBS, g),
            Item::Gear(_, g) => (&FEET_BLURBS, g),
        };
        list.get(i as usize).copied().unwrap_or("")
    }

    /// Its rank lock (`proto::SKIN_FLOOR`); gear has none.
    fn line(self) -> u16 {
        match self {
            Item::Skin(i) => proto::SKIN_FLOOR.get(i as usize).copied().unwrap_or(0),
            Item::Gear(..) => 0,
        }
    }

    fn owned(self, w: &proto::Wardrobe) -> bool {
        match self {
            Item::Skin(i) => proto::Wardrobe::has(w.skins, i),
            Item::Gear(0, g) => proto::Wardrobe::has(w.headwear, g),
            Item::Gear(_, g) => proto::Wardrobe::has(w.footwear, g),
        }
    }

    /// Where it stands for `w`, the server's word on our wallet (none till
    /// it has said). The server checks again on every hello; this only
    /// says what it will find.
    fn stand(self, w: Option<&proto::Wardrobe>) -> Stand {
        let line = self.line();
        let at_line = |word: &str| match line {
            0 => word.to_string(),
            l if word.is_empty() => format!("{l}+"),
            l => format!("{word} · {l}+"),
        };
        let stand = |word: String, line: String, colour: Color, dim: bool| Stand {
            word,
            line,
            colour,
            dim,
        };
        let worn_from = match line {
            0 => "Worn if your wallet owns it.".to_string(),
            l => format!("Worn if your wallet owns it, from a {l} rating."),
        };
        if matches!(self, Item::Skin(0) | Item::Gear(_, 0)) {
            return stand(String::new(), "Everyone has it.".into(), ui::FAINT, false);
        }
        let Some(w) = w else {
            return stand(at_line(""), worn_from, ui::MARK, false);
        };
        if !w.wallet {
            return stand(
                at_line("WALLET"),
                format!("{worn_from} Sign in with one to wear it."),
                ui::FAINT,
                true,
            );
        }
        if !w.known {
            return stand(
                at_line(""),
                format!("{worn_from} Your wallet couldn't be read just now; it is when you play."),
                ui::MARK,
                false,
            );
        }
        match (self.owned(w), w.floor) {
            (false, _) => stand(
                at_line("LOCKED"),
                format!("{worn_from} Not in yours yet."),
                ui::FAINT,
                true,
            ),
            (true, _) if line == 0 => stand("OWNED".into(), "In your wallet: yours to wear.".into(), ui::GOOD, false),
            (true, Some(f)) if f >= line => stand(
                "OWNED".into(),
                format!("In your wallet, and your {f} rating is over its line."),
                ui::GOOD,
                false,
            ),
            (true, Some(f)) => stand(
                at_line("OWNED"),
                format!("In your wallet, worn from a {line} rating: yours is {f}. Till then, the standard look."),
                ui::MARK,
                true,
            ),
            (true, None) => stand(
                at_line("OWNED"),
                format!(
                    "In your wallet, worn from a {line} rating: you aren't rated yet. Till then, the standard look."
                ),
                ui::MARK,
                true,
            ),
        }
    }
}

/// What each item is, said on the box under the cards (`proto::SKINS`,
/// `proto::HEADWEAR`, `proto::FOOTWEAR` order).
const SKIN_BLURBS: [&str; 6] = [
    "The issue plate in your side's colour, nothing on it.",
    "A clean white stripe round the waist.",
    "Trim the orange of a fuse burning down.",
    "Ice-blue trim, for the ones who stay cold under fire.",
    "Green trim, grown on a long climb up the ladder.",
    "Gold trim. Only the top of the ladder wears it.",
];
const HEAD_BLURBS: [&str; proto::HEADWEAR.len()] = [
    "Nothing on your head.",
    "Dark lenses on the bridge of the nose. They dim nothing you see.",
    "Gold wire and mirrored glass. Whoever looks at you sees themselves first.",
    "Two small round lenses on a thin wire. Seen it all, said nothing.",
    "A bar of hard light across the eyes. It tells you nothing you didn't know.",
    "Brass and old leather, from when the flying was the dangerous part.",
    "Two filters and a valve. The air's fine; it's the company.",
    "Jade lacquer and gilded eyes, and your own grin somewhere behind them.",
    "A dark window in a burnt hood. It's all sparks out there anyway.",
    "An old ram's skull. The ram has no further use for it.",
    "Yellow, scuffed, rated for falling objects. Not rated for rockets.",
    "Night vision, folded up. It stays folded: it shows you nothing more.",
    "Holds no water. The brim is wide; your head is the size it always was.",
    "Thick wool on a sawn-off top. A stump feels the cold.",
];
const FEET_BLURBS: [&str; proto::FOOTWEAR.len()] = [
    "Triple T's own feet.",
    "Oiled leather and lugged soles. A log in logger's boots knows what it's doing.",
    "White leather, a teal heel and a cupsole. Your steps sound no quieter in them.",
    "Tooled leather and steel. They don't jingle: your steps sound no louder in them.",
    "Armour plate and a lit seam. The magnets hold you to nothing.",
    "Yellow rubber, mud to the ankle. Dry where it matters.",
    "Huge, goofy, and in the pill's colours. For PROS holders; they don't make you any bigger.",
];

/// A line of the box under the cards: the item under the pointer, else
/// the one worn.
#[derive(Component, Clone, Copy)]
enum Peek {
    Name,
    Word,
    Blurb,
    Line,
}

fn peek_box(p: &mut ChildSpawnerCommands) {
    p.spawn((
        Node {
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(5.0),
            padding: UiRect::all(Val::Px(10.0)),
            margin: UiRect::top(Val::Px(4.0)),
            min_height: Val::Px(96.0),
            flex_shrink: 0.0,
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::all(Val::Px(2.0)),
            ..default()
        },
        BackgroundColor(ui::WELL),
        BorderColor::all(ui::RULE),
    ))
    .with_children(|b| {
        b.spawn(Node {
            flex_direction: FlexDirection::Row,
            justify_content: JustifyContent::SpaceBetween,
            align_items: AlignItems::Baseline,
            ..default()
        })
        .with_children(|r| {
            r.spawn((ui::strong("", 16.0, ui::TITLE), Peek::Name));
            r.spawn((ui::strong("", 10.5, ui::FAINT), Peek::Word));
        });
        b.spawn((ui::label("", 12.0, ui::TEXT_COLOR), Peek::Blurb));
        b.spawn((ui::label("", 11.0, ui::FAINT), Peek::Line));
    });
}

/// The box under the cards says the item under the pointer, else the one
/// worn.
fn peek(
    cards: Query<(&Interaction, &Hit)>,
    front: Res<Front>,
    player: Res<Player>,
    party: Res<PartyView>,
    mut lines: Query<(&Peek, &mut Text, &mut TextColor)>,
) {
    if lines.is_empty() {
        return;
    }
    let over = cards
        .iter()
        .filter(|(i, _)| **i != Interaction::None)
        .find_map(|(_, h)| Item::of(*h));
    let Some(item) = over.or_else(|| Item::worn(&player, front.armory)) else {
        return;
    };
    let stand = item.stand(party.wardrobe.as_ref());
    for (part, mut t, mut c) in &mut lines {
        let (text, colour) = match part {
            Peek::Name => (item.name(), if stand.dim { ui::DIM } else { ui::TITLE }),
            Peek::Word => (stand.word.clone(), stand.colour),
            Peek::Blurb => (item.blurb().to_string(), ui::TEXT_COLOR),
            Peek::Line if stand.colour == ui::GOOD => (stand.line.clone(), ui::FAINT),
            Peek::Line => (stand.line.clone(), stand.colour),
        };
        if t.0 != text {
            t.0 = text;
        }
        c.set_if_neq(TextColor(colour));
    }
}

/// A page's heading: how many there are to wear, and of those how many
/// the wallet owns, once the server has said.
fn armory_count(label: &str, items: impl Iterator<Item = Item>, w: Option<&proto::Wardrobe>) -> String {
    let (mut n, mut owned) = (0, 0);
    for item in items.filter(|i| !matches!(i, Item::Skin(0) | Item::Gear(_, 0))) {
        n += 1;
        owned += usize::from(w.is_some_and(|w| item.owned(w)));
    }
    match w {
        Some(w) if w.wallet && w.known => format!("{label} · {owned} OF {n} OWNED"),
        _ => format!("{label} · {n}"),
    }
}

/// The armory's pages across its top: the picked one blocked out in the blue.
fn armory_tabs(p: &mut ChildSpawnerCommands, at: usize) {
    p.spawn(Node {
        flex_direction: FlexDirection::Row,
        column_gap: Val::Px(4.0),
        flex_shrink: 0.0,
        margin: UiRect::bottom(Val::Px(4.0)),
        ..default()
    })
    .with_children(|r| {
        let w = ((ARMORY_W - 3.0 * 4.0) / 4.0).floor();
        for (k, name) in ARMORY_TABS.iter().enumerate() {
            let picked = k == at;
            let (idle, over) = if picked {
                (ui::ACCENT, ui::ACCENT_HOVER)
            } else {
                (ui::ROW_IDLE, ui::ROW_HOVER)
            };
            r.spawn((
                Button,
                Hit::Armory(k),
                Node {
                    width: Val::Px(w),
                    height: Val::Px(28.0),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    border: UiRect::all(Val::Px(1.0)),
                    border_radius: BorderRadius::all(Val::Px(2.0)),
                    ..default()
                },
                BackgroundColor(idle),
                BorderColor::all(if picked { Color::NONE } else { ui::RULE }),
                ui::Hover::new(idle, over),
            ))
            .with_child(ui::strong(*name, 11.5, if picked { ui::TITLE } else { ui::DIM }));
        }
    });
}

/// ARMORY: what you wear, a page each (the skins, a gear slot, the emblem),
/// every choice a card you can see, with PLAY at the foot. Triple T beside
/// it wears what is picked, and turns round for the emblem
/// (`look/portrait.rs`).
fn armory_panel(
    body: &mut ChildSpawnerCommands,
    front: &Front,
    player: &Player,
    knocking: bool,
    party: &PartyView,
    (pics, images): (&mut EmblemPics, &mut Assets<Image>),
) {
    let wardrobe = party.wardrobe.as_ref();
    body.spawn(ui::panel(380.0)).with_children(|panel| {
        armory_tabs(panel, front.armory);
        panel.spawn(rows(front.scroll)).with_children(|p| match front.armory {
            0 => {
                let items = (0..proto::SKINS.len() as u8).map(Item::Skin);
                p.spawn(ui::group(&armory_count("ARMOUR", items.clone(), wardrobe)));
                p.spawn(tiles()).with_children(|t| {
                    for item in items {
                        let Item::Skin(i) = item else { continue };
                        card(t, item, player.skin == i, Face::Colour(skin_colour(i)), wardrobe);
                    }
                });
            }
            k if k <= GEAR_ROWS.len() => {
                let (label, slot) = GEAR_ROWS[k - 1];
                let on = proto::gear_valid(slot, player.gear(k - 1));
                let items = (0..slot.len() as u8).map(|g| Item::Gear(k - 1, g));
                p.spawn(ui::group(&armory_count(label, items.clone(), wardrobe)));
                p.spawn(tiles()).with_children(|t| {
                    for g in 0..slot.len() as u8 {
                        card(t, Item::Gear(k - 1, g), on == g, Face::Gear(k - 1, g), wardrobe);
                    }
                });
            }
            _ => emblem_page(p, player, pics, images),
        });
        // Under the rows, not in them: a long page's cards scroll, and what the
        // one under the pointer is stays in sight.
        if front.armory <= GEAR_ROWS.len() {
            peek_box(panel);
        }
        play_foot(panel, front, party, knocking);
    });
}

/// The emblem's page: its picture, the shapes beside it with the glyph on
/// each, every glyph, then the two colours.
fn emblem_page(p: &mut ChildSpawnerCommands, player: &Player, pics: &mut EmblemPics, images: &mut Assets<Image>) {
    let (g, f, gc, fc) = proto::emblem_parts(proto::emblem_valid(player.emblem));
    p.spawn(ui::group("EMBLEM · ON YOUR BACK"));
    p.spawn(Node {
        flex_direction: FlexDirection::Row,
        align_items: AlignItems::FlexStart,
        column_gap: Val::Px(10.0),
        flex_shrink: 0.0,
        ..default()
    })
    .with_children(|r| {
        // The picture.
        r.spawn((
            Node {
                width: Val::Px(EMBLEM_BOX),
                height: Val::Px(EMBLEM_BOX),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                flex_shrink: 0.0,
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(2.0)),
                ..default()
            },
            BackgroundColor(ui::WELL),
            BorderColor::all(ui::RULE),
        ))
        .with_children(|b| {
            if g == 0 {
                b.spawn(ui::strong("NONE", 12.0, ui::FAINT));
            } else {
                b.spawn((
                    ImageNode::new(pics.pic(images, player.emblem, EMBLEM_PX)),
                    Node {
                        width: Val::Px(EMBLEM_BOX - 16.0),
                        height: Val::Px(EMBLEM_BOX - 16.0),
                        ..default()
                    },
                ));
            }
        });
        // The shapes, the glyph (a star while there is none) on each.
        let shown = if g == 0 { 1 } else { g };
        r.spawn(Node {
            flex_direction: FlexDirection::Row,
            flex_wrap: FlexWrap::Wrap,
            column_gap: Val::Px(4.0),
            row_gap: Val::Px(4.0),
            width: Val::Px(4.0 * FIELD_TILE + 3.0 * 4.0),
            ..default()
        })
        .with_children(|t| {
            for i in 0..proto::EMBLEM_FIELDS.len() as u8 {
                t.spawn((tile(FIELD_TILE, FIELD_TILE, f == i), Hit::Field(i)))
                    .with_children(|c| {
                        if i == 0 {
                            c.spawn(ui::strong("NONE", 9.0, ui::FAINT));
                        } else {
                            c.spawn((
                                ImageNode::new(pics.pic(images, proto::emblem(shown, i, gc, fc), TILE_PX)),
                                Node {
                                    width: Val::Px(FIELD_TILE - 10.0),
                                    height: Val::Px(FIELD_TILE - 10.0),
                                    ..default()
                                },
                            ));
                        }
                    });
            }
        });
    });
    // Every glyph, white, as an icon; a rank lock under the ones that have one.
    p.spawn(Node {
        flex_direction: FlexDirection::Row,
        flex_wrap: FlexWrap::Wrap,
        column_gap: Val::Px(4.0),
        row_gap: Val::Px(4.0),
        flex_shrink: 0.0,
        ..default()
    })
    .with_children(|t| {
        for i in 0..proto::EMBLEM_GLYPHS.len() as u8 {
            t.spawn((tile(GLYPH_TILE, GLYPH_TILE, g == i), Hit::Glyph(i)))
                .with_children(|c| {
                    if i == 0 {
                        c.spawn(ui::strong("NONE", 9.0, ui::FAINT));
                        return;
                    }
                    let line = proto::GLYPH_FLOOR[i as usize];
                    let px = if line > 0 { GLYPH_PX - 8.0 } else { GLYPH_PX };
                    c.spawn((
                        ImageNode::new(pics.pic(images, proto::emblem(i, 0, 0, 0), TILE_PX)),
                        Node {
                            width: Val::Px(px),
                            height: Val::Px(px),
                            ..default()
                        },
                    ));
                    if line > 0 {
                        c.spawn(ui::strong(format!("{line}+"), 8.5, ui::MARK));
                    }
                });
        }
    });
    // The colours.
    if g != 0 {
        let colours = [("GLYPH", gc, true), ("SHAPE", fc, f != 0)];
        for (k, (label, at, shown)) in colours.into_iter().enumerate() {
            if !shown {
                continue;
            }
            p.spawn(Node {
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                column_gap: Val::Px(SWATCH_GAP),
                flex_shrink: 0.0,
                ..default()
            })
            .with_children(|r| {
                r.spawn(Node {
                    width: Val::Px(44.0 + TILE_GAP - SWATCH_GAP),
                    flex_shrink: 0.0,
                    ..default()
                })
                .with_child(ui::strong(label, 11.0, ui::FAINT));
                for (i, [cr, cg, cb]) in crate::look::emblem::PALETTE.iter().enumerate() {
                    let c = Color::srgb_u8(*cr, *cg, *cb);
                    let picked = at as usize == i;
                    r.spawn((
                        Button,
                        Hit::EmblemColour(k, i as u8),
                        Node {
                            width: Val::Px(SWATCH),
                            height: Val::Px(SWATCH),
                            flex_shrink: 0.0,
                            border: UiRect::all(Val::Px(2.0)),
                            border_radius: BorderRadius::all(Val::Px(2.0)),
                            ..default()
                        },
                        BackgroundColor(c),
                        BorderColor::all(if picked { ui::TITLE } else { ui::RULE }),
                        ui::Hover::new(c, c),
                    ));
                }
            });
        }
    }
}

/// The stage's words in the armory: the page's pick, and what you wear,
/// said as a person would.
fn armory_words(player: &Player, page: usize) -> (String, String, String) {
    let mut worn: Vec<String> = Vec::new();
    for (k, (_, slot)) in GEAR_ROWS.iter().enumerate() {
        let g = proto::gear_valid(slot, player.gear(k));
        if g != proto::GEAR_NONE {
            worn.push(slot[g as usize].to_string());
        }
    }
    let (g, f, gc, fc) = proto::emblem_parts(proto::emblem_valid(player.emblem));
    if g != 0 {
        let glyph = proto::EMBLEM_GLYPHS[g as usize];
        worn.push(if f == 0 {
            format!("a {} {glyph} on the back", colour_word(gc))
        } else {
            format!(
                "a {} {glyph} on a {} {} on the back",
                colour_word(gc),
                colour_word(fc),
                proto::EMBLEM_FIELDS[f as usize]
            )
        });
    }
    let mut about = match worn.len() {
        0 => "Nothing else on.".to_string(),
        _ => {
            let mut w = worn.join(", ");
            if let Some(c) = w.get(..1) {
                w = c.to_uppercase() + &w[1..];
            }
            w + "."
        }
    };
    about.push_str(" Drag him to turn him round.");
    let (g, ..) = proto::emblem_parts(proto::emblem_valid(player.emblem));
    let name = match page {
        0 => skin_word(player.skin),
        k if k <= GEAR_ROWS.len() => {
            let (label, slot) = GEAR_ROWS[k - 1];
            match proto::gear_valid(slot, player.gear(k - 1)) {
                proto::GEAR_NONE => format!("BARE {label}"),
                g => slot[g as usize].to_uppercase(),
            }
        }
        _ if g == 0 => "NO EMBLEM".into(),
        _ => proto::EMBLEM_GLYPHS[g as usize].to_uppercase(),
    };
    (
        format!("ARMORY · {}", ARMORY_TABS[page.min(ARMORY_EMBLEM)]),
        name,
        about,
    )
}

/// A palette colour's name (`look/emblem.rs`' order).
fn colour_word(i: u8) -> &'static str {
    const NAMES: [&str; 16] = [
        "white", "grey", "slate", "black", "red", "orange", "yellow", "lime", "green", "teal", "sky", "blue", "navy",
        "purple", "pink", "brown",
    ];
    NAMES[i as usize & 15]
}

/// The armory's emblem pictures, each an emblem drawn `size` px a side
/// (`look/emblem.rs`), kept while a build shows them.
#[derive(Resource, Default)]
struct EmblemPics {
    pics: std::collections::HashMap<(proto::Emblem, u32), Handle<Image>>,
    used: Vec<(proto::Emblem, u32)>,
}

impl EmblemPics {
    /// `code`'s picture, drawn if it isn't yet.
    fn pic(&mut self, images: &mut Assets<Image>, code: proto::Emblem, size: u32) -> Handle<Image> {
        use bevy::asset::RenderAssetUsages;
        use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
        let key = (proto::emblem_valid(code), size);
        self.used.push(key);
        self.pics
            .entry(key)
            .or_insert_with(|| {
                images.add(Image::new(
                    Extent3d {
                        width: size,
                        height: size,
                        depth_or_array_layers: 1,
                    },
                    TextureDimension::D2,
                    crate::look::emblem::rgba(key.0, size),
                    TextureFormat::Rgba8UnormSrgb,
                    RenderAssetUsages::RENDER_WORLD | RenderAssetUsages::MAIN_WORLD,
                ))
            })
            .clone()
    }

    /// A build starts: nothing used yet.
    fn begin(&mut self) {
        self.used.clear();
    }

    /// A build is done: the pictures it didn't show are dropped.
    fn end(&mut self, images: &mut Assets<Image>) {
        let used = std::mem::take(&mut self.used);
        self.pics.retain(|k, h| {
            if used.contains(k) {
                return true;
            }
            images.remove(h.id());
            false
        });
    }
}

/// A small button in a row: a member's LEAD or MUTE, a friend's JOIN.
fn chip(width: f32) -> impl Bundle {
    (
        Button,
        Node {
            width: Val::Px(width),
            height: Val::Px(22.0),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            flex_shrink: 0.0,
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::all(Val::Px(2.0)),
            ..default()
        },
        BackgroundColor(ui::ROW_IDLE),
        BorderColor::all(ui::RULE),
        ui::Hover::default(),
    )
}

fn chip_label(s: &str) -> impl Bundle {
    ui::strong(s.to_string(), 11.0, ui::TEXT_COLOR)
}

/// One line of a list: a light, a name, what they're doing, its buttons.
fn line_row() -> impl Bundle {
    (
        Node {
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::Center,
            column_gap: Val::Px(8.0),
            height: Val::Px(32.0),
            flex_shrink: 0.0,
            padding: UiRect::horizontal(Val::Px(10.0)),
            border: UiRect::all(Val::Px(1.0)),
            ..default()
        },
        BackgroundColor(ui::ROW_IDLE),
        BorderColor::all(ui::RULE),
    )
}

fn grow() -> Node {
    Node {
        flex_grow: 1.0,
        min_width: Val::Px(0.0),
        overflow: Overflow::clip(),
        ..default()
    }
}

fn playing_words(p: u8) -> String {
    if p == pp::PLAYING_NONE {
        "IN THE MENU".into()
    } else {
        format!("PLAYING {}", proto::mode_name(p).to_uppercase())
    }
}

/// Whether map `d` is made for `mode`.
fn made_for(d: &sim::map::Def, mode: u8) -> bool {
    !d.practice && d.suits(proto::rotation(mode))
}

/// The maps a private match of `mode` can be on, in MAP's order: those made
/// for it first, ours before the community's. One without the flags or the
/// generators the mode needs isn't there: the server would pick another.
fn private_maps(mode: u8) -> Vec<&'static sim::map::Def> {
    let can = |d: &&'static sim::map::Def| match mode {
        proto::MODE_CTF => d.flags.len() == 2,
        proto::MODE_SIEGE => d.siege.len() == sim::consts::SIEGE_NODES,
        _ => true,
    };
    let mut maps: Vec<_> = sim::maps::ALL.into_iter().filter(can).collect();
    maps.sort_by_key(|d| (!made_for(d, mode), d.community));
    maps
}

/// The map our private match of `mode` will be on; None: the server's pick,
/// or no private match (a rated mode, watching, the party's line down).
fn private_map(party: &PartyView, mode: u8) -> Option<&'static sim::map::Def> {
    let room = party.alone && party.connected && (pp::shared(mode) || mode == proto::MODE_CASUAL);
    let id = party.custom.map.filter(|_| room)?;
    private_maps(mode).into_iter().find(|d| d.id == id)
}

/// Whose map `d` is, and which of a private match's modes it is made for.
fn map_words(d: &sim::map::Def) -> String {
    if d.practice {
        return "every gun on a pad, to try them".into();
    }
    let suits = LISTED.into_iter().chain([proto::MODE_CTF]).filter(|&m| made_for(d, m));
    let modes = suits.map(proto::mode_name).collect::<Vec<_>>().join(", ");
    let by = (!d.by.is_empty()).then(|| format!("by {}", d.by));
    let made = (!modes.is_empty()).then(|| format!("made for {modes}"));
    by.into_iter().chain(made).collect::<Vec<_>>().join(" · ")
}

/// PARTY: who is in it, who leads, who may join, the link, and voice.
/// `mode` is the one picked. `streamer`: streamer mode, which keeps the code
/// off the screen (dots) until SHOW (`peek`); the links still copy.
fn party_panel(body: &mut ChildSpawnerCommands, party: &PartyView, mode: u8, streamer: bool, peek: bool) {
    body.spawn(column()).with_children(|p| {
        let Some(info) = party.party.as_ref() else {
            p.spawn(ui::group("PARTY"));
            p.spawn(ui::label("Getting your party ready...", 13.0, ui::DIM));
            return;
        };
        let hidden = streamer && !peek;
        let code = if hidden {
            "••••••".to_string()
        } else {
            pp::code_text(info.code)
        };
        if streamer {
            p.spawn(Node {
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                column_gap: Val::Px(10.0),
                flex_shrink: 0.0,
                ..default()
            })
            .with_children(|r| {
                r.spawn(ui::group(&format!("PARTY · {code}")));
                r.spawn((chip(52.0), Hit::PeekCode, Tag("party-peek")))
                    .with_child(chip_label(if hidden { "SHOW" } else { "HIDE" }));
            });
        } else {
            p.spawn(ui::group(&format!("PARTY · {code}")));
        }
        let lead = party.leads();
        for m in info.members() {
            let mine = m.tag == info.me;
            p.spawn(line_row()).with_children(|r| {
                r.spawn((
                    TalkLight(m.tag),
                    Node {
                        width: Val::Px(8.0),
                        height: Val::Px(8.0),
                        border_radius: BorderRadius::all(Val::Px(4.0)),
                        flex_shrink: 0.0,
                        ..default()
                    },
                    BackgroundColor(ui::RULE),
                ));
                let name = if mine {
                    format!("{} (YOU)", m.name.as_str())
                } else {
                    m.name.as_str().to_string()
                };
                r.spawn(grow())
                    .with_child(ui::strong(name, 14.0, if m.away { ui::FAINT } else { ui::TITLE }));
                if m.tag == info.leader {
                    r.spawn(ui::strong("LEADS", 10.5, ui::MARK));
                }
                r.spawn(ui::label(
                    if m.away {
                        "ON THE WAY".into()
                    } else {
                        playing_words(m.playing)
                    },
                    10.5,
                    ui::FAINT,
                ));
                if !mine && party.mic != Mic::None {
                    let muted = party::muted(&party::voice_key(party.party.as_ref().map_or(0, |p| p.code), m));
                    r.spawn((chip(52.0), Hit::Mute(m.tag))).with_child(chip_label(if muted {
                        "UNMUTE"
                    } else {
                        "MUTE"
                    }));
                }
                if lead && !mine {
                    r.spawn((chip(44.0), Hit::Lead(m.tag))).with_child(chip_label("LEAD"));
                    r.spawn((chip(24.0), Hit::Kick(m.tag))).with_child(chip_label("X"));
                }
            });
        }
        if info.members().len() < pp::MAX_PARTY {
            p.spawn(ui::label(
                "Send your link to bring people in. Whoever leads picks the game.",
                12.0,
                ui::FAINT,
            ));
        }

        p.spawn(ui::group("WHO CAN JOIN"));
        p.spawn(Node {
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::Center,
            column_gap: Val::Px(8.0),
            flex_shrink: 0.0,
            ..default()
        })
        .with_children(|r| {
            let word = match info.privacy {
                pp::PRIVACY_OPEN => "ANYONE WITH THE LINK",
                pp::PRIVACY_FRIENDS => "YOUR FRIENDS",
                _ => "ONLY WHO YOU INVITE",
            };
            if lead {
                r.spawn((ui::stepper(), Hit::Privacy(-1)))
                    .with_child(ui::strong("<", 14.0, ui::TEXT_COLOR));
            }
            r.spawn(Node {
                flex_grow: 1.0,
                justify_content: JustifyContent::Center,
                ..default()
            })
            .with_child(ui::strong(word, 13.0, ui::TEXT_COLOR));
            if lead {
                r.spawn((ui::stepper(), Hit::Privacy(1)))
                    .with_child(ui::strong(">", 14.0, ui::TEXT_COLOR));
            }
        });
        p.spawn(Node {
            flex_direction: FlexDirection::Row,
            column_gap: Val::Px(8.0),
            flex_shrink: 0.0,
            ..default()
        })
        .with_children(|r| {
            r.spawn((ui::button(168.0, true), Hit::CopyLink, Tag("party-copy")))
                .with_child(ui::button_label("COPY PARTY LINK"));
            if info.members().len() > 1 {
                r.spawn((ui::button(168.0, false), Hit::Leave, Tag("party-leave")))
                    .with_child(ui::button_label("LEAVE PARTY"));
            }
        });
        // The watch link: the game opens watching this party's match
        // (`?watch=CODE`), through a player's eyes, a little behind.
        p.spawn(Node {
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::Center,
            column_gap: Val::Px(8.0),
            flex_shrink: 0.0,
            ..default()
        })
        .with_children(|r| {
            r.spawn((ui::button(168.0, false), Hit::CopyWatch, Tag("party-watch")))
                .with_child(ui::button_label("COPY WATCH LINK"));
            r.spawn(ui::label(
                "anyone with it watches your match, a little behind",
                10.5,
                ui::FAINT,
            ));
        });
        let alone = if party.alone { "ON" } else { "OFF" };
        p.spawn(line_row()).with_children(|r| {
            r.spawn(grow())
                .with_child(ui::strong("PRIVATE MATCH · BOTS FILL THE REST", 12.0, ui::TEXT_COLOR));
            r.spawn((chip(44.0), Hit::Alone, Tag("party-alone")))
                .with_child(chip_label(alone));
        });
        // Alone, the leader sets the room's own map, score and clock.
        if party.alone && lead {
            let c = party.custom;
            let on = private_map(party, mode);
            let map = on.map_or("THE SERVER'S PICK".to_string(), |d| d.name.to_uppercase());
            let score = match pp::SCORE_LIMITS[c.score as usize] {
                0 => "THE MODE'S".to_string(),
                i32::MAX => "NO LIMIT".to_string(),
                n => n.to_string(),
            };
            let time = match pp::TIME_LIMITS_MIN[c.time as usize] {
                0 => "THE MODE'S".to_string(),
                u32::MAX => "NO CLOCK".to_string(),
                m => format!("{m} MIN"),
            };
            for (k, what, word) in [(0u8, "MAP", map), (1, "TO WIN", score), (2, "CLOCK", time)] {
                p.spawn(line_row()).with_children(|r| {
                    r.spawn(Node {
                        width: Val::Px(64.0),
                        flex_shrink: 0.0,
                        ..default()
                    })
                    .with_child(ui::label(what, 11.0, ui::FAINT));
                    r.spawn((ui::stepper(), Hit::Custom(k, -1)))
                        .with_child(ui::strong("<", 14.0, ui::TEXT_COLOR));
                    r.spawn(Node {
                        flex_grow: 1.0,
                        justify_content: JustifyContent::Center,
                        ..default()
                    })
                    .with_child(ui::strong(word, 12.5, ui::TEXT_COLOR));
                    let mut next = r.spawn((ui::stepper(), Hit::Custom(k, 1)));
                    next.with_child(ui::strong(">", 14.0, ui::TEXT_COLOR));
                    if k == 0 {
                        next.insert(Tag("map-next"));
                    }
                });
                if let Some(d) = on.filter(|_| k == 0) {
                    let ink = if made_for(d, mode) { ui::FAINT } else { ui::MARK };
                    p.spawn(ui::label(map_words(d), 10.5, ink));
                }
            }
        }

        p.spawn(ui::group("VOICE"));
        if party.mic == Mic::None {
            p.spawn(ui::label(
                if cfg!(target_arch = "wasm32") {
                    "This browser can't do voice."
                } else {
                    "Party voice is in the browser for now."
                },
                12.0,
                ui::FAINT,
            ));
        } else {
            p.spawn(line_row()).with_children(|r| {
                let mic = match party.mic {
                    Mic::Off => "MIC OFF",
                    Mic::On => "MIC ON",
                    _ => "TALKING",
                };
                r.spawn((chip(96.0), Hit::Mic, Tag("party-mic")))
                    .with_child(chip_label(mic));
                r.spawn(grow()).with_child(ui::label(
                    if party.open_mic {
                        "Open mic".to_string()
                    } else {
                        let when = if party.talk_in_match { " in a match" } else { "" };
                        format!("Hold {} to talk{when}", party.talk_key)
                    },
                    12.0,
                    ui::DIM,
                ));
                r.spawn((chip(96.0), Hit::TalkMode))
                    .with_child(chip_label(&if party.open_mic {
                        format!("HOLD {}", party.talk_key)
                    } else {
                        "OPEN MIC".to_string()
                    }));
            });
            if let Some(why) = party.mic_why {
                p.spawn(ui::label(why, 12.0, ui::BAD));
            }
            p.spawn(ui::label(
                "Your party hears you, here and in a match. Nobody else does.",
                11.5,
                ui::FAINT,
            ));
        }
        p.spawn(ui::spacer());
        if let Some(n) = &party.notice {
            p.spawn(ui::label(n.clone(), 12.5, ui::DIM));
        }
        if !party.connected {
            p.spawn(ui::label(
                "The party's line dropped: joining it again...",
                12.5,
                ui::BAD,
            ));
        }
    });
}

/// FRIENDS: your Elo Pros friends, where they are, and a way in or to ask.
/// Today's and this week's challenges, as Elo Pros has them
/// (`challenges.rs`), with our progress once we're signed in.
fn challenges_panel(body: &mut ChildSpawnerCommands, ch: &crate::challenges::Challenges, signin: &SignIn) {
    use crate::challenges::{left_words, progress_words};
    body.spawn(column()).with_children(|p| {
        let Some(v) = &ch.view else {
            p.spawn(ui::group("CHALLENGES"));
            p.spawn(ui::label(
                if ch.failed {
                    "The challenges didn't come through just now."
                } else {
                    "Reading today's challenges..."
                },
                13.0,
                if ch.failed { ui::BAD } else { ui::DIM },
            ));
            return;
        };
        let now = crate::challenges::unix_now();
        for (title, per) in [("TODAY", &v.day), ("THIS WEEK", &v.week)] {
            p.spawn(ui::group(&format!("{title} · {} LEFT", left_words(per.ends_at, now))));
            if per.challenges.is_empty() {
                p.spawn(ui::label("None yet.", 12.5, ui::FAINT));
            }
            for c in &per.challenges {
                p.spawn(line_row()).with_children(|r| {
                    r.spawn(Node {
                        flex_direction: FlexDirection::Column,
                        flex_grow: 1.0,
                        ..default()
                    })
                    .with_children(|t| {
                        t.spawn(ui::strong(c.name.to_uppercase(), 13.5, ui::TITLE));
                        if !c.desc.is_empty() {
                            t.spawn(ui::label(c.desc.clone(), 11.0, ui::FAINT));
                        }
                    });
                    let done = c.done == Some(true);
                    r.spawn(ui::strong(
                        progress_words(c),
                        12.0,
                        if done { ui::GOOD } else { ui::TEXT_COLOR },
                    ));
                    if c.cards > 0 {
                        let cards = if c.cards == 1 {
                            "1 CARD".to_string()
                        } else {
                            format!("{} CARDS", c.cards)
                        };
                        r.spawn(ui::label(cards, 10.5, ui::ACCENT));
                    }
                });
            }
        }
        p.spawn(ui::spacer());
        if let Some((say, mine)) = ch.pot.as_ref().and_then(|pot| pot.lines()) {
            p.spawn(ui::label(say, 12.5, ui::MARK));
            if let Some(mine) = mine {
                p.spawn(ui::strong(mine, 12.0, ui::MARK));
            }
        }
        if !matches!(signin, SignIn::In(_)) {
            p.spawn(ui::label("Sign in to count your progress.", 12.5, ui::DIM));
        }
        if !v.rules.is_empty() {
            p.spawn(ui::label(v.rules.clone(), 10.5, ui::FAINT));
        }
    });
}

fn friends_panel(body: &mut ChildSpawnerCommands, party: &PartyView, signin: &SignIn) {
    body.spawn(column()).with_children(|p| {
        let here = party.friends.iter().filter(|f| f.at >= pp::AT_HERE).count();
        p.spawn(ui::group(&if party.friends.is_empty() {
            "FRIENDS".to_string()
        } else {
            format!("FRIENDS · {here} HERE")
        }));
        if !matches!(signin, SignIn::In(_)) && party.friends.is_empty() {
            p.spawn(ui::label("Sign in to see your friends here.", 13.0, ui::DIM));
            if matches!(signin, SignIn::Ready | SignIn::Failed(_)) {
                p.spawn((ui::button(220.0, false), Hit::SignIn))
                    .with_child(ui::button_label("SIGN IN WITH ELO PROS"));
            }
            return;
        }
        if !party.reachable && party.friends_known {
            p.spawn(ui::label("Your friends didn't come through just now.", 12.5, ui::BAD));
        } else if party.friends_known && party.friends.is_empty() {
            p.spawn(ui::label("No friends yet. Add them on your profile.", 13.0, ui::DIM));
        } else if !party.friends_known {
            p.spawn(ui::label("Reading your friends...", 13.0, ui::DIM));
        }
        let mine: Vec<&str> = party.members().iter().map(|m| m.player.as_str()).collect();
        let order = |f: &Friend| match f.at {
            pp::AT_HERE => 0,
            pp::AT_MATCH => 1,
            pp::AT_ELSEWHERE => 2,
            _ => 3,
        };
        let mut rows: Vec<(usize, &Friend)> = party.friends.iter().enumerate().collect();
        rows.sort_by_key(|(_, f)| order(f));
        for (i, f) in rows.into_iter().take(12) {
            p.spawn(line_row()).with_children(|r| {
                let lit = match f.at {
                    pp::AT_HERE => ui::GOOD,
                    pp::AT_MATCH => ui::MARK,
                    pp::AT_ELSEWHERE => ui::ACCENT,
                    _ => ui::RULE,
                };
                r.spawn((
                    Node {
                        width: Val::Px(8.0),
                        height: Val::Px(8.0),
                        border_radius: BorderRadius::all(Val::Px(4.0)),
                        flex_shrink: 0.0,
                        ..default()
                    },
                    BackgroundColor(lit),
                ));
                r.spawn(grow()).with_child(ui::strong(f.name.clone(), 14.0, ui::TITLE));
                let in_mine = mine.contains(&f.player.as_str());
                let where_ = if in_mine {
                    "IN YOUR PARTY".to_string()
                } else {
                    match f.at {
                        pp::AT_MATCH => playing_words(f.playing),
                        pp::AT_HERE if f.size > 1 => format!("PARTY OF {}", f.size),
                        pp::AT_HERE => "IN THE MENU".into(),
                        pp::AT_ELSEWHERE => "ONLINE".into(),
                        _ => "OFFLINE".into(),
                    }
                };
                r.spawn(ui::label(where_, 10.5, ui::FAINT));
                if f.party != 0 && !in_mine {
                    r.spawn((chip(44.0), Hit::Join(f.party))).with_child(chip_label("JOIN"));
                }
                if f.party != 0 && f.at == pp::AT_MATCH && !in_mine {
                    r.spawn((chip(56.0), Hit::Watch(f.party)))
                        .with_child(chip_label("WATCH"));
                }
                if f.at >= pp::AT_HERE && !in_mine {
                    r.spawn((chip(56.0), Hit::Invite(i as u8)))
                        .with_child(chip_label("INVITE"));
                }
            });
        }
        p.spawn(ui::spacer());
        if let Some(n) = &party.notice {
            p.spawn(ui::label(n.clone(), 12.5, ui::DIM));
        }
        p.spawn((ui::button(140.0, false), Hit::Friends))
            .with_child(ui::button_label("REFRESH"));
    });
}

/// An invite, over the title's corner: join, or not now.
fn invite_card(root: &mut ChildSpawnerCommands, from: &str) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            right: Val::Px(GUT),
            top: Val::Px(84.0),
            width: Val::Px(320.0),
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(8.0),
            padding: UiRect::all(Val::Px(14.0)),
            border: UiRect::new(Val::Px(3.0), Val::Px(1.0), Val::Px(1.0), Val::Px(1.0)),
            ..default()
        },
        BackgroundColor(ui::PANE_BG),
        BorderColor {
            left: ui::MARK,
            ..BorderColor::all(ui::RULE_HI)
        },
        GlobalZIndex(7),
    ))
    .with_children(|c| {
        c.spawn(ui::strong(
            format!("{} ASKS YOU INTO THEIR PARTY", from.to_uppercase()),
            13.0,
            ui::TITLE,
        ));
        c.spawn(Node {
            flex_direction: FlexDirection::Row,
            column_gap: Val::Px(8.0),
            ..default()
        })
        .with_children(|r| {
            r.spawn((ui::button(120.0, true), Hit::InviteJoin, Tag("invite-join")))
                .with_child(ui::button_label("JOIN"));
            r.spawn((ui::button(120.0, false), Hit::InviteDismiss))
                .with_child(ui::button_label("NOT NOW"));
        });
    });
}

fn mode_row(p: &mut ChildSpawnerCommands, m: &Mode, picked: bool, open: bool, short: &'static str) {
    let (idle, over) = if picked {
        (ui::PICKED, Color::srgba(0.290, 0.580, 0.800, 0.42))
    } else {
        (ui::ROW_IDLE, ui::ROW_HOVER)
    };
    let node = Node {
        flex_direction: FlexDirection::Row,
        align_items: AlignItems::Center,
        justify_content: JustifyContent::SpaceBetween,
        height: Val::Px(30.0),
        flex_shrink: 0.0,
        padding: UiRect::horizontal(Val::Px(12.0)),
        border: UiRect::new(
            Val::Px(if picked { 3.0 } else { 1.0 }),
            Val::Px(1.0),
            Val::Px(1.0),
            Val::Px(1.0),
        ),
        ..default()
    };
    let edge = BorderColor {
        left: if picked { ui::ACCENT_HOVER } else { ui::RULE },
        ..BorderColor::all(ui::RULE)
    };
    let (name_c, short_c) = match (open, picked) {
        (false, _) => (ui::FAINT.with_alpha(0.55), ui::FAINT.with_alpha(0.45)),
        (true, true) => (ui::TITLE, ui::TEXT_COLOR),
        (true, false) => (ui::TEXT_COLOR, ui::FAINT),
    };
    let kids = (ui::strong(m.name, 15.0, name_c), ui::strong(short, 11.0, short_c));
    if open {
        p.spawn((
            Button,
            Hit::Mode(m.id),
            Tag(m.tag),
            node,
            BackgroundColor(idle),
            edge,
            ui::Hover::new(idle, over),
        ))
        .with_children(|r| {
            r.spawn(kids.0);
            r.spawn(kids.1);
        });
    } else {
        p.spawn((node, BackgroundColor(ui::ROW_IDLE.with_alpha(0.4)), edge))
            .with_children(|r| {
                r.spawn(kids.0);
                r.spawn(kids.1);
            });
    }
}

/// How tall Triple T stands on the stage: tall enough to read at 720p
/// without reaching the wordmark (his picture is drawn at that size).
const HERO_VH: f32 = crate::look::portrait::VIEW_VH;

/// The open stage: Triple T beside the panel, and the picked mode over the
/// scene.
fn stage(
    body: &mut ChildSpawnerCommands,
    (kicker, name, about): (String, String, String),
    portrait: Option<&crate::look::portrait::Portrait>,
) {
    body.spawn(Node {
        flex_grow: 1.0,
        min_width: Val::Px(0.0),
        flex_direction: FlexDirection::Row,
        align_items: AlignItems::FlexEnd,
        column_gap: Val::Px(20.0),
        padding: UiRect::new(Val::Px(24.0), Val::Px(0.0), Val::Px(0.0), Val::Px(8.0)),
        ..default()
    })
    .with_children(|stage| {
        if let Some(p) = portrait {
            stage.spawn(crate::look::portrait::view(p, Val::Vh(HERO_VH)));
        }
        stage
            .spawn(Node {
                flex_grow: 1.0,
                min_width: Val::Px(0.0),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::FlexEnd,
                ..default()
            })
            .with_children(|s| {
                s.spawn(Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(10.0),
                    max_width: Val::Px(640.0),
                    ..default()
                })
                .with_children(|hero| {
                    hero.spawn(Node {
                        flex_direction: FlexDirection::Row,
                        align_items: AlignItems::Center,
                        column_gap: Val::Px(10.0),
                        ..default()
                    })
                    .with_children(|k| {
                        k.spawn((
                            Node {
                                width: Val::Px(26.0),
                                height: Val::Px(3.0),
                                ..default()
                            },
                            BackgroundColor(ui::MARK),
                        ));
                        k.spawn((ui::strong(kicker, 12.0, ui::TITLE), ui::TEXT_SHADOW));
                    });
                    hero.spawn((
                        Text::new(name),
                        ui::display(44.0),
                        TextColor(ui::TITLE),
                        ui::TEXT_SHADOW,
                    ));
                    hero.spawn((ui::label(about, 16.0, ui::TEXT_COLOR.with_alpha(0.88)), ui::TEXT_SHADOW));
                });
            });
    });
}

/// A skin's name.
fn skin_word(i: u8) -> String {
    proto::SKINS
        .get(i as usize)
        .copied()
        .unwrap_or("standard")
        .to_uppercase()
}

/// The gear's rows in the armory: its label and its slot.
const GEAR_ROWS: [(&str, &[&str]); 2] = [("HEAD", &proto::HEADWEAR), ("FEET", &proto::FOOTWEAR)];

/// The name as the field shows it: what's typed, a caret while editing, a
/// prompt while empty.
fn name_shown(p: &Player, editing: bool, caret: bool) -> String {
    match (p.name.is_empty(), editing) {
        (true, false) => "TYPE A NAME".into(),
        (_, true) => format!("{}{}", p.name, if caret { "|" } else { " " }),
        (false, false) => p.name.clone(),
    }
}

fn name_color(p: &Player, editing: bool) -> Color {
    if p.name.is_empty() && !editing {
        ui::FAINT
    } else {
        ui::TITLE
    }
}

/// Clicks and keys on the title.
#[allow(clippy::too_many_arguments)]
fn click(
    hits: Query<(&Interaction, &Hit), Changed<Interaction>>,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    mut front: ResMut<Front>,
    mut player: ResMut<Player>,
    mut door: NonSendMut<Door>,
    mut knocking: NonSendMut<Knocking>,
    mut page: ResMut<crate::options::Page>,
    mut next: ResMut<NextState<Screen>>,
    mut exit: MessageWriter<AppExit>,
    time: Res<Time>,
    mut party: ResMut<PartyView>,
    mut asks: ResMut<PartyAsks>,
    in_match: Res<InMatch>,
    (settings, opts): (Res<crate::settings::Settings>, Res<crate::Opts>),
) {
    let hit = hits.iter().find(|(i, _)| **i == Interaction::Pressed).map(|(_, h)| *h);
    // A click anywhere but the field puts the keys back.
    if front.editing && mouse.just_pressed(MouseButton::Left) && hit != Some(Hit::Name) {
        front.editing = false;
        front.dirty = true;
    }
    let hit = hit.or_else(|| {
        if front.editing {
            if keys.just_pressed(KeyCode::Enter) || keys.just_pressed(KeyCode::Escape) {
                front.editing = false;
                front.dirty = true;
            }
            return None;
        }
        if keys.just_pressed(KeyCode::Enter) || keys.just_pressed(KeyCode::NumpadEnter) {
            return Some(Hit::Go);
        }
        if keys.just_pressed(KeyCode::Escape) && (knocking.0.is_some() || front.held) {
            return Some(Hit::Go);
        }
        None
    });
    let Some(hit) = hit else {
        return;
    };
    match hit {
        Hit::Options => {
            page.cat = 0;
            next.set(Screen::Settings);
        }
        Hit::Controls => {
            page.cat = crate::options::KEYS;
            next.set(Screen::Settings);
        }
        Hit::Quit => {
            exit.write(AppExit::Success);
        }
        // Not while a knock is out: it was made for the mode picked then.
        Hit::Mode(m) => {
            if knocking.0.is_none() {
                front.mode = m;
                front.picked = crate::challenges::unix_now();
                front.dirty = true;
            }
        }
        Hit::Discord => {
            if let Some(line) = crate::night::discord(party.night) {
                (front.status, front.bad) = (line, false);
                front.dirty = true;
            }
        }
        Hit::Remind => {
            if let Some(n) = party.night {
                let (line, ok) = crate::night::remind(n);
                (front.status, front.bad) = (line, !ok);
                front.dirty = true;
            }
        }
        Hit::Skin(i) => {
            player.skin = i;
            front.dirty = true;
        }
        Hit::Gear(k, g) => {
            *player.gear_mut(k) = proto::gear_valid(GEAR_ROWS[k].1, g);
            front.dirty = true;
        }
        Hit::Armory(k) => {
            if front.armory != k {
                front.scroll = 0.0;
            }
            front.armory = k;
            front.dirty = true;
        }
        Hit::Glyph(g) => {
            let p = proto::emblem_parts(player.emblem);
            player.emblem = proto::emblem(g, p.1, p.2, p.3);
            front.dirty = true;
        }
        Hit::Field(f) => {
            let p = proto::emblem_parts(player.emblem);
            player.emblem = proto::emblem(p.0, f, p.2, p.3);
            front.dirty = true;
        }
        Hit::EmblemColour(k, c) => {
            let mut p = proto::emblem_parts(player.emblem);
            if k == 0 {
                p.2 = c;
            } else {
                p.3 = c;
            }
            player.emblem = proto::emblem(p.0, p.1, p.2, p.3);
            front.dirty = true;
        }
        Hit::Name => {
            front.editing = true;
            front.dirty = true;
        }
        Hit::SignIn => {
            door.sign_in();
            front.dirty = true;
        }
        Hit::Tab(t) => {
            if front.tab != t {
                front.scroll = 0.0;
                front.peek_code = false;
            }
            front.tab = t;
            if t == Tab::Friends {
                asks.0.push(Do::Act(pp::ACT_FRIENDS, 0));
            }
            front.dirty = true;
        }
        Hit::Lead(tag) => asks.0.push(Do::Act(pp::ACT_LEAD, tag as u32)),
        Hit::Kick(tag) => asks.0.push(Do::Act(pp::ACT_KICK, tag as u32)),
        Hit::Mute(tag) => {
            if let Some(m) = party.members().iter().find(|m| m.tag == tag) {
                party::toggle_mute(&party::voice_key(party.party.as_ref().map_or(0, |p| p.code), m));
                front.dirty = true;
            }
        }
        Hit::Privacy(d) => {
            if let Some(p) = &party.party {
                let next = (p.privacy as i32 + d as i32).rem_euclid(3) as u32;
                asks.0.push(Do::Act(pp::ACT_PRIVACY, next));
            }
        }
        Hit::CopyLink | Hit::CopyWatch => {
            let watch = hit == Hit::CopyWatch;
            let code = party.code_text();
            let copied = if watch {
                party::copy_watch_link(&code)
            } else {
                party::copy_link(&code)
            };
            // Streamer mode says what was copied, never the code itself.
            let streamer = settings.streaming(&opts);
            party.notice = Some(match (copied, streamer) {
                (Some(_), true) if watch => {
                    "Copied the watch link: anyone with it watches your match, a little behind.".into()
                }
                (Some(_), true) => "Copied the party link.".into(),
                (Some(link), false) => format!("Copied: {link}"),
                (None, true) => {
                    "The code is hidden: press SHOW, or turn streamer mode off in SETTINGS > STREAM.".into()
                }
                (None, false) if watch => format!("Anyone can watch your match: oneshot --mode watch --party {code}"),
                (None, false) => format!("Your party's code is {code}: oneshot --party {code}"),
            });
            front.dirty = true;
        }
        Hit::PeekCode => {
            front.peek_code = !front.peek_code;
            front.dirty = true;
        }
        Hit::Leave => asks.0.push(Do::Act(pp::ACT_LEAVE, 0)),
        Hit::Alone => {
            party.alone = !party.alone;
            front.dirty = true;
        }
        Hit::Custom(k, d) => {
            let step = |i: u8, n: usize| (i as i32 + d as i32).rem_euclid(n as i32) as u8;
            let c = &mut party.custom;
            match k {
                0 => {
                    // None: the server's pick.
                    let ids: Vec<Option<u8>> = core::iter::once(None)
                        .chain(private_maps(front.mode).into_iter().map(|m| Some(m.id)))
                        .collect();
                    let at = ids.iter().position(|&m| m == c.map).unwrap_or(0);
                    c.map = ids[step(at as u8, ids.len()) as usize];
                }
                1 => c.score = step(c.score, pp::SCORE_LIMITS.len()),
                _ => c.time = step(c.time, pp::TIME_LIMITS_MIN.len()),
            }
            front.dirty = true;
        }
        Hit::Mic => party::mic_toggle(),
        Hit::TalkMode => party::set_open_mic(!party.open_mic),
        Hit::Join(code) => {
            asks.0.push(Do::Act(pp::ACT_JOIN, code));
            front.tab = Tab::Party;
            front.dirty = true;
        }
        Hit::Watch(code) => {
            if knocking.0.is_none() {
                front.held = false;
                front.mode = proto::MODE_WATCH;
                let ask = Ask {
                    name: player.sent_name(),
                    pass: party::match_pass(&party, &door),
                    mode: proto::MODE_WATCH,
                    look: player.look(),
                    party: code,
                };
                knocking.0 = Some(door.knock(ask));
                front.knocked_at = time.elapsed_secs();
                front.status.clear();
                front.bad = false;
                front.dirty = true;
            }
        }
        Hit::Invite(i) => {
            if let Some(f) = party.friends.get(i as usize) {
                asks.0.push(Do::Invite(f.player.clone()));
                party.notice = Some(format!("Invited {}. They can join from their title.", f.name));
                front.dirty = true;
            }
        }
        Hit::Friends => asks.0.push(Do::Act(pp::ACT_FRIENDS, 0)),
        // Not over a match that came in this very frame.
        Hit::Kills if in_match.0 => {}
        Hit::Kills => next.set(Screen::Kills),
        Hit::InviteJoin => {
            if let Some((_, code)) = party.invite.take() {
                asks.0.push(Do::Act(pp::ACT_JOIN, code));
                front.tab = Tab::Party;
            }
            front.dirty = true;
        }
        Hit::InviteDismiss => {
            party.invite = None;
            front.dirty = true;
        }
        Hit::Go => {
            let now = time.elapsed_secs();
            // A match came in this frame (`poll`): no second knock over it.
            if in_match.0 {
                return;
            }
            if knocking.0.is_some() || front.held {
                // A double click on PLAY isn't a change of mind.
                if now - front.knocked_at < CANCEL_AFTER_S {
                    return;
                }
                knocking.0 = None;
                front.held = false;
                front.status = "Cancelled".into();
                front.bad = false;
            } else {
                play(
                    Press::Play,
                    &mut front,
                    &party,
                    &mut asks,
                    &mut door,
                    &mut knocking,
                    &player,
                    now,
                );
            }
            front.dirty = true;
        }
    }
}

/// What a [`play`] came of.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Press {
    /// PLAY on the title, where it may wait for what every match draws.
    Play,
    /// It has waited.
    Waited,
    /// The match after a match, from its report.
    Next,
}

/// PLAY: a knock of our own, or in a party its leader's start.
#[allow(clippy::too_many_arguments)]
fn play(
    press: Press,
    front: &mut Front,
    party: &PartyView,
    asks: &mut PartyAsks,
    door: &mut Door,
    knocking: &mut Knocking,
    player: &Player,
    now: f32,
) {
    front.held = false;
    // The party is in a match and we aren't: into it (`play_foot`).
    let going = party.going_on().filter(|_| !party.leads()).map(|g| g.playing);
    let m = mode(going.unwrap_or(front.mode));
    let signin = door.signin();
    if m.ranked && !signin.ranked() {
        front.status = "Sign in to play ranked".into();
        front.bad = true;
    } else if press == Press::Play && m.id != proto::MODE_WATCH && unheard(party) {
        (front.held, front.knocked_at, front.bad) = (true, now, false);
    } else if going.is_none() && m.id != proto::MODE_WATCH && party.connected && (party.size() > 1 || party.alone) {
        // A party's game: its leader starts it, and the server
        // tells each of us to go (`party.rs`).
        let most = pp::most(m.id);
        let here = party.members().iter().filter(|m| !m.away).count();
        if party.leads() && press != Press::Next && here > most {
            front.status = format!("{} takes a party of {most} at most", m.name);
            front.bad = true;
        } else if party.leads() {
            if front.started_at.is_some_and(|t| now - t < START_AGAIN_S) {
                return;
            }
            front.started_at = Some(now);
            let alone = if party.alone {
                pp::START_PRIVATE | party.custom.to_arg()
            } else {
                0
            };
            let next = if press == Press::Next { pp::START_NEXT } else { 0 };
            asks.0.push(Do::Act(pp::ACT_START, m.id as u32 | alone | next));
            front.status = STARTING.into();
            front.bad = false;
        } else {
            let who = party
                .leader()
                .map_or("The leader".into(), |l| l.name.as_str().to_string());
            front.status = format!("{who} picks the game");
            front.bad = false;
        }
    } else {
        // Our party's code goes with us (friends watch by it); a
        // watcher's own is no match to watch, so none.
        let code = party.party.as_ref().map_or(0, |p| p.code);
        let ask = Ask {
            name: player.sent_name(),
            pass: party::match_pass(party, door),
            mode: m.id,
            look: player.look(),
            party: if m.id == proto::MODE_WATCH { 0 } else { code },
        };
        // JOIN's is the party's, not our last pick: the loading
        // screen names it.
        front.mode = m.id;
        front.knocked_at = now;
        front.bad = false;
        if press == Press::Play && m.id != proto::MODE_WATCH && company(party) && !crate::stages::kit_in() {
            front.held = true;
            return;
        }
        front.status.clear();
        knocking.0 = Some(door.knock(ask));
    }
}

/// The name field, while it has the keys: letters in, Backspace out, the
/// caret blinking.
fn typing(
    mut typed: MessageReader<KeyboardInput>,
    front: Res<Front>,
    mut player: ResMut<Player>,
    time: Res<Time>,
    mut shown: Query<(&mut Text, &mut TextColor), With<NameText>>,
) {
    if !front.editing {
        typed.clear();
        return;
    }
    let mut name = player.name.clone();
    for k in typed.read() {
        if k.state != ButtonState::Pressed {
            continue;
        }
        match &k.logical_key {
            Key::Backspace => {
                name.pop();
            }
            Key::Character(s) => {
                name.push_str(s);
                name = Player::clean(&name);
            }
            Key::Space => name.push(' '),
            _ => {}
        }
    }
    name.truncate(NAME_MAX);
    if name != player.name {
        player.name = name;
    }
    let caret = ((time.elapsed_secs() * 2.0) as u32).is_multiple_of(2);
    for (mut t, mut c) in &mut shown {
        let want = name_shown(&player, front.editing, caret);
        if t.0 != want {
            t.0 = want;
        }
        c.set_if_neq(TextColor(name_color(&player, front.editing)));
    }
}

/// How often the title looks at the sign-in for a change, seconds.
const SIGNIN_LOOK_S: f64 = 0.1;

/// Built again when anything on it moved, or the sign-in did.
#[allow(clippy::too_many_arguments)]
fn rebuild(
    mut commands: Commands,
    mut front: ResMut<Front>,
    player: Res<Player>,
    door: NonSend<Door>,
    knocking: NonSend<Knocking>,
    roots: Query<Entity, With<TitleRoot>>,
    mut portrait: Option<ResMut<crate::look::portrait::Portrait>>,
    party: Res<PartyView>,
    (mut challenges, time, mut looked): (ResMut<crate::challenges::Challenges>, Res<Time>, Local<f64>),
    (mut pics, mut images): (ResMut<EmblemPics>, ResMut<Assets<Image>>),
    (settings, opts, kills): (
        Res<crate::settings::Settings>,
        Res<crate::Opts>,
        Res<crate::moments::Kills>,
    ),
) {
    // The sign-in looked at a few times a second, or on a change here: each
    // look clones it (a string made, on the desktop).
    let now = time.elapsed_secs_f64();
    let due = front.dirty
        || front.drawn.is_none()
        || front.drawn_party != party.gen
        || front.drawn_challenges != challenges.gen
        || now - *looked >= SIGNIN_LOOK_S
        || now < *looked;
    if !due {
        challenges.poll();
        return;
    }
    *looked = now;
    let signin = door.signin();
    // Challenges: asked for while the title is up, for whoever is signed in.
    let wallet = match &signin {
        SignIn::In(p) => p.wallet.clone(),
        _ => None,
    };
    challenges.want(wallet, now);
    challenges.poll();
    if !front.dirty
        && front.drawn.as_ref() == Some(&signin)
        && front.drawn_party == party.gen
        && front.drawn_challenges == challenges.gen
    {
        return;
    }
    front.dirty = false;
    mode_now(&mut front, &party, knocking.0.is_some());
    // Triple T shows his back while the emblem is being picked, and wears
    // the armory's pick there; on the other panels, what the server will
    // let this wallet wear of it, as the match shows us to everyone.
    if let Some(p) = portrait.as_deref_mut() {
        let (g, ..) = proto::emblem_parts(player.emblem);
        p.show_back(front.tab == Tab::Armory && front.armory == ARMORY_EMBLEM && g != 0);
        p.wear(if front.tab == Tab::Armory {
            player.look()
        } else {
            player.worn(party.wardrobe.as_ref())
        });
    }
    front.drawn = Some(signin);
    front.drawn_party = party.gen;
    front.drawn_challenges = challenges.gen;
    for e in &roots {
        commands.entity(e).despawn();
    }
    pics.begin();
    build(
        &mut commands,
        &front,
        &player,
        &door,
        knocking.0.is_some() || front.held,
        portrait.as_deref(),
        &party,
        &challenges,
        (&mut pics, &mut images),
        settings.streaming(&opts),
        kills.title_line(),
    );
    pics.end(&mut images);
}

/// The mode PLAY asks for, as things are now. One the server shut since it was
/// picked is the one it would be played as anyway. A match night has everyone
/// in its own, but who has picked one since its doors opened; not under a
/// knock, made for the mode picked then.
fn mode_now(front: &mut Front, party: &PartyView, knocked: bool) {
    if !party.mode_open(front.mode) {
        front.mode = DEFAULT_MODE;
        front.picked = 0;
    }
    if let Some(m) = party.night_mode(front.picked).filter(|_| !knocked) {
        front.mode = m;
    }
}

/// The match night's countdown, by the second; and the title drawn again as
/// its doors open, as it starts and as it ends.
fn night_count(
    party: Res<PartyView>,
    mut front: ResMut<Front>,
    mut lines: Query<&mut Text, With<crate::night::Count>>,
    mut was: Local<Option<(crate::night::Phase, u32)>>,
) {
    let now = crate::challenges::unix_now();
    // And as the day turns: tomorrow is today.
    let is = party.night.map(|n| (n.phase(now), crate::night::day(now)));
    if *was != is {
        *was = is;
        front.dirty = true;
    }
    let Some(n) = party.night else {
        return;
    };
    for mut t in &mut lines {
        let line = n.count(party.modes.map_or(0, |(_, n)| n), now);
        if t.0 != line {
            t.0 = line;
        }
    }
}

/// The curtain over the backdrop: up until its level is there (built,
/// dressed, its models warm and its pipelines compiled: `loading::Settle`),
/// then lifted.
fn curtain(
    settle: Res<crate::loading::Settle>,
    gen: Res<LinkGen>,
    time: Res<Time<Real>>,
    mut since: Local<Option<(u32, f64)>>,
    mut q: Query<&mut BackgroundColor, With<Curtain>>,
) {
    let now = time.elapsed_secs_f64();
    let ours = settle.gen() == Some(gen.0);
    let guard = settle.given_up(now, true);
    if !ours || !(settle.ready() || guard) {
        *since = None;
        return;
    }
    let at = match *since {
        Some((g, at)) if g == gen.0 => at,
        _ => {
            if !settle.ready() {
                warn!(
                    "oneshot: the title's curtain lifted at its guard, at {}",
                    settle.now.stage()
                );
            }
            *since = Some((gen.0, now));
            now
        }
    };
    let u = ((now - at - CURTAIN_HOLD_S) / CURTAIN_FADE_S).clamp(0.0, 1.0) as f32;
    let a = 1.0 - u * u * (3.0 - 2.0 * u);
    for mut bg in &mut q {
        let want = if a <= 0.0 { Color::NONE } else { ui::BG.with_alpha(a) };
        if bg.0 != want && bg.0 != Color::NONE {
            bg.0 = want;
        }
    }
}

/// What the party asked: its leader started a match, so we knock with it.
fn page_cmds(
    mut front: ResMut<Front>,
    mut door: NonSendMut<Door>,
    mut knocking: NonSendMut<Knocking>,
    (in_match, again, mut link): (Res<InMatch>, Res<Again>, NonSendMut<LinkRes>),
    (time, real): (Res<Time>, Res<Time<Real>>),
    (cover, gen, party): (Res<crate::loading::Cover>, Res<LinkGen>, Res<PartyView>),
    // How many wait here, and since when the last has: in real time, as the
    // game's own stands still while a page is loading or out of sight.
    mut held: Local<(usize, f32)>,
) {
    let now = real.elapsed_secs();
    // While the page first loads, a match one may walk into any time waits
    // for it: a friend still fetching the game would stand in the host's,
    // seen and shot, the whole while. One already going on waits for what
    // any match draws, too: the title comes up ahead of that.
    let (n, late) = PAGE.with(|p| {
        let p = p.borrow();
        let late = matches!(p.last(), Some(PageCmd::Knock(a)) if pp::shared(a.mode));
        (p.len(), late)
    });
    let first = cover.up && gen.0 == 0;
    let game = time.elapsed_secs();
    if !late && !front.held && front.kit.0 > 0.0 {
        front.kit.0 = 0.0;
    }
    let waits = first || (party.going_on().is_some() && !crate::stages::kit_in() && !stuck(&mut front, game));
    if late && waits {
        if held.0 != n {
            *held = (n, now);
        }
        say_loading(&mut front);
        return;
    }
    let cmds: Vec<PageCmd> = PAGE.with(|p| std::mem::take(&mut *p.borrow_mut()));
    // Those that waited long go only if the party is still in there; one
    // just asked goes, its leader may only not be listed as playing yet.
    let (waited, since) = std::mem::take(&mut *held);
    let stale = now - since > HELD_STALE_S && party.going_on().is_none();
    // From the title, or from the report of a playlist's match decided: not a
    // cup's, which goes on to its next heat, nor for one who walked away.
    let free = !in_match.0 || (decided(&link) && pp::shared(front.mode) && again.here);
    for (i, c) in cmds.into_iter().enumerate() {
        match c {
            PageCmd::Knock(ask) if free && !(stale && i < waited) => {
                front.mode = ask.mode;
                front.status.clear();
                front.bad = false;
                front.dirty = true;
                // The knock it replaces is this one's, cancel guard and all;
                // the party's start asked for has come.
                front.knocked_at = time.elapsed_secs();
                front.started_at = None;
                front.held = false;
                knocking.0 = Some(door.knock(ask));
                off_the_report(&in_match, &mut link);
            }
            // Not gone to: nothing is loading for it either.
            PageCmd::Knock(_) => {
                front.status.clear();
                front.dirty = true;
            }
        }
    }
}

/// Whether others may be online, whose match PLAY could walk into. Alone it
/// makes a new one, which waits for us itself (`room::LOAD_ALONE_MS`); and
/// where the game can't be reached, PLAY had better say so.
fn company(party: &PartyView) -> bool {
    !party.unreachable && party.modes.is_none_or(|(_, online)| online > 1)
}

/// Whether the party's line has yet to say what is on: a match night, the
/// modes open. It comes up a moment after the title, and PLAY pressed in
/// that moment would go another way than everyone else.
fn unheard(party: &PartyView) -> bool {
    !party.unreachable && party.modes.is_none()
}

/// Whether nothing more of what any match draws has come for
/// [`HELD_STUCK_S`]: a file that keeps breaking is no reason to wait longer.
fn stuck(front: &mut Front, now: f32) -> bool {
    let here = crate::stages::kit_share().max(f32::MIN_POSITIVE);
    if here > front.kit.0 {
        front.kit = (here, now);
    }
    now - front.kit.1 > HELD_STUCK_S
}

/// PLAY, pressed in the page's player over the title (`moments.rs`): kept till
/// the title is there to take it. In a match it is the report's (`again`).
fn asked_play(
    mut front: ResMut<Front>,
    (party, mut asks, player): (Res<PartyView>, ResMut<PartyAsks>, Res<Player>),
    (mut door, mut knocking): (NonSendMut<Door>, NonSendMut<Knocking>),
    (in_match, cover): (Res<InMatch>, Res<crate::loading::Cover>),
    time: Res<Time>,
) {
    let now = time.elapsed_secs();
    // A party's start nobody answered is a no: it can be asked for again.
    if front.started_at.is_some_and(|t| now - t > START_AGAIN_S) {
        front.started_at = None;
        if !in_match.0 && front.status == STARTING {
            front.status = "The party's match didn't start".into();
            (front.bad, front.dirty) = (true, true);
        }
    }
    if in_match.0 || !crate::moments::play_asked() {
        return;
    }
    // On its way already: once is enough.
    let going = front.held || front.join.is_some() || knocking.0.is_some();
    if !going && cover.up {
        if front.status.is_empty() {
            front.status = "Loading the game".into();
            front.dirty = true;
        }
        return;
    }
    crate::moments::take_play();
    if !going {
        mode_now(&mut front, &party, false);
        play(
            Press::Play,
            &mut front,
            &party,
            &mut asks,
            &mut door,
            &mut knocking,
            &player,
            now,
        );
        front.dirty = true;
    }
}

/// PLAY that waits for what any match draws ([`Front::held`]), or for word of
/// what is on: how far that is, then the knock.
fn held(
    mut front: ResMut<Front>,
    (party, mut asks, player): (Res<PartyView>, ResMut<PartyAsks>, Res<Player>),
    mut door: NonSendMut<Door>,
    mut knocking: NonSendMut<Knocking>,
    time: Res<Time>,
) {
    if !front.held {
        return;
    }
    let now = time.elapsed_secs();
    let heard = !unheard(&party) || now - front.knocked_at > HEAR_S;
    if heard && (crate::stages::kit_in() || !company(&party) || stuck(&mut front, now)) {
        mode_now(&mut front, &party, false);
        play(
            Press::Waited,
            &mut front,
            &party,
            &mut asks,
            &mut door,
            &mut knocking,
            &player,
            now,
        );
        front.dirty = true;
        return;
    }
    say_loading(&mut front);
}

/// A match waits on the title for its files: how far they are, in steps the
/// title is built again at.
fn say_loading(front: &mut Front) {
    let far = (crate::stages::kit_share() * 20.0) as u32 * 5;
    let line = match far {
        100.. => "Looking for a match".into(),
        _ => format!("Loading the match \u{b7} {far}%"),
    };
    if front.status != line {
        front.status = line;
        front.bad = false;
        front.dirty = true;
    }
}

/// `Start::Join`: knock at once.
fn join(
    mut front: ResMut<Front>,
    player: Res<Player>,
    opts: Res<crate::Opts>,
    mut door: NonSendMut<Door>,
    mut knocking: NonSendMut<Knocking>,
    time: Res<Time>,
) {
    let Some(m) = front.join.take() else {
        return;
    };
    front.knocked_at = time.elapsed_secs();
    knocking.0 = Some(door.knock(Ask {
        name: player.sent_name(),
        pass: String::new(),
        mode: m,
        look: player.look(),
        // Watching: the party whose match to follow (0: any public one).
        party: if m == proto::MODE_WATCH {
            opts.watch.unwrap_or(0)
        } else {
            0
        },
    }));
    front.dirty = true;
}

/// Knocking from a report: the match it is of lets us go now, not at the
/// next one's welcome. An address holds only so many of us, and a server only
/// so many players. What it drew stays up till then.
fn off_the_report(in_match: &InMatch, link: &mut LinkRes) {
    if in_match.0 && !link.0.closed() {
        link.0.leave();
    }
}

/// The link's match is decided: its report is up, or it has gone since.
fn decided(link: &LinkRes) -> bool {
    let s = link.0.session();
    s.ready && s.core.phase() == sim::world::Phase::Over
}

/// Ours decided: the next one, by itself ([`Again`]).
#[allow(clippy::too_many_arguments)]
fn again(
    mut link: NonSendMut<LinkRes>,
    st: Res<hud::HudState>,
    (in_match, screen): (Res<InMatch>, Res<State<Screen>>),
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    (touches, pads, touch): (Res<Touches>, Query<&Gamepad>, Res<crate::touch::Touch>),
    (time, real, cover): (Res<Time>, Res<Time<Real>>, Res<crate::loading::Cover>),
    mut again: ResMut<Again>,
    mut front: ResMut<Front>,
    mut door: NonSendMut<Door>,
    mut knocking: NonSendMut<Knocking>,
    (mut party, mut asks, player): (ResMut<PartyView>, ResMut<PartyAsks>, Res<Player>),
    (mut leaving, mut report): (ResMut<Leaving>, ResMut<crate::moments::Report>),
) {
    if !in_match.0 {
        if again.over() || again.here {
            *again = Again::default();
        }
        return;
    }
    again.here = again.here
        || keys.get_just_pressed().next().is_some()
        || mouse.get_just_pressed().next().is_some()
        || touches.any_just_pressed()
        || pads.iter().any(|p| p.get_just_pressed().next().is_some());
    if !decided(&link) {
        // The player's PLAY came as the match it asked for did.
        crate::moments::take_play();
        // A cup's next heat, on the same line as the last.
        if again.over() {
            *again = Again {
                here: again.here,
                ..default()
            };
        }
        return;
    }
    let (now, game) = (real.elapsed_secs(), time.elapsed_secs());
    if !again.over() {
        // It ended while we were still loading it: we came for a match, and
        // had none to press anything in.
        again.here |= cover.up;
    }
    let since = *again.over.get_or_insert(now);
    // Going on: by hand, or by the player's gold button over the report.
    let watched = crate::moments::take_play();
    let hand = keys.just_pressed(KeyCode::Enter)
        || keys.just_pressed(KeyCode::NumpadEnter)
        || touch.just() & crate::touch::bit(Action::Jump) != 0;
    let go = *screen.get() == Screen::Playing && (watched || (hand && now - since >= REPORT_S));
    // Nobody waits on a leader's kill: the rest would be shown the title.
    let leads = party.connected && party.size() > 1 && party.leads();
    let busy = report.held(now) && !leads;
    let holds = busy && !go;
    if go {
        report.let_go();
    }
    let playlist = pp::shared(front.mode) && !link.0.session().watch && again.here;
    // A party's next is its leader's to start (`play`): the rest are told to
    // go, and go from here (`page_cmds`).
    let led = party.connected && party.size() > 1 && !party.leads();
    again.on = playlist && !led;
    // Another mode's: a match night has begun, and everyone meets in its own;
    // or fewer are online now, and ours has shut behind us: the server plays
    // it as its hub, and so do we, by name.
    let shut = !party.mode_open(front.mode);
    let picked = if shut { 0 } else { front.picked };
    let night = party.night_mode(picked).filter(|&m| m != front.mode);
    let goes = night.or(shut.then_some(DEFAULT_MODE));
    // Nothing of ours to go on to: the player gives way to what is under it.
    if watched && !(playlist && !led) {
        crate::moments::shut();
    }
    if busy && go && !playlist && front.mode != proto::MODE_CUP {
        leaving.0 = Some("Match over".into());
    }
    let line = if !playlist {
        if holds && front.mode != proto::MODE_CUP {
            crate::moments::held_line(&touch, "back to the title")
        } else {
            String::new()
        }
    } else if knocking.0.is_some() || again.asked.is_some() {
        "Finding the next match".into()
    } else if led {
        let who = party.leader().map_or("The leader", |l| l.name.as_str());
        format!("{who} starts the next match")
    } else {
        let left = proto::REPORT_MS as f32 / 1000.0 - (now - since);
        if go || due(*screen.get(), busy, left, st.ended) {
            again.asked = Some(game);
            party.notice = None;
            if let Some(m) = goes {
                front.mode = m;
            }
            play(
                Press::Next,
                &mut front,
                &party,
                &mut asks,
                &mut door,
                &mut knocking,
                &player,
                game,
            );
            if knocking.0.is_some() {
                off_the_report(&in_match, &mut link);
            }
        }
        let what = goes.map(|m| match night {
            Some(_) => format!("Match night: {}", mode_name(m)),
            None => mode_name(m).into(),
        });
        if holds {
            let next = what.map_or_else(|| "next match".into(), |m| format!("next match: {m}"));
            crate::moments::held_line(&touch, &next)
        } else {
            next_line(left, &touch, what.as_deref())
        }
    };
    if again.line != line {
        again.line = line;
    }
    // Asked, and the party was told no (it has outgrown the mode, say), or
    // there is no word: not left on a report for good.
    if again.on && again.asked.is_some() && knocking.0.is_none() {
        if let Some(why) = party.notice.clone() {
            (again.failed, leaving.0) = (true, Some(why));
        }
    }
    if again.asked.is_some_and(|t| game - t > AGAIN_GIVE_UP_S) && again.on {
        leaving.0 = Some("Match over".into());
    }
}

/// Whether the next match comes by itself now, `left` seconds from its time or
/// the server gone (`ended`). Never from under a menu: it waits for whoever is
/// reading one, or is `busy` with a kill of theirs (`moments.rs`).
fn due(screen: Screen, busy: bool, left: f32, ended: bool) -> bool {
    screen == Screen::Playing && !busy && (left <= 0.0 || ended)
}

/// The countdown to the next match, `left` seconds from now, the mode it is
/// if that is another (`mode`), and what doesn't wait for it: the keys, the
/// pad's buttons, or a tap on the line itself.
fn next_line(left: f32, touch: &crate::touch::Touch, mode: Option<&str>) -> String {
    let n = left.max(0.0).ceil() as u32;
    let what = mode.map_or_else(|| "Next match".into(), |m| format!("{m} next,"));
    let pad = &touch.pad;
    if pad.on {
        let (go, menu) = (pad.name(Action::Jump), pad.menu());
        format!("{what} in {n}  -  {go}: now  -  {menu}: menu")
    } else if touch.on {
        format!("{what} in {n}  -  tap here: now")
    } else {
        format!("{what} in {n}  -  Enter: now  -  Esc: menu")
    }
}

/// What the knock heard: a line, the welcome (the match starts), or no.
#[allow(clippy::too_many_arguments)]
fn poll(
    mut knocking: NonSendMut<Knocking>,
    mut link: NonSendMut<LinkRes>,
    mut front: ResMut<Front>,
    mut in_match: ResMut<InMatch>,
    mut gen: ResMut<LinkGen>,
    mut early: ResMut<crate::Early>,
    mut st: ResMut<hud::HudState>,
    mut fx: ResMut<crate::look::fx::Fx>,
    mut next: ResMut<NextState<Screen>>,
    mut cursor: Query<&mut CursorOptions, With<PrimaryWindow>>,
    mut look: ResMut<crate::Look>,
    mut ear: ResMut<crate::sound::Ear>,
    (mut again, mut leaving): (ResMut<Again>, ResMut<Leaving>),
) {
    let Some(k) = knocking.0.as_mut() else {
        return;
    };
    for news in k.poll() {
        front.dirty = true;
        match news {
            News::Line(l) => {
                if l == crate::door::MATCHED {
                    ear.ping("match_found_0");
                }
                front.status = l;
                front.bad = false;
            }
            News::Failed(e) => {
                // Never a progress line in red: the refusal, or that it closed.
                front.status = if e.is_empty() {
                    "The server closed the connection".into()
                } else if e.starts_with("connect:") {
                    // The browser's own words (`client_net::web::open`) go
                    // to the console: they name no cause a player can act on.
                    warn!("oneshot: {e}");
                    "Can't reach the game. This network may block it: try another one, or a phone's hotspot".into()
                } else {
                    e
                };
                front.bad = true;
                knocking.0 = None;
                // Not into the match after ours: the title says why.
                if in_match.0 && again.over() {
                    again.failed = true;
                    leaving.0 = Some(front.status.clone());
                }
                return;
            }
            // Already in a match (two knocks crossed): the extra one goes,
            // left properly, never put over the one playing.
            News::In(mut l, _) if in_match.0 && !again.over() => {
                l.leave();
                knocking.0 = None;
                return;
            }
            News::In(l, msgs) => {
                // The match after ours: from its report straight into it,
                // the screen and the mouse as they are.
                let on = in_match.0;
                if on && !link.0.closed() {
                    link.0.leave();
                }
                *again = Again { here: !on, ..default() };
                link.0 = l;
                early.0 = msgs;
                in_match.0 = true;
                gen.0 += 1;
                *st = st.fresh();
                fx.marks.clear();
                front.status.clear();
                front.bad = false;
                front.ended_at = None;
                knocking.0 = None;
                if on {
                    return;
                }
                // The mouse, taken for the match. Not in a browser, which
                // wants a click of its own for that (`grab`).
                if front.open == Screen::Playing && cfg!(not(target_arch = "wasm32")) {
                    crate::pause::lock_cursor(&mut cursor, &mut look);
                }
                next.set(front.open);
                return;
            }
        }
    }
}

/// The match over (the server said goodbye, or hung up), or left: the
/// title, saying why.
#[allow(clippy::too_many_arguments)]
fn ended(
    mut link: NonSendMut<LinkRes>,
    mut in_match: ResMut<InMatch>,
    mut leaving: ResMut<Leaving>,
    mut gen: ResMut<LinkGen>,
    mut early: ResMut<crate::Early>,
    mut st: ResMut<hud::HudState>,
    mut fx: ResMut<crate::look::fx::Fx>,
    mut front: ResMut<Front>,
    time: Res<Time>,
    mut next: ResMut<NextState<Screen>>,
    (mut again, mut knocking): (ResMut<Again>, NonSendMut<Knocking>),
    (report, real): (Res<crate::moments::Report>, Res<Time<Real>>),
) {
    if !in_match.0 {
        leaving.0 = None;
        return;
    }
    let now = time.elapsed_secs();
    let over = st.ended || link.0.closed();
    let why = if let Some(why) = leaving.0.take() {
        knocking.0 = None;
        why
    } else if over && again.over() && (again.on || knocking.0.is_some()) {
        // On the report till the next match has us (`again`).
        return;
    } else if over && again.over() && report.held(real.elapsed_secs()) {
        // Busy with a kill of theirs on it.
        front.ended_at = None;
        return;
    } else if over {
        let at = *front.ended_at.get_or_insert(now);
        if now - at < END_HOLD_S {
            return;
        }
        let mut gone = String::new();
        hud::gone_line(&mut gone, st.ended, &*link.0);
        [gone.as_str(), st.cup.as_str()]
            .iter()
            .filter(|s| !s.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" · ")
    } else {
        return;
    };
    if !link.0.closed() {
        link.0.leave();
    }
    link.0 = backdrop();
    in_match.0 = false;
    gen.0 += 1;
    early.0.clear();
    *st = st.fresh();
    fx.marks.clear();
    front.status = why;
    front.bad = std::mem::take(&mut again.failed);
    front.ended_at = None;
    front.dirty = true;
    next.set(Screen::Title);
}

/// The HUD only in a match, and not under a menu.
#[allow(clippy::type_complexity)]
fn hud_shown(
    in_match: Res<InMatch>,
    screen: Res<State<Screen>>,
    mut q: Query<
        &mut Visibility,
        Or<(
            With<hud::HudRoot>,
            With<crate::visor::TagRoot>,
            With<crate::scores::ScoresRoot>,
        )>,
    >,
) {
    let on = in_match.0 && *screen.get() == Screen::Playing;
    let want = if on { Visibility::Inherited } else { Visibility::Hidden };
    for mut v in &mut q {
        v.set_if_neq(want);
    }
}

/// On the eye while the title holds its lens ([`backdrop_focus`]), so the
/// title takes off only the blur it put on (a film's shot sets its own).
#[derive(Component)]
struct BackdropFocus;

/// Behind the title the backdrop is out of focus, so the panels, the words
/// and Triple T (his own picture, drawn over it) are what is sharp, and the
/// hall's lamps and strips are soft discs behind them. Only the title's
/// picture: a match is never blurred, nor a pose (`--pose`, no title).
/// Where the frame has its post chain and the room for another pass: never
/// WebGL2 (Bevy's depth of field reads the depth buffer, which its GL
/// can't), nor a rung without bloom, nor the lite frame.
fn backdrop_focus(
    mut commands: Commands,
    tier: Res<crate::look::quality::Tier>,
    in_match: Res<InMatch>,
    title: Query<(), With<TitleRoot>>,
    window: Query<&Window, With<PrimaryWindow>>,
    cams: Query<(Entity, Has<BackdropFocus>, Has<DepthOfField>), With<crate::look::rig::EyeCam>>,
) {
    let want = !in_match.0
        && !title.is_empty()
        && !crate::look::gpu::WEBGL2
        && tier.gfx.bloom != crate::look::quality::Glow::Off
        && !tier.lite();
    for (cam, ours, lens) in &cams {
        if want && !lens {
            let h = window.single().map_or(1080.0, |w| w.physical_height() as f32);
            commands.entity(cam).insert((
                BackdropFocus,
                DepthOfField {
                    // Bevy's bokeh doesn't work on WebGPU; its gaussian does
                    // (`film::lens`).
                    mode: if crate::look::gpu::api() == "webgpu" {
                        DepthOfFieldMode::Gaussian
                    } else {
                        DepthOfFieldMode::Bokeh
                    },
                    focal_distance: FOCUS_M,
                    aperture_f_stops: FOCUS_F_STOPS,
                    max_circle_of_confusion_diameter: FOCUS_BLUR_PX * h / 1080.0,
                    max_depth: crate::look::rig::FAR_M,
                    ..default()
                },
            ));
        } else if !want && ours {
            commands.entity(cam).remove::<(BackdropFocus, DepthOfField)>();
        }
    }
}

/// Off a match, the camera drifts over the backdrop: Gates' 70 s push,
/// eased, one way and back.
fn fly(in_match: Res<InMatch>, time: Res<Time>, mut cam: Query<&mut Transform, With<crate::Eye>>) {
    if in_match.0 {
        return;
    }
    let Ok(mut t) = cam.single_mut() else {
        return;
    };
    let u = (time.elapsed_secs() % (2.0 * DRIFT_S)) / DRIFT_S;
    let u = if u > 1.0 { 2.0 - u } else { u };
    let e = u * u * (3.0 - 2.0 * u) * 2.0 - 1.0;
    let fwd = (SHOT_LOOK - SHOT_EYE).normalize();
    let side = fwd.cross(Vec3::Y).normalize();
    let eye = SHOT_EYE + side * (SWAY * e) + Vec3::Y * (0.4 * e);
    *t = Transform::from_translation(eye).looking_at(SHOT_LOOK + side * (0.3 * SWAY * e), Vec3::Y);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The next match comes by itself, but not over a menu or a kill of theirs
    /// that somebody is busy with, whatever the server says.
    #[test]
    fn the_next_match_waits_for_whoever_is_busy() {
        let on = Screen::Playing;
        assert!(!due(on, false, 3.0, false));
        assert!(due(on, false, 0.0, false) && due(on, false, 3.0, true));
        assert!(!due(on, true, -20.0, true));
        assert!(!due(Screen::Paused, false, -20.0, true));
        let mut t = crate::touch::Touch::default();
        let held = |t: &crate::touch::Touch| crate::moments::held_line(t, "next match");
        assert_eq!(held(&t), "ENTER  next match");
        assert_eq!(next_line(2.2, &t, None), "Next match in 3  -  Enter: now  -  Esc: menu");
        t.on = true;
        assert_eq!(held(&t), "TAP HERE  next match");
        t.on = false;
        t.pad.on = true;
        assert_eq!(held(&t), "A  next match");
    }
}
