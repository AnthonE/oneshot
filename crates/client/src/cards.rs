//! Siege's cards on the HUD (docs/DESIGN.md §18, phase 1).
//!
//! - **An offer**: its two cards side by side, low in the middle over the
//!   hands and under the crosshair, each its picture, its name, one line of
//!   what it does ([`line`], its numbers the sim's) and the key that takes
//!   it, over a bar of the time left; with both hands full, the card it
//!   takes the place of ([`leaves`]). It slides in and out, and the one taken
//!   goes to its hand. It is drawn over the board, as it may be taken dead.
//! - **The hands**: a slot each, its card's picture, name and key, darkened
//!   down to where its cool has got to with the seconds left, a flash when it
//!   is ready again, a shake when its key is pressed and nothing comes of
//!   it. Nothing at all till the first card, then an empty slot for an empty
//!   hand.
//!
//! On glass the four are buttons, laid out by `touch.rs`
//! (`touch::Layout::cards`), which asks [`there`] which are up. Read from
//! the predicted fighter (its own record, the only one a card rides); what a
//! card does is the sim's (`sim::card`). The pictures are ours, by rule
//! (`tools/cards.py`), loaded for a match that deals cards (`stages.rs`).

use std::path::PathBuf;

use bevy::prelude::*;
use client_net::session::Session;
use sim::card;
use sim::consts::*;
use sim::fighter::Fighter;
use sim::input::{CARD_A, CARD_B, PICK_A, PICK_B};
use sim::world::Phase;

use crate::binds::{Action, Binds};
use crate::hud::{HudRoot, INK, KEY_EDGE, SHADOW};
use crate::scores::ScoresRoot;
use crate::touch::Touch;
use crate::{ui, words};

/// The hands' slots on a keyboard's or a pad's screen, UI px: their side,
/// the gap between, and how far up their foot is, their names under it.
const SLOT: f32 = 56.0;
const SLOT_GAP: f32 = 24.0;
const SLOT_FOOT: f32 = 36.0;
const SLOT_NAME: f32 = 11.0;
/// An offer's card, the gap between the two, how far up their foot is (over
/// the hands), and the head over them: how tall, and the bar under it.
const CARD: Vec2 = Vec2::new(322.0, 150.0);
const CARD_GAP: f32 = 14.0;
const CARD_FOOT: f32 = 102.0;
const HEAD: f32 = 24.0;
const BAR: f32 = 4.0;
/// The offer's drawing order: over the board and the death card
/// (`scores.rs`), under the menus.
const OFFER_Z: i32 = 2;
/// How long an offer takes to come and to go, and a card just taken to
/// settle in its slot, seconds.
const IN_S: f32 = 0.28;
const OUT_S: f32 = 0.26;
const LAND_S: f32 = 0.2;
/// A slot ready again: how long its flash fades and how bright it starts.
const FLASH_S: f32 = 0.45;
const FLASH_A: f32 = 0.85;
/// A slot whose key did nothing: how long it shakes, how far (UI px) and
/// how many times.
const SHAKE_S: f32 = 0.32;
const SHAKE_PX: f32 = 6.0;
const SHAKES: f32 = 3.5;
/// An offer with this little left says so, seconds.
const HURRY_S: f32 = 5.0;
/// The frost bird's edge breathes: how fast, turns a second, in this many
/// steps (each a write).
const BREATHE_HZ: f32 = 0.8;
const BREATHE_STEPS: f32 = 12.0;

/// A card's ground, a slot's where it is empty, and what a cool darkens its
/// picture with and the lit rest of it is tinted.
const GROUND: Color = Color::srgba(0.025, 0.03, 0.042, 0.94);
const EMPTY: Color = Color::srgba(0.03, 0.05, 0.08, 0.28);
const EMPTY_EDGE: Color = Color::srgba(0.74, 0.88, 1.0, 0.16);
const COOLING: Color = Color::srgba(0.0, 0.005, 0.015, 0.68);
const HALF_LIT: Color = Color::srgb(0.62, 0.62, 0.62);
/// A key's cap on a hand's picture, solid; and on an offer's, in the colour of
/// what to press (`ui::go`'s).
const CAP: (Color, Color, Color) = (Color::srgba(0.02, 0.03, 0.05, 0.95), KEY_EDGE, Color::WHITE);
const TAKE: (Color, Color, Color) = (ui::MARK, ui::MARK, ui::GO_INK);
/// A pad's D-pad on a cap, but for the arm to press.
const D_PAD: Color = Color::srgb(0.36, 0.41, 0.48);
/// The frost bird's: its edge, its glow and its tag.
const ICE: Color = Color::srgb(0.86, 0.96, 1.0);
const ICE_GLOW: Color = Color::srgb(0.35, 0.75, 1.0);

/// A card's own colour, its picture's (`tools/cards.py`, `ACCENT`).
pub fn accent(c: u8) -> Color {
    match c {
        card::GRAPPLE => Color::srgb(1.0, 0.52, 0.16),
        card::REWIND => Color::srgb(0.66, 0.47, 1.0),
        card::BIRD => Color::srgb(0.55, 0.88, 1.0),
        card::LEAP => Color::srgb(0.55, 0.92, 0.28),
        card::SHOCK => Color::srgb(1.0, 0.86, 0.22),
        card::CLOAK => Color::srgb(0.16, 0.86, 0.74),
        _ => INK,
    }
}

/// Its pictures' name in `assets/cards`.
fn stem(c: u8) -> &'static str {
    match c {
        card::GRAPPLE => "grapple",
        card::REWIND => "rewind",
        card::BIRD => "bird",
        card::LEAP => "leap",
        card::SHOCK => "shock",
        _ => "cloak",
    }
}

/// The ultimate, dealt least.
fn rare(c: u8) -> bool {
    c == card::BIRD
}

/// Its two pictures, an offer's and a slot's: apart, as the UI's pictures
/// have no mips.
fn pictures(c: u8) -> [String; 2] {
    ["", "-s"].map(|s| format!("cards/{}{s}.jpg", stem(c)))
}

/// Every card's pictures, for the match that draws them (`stages.rs`).
pub fn files() -> impl Iterator<Item = PathBuf> {
    card::DECK.into_iter().flat_map(|(c, _)| pictures(c)).map(PathBuf::from)
}

/// What a card does, in one line: a number never parted from its unit where
/// it wraps.
pub fn line(c: u8) -> String {
    match c {
        card::GRAPPLE => format!("Pulls you to where you aim, up to {GRAPPLE_RANGE}\u{a0}m"),
        card::REWIND => format!("Back where you were {}\u{a0}s ago, shields too", REWIND_MS / 1000),
        card::BIRD => "Steer it with your aim. It strips shields".into(),
        card::LEAP => "Throws you the way you go, even in the air".into(),
        card::SHOCK => format!("Throws back every enemy within {SHOCK_RADIUS}\u{a0}m"),
        card::CLOAK => format!("Hides you from players for {}\u{a0}s, not generators", CLOAK_MS / 1000),
        _ => String::new(),
    }
}

/// The card an offer's would take the place of: with both hands full, the
/// first, held longer (`World::take_card`).
pub fn leaves(f: &Fighter) -> Option<u8> {
    f.cards.iter().all(|&c| c != card::NONE).then_some(f.cards[0])
}

/// An offer card's last line: what it costs. Whether that is a card.
fn cost(c: u8, leaves: Option<u8>) -> (String, bool) {
    match leaves {
        Some(out) => (format!("Replaces {}", card::name(out)), true),
        None => (format!("Ready every {} s", card::cool_ms(c) / 1000), false),
    }
}

/// Whether our cards are drawn, and may be played: in play in a match that
/// deals them.
fn dealt(s: &Session) -> bool {
    s.ready && !s.watch && s.core.rules.siege && s.core.phase() == Phase::Playing
}

/// Which of the four are there, by `touch::CARDS`' order: the two in hand,
/// the two offered.
pub fn there(s: &Session) -> [bool; 4] {
    if !dealt(s) {
        return [false; 4];
    }
    let f = s.core.own().0;
    let offer = f.offer_left > 0;
    [f.cards[0] != card::NONE, f.cards[1] != card::NONE, offer, offer]
}

/// Whole seconds left of `ticks`, rounded up.
fn secs(ticks: u16) -> u32 {
    (ticks as u32).div_ceil(TICK_HZ)
}

/// What takes or plays a card where we play: a word, or a way of a pad's
/// D-pad, drawn as one.
#[derive(Clone, Copy, PartialEq)]
struct Key {
    word: &'static str,
    way: Option<Vec2>,
}

/// Where the cards go and how big they are drawn, UI px.
#[derive(Clone, Copy, PartialEq)]
struct Spots {
    hands: [Rect; 2],
    offer: [Rect; 2],
    /// The screen's foot.
    foot: f32,
    /// What a px of the design is, and the UI's scale.
    u: f32,
    ui: f32,
    /// Buttons under a thumb: smaller, and no slot's key or name.
    thumbs: bool,
}

impl Spots {
    /// For a `w` by `h` window whose UI is drawn at `ui`.
    fn of(w: f32, h: f32, ui: f32, touch: &Touch) -> Spots {
        if touch.on {
            let r = touch.lay.cards.map(|r| Rect {
                min: r.min / ui,
                max: r.max / ui,
            });
            return Spots {
                hands: [r[0], r[1]],
                offer: [r[2], r[3]],
                foot: h / ui,
                u: touch.lay.k / ui,
                ui,
                thumbs: true,
            };
        }
        let mid = Vec2::new(w, 2.0 * h) * 0.5 / ui;
        // A pair of `size`, `gap` apart, their foot `up` from the screen's.
        let pair = |size: Vec2, gap: f32, up: f32| {
            [-0.5, 0.5].map(|side| {
                let at = mid + Vec2::new(side * (size.x + gap), -up - size.y * 0.5);
                Rect::from_center_size(at, size)
            })
        };
        Spots {
            hands: pair(Vec2::splat(SLOT), SLOT_GAP, SLOT_FOOT),
            offer: pair(CARD, CARD_GAP, CARD_FOOT),
            foot: h / ui,
            u: 1.0,
            ui,
            thumbs: false,
        }
    }

    /// Type of `px` of the design, kept legible.
    fn type_px(&self, px: f32) -> f32 {
        words::legible(px * self.u, self.ui)
    }
}

/// The hands' root, over the whole screen: on the visor with the HUD, but
/// flat over it on glass, where a button is where it is drawn (the visor bends
/// what it shows, and trails the head).
#[derive(Component)]
pub struct HandsRoot {
    visor: Entity,
    flat: Entity,
}

/// The offer's: always flat, since the board it is drawn over is, and nothing
/// on the visor is over what isn't.
#[derive(Component)]
pub struct OfferRoot;

/// What moves of a card once it is built, by its place (0 or 1).
#[derive(Component, Clone, Copy, PartialEq)]
pub enum Bit {
    /// A slot whole, its frame, its picture, the dark over it, the seconds
    /// and the flash.
    Slot(usize),
    Frame(usize),
    Picture(usize),
    Dark(usize),
    Secs(usize),
    Flash(usize),
    /// An offer's card; the head over them, its bar and its seconds.
    Offered(usize),
    Head,
    Bar,
    Left,
}

/// After the HUD's and the scores' roots, which are hidden off a match.
pub fn setup(mut commands: Commands, hud: Query<Entity, With<HudRoot>>, scores: Query<Entity, With<ScoresRoot>>) {
    let (Ok(visor), Ok(flat)) = (hud.single(), scores.single()) else {
        return;
    };
    let whole = || Node {
        position_type: PositionType::Absolute,
        width: Val::Percent(100.0),
        height: Val::Percent(100.0),
        ..default()
    };
    commands.spawn((ChildOf(visor), HandsRoot { visor, flat }, whole()));
    commands.spawn((ChildOf(flat), OfferRoot, whole(), GlobalZIndex(OFFER_Z)));
}

/// A hand as it was last frame, and what it is in the middle of, each by
/// when it began.
#[derive(Clone, Copy, Default)]
struct Hand {
    card: u8,
    cool: u16,
    /// Its cool is a missed hook's moment.
    missed: bool,
    landed: Option<f32>,
    flashed: Option<f32>,
    shook: Option<f32>,
}

/// An offer from when it came: its cards, the one we asked for, and when it
/// went and which was taken, to which hand.
#[derive(Clone, Copy)]
struct Offer {
    cards: [u8; 2],
    since: f32,
    asked: Option<usize>,
    gone: Option<(f32, Option<(usize, usize)>)>,
}

/// The cards from frame to frame in one match.
#[derive(Clone, Copy, Default)]
struct Table {
    hands: [Hand; 2],
    /// We have had a card.
    had: bool,
    offer: Option<Offer>,
    buttons: u16,
}

/// A missed hook's cool, ticks, and how much a cool must grow in a frame to
/// have begun: less is the prediction put right.
const MISS: u16 = ticks(GRAPPLE_MISS_COOL_MS) as u16;
const BEGUN: u16 = 5;

impl Table {
    /// A frame of our fighter at `now`; the first of a match (`fresh`) has
    /// nothing happen in it.
    fn step(&mut self, f: &Fighter, now: f32, fresh: bool) {
        let went = f.last_buttons & !self.buttons;
        self.buttons = f.last_buttons;
        let was = self.hands;
        for (k, h) in self.hands.iter_mut().enumerate() {
            let (c, cool) = (f.cards[k], f.card_cool[k]);
            let pressed = went & [CARD_A, CARD_B][k] != 0 && !fresh;
            if c != h.card {
                // The second hand's, moved up as a third is taken, is no new
                // card.
                let moved = k == 0 && c == was[1].card;
                *h = Hand {
                    card: c,
                    landed: (!fresh && !moved && c != card::NONE).then_some(now),
                    ..default()
                };
            } else if c != card::NONE {
                let begun = cool > h.cool + BEGUN;
                if begun {
                    h.missed = c == card::GRAPPLE && cool <= MISS;
                }
                if cool == 0 && h.cool > 0 && !h.missed {
                    h.flashed = Some(now);
                }
                // Still cooling, a hook that met nothing, or one that can't be
                // played here (a seat, the flag, dead).
                if pressed && (!begun || h.missed) {
                    h.shook = Some(now);
                }
            }
            h.cool = cool;
            self.had |= c != card::NONE;
        }
        if f.offer_left > 0 {
            if self.offer.is_none_or(|o| o.cards != f.offer || o.gone.is_some()) {
                self.offer = Some(Offer {
                    cards: f.offer,
                    since: if fresh { now - IN_S } else { now },
                    asked: None,
                    gone: None,
                });
            }
            if let Some(o) = self.offer.as_mut() {
                let ask = [PICK_A, PICK_B].iter().position(|b| went & b != 0);
                o.asked = o.asked.or(ask);
            }
        } else if let Some(o) = self.offer.as_mut() {
            match o.gone {
                None => {
                    let to = |c: u8| f.cards.iter().position(|&h| h == c);
                    let took = (0..2).find_map(|k| Some((k, to(o.cards[k])?)));
                    o.gone = Some((now, took));
                }
                Some((at, _)) if now - at > OUT_S => self.offer = None,
                _ => {}
            }
        }
    }
}

/// How far through `s` seconds from `at` it is, 0 to 1 and there it stays.
fn through(now: f32, at: f32, s: f32) -> f32 {
    ((now - at) / s).clamp(0.0, 1.0)
}

/// Where an offer's card `k` is at `now`, off its place: how far (UI px) and
/// how big.
fn offered_at(o: &Offer, k: usize, now: f32, at: &Spots) -> (Vec2, f32) {
    let below = at.foot - at.offer[0].min.y + HEAD * at.u;
    if let Some((gone, took)) = o.gone {
        let u = through(now, gone, OUT_S);
        return match took {
            Some((i, hand)) if i == k => {
                let to = at.hands[hand].center() - at.offer[k].center();
                let small = at.hands[hand].width() / at.offer[k].width();
                let e = u * u * (3.0 - 2.0 * u);
                (to * e, 1.0 + (small - 1.0) * e)
            }
            _ => (Vec2::new(0.0, below * u * u), 1.0),
        };
    }
    let u = 1.0 - through(now, o.since, IN_S);
    let small = if o.asked == Some(k) { 0.95 } else { 1.0 };
    (Vec2::new(0.0, below * u * u * u), small)
}

/// What the hands and an offer were built of: built again for another.
#[derive(Clone, Copy, PartialEq)]
struct BuiltHands {
    at: Spots,
    cards: [u8; 2],
    keys: [Key; 2],
}
#[derive(Clone, Copy, PartialEq)]
struct BuiltOffer {
    at: Spots,
    cards: [u8; 2],
    keys: [Key; 2],
    leaves: Option<u8>,
}

/// The pictures, an offer's and a slot's by the card.
type Pictures = [[Handle<Image>; 2]; card::KINDS as usize];

/// What [`draw`] keeps: the match it is about, its table, and what is built.
#[derive(Default)]
pub struct Kept {
    of: Option<(u32, u32)>,
    table: Table,
    pictures: Option<Pictures>,
    hands: Option<BuiltHands>,
    offer: Option<BuiltOffer>,
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn draw(
    mut commands: Commands,
    link: NonSend<crate::LinkRes>,
    gen: Option<Res<crate::front::LinkGen>>,
    assets: Res<AssetServer>,
    (binds, touch): (Res<Binds>, Res<Touch>),
    (time, scale): (Res<Time>, Res<UiScale>),
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
    (hands, offers): (Query<(Entity, &HandsRoot)>, Query<Entity, With<OfferRoot>>),
    mut bits: Query<(
        &Bit,
        &mut Node,
        &mut UiTransform,
        &mut BackgroundColor,
        &mut BorderColor,
        Option<&mut ImageNode>,
        Option<&mut Text>,
        Option<&mut BoxShadow>,
    )>,
    mut kept: Local<Kept>,
) {
    let (Ok(win), Ok((hands, root)), Ok(offers)) = (windows.single(), hands.single(), offers.single()) else {
        return;
    };
    let kept = &mut *kept;
    let s = link.0.session();
    // Asked for as soon as the match says it deals them: its loading screen
    // waits for them (`stages.rs`).
    if s.ready && s.core.rules.siege && kept.pictures.is_none() {
        let mut p = Pictures::default();
        for (c, _) in card::DECK {
            p[c as usize] = pictures(c).map(|f| assets.load(f));
        }
        kept.pictures = Some(p);
    }
    let of = dealt(s).then(|| (gen.map_or(0, |g| g.0), s.welcomes));
    let fresh = kept.of != of;
    if fresh {
        (kept.of, kept.table) = (of, Table::default());
        for root in [hands, offers] {
            commands.entity(root).despawn_related::<Children>();
        }
        (kept.hands, kept.offer) = (None, None);
    }
    let (true, Some(pictures)) = (of.is_some(), &kept.pictures) else {
        return;
    };
    let now = time.elapsed_secs();
    let f = s.core.own().0;
    kept.table.step(f, now, fresh);
    let table = &kept.table;

    let at = Spots::of(win.width(), win.height(), scale.0, &touch);
    let key = |a: Action| Key {
        word: crate::touch::key(&binds, &touch, a),
        way: touch.pad.way(a),
    };
    // What isn't built yet moves from the next frame: it is built where it
    // starts.
    let want = table.had.then(|| BuiltHands {
        at,
        cards: f.cards,
        keys: [key(Action::CardA), key(Action::CardB)],
    });
    if kept.hands != want {
        kept.hands = want;
        commands.entity(hands).despawn_related::<Children>();
        if let Some(b) = want {
            let on = if at.thumbs { root.flat } else { root.visor };
            commands.entity(hands).insert(ChildOf(on)).with_children(|c| {
                for k in 0..2 {
                    slot(c, k, &b, pictures);
                }
            });
        }
    }
    let want = table.offer.map(|o| match (o.gone, kept.offer) {
        // On its way out it is what it was.
        (Some(_), Some(was)) => was,
        _ => BuiltOffer {
            at,
            cards: o.cards,
            keys: [key(Action::PickA), key(Action::PickB)],
            leaves: leaves(f),
        },
    });
    if kept.offer != want {
        kept.offer = want;
        commands.entity(offers).despawn_related::<Children>();
        if let (Some(b), Some(o)) = (want, &table.offer) {
            commands.entity(offers).with_children(|c| {
                head(c, &b, offered_at(o, 0, now, &b.at).0);
                for k in 0..2 {
                    offered(c, k, &b, pictures, offered_at(o, k, now, &b.at));
                }
            });
        }
    }

    // A card can't be played from a seat, nor with the flag, nor dead.
    let idle = f.riding().is_some() || f.flag || !f.alive;
    let left = f.offer_left as f32 / TICK_HZ as f32;
    let breath = ((now * BREATHE_HZ * core::f32::consts::TAU).sin() * 0.5 + 0.5) * BREATHE_STEPS;
    let breath = breath.round() / BREATHE_STEPS;
    for (bit, mut n, mut xf, mut bg, mut edge, img, text, glow) in &mut bits {
        match *bit {
            Bit::Slot(k) => {
                let h = &table.hands[k];
                let shake = h.shook.map_or(1.0, |t| through(now, t, SHAKE_S));
                let x = SHAKE_PX * at.u * (shake * SHAKES * core::f32::consts::TAU).sin() * (1.0 - shake);
                let land = h.landed.map_or(1.0, |t| through(now, t, LAND_S));
                let big = 1.0 + 0.3 * (1.0 - land) * (1.0 - land);
                moved(&mut xf, Vec2::new(x, 0.0), big);
            }
            Bit::Frame(k) => {
                let h = &table.hands[k];
                let shaking = h.shook.is_some_and(|t| now - t < SHAKE_S);
                let ink = if h.card == card::NONE {
                    EMPTY_EDGE
                } else if shaking {
                    ui::BAD
                } else if k == 0 && leaves(f).is_some() && f.offer_left > 0 {
                    // The one an offer's would replace.
                    ui::MARK
                } else if h.cool > 0 || idle {
                    accent(h.card).with_alpha(0.35)
                } else if rare(h.card) {
                    ICE
                } else {
                    accent(h.card)
                };
                edge.set_if_neq(BorderColor::all(ink));
            }
            Bit::Picture(k) => {
                let lit = table.hands[k].cool == 0 && !idle;
                let ink = if lit { Color::WHITE } else { HALF_LIT };
                if let Some(mut img) = img {
                    if img.color != ink {
                        img.color = ink;
                    }
                }
            }
            Bit::Dark(k) => {
                let h = &table.hands[k];
                let whole = if h.missed {
                    MISS
                } else {
                    ticks(card::cool_ms(h.card)) as u16
                };
                // By whole px: a write is a layout.
                let side = at.hands[k].height();
                let tall = (side * h.cool as f32 / whole.max(1) as f32).min(side).ceil();
                if n.height != Val::Px(tall) {
                    n.height = Val::Px(tall);
                }
            }
            Bit::Secs(k) => {
                let h = &table.hands[k];
                let left = if h.missed { 0 } else { secs(h.cool) };
                if let Some(mut t) = text {
                    number(&mut t, left);
                }
            }
            Bit::Flash(k) => {
                let h = &table.hands[k];
                let since = |t: Option<f32>, s: f32| 1.0 - t.map_or(1.0, |t| through(now, t, s));
                let a = since(h.flashed, FLASH_S).max(since(h.landed, FLASH_S) * 0.7);
                bg.set_if_neq(BackgroundColor(Color::srgba(1.0, 1.0, 1.0, FLASH_A * a * a)));
            }
            Bit::Offered(k) => {
                let (Some(o), Some(b)) = (&table.offer, &kept.offer) else {
                    continue;
                };
                let (off, big) = offered_at(o, k, now, &b.at);
                moved(&mut xf, off, big);
                let ink = match (o.asked == Some(k), rare(o.cards[k])) {
                    (true, _) => Color::WHITE,
                    (_, true) => ICE,
                    _ => accent(o.cards[k]).with_alpha(0.75),
                };
                edge.set_if_neq(BorderColor::all(ink));
                if let Some(mut glow) = glow.filter(|_| rare(o.cards[k])) {
                    glow.set_if_neq(shine(b.at.u, breath));
                }
            }
            Bit::Head => {
                if let (Some(o), Some(b)) = (&table.offer, &kept.offer) {
                    // It goes with a card not taken.
                    let still = o.gone.and_then(|g| g.1).map_or(0, |(k, _)| 1 - k);
                    moved(&mut xf, offered_at(o, still, now, &b.at).0, 1.0);
                }
            }
            Bit::Bar => {
                let share = f.offer_left as f32 / card::offer_ticks(f.cards) as f32;
                let w = Val::Percent((share.min(1.0) * 200.0).ceil() * 0.5);
                if n.width != w {
                    n.width = w;
                }
                let ink = if left < HURRY_S { ui::BAD } else { ui::MARK };
                bg.set_if_neq(BackgroundColor(ink));
            }
            Bit::Left => {
                if let Some(mut t) = text {
                    number(&mut t, secs(f.offer_left));
                }
            }
        }
    }
}

fn moved(xf: &mut Mut<UiTransform>, by: Vec2, big: f32) {
    let (by, big) = (Val2::px(by.x, by.y), Vec2::splat(big));
    if xf.translation != by || xf.scale != big {
        (xf.translation, xf.scale) = (by, big);
    }
}

/// A number written when it changes; none for nought.
fn number(t: &mut Mut<Text>, n: u32) {
    let mut buf = [0u8; 10];
    let mut i = buf.len();
    let mut v = n;
    while v > 0 {
        i -= 1;
        buf[i] = b'0' + (v % 10) as u8;
        v /= 10;
    }
    let s = core::str::from_utf8(&buf[i..]).unwrap_or("");
    if t.0 != s {
        t.0 = s.to_string();
    }
}

/// The frost bird's glow round its card, `breath` 0 to 1.
fn shine(u: f32, breath: f32) -> BoxShadow {
    BoxShadow::new(
        ICE_GLOW.with_alpha(0.35 + 0.4 * breath),
        Val::ZERO,
        Val::ZERO,
        Val::Px((1.0 + breath) * u),
        Val::Px((10.0 + 6.0 * breath) * u),
    )
}

fn placed(r: Rect) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: Val::Px(r.min.x),
        top: Val::Px(r.min.y),
        width: Val::Px(r.width()),
        height: Val::Px(r.height()),
        ..default()
    }
}

/// Over the whole of what it is in.
fn over() -> Node {
    Node {
        position_type: PositionType::Absolute,
        width: Val::Percent(100.0),
        height: Val::Percent(100.0),
        justify_content: JustifyContent::Center,
        align_items: AlignItems::Center,
        ..default()
    }
}

/// A key on its cap, kept to about `wide`; a way of the D-pad, the cross
/// with that arm lit.
fn cap(c: &mut ChildSpawnerCommands, key: Key, px: f32, wide: f32, at: &Spots, inks: (Color, Color, Color)) {
    let Some(way) = key.way else {
        let fits = wide / (key.word.len() as f32 * 0.66 + 1.0);
        let px = words::legible(px.min(fits), at.ui);
        c.spawn(words::cap(key.word, px, at.ui, inks));
        return;
    };
    let side = px * 1.9;
    let (arm, reach) = (side * 0.28, side * 0.29);
    let lit = if inks == TAKE { ui::MARK } else { Color::WHITE };
    let edge = (1.0 / at.ui).max(1.0);
    c.spawn((
        Node {
            width: Val::Px(side + 2.0 * edge),
            height: Val::Px(side + 2.0 * edge),
            border: UiRect::all(Val::Px(edge)),
            border_radius: BorderRadius::all(Val::Px(3.0)),
            ..default()
        },
        BackgroundColor(CAP.0),
        BorderColor::all(inks.1),
    ))
    .with_children(|c| {
        let mut bar = |mid: Vec2, size: Vec2, ink: Color| {
            let r = Rect::from_center_size(Vec2::splat(side * 0.5) + mid, size);
            c.spawn((placed(r), BackgroundColor(ink)));
        };
        bar(Vec2::ZERO, Vec2::new(arm + 2.0 * reach, arm), D_PAD);
        bar(Vec2::ZERO, Vec2::new(arm, arm + 2.0 * reach), D_PAD);
        let size = Vec2::splat(arm) + way.abs() * (reach - arm);
        bar(way * (arm + reach) * 0.5, size, lit);
    });
}

/// A corner of a picture that a cap or a tag sits on, a hair outside it.
fn corner(top: bool, u: f32) -> Node {
    let out = Val::Px(-3.0 * u);
    Node {
        position_type: PositionType::Absolute,
        left: out,
        top: if top { out } else { Val::Auto },
        bottom: if top { Val::Auto } else { out },
        ..default()
    }
}

/// Hand `k`'s slot.
fn slot(c: &mut ChildSpawnerCommands, k: usize, b: &BuiltHands, pictures: &Pictures) {
    let (at, held) = (&b.at, b.cards[k]);
    let u = at.u;
    let empty = held == card::NONE;
    c.spawn((Bit::Slot(k), placed(at.hands[k]))).with_children(|c| {
        c.spawn((
            Bit::Frame(k),
            Node {
                overflow: Overflow::clip(),
                border: UiRect::all(Val::Px((2.0 * u).max(1.0 / at.ui))),
                border_radius: BorderRadius::all(Val::Px(5.0 * u)),
                ..over()
            },
            BackgroundColor(if empty { EMPTY } else { GROUND }),
            BorderColor::all(EMPTY_EDGE),
        ))
        .with_children(|c| {
            if empty {
                return;
            }
            c.spawn((
                Bit::Picture(k),
                over(),
                ImageNode::new(pictures[held as usize][1].clone()),
            ));
            c.spawn((
                Bit::Dark(k),
                Node {
                    top: Val::Px(0.0),
                    height: Val::Px(0.0),
                    ..over()
                },
                BackgroundColor(COOLING),
            ));
            c.spawn(over()).with_child((
                Bit::Secs(k),
                Text::new(""),
                ui::display(at.type_px(26.0)),
                TextColor(Color::WHITE),
                SHADOW,
            ));
            c.spawn((Bit::Flash(k), over(), BackgroundColor(Color::NONE)));
        });
        if empty || at.thumbs {
            return;
        }
        c.spawn(corner(false, u))
            .with_children(|c| cap(c, b.keys[k], 13.0 * u, SLOT * u, at, CAP));
        c.spawn(Node {
            position_type: PositionType::Absolute,
            top: Val::Percent(100.0),
            left: Val::Px(-SLOT_GAP * 0.5),
            right: Val::Px(-SLOT_GAP * 0.5),
            margin: UiRect::top(Val::Px(5.0)),
            justify_content: JustifyContent::Center,
            ..default()
        })
        .with_child((
            Text::new(card::name(held)),
            ui::bold(at.type_px(SLOT_NAME)),
            TextColor(INK),
            TextLayout::new_with_no_wrap(),
            SHADOW,
        ));
    });
}

/// The line over an offer: what to do, the seconds and their bar; on glass
/// the bar alone.
fn head(c: &mut ChildSpawnerCommands, b: &BuiltOffer, off: Vec2) {
    let at = &b.at;
    let u = at.u;
    let both = at.offer[0].union(at.offer[1]);
    let r = Rect {
        min: Vec2::new(both.min.x, both.min.y - (HEAD + 3.0) * u),
        max: Vec2::new(both.max.x, both.min.y - 3.0 * u),
    };
    c.spawn((
        Bit::Head,
        Node {
            flex_direction: FlexDirection::Column,
            justify_content: JustifyContent::FlexEnd,
            row_gap: Val::Px(2.0 * u),
            ..placed(r)
        },
        UiTransform::from_translation(Val2::px(off.x, off.y)),
    ))
    .with_children(|c| {
        if !at.thumbs {
            c.spawn(Node {
                justify_content: JustifyContent::SpaceBetween,
                padding: UiRect::horizontal(Val::Px(3.0 * u)),
                ..default()
            })
            .with_children(|c| {
                let px = at.type_px(15.0);
                c.spawn((Text::new("TAKE A CARD"), ui::bold(px), TextColor(ui::MARK), SHADOW));
                c.spawn((Bit::Left, Text::new(""), ui::bold(px), TextColor(ui::TITLE), SHADOW));
            });
        }
        c.spawn((
            Node {
                height: Val::Px(BAR * u),
                border_radius: BorderRadius::all(Val::Px(2.0 * u)),
                ..default()
            },
            BackgroundColor(GROUND),
        ))
        .with_child((
            Bit::Bar,
            Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                border_radius: BorderRadius::all(Val::Px(2.0 * u)),
                ..default()
            },
            BackgroundColor(ui::MARK),
        ));
    });
}

/// An offer's card `k`, spawned `off` its place and so `big`.
fn offered(c: &mut ChildSpawnerCommands, k: usize, b: &BuiltOffer, pictures: &Pictures, (off, big): (Vec2, f32)) {
    let (at, card) = (&b.at, b.cards[k]);
    let u = at.u;
    let edge = 2.0 * u;
    // The picture fills the card's height; on glass the words need the room.
    let (pad, side, name, small) = if at.thumbs {
        (5.0 * u, 60.0 * u, 15.0, 11.0)
    } else {
        (6.0 * u, CARD.y - 2.0 * (6.0 + 2.0), 24.0, 15.0)
    };
    let mut xf = UiTransform::from_translation(Val2::px(off.x, off.y));
    xf.scale = Vec2::splat(big);
    let mut e = c.spawn((
        Bit::Offered(k),
        Node {
            border: UiRect::all(Val::Px(edge)),
            border_radius: BorderRadius::all(Val::Px(7.0 * u)),
            padding: UiRect::all(Val::Px(pad)),
            column_gap: Val::Px(if at.thumbs { 6.0 } else { 12.0 } * u),
            align_items: AlignItems::Center,
            ..placed(at.offer[k])
        },
        xf,
        BackgroundColor(GROUND),
        BorderColor::all(accent(card)),
    ));
    if rare(card) {
        e.insert(shine(u, 0.0));
    }
    e.with_children(|c| {
        c.spawn(Node {
            width: Val::Px(side),
            height: Val::Px(side),
            flex_shrink: 0.0,
            ..default()
        })
        .with_children(|c| {
            let mut n = over();
            n.border_radius = BorderRadius::all(Val::Px(4.0 * u));
            c.spawn((
                n,
                ImageNode::new(pictures[card as usize][usize::from(at.thumbs)].clone()),
            ));
            // On glass the card is the button.
            let (key, px) = if at.thumbs {
                (Key { word: "TAP", way: None }, 10.0)
            } else {
                (b.keys[k], 23.0)
            };
            c.spawn(corner(false, u))
                .with_children(|c| cap(c, key, px * u, side, at, TAKE));
            if rare(card) {
                c.spawn(corner(true, u)).with_child((
                    Node {
                        padding: UiRect::axes(Val::Px(5.0 * u), Val::Px(1.0 * u)),
                        border_radius: BorderRadius::all(Val::Px(2.0 * u)),
                        ..default()
                    },
                    BackgroundColor(ui::MARK),
                    children![(
                        Text::new("RARE"),
                        ui::bold(at.type_px(if at.thumbs { 9.0 } else { 12.0 })),
                        TextColor(ui::GO_INK),
                    )],
                ));
            }
        });
        c.spawn(Node {
            flex_direction: FlexDirection::Column,
            flex_grow: 1.0,
            flex_basis: Val::Px(0.0),
            height: Val::Percent(100.0),
            justify_content: if at.thumbs {
                JustifyContent::Center
            } else {
                JustifyContent::FlexStart
            },
            row_gap: Val::Px(if at.thumbs { 1.0 } else { 5.0 } * u),
            ..default()
        })
        .with_children(|c| {
            let ink = if rare(card) { ICE } else { accent(card) };
            c.spawn((
                Text::new(card::name(card)),
                ui::display(at.type_px(name)),
                TextColor(ink),
                TextLayout::new_with_no_wrap(),
            ));
            c.spawn((
                Text::new(line(card)),
                ui::semibold(at.type_px(small)),
                TextColor(ui::TITLE),
            ));
            let (cost, card) = cost(card, b.leaves);
            // On glass there is room for it only when it is a card.
            if card || !at.thumbs {
                c.spawn((
                    Node {
                        margin: UiRect::top(if at.thumbs { Val::ZERO } else { Val::Auto }),
                        ..default()
                    },
                    Text::new(cost),
                    ui::bold(at.type_px(small - 1.5)),
                    TextColor(if card { ui::MARK } else { ui::DIM }),
                    TextLayout::new_with_no_wrap(),
                ));
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn holding(cards: [u8; 2]) -> Fighter {
        Fighter {
            cards,
            alive: true,
            ..Fighter::default()
        }
    }

    /// Every card dealt has a line, short enough for a phone's card, with
    /// the sim's numbers in it.
    #[test]
    fn a_card_says_what_it_does() {
        for (c, _) in card::DECK {
            let l = line(c);
            assert!((20..=48).contains(&l.len()), "{}: {l:?}", card::name(c));
        }
        assert_eq!(line(card::GRAPPLE), "Pulls you to where you aim, up to 32\u{a0}m");
        assert_eq!(line(card::REWIND), "Back where you were 5\u{a0}s ago, shields too");
        assert_eq!(line(card::SHOCK), "Throws back every enemy within 8\u{a0}m");
        assert_eq!(
            line(card::CLOAK),
            "Hides you from players for 15\u{a0}s, not generators"
        );
    }

    /// With a hand free it says how often it can be played; with both full,
    /// the card that leaves, which is the one the sim lets go.
    #[test]
    fn an_offer_with_full_hands_says_what_leaves() {
        let mut f = holding([card::NONE, card::LEAP]);
        assert_eq!(leaves(&f), None);
        assert_eq!(cost(card::SHOCK, leaves(&f)), ("Ready every 25 s".into(), false));
        f.cards = [card::LEAP, card::BIRD];
        assert_eq!(cost(card::SHOCK, leaves(&f)), ("Replaces LEAP".into(), true));
    }

    /// A slot flashes when its card is ready again, and shakes when its key
    /// does nothing: cooling, or a hook that met nothing; never for a play.
    #[test]
    fn a_slot_says_when_it_is_ready_and_when_it_is_not() {
        let mut t = Table::default();
        let mut f = holding([card::GRAPPLE, card::NONE]);
        t.step(&f, 0.0, true);
        assert!(t.had && t.hands[0].landed.is_none(), "held when we came");
        let mut press = |t: &mut Table, cool: u16, now: f32| {
            f.last_buttons = CARD_A;
            f.card_cool[0] = cool;
            t.step(&f, now, false);
            f.last_buttons = 0;
            t.step(&f, now, false);
        };
        press(&mut t, ticks(GRAPPLE_COOL_MS) as u16, 1.0);
        assert_eq!(t.hands[0].shook, None, "played");
        press(&mut t, 40, 2.0);
        assert_eq!(t.hands[0].shook, Some(2.0), "still cooling");
        press(&mut t, 0, 3.0);
        assert_eq!(t.hands[0].flashed, Some(3.0));
        press(&mut t, MISS, 4.0);
        assert!(t.hands[0].missed && t.hands[0].shook == Some(4.0));
        press(&mut t, 0, 5.0);
        assert_eq!(t.hands[0].flashed, Some(3.0), "a miss is no wait");
    }

    /// The card taken goes to its hand and the other drops; a third moves
    /// the second up without landing it again.
    #[test]
    fn a_card_taken_goes_to_its_hand() {
        let mut t = Table::default();
        let mut f = holding([card::LEAP, card::SHOCK]);
        t.step(&f, 0.0, true);
        f.offer = [card::CLOAK, card::BIRD];
        f.offer_left = 100;
        t.step(&f, 1.0, false);
        f.last_buttons = PICK_B;
        t.step(&f, 1.1, false);
        assert_eq!(t.offer.unwrap().asked, Some(1));
        (f.cards, f.offer, f.offer_left) = ([card::SHOCK, card::BIRD], [card::NONE; 2], 0);
        t.step(&f, 1.2, false);
        assert_eq!(t.offer.unwrap().gone, Some((1.2, Some((1, 1)))));
        assert_eq!((t.hands[0].landed, t.hands[1].landed), (None, Some(1.2)));
        t.step(&f, 2.0, false);
        assert!(t.offer.is_none());
    }

    /// On a keyboard's screen: under the crosshair and its prompt, over the
    /// hands, none on another.
    #[test]
    fn an_offer_is_clear_of_the_crosshair_and_the_hands() {
        for (w, h) in [(1280.0_f32, 720.0_f32), (1920.0, 1080.0), (1024.0, 768.0)] {
            let ui = (w / 1280.0).min(h / 720.0).min(1.0);
            let at = Spots::of(w, h, ui, &Touch::default());
            let top = at.offer[0].min.y - HEAD - 3.0;
            assert!(top * ui > h * 0.6, "{w}x{h}: from {top}");
            assert!(at.offer[0].max.y < at.hands[0].min.y);
            assert!(at.offer[0].max.x < at.offer[1].min.x && at.offer[0].min.x > 0.0);
            assert!(at.hands[1].max.y + SLOT_FOOT <= h / ui + 0.1);
        }
    }
}
