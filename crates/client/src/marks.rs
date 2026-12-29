//! Siege on the screen, for whoever never played it and has no sound: a mark
//! over each ring in the world, the strip of both sides' rings, the bar of
//! the ring we stand in, and the banner that says what has just changed.
//! All of it off [`Siege`] (`siege.rs`), which every client is told the
//! same of, so nothing here gives anyone away.
//!
//! A ring is the same badge everywhere: a disc for a generator, its letter
//! in it; a diamond for a core. In its side's colour, its overload a white
//! arc filling round it; a shield for a core nobody can touch yet, a cross on
//! one that is broken. It beats while its enemy is in it.
//!
//! - **The marks** ([`marks`]) are small and see-through, and fainter still
//!   by the crosshair. The ones to go to now are big and named: ours under
//!   attack (DEFEND) and one of theirs (BREAK, [`push_at`]). Those stay at
//!   the screen's side with an arrow when they are out of view; the rest
//!   are just not drawn.
//! - **The strip** ([`strip`]) heads the feed.
//! - **The ring's bar** ([`bar`]) is over the cards while we stand in one,
//!   and says what to do in it ([`ring_says`]).
//! - **The banner** ([`banner`]) is one line at a time, the urgent first
//!   ([`Herald`]).

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::window::PrimaryWindow;
use sim::bot::PUSH_ORDER;
use sim::consts::{SIEGE_GENS, SIEGE_NODES, TICK_HZ};
use sim::world::{Phase, World, NODE_CONTESTED, NODE_FALLING, NODE_RISING};
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};

use crate::hud::{self, HudRoot, HudState, INK, SHADOW};
use crate::siege::{self, Cue, Ring, Siege};
use crate::visor::TagRoot;
use crate::words::legible;
use crate::{ui, Eye, LinkRes};

/// A letter's type, px, on the strip, on a quiet mark and on one to go to;
/// a badge is this many letters wide.
const STRIP_PX: f32 = 13.0;
const MARK_PX: f32 = 12.0;
const BIG_PX: f32 = 19.0;
const BADGE: f32 = 1.8;
/// The arc round a badge, and a diamond's side, shares of its width.
const ARC: f32 = 0.13;
const DIAMOND: f32 = 0.76;
/// A mark's metres, and its word, shares of its letter.
const DIST: f32 = 0.92;
const WORD: f32 = 0.8;
/// How far over its ring's foot a mark is, metres: a generator, a core.
const OVER_M: (f32, f32) = (4.6, 6.6);
/// How solid a mark is: quiet, and one to go to; and the least either is by
/// the crosshair, shares of it, from within `NEAR` of the middle of the
/// screen to `FAR` (of half its height).
const QUIET_A: f32 = 0.62;
const BIG_A: f32 = 0.96;
const NEAR_A: (f32, f32) = (0.22, 0.5);
const NEAR: f32 = 0.09;
const FAR: f32 = 0.34;
/// A mark behind one that matters more fades as they meet, from this far to
/// this near, the same shares.
const CROWD: (f32, f32) = (0.27, 0.13);
/// A broken ring's mark stays this long, and how solid, seconds.
const BROKEN_S: f32 = 5.0;
const BROKEN_A: f32 = 0.45;
/// Where a mark to go to is held, NDC: no further left or right than `x`, nor
/// lower or higher than `y`, and at `side` up where it waits out of view.
#[derive(Clone, Copy)]
struct Hold {
    x: (f32, f32),
    y: (f32, f32),
    side: f32,
}
/// Off the feed, the banner and the cards; on a touchscreen off its buttons
/// too, all of them to the right.
const HOLD: Hold = Hold {
    x: (-0.86, 0.86),
    y: (-0.4, 0.26),
    side: 0.06,
};
const HOLD_TOUCH: Hold = Hold {
    x: (-0.6, 0.36),
    y: (-0.3, 0.22),
    side: 0.22,
};
/// Two marks to go to keep this far apart, across and down.
const APART: Vec2 = Vec2::new(0.16, 0.26);
/// Where a line across the screen is, NDC up from a mark's foot: the opening
/// banner (`words::Banner`) or ours. While one is up no quiet mark is there.
const BAND: (f32, f32) = (0.22, 0.6);
/// A mark moves when it has moved this much, percent of the screen.
const MOVE: f32 = 0.02;
/// Solidity is drawn in this many steps, and an arc in the wire's.
const SOLID: f32 = 20.0;
/// A badge under attack beats this often a second, this much bigger.
const BEAT_HZ: f32 = 1.6;
const BEAT: f32 = 0.16;

/// The badge's colours: its arc filled and not, a broken one's disc.
const ARC_LIT: Color = Color::srgb(1.0, 0.98, 0.9);
const ARC_DARK: Color = Color::srgba(0.02, 0.04, 0.08, 0.78);
const DEAD: Color = Color::srgba(0.16, 0.18, 0.22, 0.85);
/// What goes well, and what doesn't.
const GOOD: Color = Color::srgb(0.62, 0.95, 0.66);
const ALARM: Color = Color::srgb(1.0, 0.5, 0.36);

/// The ring's bar: its width, its height, its type, and how far up from the
/// bottom its foot is: over the two cards held (`cards.rs`), or a
/// touchscreen's scores. An offer open leaves no room under the crosshair but
/// the kill line's and the prompt's: then it is this far over the middle.
const BAR_W: f32 = 330.0;
const BAR_H: f32 = 9.0;
const BAR_PX: f32 = 15.0;
const BAR_UP_PX: f32 = 150.0;
const BAR_TOUCH_PX: f32 = 152.0;
const BAR_OVER_PX: f32 = 76.0;
/// It comes down once an offer has slid away, seconds after it closed.
const OFFER_GOES_S: f32 = 0.35;
/// Its height in all: what a hint keeps clear of (`hints.rs`).
const BAR_ROOM_PX: f32 = 52.0;
/// The least time a pace is told by, seconds ([`Pace`]).
const PACE_S: f32 = 0.45;
/// A ring is shooting us for this long after a needle of its hit, seconds.
const NEEDLED_S: f32 = 1.2;

/// The banner: how far down the screen (a share), or from its top while
/// the death card is under it; its type; how long one stays, its last fade
/// and how soon a more urgent one takes its place, seconds.
const BANNER_TOP_PCT: f32 = 20.5;
const BANNER_DEAD_PX: f32 = 8.0;
const BANNER_PX: f32 = 25.0;
const BANNER_S: f32 = 3.4;
const BANNER_FADE_S: f32 = 0.5;
const BANNER_LEAST_S: f32 = 0.9;
/// One that waited longer than this is old news, seconds.
const STALE_S: f32 = 8.0;

// ---- what is said: the pure half ----

/// The ring of theirs to go to: the one we stand in, the one our side is on
/// (the furthest gone), or where our minions walk and our bots go: the
/// first standing in the side's own order ([`PUSH_ORDER`]), their core after
/// the last, in sudden death too (`sim::bot::push_target`).
pub fn push_at(s: &Siege) -> Option<usize> {
    let open = || s.standing(false).filter(|(_, r)| !r.shielded);
    let most = |a: &(usize, &Ring), b: &(usize, &Ring)| a.1.load.total_cmp(&b.1.load).then(b.0.cmp(&a.0));
    let us = s.team as usize & 1;
    let theirs = (us ^ 1) * (SIEGE_GENS + 1);
    open()
        .find(|(_, r)| r.here)
        .or_else(|| open().filter(|(_, r)| r.attacked()).max_by(most))
        .map(|(n, _)| n)
        .or_else(|| {
            let order = PUSH_ORDER[us].iter().copied().chain([SIEGE_GENS]);
            order
                .map(|k| theirs + k)
                .find(|&n| !s.rings[n].broken && !s.rings[n].shielded)
        })
}

/// The word over a mark to go to now; none for the quiet ones.
fn call(s: &Siege, n: usize, push: Option<usize>) -> Option<&'static str> {
    let r = &s.rings[n];
    if r.broken || r.shielded {
        None
    } else if r.ours && (r.attacked() || r.core) {
        Some("DEFEND")
    } else if r.core && !r.ours {
        // Open: in sudden death beside the generator our side is after.
        Some("BREAK TO WIN")
    } else if push == Some(n) {
        Some("BREAK")
    } else {
        None
    }
}

/// Generators a side has standing.
fn left(s: &Siege, ours: bool) -> usize {
    s.standing(ours).filter(|(_, r)| !r.core).count()
}

/// How a line is meant: its colour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Plain,
    Good,
    Alarm,
    Gold,
}

impl Tone {
    fn ink(self) -> Color {
        match self {
            Tone::Plain => INK,
            Tone::Good => GOOD,
            Tone::Alarm => ALARM,
            Tone::Gold => ui::GOLD,
        }
    }
}

/// What the bar says of ring `n`, which we stand in: what goes on and what
/// to do. `secs`: until it is full, or empty again, at the pace it goes.
/// `shot`: it is shooting us, whom it would let be for a minion: alone in
/// it, we are dead before it is broken.
pub fn ring_says(s: &Siege, n: usize, secs: Option<u32>, shot: bool) -> (String, Tone) {
    let r = &s.rings[n];
    let what = siege::name(n);
    let and = |line: String| secs.map_or(line.clone(), |t| format!("{line}: {t}s LEFT"));
    if r.shielded {
        let k = left(s, r.ours);
        return if r.ours {
            ("YOUR CORE IS SHIELDED: GUARD YOUR GENERATORS".into(), Tone::Plain)
        } else {
            (format!("BREAK THEIR GENERATORS FIRST: {k} LEFT"), Tone::Alarm)
        };
    }
    match (r.ours, r.held) {
        (false, NODE_CONTESTED) => ("HELD BY A DEFENDER: CLEAR THE RING".into(), Tone::Alarm),
        (false, NODE_RISING) if shot => (and("IT IS SHOOTING YOU, BRING YOUR MINIONS".into()), Tone::Alarm),
        (false, NODE_RISING) => (and(format!("BREAKING THEIR {what}")), Tone::Good),
        (false, _) => (format!("STAY IN THE RING TO BREAK THEIR {what}"), Tone::Plain),
        (true, NODE_CONTESTED) => ("YOU ARE HOLDING IT: CLEAR THE RING".into(), Tone::Alarm),
        (true, NODE_RISING) => (and(format!("YOUR {what} IS BREAKING")), Tone::Alarm),
        (true, NODE_FALLING) => (and("WINDING IT BACK".into()), Tone::Good),
        (true, _) => (format!("YOUR {what} IS SAFE"), Tone::Plain),
    }
}

/// What the banner says of a change; none for the feed's alone.
pub fn cue_says(s: &Siege, cue: Cue) -> Option<(String, Tone)> {
    let whose = |ours: bool| if ours { "YOUR" } else { "THEIR" };
    Some(match cue {
        Cue::Attacked(n) => {
            let r = s.rings[n as usize & 7];
            if !r.ours {
                return None;
            }
            (format!("YOUR {} IS UNDER ATTACK", siege::name(n as usize)), Tone::Alarm)
        }
        Cue::Broken(n) => {
            let r = s.rings[n as usize & 7];
            // The last of them lays the core open, which says more, but in
            // sudden death (it is open); a core ends the match.
            let k = left(s, r.ours);
            if r.core || (k == 0 && !s.sudden) {
                return None;
            }
            let (more, tone) = if r.ours {
                ("LEFT", Tone::Alarm)
            } else {
                ("TO GO", Tone::Good)
            };
            let line = format!("{} {} IS DOWN  ({k} {more})", whose(r.ours), siege::name(n as usize));
            (line, tone)
        }
        Cue::Open(n) if s.rings[n as usize & 7].ours => ("YOUR CORE IS OPEN: DEFEND IT".into(), Tone::Alarm),
        Cue::Open(_) => ("THEIR CORE IS OPEN: BREAK IT TO WIN".into(), Tone::Good),
        Cue::Sudden => ("SUDDEN DEATH: BREAK THEIR CORE TO WIN".into(), Tone::Gold),
    })
}

/// How the match ended, for the report, after "Your side wins" and the rest:
/// the core, or the clock and the generators. `won`: our side did, or
/// neither.
pub fn ended(snap: &proto::Snapshot, team: u8, won: Option<bool>) -> String {
    let down = |side: u8| {
        let first = side as usize * (SIEGE_GENS + 1);
        let of = snap.nodes().get(first..=first + SIEGE_GENS).unwrap_or_default();
        let gens = of.iter().take(SIEGE_GENS).filter(|n| n.broken).count();
        (gens, of.last().is_some_and(|c| c.broken))
    };
    let us = team & 1;
    let ((lost, our_core), (broke, their_core)) = (down(us), down(us ^ 1));
    let (most, least) = (broke.max(lost), broke.min(lost));
    match won {
        Some(true) if their_core => "their core is broken".into(),
        Some(false) if our_core => "your core was broken".into(),
        None if broke == 0 => "time ran out, no generator broken".into(),
        None => format!("time ran out, level: {broke} broken each"),
        Some(_) if most > least => format!("time ran out, generators broken {most} to {least}"),
        // Level on what was broken: the side longer breaking the other's
        // rings (`World::end`), told in whole seconds.
        Some(we) => {
            let t = |s: u16| format!("{}:{:02}", s / 60, s % 60);
            let who = if we {
                "you spent longer breaking their rings"
            } else {
                "they spent longer breaking your rings"
            };
            let (a, b) = (snap.pushed[0].max(snap.pushed[1]), snap.pushed[0].min(snap.pushed[1]));
            let by = if a == b {
                "by under a second".into()
            } else {
                format!("{} to {}", t(a), t(b))
            };
            format!("level on generators, {who}, {by}")
        }
    }
}

/// How fast a ring's overload goes, told from it going: whole paces, as many
/// as count in it (`NODE_PUSHERS`).
#[derive(Default)]
pub struct Pace {
    /// The ring and what is done in it; the load last seen, and when and at
    /// what it was last measured from (a step of the wire's just come).
    of: Option<(usize, u8)>,
    load: f32,
    from: Option<(f32, f32)>,
    paces: Option<u32>,
}

impl Pace {
    /// Whole seconds till `r` is full, or empty again.
    fn secs(&mut self, n: usize, r: &Ring, now: f32) -> Option<u32> {
        if !matches!(r.held, NODE_RISING | NODE_FALLING) {
            *self = Pace::default();
            return None;
        }
        if self.of != Some((n, r.held)) {
            *self = Pace {
                of: Some((n, r.held)),
                load: r.load,
                ..default()
            };
        }
        let whole = World::node_full(n) as f32 / TICK_HZ as f32;
        if r.load != self.load {
            self.load = r.load;
            match self.from {
                None => self.from = Some((now, r.load)),
                Some((at, load)) if now - at >= PACE_S => {
                    let paces = (r.load - load).abs() * whole / (now - at);
                    self.paces = Some((paces.round() as u32).clamp(1, sim::consts::NODE_PUSHERS));
                    self.from = Some((now, r.load));
                }
                Some(_) => {}
            }
        }
        let to_go = if r.held == NODE_RISING { 1.0 - r.load } else { r.load };
        self.paces.map(|k| (to_go * whole / k as f32).ceil().max(1.0) as u32)
    }
}

/// Which change is up, since when, and those that wait.
#[derive(Default)]
struct Herald {
    up: Option<(Cue, f32)>,
    wait: Vec<(Cue, f32)>,
}

/// How much a change matters; the more goes first.
fn urgency(s: &Siege, cue: Cue) -> u8 {
    let ring = |n: u8| s.rings[n as usize & 7];
    match cue {
        Cue::Sudden => 5,
        Cue::Open(n) if ring(n).ours => 4,
        Cue::Attacked(n) if ring(n).core => 4,
        Cue::Open(_) => 3,
        Cue::Broken(_) => 2,
        Cue::Attacked(_) => 1,
    }
}

impl Herald {
    /// The change to tell now and how long it has been up. `may`: the place
    /// is free.
    fn step(&mut self, s: &Siege, now: f32, may: bool) -> Option<(Cue, f32)> {
        let told = s.cues.iter().filter(|&&c| cue_says(s, c).is_some());
        self.wait.extend(told.map(|&c| (c, now)));
        // An attack that is over by the time there is room for it is no
        // news, nor is a break that the core laid open since says better.
        self.wait.retain(|&(c, at)| {
            let over = matches!(c, Cue::Attacked(n) if !s.rings[n as usize & 7].attacked());
            now - at < STALE_S && !over && cue_says(s, c).is_some()
        });
        if self.up.is_some_and(|(_, at)| now - at >= BANNER_S) {
            self.up = None;
        }
        let next = (0..self.wait.len()).max_by_key(|&i| (urgency(s, self.wait[i].0), std::cmp::Reverse(i)));
        if let Some(i) = next.filter(|_| may) {
            let more = self
                .up
                .is_none_or(|(c, at)| now - at >= BANNER_LEAST_S && urgency(s, self.wait[i].0) > urgency(s, c));
            if more {
                self.up = Some((self.wait.remove(i).0, now));
            }
        }
        self.up.filter(|_| may).map(|(c, at)| (c, now - at))
    }
}

// ---- the badge ----

/// What a badge has in its middle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Sign {
    /// A generator's.
    #[default]
    Letter,
    /// A core's own.
    Pip,
    Shield,
    Cross,
}

/// A badge as it is to be drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Face {
    n: usize,
    sign: Sign,
    /// Its overload in the wire's steps, and how solid it is, in [`SOLID`]'s.
    load: u8,
    solid: u8,
    beats: bool,
}

impl Face {
    fn of(n: usize, r: &Ring, solid: f32) -> Face {
        let sign = if r.broken {
            Sign::Cross
        } else if r.shielded {
            Sign::Shield
        } else if r.core {
            Sign::Pip
        } else {
            Sign::Letter
        };
        Face {
            n,
            sign,
            load: if r.broken {
                0
            } else {
                (r.load * proto::NODE_LOAD_MAX as f32).round() as u8
            },
            solid: (solid * SOLID).round() as u8,
            beats: r.attacked(),
        }
    }
}

/// A badge: what it is to show (none: nothing yet), and what it last did.
#[derive(Component, Default)]
pub struct Badge {
    face: Option<Face>,
    was: Option<Face>,
}

/// A badge's parts.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Arc,
    Disc,
    Letter,
    Sign,
}

/// The signs drawn here, white, for a badge's middle and a mark's arrow.
#[derive(Resource)]
pub struct Signs {
    /// Red's and blue's, in their colours, a core's pip in the middle.
    shields: [Handle<Image>; 2],
    cross: Handle<Image>,
    pip: Handle<Image>,
    arrow: Handle<Image>,
}

/// A sign's texels a side, and how far in from a badge's edge it is, percent
/// (a shield is all of one).
const SIGN_TEX: u32 = 48;
const SIGN_IN: f32 = 17.0;

/// How much of a texel is inside, its middle `d` out of the edge.
fn cover(d: f32) -> f32 {
    (0.5 - d).clamp(0.0, 1.0)
}

/// A white picture whose alpha is where `inside` is under nought.
fn sign(inside: impl Fn(Vec2) -> f32) -> Image {
    picture(|p| Srgba::new(1.0, 1.0, 1.0, cover(inside(p))))
}

/// A core's shield in its side's colour: a dark edge, the pip on it.
fn shield(side: Srgba) -> Image {
    let edge = Srgba::rgb(0.02, 0.04, 0.08);
    picture(|p| {
        let c = edge.mix(&side, cover(shield_at(p) + 4.0));
        c.mix(&Srgba::WHITE, cover(pip_at(p * 1.2)))
            .with_alpha(cover(shield_at(p)) * 0.95)
    })
}

/// A picture off `at`, the colour at a point, texels from the middle, x
/// right and y down.
fn picture(at: impl Fn(Vec2) -> Srgba) -> Image {
    let n = SIGN_TEX as usize;
    let mut data = vec![255u8; n * n * 4];
    for (i, px) in data.chunks_exact_mut(4).enumerate() {
        let p = Vec2::new((i % n) as f32, (i / n) as f32) + 0.5 - n as f32 / 2.0;
        px.copy_from_slice(&at(p).to_u8_array());
    }
    Image::new(
        Extent3d {
            width: SIGN_TEX,
            height: SIGN_TEX,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    )
}

/// A shield, broad at its head and drawn to a point.
fn shield_at(p: Vec2) -> f32 {
    let (x, y) = (p.x.abs(), p.y);
    let side = if y < 0.0 {
        20.0
    } else {
        20.0 * (1.0 - (y / 23.0).powi(2)).max(0.0)
    };
    (x - side).max(-21.0 - y)
}

fn cross_at(p: Vec2) -> f32 {
    let q = Vec2::new(p.x + p.y, p.x - p.y).abs() * std::f32::consts::FRAC_1_SQRT_2;
    (q.max_element() - 22.0).max(q.min_element() - 3.6)
}

fn pip_at(p: Vec2) -> f32 {
    (p.x.abs() + p.y.abs() - 12.0) * std::f32::consts::FRAC_1_SQRT_2
}

/// An arrow head to the right.
fn arrow_at(p: Vec2) -> f32 {
    let back = -9.0 - p.x;
    let edge = (p.y.abs() * 0.62 + p.x * 0.78 - 12.0).max(back);
    // Cut away behind, so it is a head and not a wedge.
    edge.max(-(p.y.abs() * 0.62 + p.x * 0.78 + 2.0))
}

/// A badge `px` wide, under `tag`.
fn badge(c: &mut ChildSpawnerCommands, tag: impl Bundle, px: f32) {
    let within = |inset: f32| Node {
        position_type: PositionType::Absolute,
        left: Val::Px(inset),
        top: Val::Px(inset),
        width: Val::Px(px - 2.0 * inset),
        height: Val::Px(px - 2.0 * inset),
        border_radius: BorderRadius::MAX,
        ..default()
    };
    c.spawn((
        tag,
        Badge::default(),
        Node {
            width: Val::Px(px),
            height: Val::Px(px),
            flex_shrink: 0.0,
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
        UiTransform::default(),
        children![
            (
                Part::Arc,
                within(0.0),
                UiTransform::default(),
                BackgroundGradient::default(),
            ),
            (
                Part::Disc,
                within(px * ARC),
                UiTransform::default(),
                BackgroundColor(Color::NONE),
            ),
            (
                Part::Letter,
                Text::new(""),
                ui::bold(px / BADGE),
                TextColor(Color::NONE),
            ),
            (
                Part::Sign,
                Node {
                    position_type: PositionType::Absolute,
                    display: Display::None,
                    ..default()
                },
                ImageNode::default(),
            ),
        ],
    ));
}

/// Every badge as its face is, written only as that changes.
#[allow(clippy::type_complexity)]
pub fn paint(
    signs: Option<Res<Signs>>,
    mut badges: Query<(&mut Badge, &Children), Changed<Badge>>,
    mut parts: Query<(
        &Part,
        &mut Node,
        Option<&mut UiTransform>,
        Option<&mut BackgroundGradient>,
        Option<&mut BackgroundColor>,
        Option<(&mut Text, &mut TextColor)>,
        Option<&mut ImageNode>,
    )>,
) {
    let Some(signs) = signs else {
        return;
    };
    for (mut b, kids) in &mut badges {
        let Some(f) = b.face.filter(|_| b.face != b.was) else {
            continue;
        };
        b.bypass_change_detection().was = Some(f);
        let a = f.solid as f32 / SOLID;
        let core = World::is_core(f.n);
        let faded = |c: Color| c.with_alpha(c.alpha() * a);
        let side = hud::side_color(World::node_side(f.n) as u8).with_alpha(1.0);
        let colour = match f.sign {
            Sign::Cross => DEAD,
            // The shield is the whole of the badge.
            Sign::Shield => Color::NONE,
            _ => side,
        };
        for k in kids.iter() {
            let Ok((part, mut node, turn, arc, disc, letter, pic)) = parts.get_mut(k) else {
                continue;
            };
            if let Some(mut t) = turn.filter(|_| matches!(part, Part::Arc | Part::Disc)) {
                // A diamond is a square on its corner, a disc's own width.
                let (rot, by) = if core { (FRAC_PI_4, DIAMOND) } else { (0.0, 1.0) };
                let want = UiTransform {
                    rotation: Rot2::radians(rot),
                    scale: Vec2::splat(by),
                    ..default()
                };
                if *t != want {
                    *t = want;
                    node.border_radius = if core {
                        BorderRadius::all(Val::Percent(10.0))
                    } else {
                        BorderRadius::MAX
                    };
                }
            }
            match part {
                Part::Arc => {
                    let Some(mut g) = arc else { continue };
                    let to = f.load as f32 / proto::NODE_LOAD_MAX as f32 * TAU;
                    let (lit, dark) = match f.sign {
                        Sign::Shield => (Color::NONE, Color::NONE),
                        _ => (faded(ARC_LIT), faded(ARC_DARK)),
                    };
                    let stop = AngularColorStop::new;
                    let stops = vec![stop(lit, 0.0), stop(lit, to), stop(dark, to), stop(dark, TAU)];
                    let start = if core { -FRAC_PI_4 } else { 0.0 };
                    *g = BackgroundGradient(vec![ConicGradient::new(UiPosition::CENTER, stops)
                        .with_start(start)
                        .into()]);
                }
                Part::Disc => {
                    if let Some(mut bg) = disc {
                        bg.set_if_neq(BackgroundColor(faded(colour)));
                    }
                }
                Part::Letter => {
                    let Some((mut t, mut ink)) = letter else { continue };
                    let mut buf = [0; 4];
                    let l: &str = match f.sign {
                        Sign::Letter => siege::letter(f.n).encode_utf8(&mut buf),
                        _ => "",
                    };
                    if t.0 != l {
                        t.0 = l.into();
                    }
                    ink.set_if_neq(TextColor(faded(Color::WHITE)));
                }
                Part::Sign => {
                    let Some(mut img) = pic else { continue };
                    let want = match f.sign {
                        Sign::Letter => None,
                        Sign::Pip => Some(&signs.pip),
                        Sign::Shield => Some(&signs.shields[World::node_side(f.n) & 1]),
                        Sign::Cross => Some(&signs.cross),
                    };
                    let show = if want.is_some() { Display::Flex } else { Display::None };
                    if node.display != show {
                        node.display = show;
                    }
                    let inset = if f.sign == Sign::Shield { 0.0 } else { SIGN_IN };
                    if node.left != Val::Percent(inset) {
                        (node.left, node.top) = (Val::Percent(inset), Val::Percent(inset));
                        let wide = Val::Percent(100.0 - 2.0 * inset);
                        (node.width, node.height) = (wide, wide);
                    }
                    if let Some(h) = want {
                        if img.image != *h {
                            img.image = h.clone();
                        }
                        let ink = faded(if f.sign == Sign::Cross { ui::FAINT } else { Color::WHITE });
                        if img.color != ink {
                            img.color = ink;
                        }
                    }
                }
            }
        }
    }
}

/// A badge whose ring is under attack beats.
pub fn beat(time: Res<Time>, mut badges: Query<(&Badge, &mut UiTransform)>) {
    let u = (time.elapsed_secs() * BEAT_HZ * PI).sin();
    for (b, mut t) in &mut badges {
        let by = if b.face.is_some_and(|f| f.beats) {
            1.0 + BEAT * u * u
        } else {
            1.0
        };
        if t.scale.x != by {
            t.scale = Vec2::splat(by);
        }
    }
}

fn show(b: &mut Mut<Badge>, f: Face) {
    if b.face != Some(f) {
        b.face = Some(f);
    }
}

fn set_text(t: &mut Text, v: &str) {
    if t.0 != v {
        t.0.clear();
        t.0.push_str(v);
    }
}

/// After the HUD and its visor are built: the signs, the bar and the banner
/// on the HUD, the marks over the world beside the names (`tags.rs`).
pub fn setup(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    hud: Query<Entity, With<HudRoot>>,
    tags: Query<Entity, With<TagRoot>>,
) {
    commands.insert_resource(Signs {
        shields: [0, 1].map(|t| images.add(shield(hud::side_color(t).to_srgba()))),
        cross: images.add(sign(cross_at)),
        pip: images.add(sign(pip_at)),
        arrow: images.add(sign(arrow_at)),
    });
    if let Ok(root) = tags.single() {
        for n in 0..SIEGE_NODES {
            commands.spawn((
                ChildOf(root),
                Mark(n),
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(0.0),
                    top: Val::Px(0.0),
                    ..default()
                },
                UiTransform::default(),
                Visibility::Hidden,
            ));
        }
    }
    let Ok(root) = hud.single() else {
        return;
    };
    let row = |bottom: f32| Node {
        position_type: PositionType::Absolute,
        width: Val::Percent(100.0),
        bottom: Val::Px(bottom),
        justify_content: JustifyContent::Center,
        ..default()
    };
    commands.spawn((ChildOf(root), BarRoot, row(BAR_UP_PX), Visibility::Hidden));
    commands.spawn((
        ChildOf(root),
        BannerRoot,
        Node {
            position_type: PositionType::Absolute,
            width: Val::Percent(100.0),
            top: Val::Percent(BANNER_TOP_PCT),
            padding: UiRect::vertical(Val::Px(5.0)),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            column_gap: Val::Px(12.0),
            ..default()
        },
        crate::scores::band(0.0),
        Visibility::Hidden,
    ));
}

// ---- the marks ----

/// Ring `n`'s mark, at its place on the screen; its parts hang off it.
#[derive(Component)]
pub struct Mark(usize);
#[derive(Component)]
pub struct MarkBadge(usize);
/// Its word (`true`), or its metres.
#[derive(Component)]
pub struct MarkText(usize, bool);
#[derive(Component)]
pub struct MarkArrow(usize);

/// A mark this frame.
#[derive(Clone, Copy, Default)]
struct At {
    on: bool,
    /// NDC.
    at: Vec2,
    solid: f32,
    dist: u32,
    word: Option<&'static str>,
    /// Out of view, and which way: radians from the right, down.
    arrow: Option<f32>,
}

/// What the marks keep from frame to frame.
#[derive(Default)]
pub struct Marking {
    /// Each mark's parts as last built: big or small, for a UI this big.
    built: [Option<(bool, u32)>; SIEGE_NODES],
    /// When each ring was first seen broken.
    broken: [Option<f32>; SIEGE_NODES],
    at: [At; SIEGE_NODES],
    line: String,
}

/// Metres as a mark says them: whole near by, by fives far off.
fn metres(d: f32) -> u32 {
    if d < 50.0 {
        d.round() as u32
    } else {
        (d / 5.0).round() as u32 * 5
    }
}

/// How solid what is `r` from the middle is (of half the screen's height),
/// a share: `least` by the crosshair.
fn clear_of_aim(r: f32, least: f32) -> f32 {
    let u = ((r - NEAR) / (FAR - NEAR)).clamp(0.0, 1.0);
    least + (1.0 - least) * u
}

/// Where a point `v` in the view's space is, NDC, and whether that is in
/// view. `spread`: NDC a unit of slope, across and up.
fn seen_at(v: Vec3, spread: Vec2) -> (Vec2, bool) {
    let at = Vec2::new(v.x, v.y) * spread / (-v.z).max(0.05);
    (at, v.z < -0.05 && at.abs().max_element() <= 1.0)
}

/// That for a mark to go to, held where it can be read, and which way it is
/// if it is out of view.
fn held_at(v: Vec3, spread: Vec2, hold: &Hold) -> (Vec2, Option<f32>) {
    let (at, seen) = seen_at(v, spread);
    if v.z > -0.05 || at.x < hold.x.0 || at.x > hold.x.1 {
        let (x, way) = if v.x < 0.0 { (hold.x.0, PI) } else { (hold.x.1, 0.0) };
        return (Vec2::new(x, hold.side), Some(way));
    }
    let way = (!seen).then_some(if at.y > 0.0 { -FRAC_PI_2 } else { FRAC_PI_2 });
    (Vec2::new(at.x, at.y.clamp(hold.y.0, hold.y.1)), way)
}

/// The lines a quiet mark keeps off: the match's opening one, and ours.
type AcrossTheScreen = Or<(With<crate::words::Banner>, With<BannerRoot>)>;

/// A mark over each ring, worked out here and drawn below.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn marks(
    mut commands: Commands,
    link: NonSend<LinkRes>,
    (siege, st, signs): (Res<Siege>, Res<HudState>, Option<Res<Signs>>),
    (time, scale, touch): (Res<Time>, Res<UiScale>, Res<crate::touch::Touch>),
    eye: Query<(&Transform, &Projection), With<Eye>>,
    lines: Query<&Visibility, (AcrossTheScreen, Without<Mark>, Without<MarkArrow>)>,
    mut w: Local<Marking>,
    mut roots: Query<(Entity, &Mark, &mut UiTransform, &mut Visibility), Without<MarkArrow>>,
    mut badges: Query<(&MarkBadge, &mut Badge)>,
    mut texts: Query<(&MarkText, &mut Text, &mut TextColor, &mut TextShadow)>,
    mut arrows: Query<(&MarkArrow, &mut UiTransform, &mut ImageNode, &mut Visibility), Without<Mark>>,
) {
    let w = &mut *w;
    let now = time.elapsed_secs();
    let core = &link.0.session().core;
    w.at = default();
    let up = siege.on && core.phase() != Phase::Over && !st.board && !hud::boarded(core.own().0, &core.rules);
    if !siege.on {
        w.broken = default();
    }
    if let (true, Ok((t, Projection::Perspective(pp)))) = (up, eye.single()) {
        let line = lines.iter().any(|v| *v != Visibility::Hidden);
        look(w, &siege, now, t, pp, touch.on, line);
    }
    let Some(signs) = signs else {
        return;
    };
    for (e, m, mut t, mut vis) in &mut roots {
        let a = w.at[m.0];
        vis.set_if_neq(if a.on {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
        if !a.on {
            continue;
        }
        let (x, y) = ((a.at.x + 1.0) * 50.0, (1.0 - a.at.y) * 50.0);
        let moved = |v: Val, to: f32, vw: bool| match v {
            Val::Vw(at) if vw => (at - to).abs() >= MOVE,
            Val::Vh(at) if !vw => (at - to).abs() >= MOVE,
            _ => true,
        };
        if moved(t.translation.x, x, true) || moved(t.translation.y, y, false) {
            t.translation = Val2::new(Val::Vw(x), Val::Vh(y));
        }
        let key = Some((a.word.is_some(), scale.0.to_bits()));
        if w.built[m.0] != key {
            w.built[m.0] = key;
            commands.entity(e).despawn_related::<Children>();
            let px = legible(if a.word.is_some() { BIG_PX } else { MARK_PX }, scale.0);
            commands.entity(e).with_children(|c| dress(c, m.0, px, &signs));
        }
    }
    for (b, mut badge) in &mut badges {
        let a = w.at[b.0];
        if a.on {
            show(&mut badge, Face::of(b.0, &siege.rings[b.0], a.solid));
        }
    }
    let buf = &mut w.line;
    for (k, mut t, mut ink, mut sh) in &mut texts {
        let a = w.at[k.0];
        if !a.on {
            continue;
        }
        buf.clear();
        if k.1 {
            buf.push_str(a.word.unwrap_or_default());
        } else {
            use std::fmt::Write as _;
            let _ = write!(buf, "{} m", a.dist);
        }
        set_text(&mut t, buf);
        let solid = (a.solid * SOLID).round() / SOLID;
        let c = if !k.1 {
            Color::WHITE
        } else if siege.rings[k.0].ours {
            ALARM
        } else {
            ui::GOLD
        };
        ink.set_if_neq(TextColor(c.with_alpha(solid)));
        let shade = SHADOW.color.with_alpha((SHADOW.color.alpha() * 1.5 * solid).min(1.0));
        if sh.color != shade {
            sh.color = shade;
        }
    }
    for (k, mut t, mut img, mut vis) in &mut arrows {
        let a = w.at[k.0];
        let Some(turn) = a.arrow.filter(|_| a.on) else {
            vis.set_if_neq(Visibility::Hidden);
            continue;
        };
        vis.set_if_neq(Visibility::Inherited);
        // Round the badge, on the side it points to: percents are its own.
        let out = Vec2::from_angle(turn) * ARROW_OUT * 100.0;
        let want = UiTransform {
            translation: Val2::percent(out.x, out.y),
            rotation: Rot2::radians(turn),
            ..default()
        };
        if *t != want {
            *t = want;
        }
        let ink = Color::WHITE.with_alpha((a.solid * SOLID).round() / SOLID);
        if img.color != ink {
            img.color = ink;
        }
    }
}

/// An arrow's size and how far from the badge's middle it is, shares of the
/// badge's width and of its own.
const ARROW: f32 = 0.6;
const ARROW_OUT: f32 = 1.35;

/// A mark's parts, its foot at the point it marks: the word, the badge (its
/// arrow round it) and the metres.
fn dress(c: &mut ChildSpawnerCommands, n: usize, px: f32, signs: &Signs) {
    let wide = px * BADGE;
    c.spawn((
        Node {
            position_type: PositionType::Absolute,
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            ..default()
        },
        UiTransform::from_translation(Val2::percent(-50.0, -100.0)),
    ))
    .with_children(|c| {
        c.spawn((
            MarkText(n, true),
            Text::new(""),
            TextLayout::new_with_no_wrap(),
            ui::bold(px * WORD),
            TextColor(Color::NONE),
            SHADOW,
        ));
        c.spawn(Node {
            margin: UiRect::vertical(Val::Px(px * 0.16)),
            ..default()
        })
        .with_children(|c| {
            badge(c, MarkBadge(n), wide);
            c.spawn((
                MarkArrow(n),
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(wide * (1.0 - ARROW) / 2.0),
                    top: Val::Px(wide * (1.0 - ARROW) / 2.0),
                    width: Val::Px(wide * ARROW),
                    height: Val::Px(wide * ARROW),
                    ..default()
                },
                ImageNode::new(signs.arrow.clone()),
                UiTransform::default(),
                Visibility::Hidden,
            ));
        });
        c.spawn((
            MarkText(n, false),
            Text::new(""),
            TextLayout::new_with_no_wrap(),
            ui::bold(px * DIST),
            TextColor(Color::NONE),
            SHADOW,
        ));
    });
}

/// Where each mark is this frame, and how solid.
fn look(w: &mut Marking, s: &Siege, now: f32, eye: &Transform, pp: &PerspectiveProjection, touch: bool, line: bool) {
    let view = eye.compute_affine().inverse();
    let wide = pp.aspect_ratio.max(1e-3);
    let f = 1.0 / (pp.fov * 0.5).tan();
    let spread = Vec2::new(f / wide, f);
    let push = push_at(s);
    // From where each is on the screen: its middle over the point it marks.
    let shape = |at: Vec2| Vec2::new(at.x * wide, at.y);
    for (n, r) in s.rings.iter().enumerate() {
        let seen = r.broken.then(|| *w.broken[n].get_or_insert(now));
        if !r.broken {
            w.broken[n] = None;
        }
        if r.here || seen.is_some_and(|at| now - at > BROKEN_S) {
            continue;
        }
        let foot = Vec3::new(r.at.x, r.at.y, r.at.z);
        let up = if r.core { OVER_M.1 } else { OVER_M.0 };
        let word = call(s, n, push);
        let v = view.transform_point3(foot + Vec3::Y * up);
        // Only the ones to go to are told of out of view.
        let (at, arrow) = if word.is_some() {
            held_at(v, spread, if touch { &HOLD_TOUCH } else { &HOLD })
        } else {
            let (at, seen) = seen_at(v, spread);
            if !seen || (line && (BAND.0..BAND.1).contains(&at.y)) {
                continue;
            }
            (at, None)
        };
        let (solid, least) = if word.is_some() {
            (BIG_A, NEAR_A.1)
        } else {
            (QUIET_A, NEAR_A.0)
        };
        let solid = if r.broken { BROKEN_A } else { solid };
        w.at[n] = At {
            on: true,
            at,
            solid: solid * clear_of_aim(shape(at).length(), least),
            dist: metres(eye.translation.distance(foot)),
            word,
            arrow,
        };
    }
    // One to go to that waits at a side goes under any other there.
    for n in 0..SIEGE_NODES {
        if !w.at[n].on || !w.at[n].arrow.is_some_and(|way| way == 0.0 || way == PI) {
            continue;
        }
        for _ in 0..SIEGE_NODES {
            let a = w.at[n].at;
            let waits = |b: &At| b.arrow.is_some_and(|way| way == 0.0 || way == PI);
            let over = |(m, b): &(usize, &At)| {
                b.on && b.word.is_some() && (*m < n || !waits(b)) && {
                    let d = (b.at - a).abs();
                    d.x < APART.x && d.y < APART.y - 1e-3
                }
            };
            let Some((_, b)) = w.at.iter().enumerate().find(over) else {
                break;
            };
            w.at[n].at.y = b.at.y - APART.y;
        }
    }
    // One behind another gives way to whichever matters more, then the
    // nearer.
    let rank = |a: &At| (a.word.is_none(), a.dist);
    let was = w.at;
    for (n, a) in w.at.iter_mut().enumerate().filter(|(_, a)| a.on && a.word.is_none()) {
        for (m, b) in was.iter().enumerate().filter(|(_, b)| b.on) {
            if m != n && (rank(b), m) < (rank(a), n) {
                let r = shape(a.at - b.at).length();
                a.solid *= ((r - CROWD.1) / (CROWD.0 - CROWD.1)).clamp(0.0, 1.0);
            }
        }
        a.on = a.solid * SOLID >= 0.5;
    }
}

// ---- the strip ----

/// The strip's place, at the head of the feed (`hud::setup`).
#[derive(Component)]
pub struct Strip;
/// The badge of our ring `k` (its generators, then its core), or theirs.
#[derive(Component)]
pub struct StripBadge(bool, usize);

/// The strip as it stands before the feed, empty off Siege.
pub fn strip_bundle() -> impl Bundle {
    (
        Strip,
        Node {
            display: Display::None,
            // A grid, so the badges of both rows line up.
            grid_template_columns: vec![GridTrack::auto(); SIEGE_GENS + 2],
            align_items: AlignItems::Center,
            ..default()
        },
    )
}

/// Two rows of badges: our rings, theirs.
pub fn strip(
    mut commands: Commands,
    siege: Res<Siege>,
    scale: Res<UiScale>,
    mut root: Query<(Entity, &mut Node), With<Strip>>,
    mut badges: Query<(&StripBadge, &mut Badge)>,
    mut was: Local<Option<u32>>,
) {
    let Ok((root, mut node)) = root.single_mut() else {
        return;
    };
    let want = siege.on.then(|| scale.0.to_bits());
    if *was != want {
        *was = want;
        node.display = if siege.on { Display::Grid } else { Display::None };
        commands.entity(root).despawn_related::<Children>();
        if !siege.on {
            return;
        }
        let px = legible(STRIP_PX, scale.0);
        node.column_gap = Val::Px(px * 0.36);
        node.row_gap = Val::Px(px * 0.3);
        commands.entity(root).with_children(|c| {
            for ours in [true, false] {
                let word = if ours { "YOURS" } else { "THEIRS" };
                c.spawn((
                    ui::strong(word, px, INK),
                    SHADOW,
                    Node {
                        margin: UiRect::right(Val::Px(px * 0.3)),
                        ..default()
                    },
                ));
                for k in 0..=SIEGE_GENS {
                    badge(c, StripBadge(ours, k), px * BADGE);
                }
            }
        });
        return;
    }
    if !siege.on {
        return;
    }
    let side = |ours: bool| (siege.team ^ !ours as u8) as usize & 1;
    for (b, mut badge) in &mut badges {
        let n = side(b.0) * (SIEGE_GENS + 1) + b.1;
        show(&mut badge, Face::of(n, &siege.rings[n], 1.0));
    }
}

// ---- the ring's bar ----

#[derive(Component)]
pub struct BarRoot;
#[derive(Component)]
pub struct BarBadge;
#[derive(Component)]
pub struct BarText;
#[derive(Component)]
pub struct BarFill;

/// What the bar's line was last made of: the ring, what is done in it, its
/// shield, its side's generators left, the seconds and whether it shoots us.
type Said = (usize, u8, bool, usize, Option<u32>, bool);

/// How far up from the bottom the bar's foot is, in a UI `tall` px high: over
/// the cards, or over the crosshair while an `offer` of two more is open;
/// and, with the `bar` up, over it (what a hint keeps clear of).
pub fn foot(tall: f32, offer: bool, touch: bool, bar: bool) -> f32 {
    let up = match (offer, touch) {
        (true, _) => tall * 0.5 + BAR_OVER_PX,
        (_, true) => BAR_TOUCH_PX,
        _ => BAR_UP_PX,
    };
    up + if bar { BAR_ROOM_PX } else { 0.0 }
}

/// The bar of the ring we stand in: its load, what is going on, what to do.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn bar(
    mut commands: Commands,
    link: NonSend<LinkRes>,
    (siege, st): (Res<Siege>, Res<HudState>),
    (time, scale, touch): (Res<Time>, Res<UiScale>, Res<crate::touch::Touch>),
    window: Query<&Window, With<PrimaryWindow>>,
    mut root: Query<(Entity, &mut Node, &mut Visibility), (With<BarRoot>, Without<BarFill>)>,
    mut badges: Query<&mut Badge, With<BarBadge>>,
    mut texts: Query<(&mut Text, &mut TextColor), With<BarText>>,
    mut fill: Query<(&mut Node, &mut BackgroundColor), (With<BarFill>, Without<BarRoot>)>,
    (mut pace, mut built, mut said, mut offered): (Local<Pace>, Local<Option<u32>>, Local<Option<Said>>, Local<f32>),
) {
    let Ok((root, mut node, mut vis)) = root.single_mut() else {
        return;
    };
    let core = &link.0.session().core;
    let here = siege.here().filter(|_| siege.on && core.phase() == Phase::Playing);
    let Some((n, r)) = here else {
        vis.set_if_neq(Visibility::Hidden);
        // The next one is another's, maybe with us on the other side.
        (*pace, *said) = (Pace::default(), None);
        return;
    };
    let now = time.elapsed_secs();
    if core.own().0.offer_left > 0 {
        *offered = now;
    }
    let tall = window.single().map_or(0.0, |w| w.height() / scale.0);
    let bottom = Val::Px(foot(tall, now - *offered < OFFER_GOES_S, touch.on, false));
    if node.bottom != bottom {
        node.bottom = bottom;
    }
    if *built != Some(scale.0.to_bits()) {
        (*built, *said) = (Some(scale.0.to_bits()), None);
        commands.entity(root).despawn_related::<Children>();
        let px = legible(BAR_PX, scale.0);
        commands.entity(root).with_children(|c| {
            c.spawn(Node {
                align_items: AlignItems::Center,
                column_gap: Val::Px(px * 0.6),
                padding: UiRect::axes(Val::Px(px * 0.6), Val::Px(px * 0.35)),
                border_radius: BorderRadius::all(Val::Px(4.0)),
                ..default()
            })
            .insert(BackgroundColor(hud::KEY_BG))
            .with_children(|c| {
                badge(c, BarBadge, px * BADGE * 1.15);
                c.spawn(Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(px * 0.25),
                    min_width: Val::Px(BAR_W),
                    ..default()
                })
                .with_children(|c| {
                    c.spawn((BarText, ui::strong("", px, INK), SHADOW));
                    c.spawn((
                        Node {
                            width: Val::Percent(100.0),
                            height: Val::Px(BAR_H.max(px * 0.5)),
                            border: UiRect::all(Val::Px(1.0)),
                            border_radius: BorderRadius::all(Val::Px(2.0)),
                            ..default()
                        },
                        BackgroundColor(hud::KEY_BG),
                        BorderColor::all(hud::KEY_EDGE),
                        children![(
                            BarFill,
                            Node {
                                width: Val::Percent(0.0),
                                height: Val::Percent(100.0),
                                ..default()
                            },
                            BackgroundColor(INK),
                        )],
                    ));
                });
            });
        });
        return;
    }
    vis.set_if_neq(Visibility::Inherited);
    let secs = pace.secs(n, r, now);
    for mut b in &mut badges {
        show(&mut b, Face::of(n, r, 1.0));
    }
    // Written when it changes, not a fresh line a frame.
    let shot = st
        .needled
        .is_some_and(|(by, at)| by as usize == n && now - at < NEEDLED_S);
    let of = Some((n, r.held, r.shielded, left(&siege, r.ours), secs, shot));
    if *said != of {
        *said = of;
        let (line, tone) = ring_says(&siege, n, secs, shot);
        for (mut t, mut ink) in &mut texts {
            set_text(&mut t, &line);
            ink.set_if_neq(TextColor(tone.ink()));
        }
    }
    for (mut f, mut bg) in &mut fill {
        let wide = Val::Percent(r.load * 100.0);
        if f.width != wide {
            f.width = wide;
        }
        // What fills is whose doing it is: theirs breaking is ours.
        bg.set_if_neq(BackgroundColor(if r.ours { ALARM } else { GOOD }));
    }
}

// ---- the banner ----

#[derive(Component)]
pub struct BannerRoot;
#[derive(Component)]
pub struct BannerBadge;
#[derive(Component)]
pub struct BannerText;

/// What the banner keeps from frame to frame: what is to be told, and what
/// it was last drawn as.
#[derive(Default)]
pub struct Telling {
    herald: Herald,
    drawn: Option<(Cue, u32)>,
    tone: Tone,
    solid: f32,
}

/// What has just changed, one line high in the middle, over the shield's
/// place while the death card has that one.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn banner(
    mut commands: Commands,
    link: NonSend<LinkRes>,
    siege: Res<Siege>,
    (time, scale): (Res<Time>, Res<UiScale>),
    welcome: Query<&Visibility, (With<crate::words::Banner>, Without<BannerRoot>)>,
    mut root: Query<(Entity, &mut Node, &mut Visibility, &mut BackgroundGradient), With<BannerRoot>>,
    mut badges: Query<&mut Badge, With<BannerBadge>>,
    mut texts: Query<(&mut TextColor, &mut TextShadow), With<BannerText>>,
    mut w: Local<Telling>,
) {
    let Ok((root, mut node, mut vis, mut band)) = root.single_mut() else {
        return;
    };
    let w = &mut *w;
    let core = &link.0.session().core;
    if !siege.on || core.phase() != Phase::Playing {
        vis.set_if_neq(Visibility::Hidden);
        (w.herald, w.drawn) = (Herald::default(), None);
        return;
    }
    // The side and the goal have the place in the first seconds.
    let may = welcome.iter().all(|v| *v == Visibility::Hidden);
    let Some((cue, age)) = w.herald.step(&siege, time.elapsed_secs(), may) else {
        vis.set_if_neq(Visibility::Hidden);
        w.drawn = None;
        return;
    };
    let top = if core.own().0.alive {
        Val::Percent(BANNER_TOP_PCT)
    } else {
        Val::Px(BANNER_DEAD_PX)
    };
    if node.top != top {
        node.top = top;
    }
    let solid = ((BANNER_S - age) / BANNER_FADE_S).clamp(0.0, 1.0);
    let solid = (solid * SOLID).round() / SOLID;
    let fresh = w.drawn != Some((cue, scale.0.to_bits()));
    if fresh || w.solid != solid {
        w.solid = solid;
        *band = crate::scores::band(solid);
    }
    if fresh {
        w.drawn = Some((cue, scale.0.to_bits()));
        let (line, tone) = cue_says(&siege, cue).unwrap_or_default();
        w.tone = tone;
        let px = legible(BANNER_PX, scale.0);
        commands.entity(root).despawn_related::<Children>();
        commands.entity(root).with_children(|c| {
            if let Cue::Attacked(_) | Cue::Broken(_) | Cue::Open(_) = cue {
                badge(c, BannerBadge, px * 1.25);
            }
            c.spawn((
                BannerText,
                Text::new(line),
                ui::display(px),
                TextColor(tone.ink().with_alpha(solid)),
                SHADOW,
            ));
        });
        return;
    }
    vis.set_if_neq(Visibility::Inherited);
    if let Cue::Attacked(n) | Cue::Broken(n) | Cue::Open(n) = cue {
        let n = n as usize & 7;
        for mut b in &mut badges {
            show(&mut b, Face::of(n, &siege.rings[n], solid));
        }
    }
    for (mut ink, mut sh) in &mut texts {
        ink.set_if_neq(TextColor(w.tone.ink().with_alpha(solid)));
        let shade = SHADOW.color.with_alpha(SHADOW.color.alpha() * solid);
        if sh.color != shade {
            sh.color = shade;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::world::NODE_QUIET;

    /// We are blue; every ring whole.
    fn siege() -> Siege {
        let mut s = Siege::default();
        (s.on, s.team) = (true, 1);
        for (n, r) in s.rings.iter_mut().enumerate() {
            r.side = World::node_side(n) as u8;
            r.ours = r.side == 1;
            r.core = World::is_core(n);
            r.shielded = r.core;
        }
        s
    }

    fn says(s: &Siege, n: usize, secs: Option<u32>) -> String {
        ring_says(s, n, secs, false).0
    }

    #[test]
    fn the_bar_says_what_goes_on_and_what_to_do() {
        let mut s = siege();
        s.rings[1].held = NODE_RISING;
        assert_eq!(says(&s, 1, Some(9)), "BREAKING THEIR GENERATOR B: 9s LEFT");
        assert_eq!(says(&s, 1, None), "BREAKING THEIR GENERATOR B");
        let shot = ring_says(&s, 1, Some(9), true);
        assert_eq!(
            shot,
            ("IT IS SHOOTING YOU, BRING YOUR MINIONS: 9s LEFT".into(), Tone::Alarm)
        );
        s.rings[1].held = NODE_CONTESTED;
        assert_eq!(says(&s, 1, None), "HELD BY A DEFENDER: CLEAR THE RING");
        assert_eq!(says(&s, 3, None), "BREAK THEIR GENERATORS FIRST: 3 LEFT");
        s.rings[0].broken = true;
        assert_eq!(says(&s, 3, None), "BREAK THEIR GENERATORS FIRST: 2 LEFT");
        assert_eq!(says(&s, 7, None), "YOUR CORE IS SHIELDED: GUARD YOUR GENERATORS");
        assert_eq!(says(&s, 4, None), "YOUR GENERATOR A IS SAFE");
        s.rings[4].held = NODE_FALLING;
        assert_eq!(says(&s, 4, Some(3)), "WINDING IT BACK: 3s LEFT");
        s.rings[4].held = NODE_CONTESTED;
        assert_eq!(says(&s, 4, None), "YOU ARE HOLDING IT: CLEAR THE RING");
        s.rings[3].shielded = false;
        s.rings[3].held = NODE_RISING;
        assert_eq!(says(&s, 3, Some(20)), "BREAKING THEIR CORE: 20s LEFT");
    }

    #[test]
    fn the_banner_says_what_changed() {
        let mut s = siege();
        let line = |s: &Siege, c| cue_says(s, c).map(|x| x.0);
        assert_eq!(line(&s, Cue::Attacked(5)).unwrap(), "YOUR GENERATOR B IS UNDER ATTACK");
        assert_eq!(line(&s, Cue::Attacked(1)), None, "our own push is no news");
        s.rings[0].broken = true;
        assert_eq!(
            line(&s, Cue::Broken(0)).unwrap(),
            "THEIR GENERATOR A IS DOWN  (2 TO GO)"
        );
        s.rings[6].broken = true;
        assert_eq!(line(&s, Cue::Broken(6)).unwrap(), "YOUR GENERATOR C IS DOWN  (2 LEFT)");
        (s.rings[1].broken, s.rings[2].broken) = (true, true);
        assert_eq!(line(&s, Cue::Broken(2)), None, "the core open says it");
        s.sudden = true;
        assert_eq!(
            line(&s, Cue::Broken(2)).unwrap(),
            "THEIR GENERATOR C IS DOWN  (0 TO GO)",
            "it was open already"
        );
        s.sudden = false;
        assert_eq!(line(&s, Cue::Open(3)).unwrap(), "THEIR CORE IS OPEN: BREAK IT TO WIN");
        assert_eq!(line(&s, Cue::Open(7)).unwrap(), "YOUR CORE IS OPEN: DEFEND IT");
        assert_eq!(line(&s, Cue::Sudden).unwrap(), "SUDDEN DEATH: BREAK THEIR CORE TO WIN");
    }

    /// One at a time, the urgent first; an attack that is over is not told
    /// late, and what is up is let be read unless something worse comes.
    #[test]
    fn the_urgent_goes_first() {
        let mut s = siege();
        let mut h = Herald::default();
        s.rings[4].held = NODE_RISING;
        s.cues = vec![Cue::Attacked(4), Cue::Open(3)];
        assert_eq!(h.step(&s, 0.0, true), Some((Cue::Open(3), 0.0)));
        s.cues = vec![Cue::Open(7)];
        assert_eq!(h.step(&s, 0.1, true).unwrap().0, Cue::Open(3));
        s.cues.clear();
        assert_eq!(h.step(&s, 1.0, true).unwrap().0, Cue::Open(7));
        assert_eq!(h.step(&s, 1.0 + BANNER_S, true).unwrap().0, Cue::Attacked(4));
        let mut h = Herald::default();
        s.cues = vec![Cue::Attacked(4), Cue::Sudden];
        assert_eq!(h.step(&s, 0.0, false), None, "the place is taken");
        s.cues.clear();
        s.rings[4].held = NODE_QUIET;
        assert_eq!(h.step(&s, 2.0, true).unwrap().0, Cue::Sudden);
        assert_eq!(h.step(&s, 2.0 + BANNER_S, true), None);
        // A break that waited till the last of them went has no words left.
        let mut h = Herald::default();
        for n in 0..2 {
            s.rings[n].broken = true;
            s.cues = vec![Cue::Broken(n as u8)];
            h.step(&s, n as f32, true);
        }
        s.rings[2].broken = true;
        s.cues = vec![Cue::Broken(2), Cue::Open(3)];
        assert_eq!(h.step(&s, 2.0, true).unwrap().0, Cue::Open(3));
        s.cues.clear();
        assert_eq!(h.step(&s, 2.0 + BANNER_S, true), None);
    }

    /// The seconds left are the pace's it is seen to go at, however many
    /// push, in the wire's coarse steps.
    #[test]
    fn the_seconds_left_come_from_the_pace() {
        for (n, held, pushers, want) in [
            (0, NODE_RISING, 1, 12),
            (0, NODE_RISING, 3, 3),
            (3, NODE_RISING, 2, 12),
            (4, NODE_FALLING, 1, 3),
        ] {
            let whole = World::node_full(n) as f32 / TICK_HZ as f32;
            let mut p = Pace::default();
            let mut secs = None;
            for i in 0..180 {
                let t = i as f32 / 60.0;
                let gone = t * pushers as f32 / whole;
                let load = if held == NODE_RISING { gone } else { 0.4 - gone };
                let steps = proto::NODE_LOAD_MAX as f32;
                let r = Ring {
                    load: (load * steps).floor() / steps,
                    held,
                    ..default()
                };
                secs = p.secs(n, &r, t);
            }
            let secs = secs.unwrap();
            assert!(secs.abs_diff(want) <= 1, "{n} {pushers}: {secs}, not {want}");
        }
    }

    #[test]
    fn the_ring_to_push_is_the_one_that_counts_now() {
        let mut s = siege();
        let first = PUSH_ORDER[1][0];
        assert_eq!(push_at(&s), Some(first), "where the minions walk");
        s.rings[2].held = NODE_RISING;
        assert_eq!(push_at(&s), Some(2));
        s.rings[1].here = true;
        assert_eq!(push_at(&s), Some(1));
        s.rings[1].here = false;
        s.rings[2].held = NODE_QUIET;
        // The clock out: where our side goes still, till they are all broken.
        s.rings[3].shielded = false;
        assert_eq!(push_at(&s), Some(first));
        assert_eq!(call(&s, first, Some(first)), Some("BREAK"));
        for n in 0..SIEGE_GENS {
            s.rings[n].broken = true;
        }
        assert_eq!(push_at(&s), Some(3));
        assert_eq!(call(&s, 3, Some(3)), Some("BREAK TO WIN"));
        assert_eq!(call(&s, 4, Some(3)), None);
        s.rings[4].held = NODE_CONTESTED;
        assert_eq!(call(&s, 4, Some(3)), Some("DEFEND"));
    }

    /// With an offer open the bar, and a hint over it, are over the
    /// crosshair and under the banner, however tall the window.
    #[test]
    fn an_offer_puts_the_bar_between_the_crosshair_and_the_banner() {
        for tall in [720.0, 889.0, 960.0, 1080.0] {
            let up = |bar| foot(tall, true, false, bar);
            assert!(up(false) > tall * 0.5 + 40.0);
            let banner = tall * (1.0 - BANNER_TOP_PCT / 100.0) - 2.0 * BANNER_PX;
            assert!(up(true) + 34.0 < banner, "{} at {tall}", up(true));
        }
    }

    #[test]
    fn the_report_says_how_it_ended() {
        let mut x = proto::Snapshot {
            n_nodes: SIEGE_NODES as u8,
            ..default()
        };
        for n in [0, 1, 4] {
            x.nodes[n].broken = true;
        }
        assert_eq!(ended(&x, 1, Some(true)), "time ran out, generators broken 2 to 1");
        assert_eq!(ended(&x, 0, Some(false)), "time ran out, generators broken 2 to 1");
        x.nodes[5].broken = true;
        assert_eq!(ended(&x, 0, None), "time ran out, level: 2 broken each");
        x.pushed = [125, 61];
        assert_eq!(
            ended(&x, 0, Some(true)),
            "level on generators, you spent longer breaking their rings, 2:05 to 1:01"
        );
        x.pushed = [61, 61];
        assert_eq!(
            ended(&x, 1, Some(false)),
            "level on generators, they spent longer breaking your rings, by under a second"
        );
        x.nodes[7].broken = true;
        assert_eq!(ended(&x, 0, Some(true)), "their core is broken");
        assert_eq!(ended(&x, 1, Some(false)), "your core was broken");
    }

    /// One ahead is where it is; one past the edge or behind waits at the
    /// side it is on, and one overhead at the top.
    #[test]
    fn a_mark_out_of_view_waits_at_its_side() {
        let spread = Vec2::new(0.8, 1.4);
        let at = |x, y, z| held_at(Vec3::new(x, y, z), spread, &HOLD);
        assert_eq!(at(0.0, 0.0, -10.0), (Vec2::ZERO, None));
        assert_eq!(at(50.0, 0.0, -10.0), (Vec2::new(HOLD.x.1, HOLD.side), Some(0.0)));
        assert_eq!(at(-1.0, 0.0, 10.0), (Vec2::new(HOLD.x.0, HOLD.side), Some(PI)));
        let (up, way) = at(0.0, 30.0, -10.0);
        assert_eq!((up.y, way), (HOLD.y.1, Some(-FRAC_PI_2)));
        let (up, way) = at(0.0, 5.0, -10.0);
        assert_eq!((up.y, way), (HOLD.y.1, None), "seen, but under the banner");
    }

    /// Two that wait at one side are read one under the other.
    #[test]
    fn marks_at_a_side_are_kept_apart() {
        let mut s = siege();
        for n in [4, 5] {
            s.rings[n].held = NODE_RISING;
        }
        for r in s.rings.iter_mut() {
            r.at = sim::geom::V3::new(-40.0, 0.0, 5.0);
        }
        let mut w = Marking::default();
        let (eye, pp) = (Transform::default(), PerspectiveProjection::default());
        look(&mut w, &s, 0.0, &eye, &pp, false, false);
        let mut up: Vec<f32> = w.at.iter().filter(|a| a.on).map(|a| a.at.y).collect();
        up.sort_by(f32::total_cmp);
        assert_eq!(up.len(), 3, "the two attacked and the one to push");
        assert!(up.windows(2).all(|p| p[1] - p[0] >= APART.y - 1e-3), "{up:?}");
    }
}
