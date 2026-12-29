//! What a newcomer is told: which side they are on, what wins, which keys to
//! press, and that a page's match wants a click before any of them works.
//!
//! - **The side and the goal**, in one line each, made from the match's own
//!   rules ([`side`], [`goal`]) and never from its mode's number: a mode made
//!   of old rules says the right thing the day it is added. On the match's
//!   loading screen ([`brief`]), and over the HUD's first seconds of play
//!   ([`banner`]).
//! - **The keys** ([`keys`]), the player's own binds or the touch buttons,
//!   on the same loading screen.
//! - **CLICK TO PLAY** ([`click`]). A page's match counts down and starts
//!   with the mouse free, and no key plays till a click takes it
//!   (`crate::grab`). Said over the match for as long as that is so.
//!
//! The things people miss are told one at a time later on (`hints.rs`).
//! Read from the session, the binds and the window; nothing is decided here.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::ui::FocusPolicy;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use client_net::session::Session;
use sim::world::{Phase, Rules};

use crate::binds::{Action, Binds};
use crate::front::{InMatch, LinkGen};
use crate::hud::{self, HudRoot, HudState};
use crate::loading::Cover;
use crate::touch::Touch;
use crate::{ui, LinkRes, Screen};

/// The least a line meant to be read is drawn at, logical px: the UI shrinks
/// with the window (`ui.rs`), to half on a phone, and its small type with it.
const LEAST_PX: f32 = 11.0;
/// The side and the goal on the loading screen, and a key's cap and word.
const SIDE_PX: f32 = 40.0;
const GOAL_PX: f32 = 18.0;
const KEY_PX: f32 = 13.0;
/// Between the keys' two columns.
const COLUMNS_GAP: f32 = 54.0;
/// The banner: how far down the screen (a share: under the shield and a
/// phone's MENU, over the countdown's line), its two lines, how long it
/// stays once we are playing and how long it takes to go, seconds.
const BANNER_TOP_PCT: f32 = 21.0;
const BANNER_SIDE_PX: f32 = 30.0;
const BANNER_GOAL_PX: f32 = 16.0;
const BANNER_TIP_PX: f32 = 14.0;
pub const BANNER_S: f32 = 6.0;
const BANNER_FADE_S: f32 = 0.8;
/// CLICK TO PLAY: its type, the band behind it, and its place: over the HUD,
/// the board and the touch controls, under the loading screen and the menus.
const CLICK_PX: f32 = 66.0;
const CLICK_BAND: Color = Color::srgba(0.03, 0.03, 0.035, 0.74);
const CLICK_Z: i32 = 3;

/// `px`, or what it takes to be read in a window whose UI is drawn at `ui`.
pub fn legible(px: f32, ui: f32) -> f32 {
    px.max(LEAST_PX / ui.max(0.1))
}

/// Whose hands are on the match.
#[derive(SystemParam)]
pub struct Hands<'w> {
    binds: Res<'w, Binds>,
    touch: Res<'w, Touch>,
    auto: Res<'w, crate::Autoplay>,
}

impl Hands<'_> {
    /// Whether the mouse must be taken before a page's match plays at all.
    /// A finger or a pad needs none, nor the autopilot. The one place that
    /// says so: another way to play is a line here.
    pub fn mouse_needed(&self) -> bool {
        !self.thumbs() && !self.pad() && !self.autopilot()
    }

    /// Fingers play: what they press is on the glass, not on a keyboard.
    pub fn thumbs(&self) -> bool {
        self.touch.on
    }

    /// A pad plays (`sticks.rs`).
    pub fn pad(&self) -> bool {
        self.touch.pad.on
    }

    /// The autopilot plays, not a person.
    pub fn autopilot(&self) -> bool {
        self.auto.on
    }

    /// What opens the Esc menu; nothing to press on glass but its button.
    pub fn menu(&self) -> Option<&'static str> {
        match (self.thumbs(), self.pad()) {
            (true, _) => None,
            (_, true) => Some(self.touch.pad.menu()),
            _ => Some("Esc"),
        }
    }

    /// What `a`'s control is called where we play.
    pub fn key(&self, a: Action) -> &'static str {
        crate::touch::key(&self.binds, &self.touch, a)
    }
}

/// Who we are in the match: our side in its colour, or that there are none.
pub fn side(r: &Rules, team: u8) -> (String, Color) {
    if r.teams {
        (format!("YOU ARE {}", hud::side_name(team)), hud::side_color(team))
    } else if r.seats == 2 {
        ("ONE ON ONE".into(), ui::TITLE)
    } else {
        ("EVERYONE FOR THEMSELVES".into(), ui::TITLE)
    }
}

/// What wins it, and how long it can last.
pub fn goal(r: &Rules) -> String {
    let who = if r.teams { "First side" } else { "First" };
    // A private match may have no limit (`proto::party::SCORE_LIMITS`): the
    // clock decides it.
    let most = r.score_limit == i32::MAX;
    let what = if r.siege {
        format!(
            "Stand in their rings to break {} generators, then the core",
            sim::consts::SIEGE_GENS
        )
    } else if r.gun_game {
        format!("First to kill with all {} guns", r.score_limit)
    } else if r.ctf && most {
        "Bring their flag to yours, the most times".into()
    } else if r.ctf {
        format!("Bring their flag to yours \u{b7} {who} to {}", r.score_limit)
    } else if most {
        "The most kills".into()
    } else {
        format!("{who} to {}", counted(r.score_limit as u32, "kill"))
    };
    match r.time_limit_ms {
        0 => format!("{what} \u{b7} No clock"),
        ms => format!("{what} \u{b7} {}", span(ms)),
    }
}

/// How it is won, where that isn't plain from the goal: a line of its own.
pub fn tip(r: &Rules) -> Option<&'static str> {
    r.siege
        .then_some("Generators shoot back: go in behind your minions, play your cards")
}

/// What settles it if the clock ends it level, where something does
/// (`World::end`).
pub fn level(r: &Rules) -> Option<&'static str> {
    (r.siege && r.time_limit_ms > 0)
        .then_some("Level on generators at the end? The side that spent more time breaking rings wins")
}

fn counted(n: u32, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// A clock in words: whole minutes, or a test's few seconds.
fn span(ms: u32) -> String {
    let s = ms / 1000;
    match (s / 60, s % 60) {
        (0, s) => counted(s, "second"),
        (m, 0) => counted(m, "minute"),
        (m, s) => format!("{m}:{s:02}"),
    }
}

/// A line of the keys: what to press (several for one thing: the four that
/// walk), and what it does.
pub type KeyLine = (Vec<&'static str>, &'static str);

/// The keys that matter, `key` naming each action's. `thumbs`: on a
/// touchscreen, where the buttons say their own names, only what a word on
/// a button doesn't tell. `pad`: a stick walks and the other one looks.
/// `cards`: the match deals them (Siege); on glass they are the buttons.
pub fn keys(key: impl Fn(Action) -> &'static str, thumbs: bool, pad: bool, cards: bool) -> Vec<KeyLine> {
    use Action as A;
    let one = |a: A, what: &'static str| (vec![key(a)], what);
    if thumbs {
        return vec![
            (vec!["LEFT THUMB"], "Move"),
            (vec!["RIGHT THUMB"], "Look"),
            one(A::Fire, "Hold, and drag to aim"),
            one(A::Zoom, "Zoom in and out"),
            one(A::Grenade, "Throw a grenade"),
            one(A::Melee, "Hit them up close"),
            one(A::Swap, "Change weapon"),
            one(A::Use, "Pick up, get in"),
        ];
    }
    let (walk, look) = if pad {
        (vec!["LEFT STICK"], "RIGHT STICK")
    } else {
        (
            vec![key(A::Forward), key(A::Left), key(A::Back), key(A::Right)],
            "MOUSE",
        )
    };
    let mut lines = vec![
        (walk, "Move"),
        (vec![look], "Look"),
        one(A::Fire, "Fire"),
        one(A::Zoom, "Zoom"),
        one(A::Jump, "Jump"),
        one(A::Crouch, "Crouch"),
        one(A::Grenade, "Throw a grenade"),
        one(A::Melee, "Melee"),
        one(A::Swap, "Change weapon"),
        one(A::Use, "Pick up, get in"),
    ];
    if cards {
        lines.push((vec![key(A::PickA), key(A::PickB)], "Take a card you are dealt"));
        lines.push((vec![key(A::CardA), key(A::CardB)], "Play your cards"));
    }
    lines
}

/// A key's cap, `(ground, edge, ink)`, in a UI drawn at `scale`: its edge a
/// whole pixel however small that is.
pub fn cap(word: &str, px: f32, scale: f32, (ground, edge, ink): (Color, Color, Color)) -> impl Bundle {
    (
        Node {
            min_width: Val::Px(px * 1.9),
            padding: UiRect::axes(Val::Px(px * 0.5), Val::Px(px * 0.16)),
            justify_content: JustifyContent::Center,
            border: UiRect::all(Val::Px((1.0 / scale.max(0.1)).max(1.0))),
            border_radius: BorderRadius::all(Val::Px(3.0)),
            flex_shrink: 0.0,
            ..default()
        },
        BackgroundColor(ground),
        BorderColor::all(edge),
        children![ui::strong(word.to_string(), px, ink)],
    )
}

/// The match's loading screen (`loading.rs`): the side, the goal and the
/// keys, for a UI drawn at `scale`. Someone watching has no side and no keys.
pub fn brief(p: &mut ChildSpawnerCommands, s: &Session, hands: &Hands, scale: f32) {
    let r = &s.core.rules;
    if !s.watch {
        let (line, ink) = side(r, s.core.team);
        p.spawn((
            Text::new(line),
            ui::display(SIDE_PX),
            TextColor(ink),
            Node {
                margin: UiRect::top(Val::Px(16.0)),
                ..default()
            },
        ));
    }
    p.spawn(ui::strong(goal(r), legible(GOAL_PX, scale), ui::TEXT_COLOR));
    for t in [tip(r), level(r)].into_iter().flatten() {
        p.spawn(ui::strong(t, legible(KEY_PX, scale), ui::DIM));
    }
    if s.watch {
        return;
    }
    let lines = keys(|a| hands.key(a), hands.thumbs(), hands.pad(), r.siege);
    let px = legible(KEY_PX, scale);
    let half = lines.len().div_ceil(2);
    p.spawn(Node {
        column_gap: Val::Px(COLUMNS_GAP),
        margin: UiRect::vertical(Val::Px(12.0)),
        ..default()
    })
    .with_children(|c| {
        for column in lines.chunks(half) {
            // A grid, so the caps end in line whatever is bound.
            c.spawn(Node {
                display: Display::Grid,
                grid_template_columns: vec![GridTrack::auto(), GridTrack::auto()],
                align_items: AlignItems::Center,
                column_gap: Val::Px(12.0),
                row_gap: Val::Px(6.0),
                ..default()
            })
            .with_children(|g| {
                for (caps, what) in column {
                    g.spawn(Node {
                        justify_self: JustifySelf::End,
                        column_gap: Val::Px(4.0),
                        ..default()
                    })
                    .with_children(|r| {
                        for k in caps {
                            r.spawn(cap(k, px, scale, (ui::ROW_IDLE, ui::RULE_HI, ui::TITLE)));
                        }
                    });
                    g.spawn(ui::strong(*what, px, ui::DIM));
                }
            });
        }
    });
}

/// The banner over the HUD, and its lines (0 the side, 1 the goal, 2 the
/// tip, if there is one).
#[derive(Component)]
pub struct Banner;
#[derive(Component)]
pub struct BannerText(u8);

/// CLICK TO PLAY's root.
#[derive(Component)]
pub struct ClickRoot;

/// After the HUD is built: the banner on it, and CLICK TO PLAY over it all.
pub fn setup(mut commands: Commands, root: Query<Entity, With<HudRoot>>) {
    let Ok(root) = root.single() else {
        return;
    };
    commands.spawn((
        ChildOf(root),
        Banner,
        Node {
            position_type: PositionType::Absolute,
            width: Val::Percent(100.0),
            top: Val::Percent(BANNER_TOP_PCT),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            ..default()
        },
        crate::scores::band(0.0),
        Visibility::Hidden,
        children![
            (
                BannerText(0),
                Text::new(""),
                ui::display(BANNER_SIDE_PX),
                TextColor(ui::TITLE),
                hud::SHADOW,
            ),
            (
                BannerText(1),
                Text::new(""),
                ui::bold(BANNER_GOAL_PX),
                TextColor(ui::TITLE),
                hud::SHADOW,
            ),
            (
                BannerText(2),
                Text::new(""),
                ui::bold(BANNER_TIP_PX),
                TextColor(ui::TITLE),
                hud::SHADOW,
            ),
        ],
    ));
    commands.spawn((
        ClickRoot,
        Node {
            position_type: PositionType::Absolute,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
        GlobalZIndex(CLICK_Z),
        // The click it asks for is the match's (`crate::grab`), not its own.
        FocusPolicy::Pass,
        Visibility::Hidden,
        children![(
            Node {
                width: Val::Percent(100.0),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                padding: UiRect::vertical(Val::Px(16.0)),
                border: UiRect::vertical(Val::Px(1.0)),
                ..default()
            },
            BackgroundColor(CLICK_BAND),
            BorderColor::all(ui::RULE_HI),
            FocusPolicy::Pass,
            children![
                (
                    Text::new("CLICK TO PLAY"),
                    ui::display(CLICK_PX),
                    TextColor(ui::MARK),
                    ui::TEXT_SHADOW,
                ),
                ui::strong("The mouse turns you \u{b7} Esc frees it", 20.0, ui::TEXT_COLOR),
            ],
        )],
    ));
}

/// The match we have a seat in (its link and welcome), and since when we
/// have been playing it on screen, seconds. None of a film's, a picture's
/// stand-in's or a match we only watch.
#[derive(Resource, Default)]
pub struct Seat {
    pub of: Option<(u32, u32)>,
    pub since: Option<f32>,
}

/// [`Seat`] as it is this frame, for the banner and the hints.
pub fn seat(
    link: NonSend<LinkRes>,
    gen: Option<Res<LinkGen>>,
    (in_match, st): (Option<Res<InMatch>>, Res<HudState>),
    time: Res<Time>,
    cover: Res<Cover>,
    mut seat: ResMut<Seat>,
) {
    let s = link.0.session();
    // The server's goodbye and a dead line have words of their own.
    let gone = st.ended || link.0.closed();
    let on = s.ready && !s.watch && !s.awaited && !gone && in_match.is_some_and(|m| m.0);
    let of = gen.filter(|_| on).map(|g| (g.0, s.welcomes));
    if seat.of != of {
        *seat = Seat { of, since: None };
    }
    if of.is_some() && seat.since.is_none() && !cover.up && s.core.phase() == Phase::Playing {
        seat.since = Some(time.elapsed_secs());
    }
}

/// The side and the goal over the HUD: from when the match is seen, through
/// its countdown and the first seconds of play. `was`: the match it was last
/// written for, and how solid it was last drawn.
#[allow(clippy::type_complexity)]
pub fn banner(
    link: NonSend<LinkRes>,
    seat: Res<Seat>,
    (time, scale): (Res<Time>, Res<UiScale>),
    mut was: Local<(Option<(u32, u32)>, f32)>,
    mut root: Query<(&mut Visibility, &mut BackgroundGradient), With<Banner>>,
    mut texts: Query<(
        &BannerText,
        &mut Text,
        &mut TextFont,
        &mut TextColor,
        &mut TextShadow,
        &mut Node,
    )>,
) {
    let Ok((mut vis, mut band)) = root.single_mut() else {
        return;
    };
    let core = &link.0.session().core;
    let left = seat.since.map_or(BANNER_S, |at| BANNER_S - (time.elapsed_secs() - at));
    // Dead, the card says who by (`scores.rs`); over, the end's own words.
    let on = seat.of.is_some()
        && left > 0.0
        && match core.phase() {
            Phase::Countdown => true,
            Phase::Playing => core.own().0.alive,
            Phase::Over => false,
        };
    vis.set_if_neq(if on { Visibility::Inherited } else { Visibility::Hidden });
    let a = (left / BANNER_FADE_S).min(1.0);
    if !on || *was == (seat.of, a) {
        return;
    }
    let fresh = was.0 != seat.of;
    *was = (seat.of, a);
    *band = crate::scores::band(a);
    let (line, ink) = side(&core.rules, core.team);
    let tip = tip(&core.rules);
    for (which, mut t, mut font, mut c, mut shadow, mut node) in &mut texts {
        let ink = if which.0 == 0 { ink } else { ui::TITLE };
        c.0 = ink.with_alpha(ink.alpha() * a);
        shadow.color = hud::SHADOW.color.with_alpha(hud::SHADOW.color.alpha() * a);
        if !fresh {
            continue;
        }
        match which.0 {
            0 => t.0.clone_from(&line),
            1 => {
                t.0 = goal(&core.rules);
                font.font_size = legible(BANNER_GOAL_PX, scale.0);
            }
            _ => {
                t.0 = tip.unwrap_or_default().into();
                font.font_size = legible(BANNER_TIP_PX, scale.0);
                node.display = if tip.is_some() { Display::Flex } else { Display::None };
            }
        }
    }
}

/// CLICK TO PLAY, for as long as a page's match waits for its mouse: a seat
/// in it, on screen, nothing over it, and nobody playing it another way. It
/// goes at the click; a lock the browser refused brings it back
/// (`pointer::follow`). The desktop takes the mouse by itself
/// (`front::poll`): there it is up only for a picture (`Opts::click`).
#[allow(clippy::too_many_arguments)]
pub fn click(
    link: NonSend<LinkRes>,
    hands: Hands,
    seat: Res<Seat>,
    (opts, cover): (Res<crate::Opts>, Res<Cover>),
    screen: Res<State<Screen>>,
    cursor: Query<&CursorOptions, With<PrimaryWindow>>,
    mut root: Query<&mut Visibility, With<ClickRoot>>,
) {
    let Ok(mut vis) = root.single_mut() else {
        return;
    };
    let seen = seat.of.is_some() && !cover.up && *screen.get() == Screen::Playing;
    // The end's report has the screen.
    let over = link.0.session().core.phase() == Phase::Over;
    let free = cursor.single().is_ok_and(|c| c.grab_mode == CursorGrabMode::None);
    let waits = cfg!(target_arch = "wasm32") && free && hands.mouse_needed();
    vis.set_if_neq(if seen && !over && (waits || opts.click) {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each match says what wins it from its rules alone, its own score and
    /// clock in the words.
    #[test]
    fn the_goal_is_the_rules_own() {
        assert_eq!(goal(&Rules::big_team()), "First side to 50 kills \u{b7} 15 minutes");
        assert_eq!(goal(&Rules::ffa()), "First to 25 kills \u{b7} 10 minutes");
        assert_eq!(goal(&Rules::duel()), "First to 15 kills \u{b7} 10 minutes");
        assert_eq!(
            goal(&Rules::gun_game()),
            "First to kill with all 7 guns \u{b7} 10 minutes"
        );
        assert_eq!(
            goal(&Rules::ctf()),
            "Bring their flag to yours \u{b7} First side to 3 \u{b7} 15 minutes"
        );
        assert_eq!(
            goal(&Rules::siege()),
            "Stand in their rings to break 3 generators, then the core \u{b7} 25 minutes"
        );
        // Sides without flags at any size, as a mode not made yet would be.
        let four = Rules {
            seats: 8,
            score_limit: 1,
            time_limit_ms: 60_000,
            ..Rules::big_team()
        };
        assert_eq!(goal(&four), "First side to 1 kill \u{b7} 1 minute");
    }

    /// A private match may take the limit or the clock off, and a test's
    /// clock is seconds.
    #[test]
    fn a_match_with_no_limit_says_so() {
        let open = Rules {
            score_limit: i32::MAX,
            ..Rules::ffa()
        };
        assert_eq!(goal(&open), "The most kills \u{b7} 10 minutes");
        let no_clock = Rules {
            time_limit_ms: 0,
            ..Rules::ffa()
        };
        assert_eq!(goal(&no_clock), "First to 25 kills \u{b7} No clock");
        assert_eq!((span(30_000), span(90_000)), ("30 seconds".into(), "1:30".into()));
    }

    #[test]
    fn the_side_is_ours_or_there_are_none() {
        assert_eq!(side(&Rules::big_team(), 0).0, "YOU ARE RED");
        assert_eq!(side(&Rules::ctf(), 1).0, "YOU ARE BLUE");
        assert_ne!(side(&Rules::ctf(), 0).1, side(&Rules::ctf(), 1).1);
        assert_eq!(side(&Rules::duel(), 1).0, "ONE ON ONE");
        assert_eq!(side(&Rules::gun_game(), 1).0, "EVERYONE FOR THEMSELVES");
    }

    /// The keys are the player's own binds; on a touchscreen, the buttons'
    /// words, and none of a keyboard's.
    #[test]
    fn the_keys_are_the_players_own() {
        let mut b = Binds::default();
        b.set(Action::Grenade, 0, crate::binds::Bind::from_token("KeyH"));
        let mut t = Touch::default();
        let on_keys = keys(|a| crate::touch::key(&b, &t, a), false, false, false);
        let siege = keys(|a| crate::touch::key(&b, &t, a), false, false, true);
        assert_eq!(siege[..on_keys.len()], on_keys);
        assert_eq!(siege.len(), on_keys.len() + 2, "its cards' keys, to take and to play");
        assert_eq!(on_keys[0].0, ["W", "A", "S", "D"]);
        let throw = on_keys.iter().find(|l| l.1 == "Throw a grenade").unwrap();
        assert_eq!(throw.0, ["H"]);
        t.pad.on = true;
        let on_pad = keys(|a| crate::touch::key(&b, &t, a), false, true, false);
        assert_eq!((&on_pad[0].0[..], on_pad[0].1), (&["LEFT STICK"][..], "Move"));
        assert!(on_pad.iter().any(|l| l.0 == ["RT"]) && !on_pad.iter().any(|l| l.0 == ["MOUSE"]));
        t.pad.on = false;
        t.on = true;
        let on_glass = keys(|a| crate::touch::key(&b, &t, a), true, false, true);
        assert!(on_glass.iter().all(|l| l.0.len() == 1));
        assert!(on_glass.iter().any(|l| l.0 == ["SWAP"]));
        assert!(!on_glass.iter().any(|l| l.0 == ["W"] || l.0 == ["H"]));
    }

    #[test]
    fn small_type_is_kept_legible_in_a_small_window() {
        assert_eq!(legible(13.0, 1.0), 13.0);
        assert_eq!(legible(13.0, 0.5) * 0.5, LEAST_PX);
    }
}
