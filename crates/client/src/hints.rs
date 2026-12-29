//! Hints: the few things people new to this miss, said one at a time low on
//! the screen in their first casual matches: a grenade, a blow, the other
//! gun, the scope; and in Siege what its rings, its towers and its cards
//! want of you, before those. (Getting into a vehicle and picking up a gun have the USE
//! prompt already, `hud::prompt`.)
//!
//! A hint goes the moment its thing is done, and a thing done is never told
//! again on this machine, whether its hint had come up or not: the settings
//! file keeps a line for each (`hint.grenade = done`). So whoever knows the
//! game sees one for a moment at most. It waits for a quiet moment and goes
//! when that ends ([`Coach`]). Never in a ranked match, nor over somebody
//! else's.
//!
//! What is quiet is told by what is on the screen already (we are hit, we
//! fire, the crosshair is red), never by who is near: a hint that kept away
//! for someone behind a wall would give them away.

use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use sim::arms::{arm, NONE};
use sim::card;
use sim::consts::{TOWER_EYE, TOWER_RANGE};
use sim::fighter::Fighter;
use sim::geom::V3;
use sim::world::Phase;

use crate::binds::Action;
use crate::hud::{self, HudRoot, HudState};
use crate::settings::Settings;
use crate::siege::Siege;
use crate::words::{cap, legible, Hands, Seat};
use crate::{ui, LinkRes, Screen};

/// What is told, in the order it is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hint {
    /// Siege's: an offered card taken (first: an offer closes), an enemy
    /// ring stood in, a card in hand played, a tower come to behind minions.
    Take,
    Ring,
    Play,
    Wave,
    Grenade,
    Melee,
    Swap,
    Zoom,
}

pub const HINTS: [Hint; 8] = [
    Hint::Take,
    Hint::Ring,
    Hint::Play,
    Hint::Wave,
    Hint::Grenade,
    Hint::Melee,
    Hint::Swap,
    Hint::Zoom,
];

impl Hint {
    /// Its key in the settings file.
    pub fn token(self) -> &'static str {
        match self {
            Hint::Take => "hint.take",
            Hint::Ring => "hint.ring",
            Hint::Play => "hint.play",
            Hint::Wave => "hint.wave",
            Hint::Grenade => "hint.grenade",
            Hint::Melee => "hint.melee",
            Hint::Swap => "hint.swap",
            Hint::Zoom => "hint.zoom",
        }
    }

    /// The control that does it, if one does, for `f` as it is, and what it
    /// says beside that.
    fn says(self, f: &Fighter) -> (Option<Action>, &'static str) {
        let hand = if ready(f, 0) { Action::CardA } else { Action::CardB };
        match self {
            Hint::Take => (None, "PICK ONE OF THE TWO: KILLS AND RINGS EARN MORE"),
            Hint::Ring => (None, "FOLLOW THE BREAK MARK AND STAND IN THEIR RING"),
            Hint::Play => (Some(hand), "PLAY YOUR CARD: IT COMES BACK"),
            Hint::Wave => (None, "GENERATORS SHOOT MINIONS FIRST: GO IN BEHIND YOURS"),
            Hint::Grenade => (Some(Action::Grenade), "THROW A GRENADE"),
            Hint::Melee => (Some(Action::Melee), "HIT THEM UP CLOSE"),
            Hint::Swap => (Some(Action::Swap), "CHANGE WEAPON: YOU CARRY TWO"),
            Hint::Zoom => (Some(Action::Zoom), "LOOK DOWN THE SCOPE"),
        }
    }
}

/// Some of the hints: the ones done on this machine (`Settings::learnt`),
/// the ones that could be done now.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct HintSet(u8);

impl HintSet {
    pub fn has(self, h: Hint) -> bool {
        self.0 & 1 << h as u8 != 0
    }

    pub fn with(self, h: Hint) -> HintSet {
        self.with_if(h, true)
    }

    fn with_if(self, h: Hint, on: bool) -> HintSet {
        HintSet(self.0 | (on as u8) << h as u8)
    }

    fn or(self, o: HintSet) -> HintSet {
        HintSet(self.0 | o.0)
    }
}

/// How long a hint stays if it isn't done, seconds, and how long until the
/// next: after one that was (or that a fight took down), and one that wasn't.
const UP_S: f32 = 8.0;
const SOON_S: f32 = 4.0;
const LATER_S: f32 = 14.0;
/// One not done comes round again, this often in all till the game is
/// opened again: it isn't said for ever to somebody who won't.
const TIMES: u8 = 3;
/// Quiet: this long into our playing, and since we were hit and since we
/// fired, seconds.
const FIRST_S: f32 = crate::words::BANNER_S + 6.0;
const UNHURT_S: f32 = 5.0;
const HELD_FIRE_S: f32 = 2.0;
/// What we do is learnt from this long into our playing.
const SETTLED_S: f32 = 1.0;
/// Towers are told of from this near one, metres: on the way in, and not
/// yet under its fire.
const WAVE_M: f32 = 75.0;
/// The line, up from the bottom over a phone's scores
/// (`hud::score_corner`), and its type. In Siege it is over the cards and
/// the ring's bar (`marks::foot`).
const BOTTOM_PX: f32 = 158.0;
const LINE_PX: f32 = 15.0;

/// A frame, as far as a hint minds.
pub struct Moment {
    pub now: f32,
    /// Nothing else wants the eye.
    pub quiet: bool,
    pub can: HintSet,
    pub learnt: HintSet,
}

/// Which hint is up and since when, when the next may come, and how often
/// each has had its time.
#[derive(Default)]
pub struct Coach {
    up: Option<(Hint, f32)>,
    next_at: f32,
    had: [u8; HINTS.len()],
}

impl Coach {
    /// The hint to show now, if any.
    pub fn step(&mut self, m: &Moment) -> Option<Hint> {
        if let Some((h, since)) = self.up {
            let done = m.learnt.has(h);
            let spent = m.now - since >= UP_S;
            if done || spent || !m.quiet || !m.can.has(h) {
                self.up = None;
                self.had[h as usize] += (spent && !done) as u8;
                self.next_at = m.now + if spent && !done { LATER_S } else { SOON_S };
            }
        }
        if self.up.is_none() && m.quiet && m.now >= self.next_at {
            // The one told least, the first of those.
            self.up = HINTS
                .into_iter()
                .filter(|&h| !m.learnt.has(h) && m.can.has(h) && self.had[h as usize] < TIMES)
                .min_by_key(|&h| self.had[h as usize])
                .map(|h| (h, m.now));
        }
        self.up.map(|(h, _)| h)
    }
}

/// Hand `k` holds a card that may be played.
fn ready(f: &Fighter, k: usize) -> bool {
    f.cards[k] != card::NONE && f.card_cool[k] == 0
}

/// What of Siege's `f`, at `at`, could do now, and what it does: their ring
/// to stand in, and stood in; a tower of theirs ahead, and come under with
/// one of our `minions` nearer to it.
fn siege_now(s: &Siege, f: &Fighter, at: V3, minions: impl Iterator<Item = V3> + Clone) -> (HintSet, HintSet) {
    let none = HintSet::default();
    if !s.on || !f.alive || f.riding().is_some() {
        return (none, none);
    }
    let open = || s.standing(false).filter(|(_, r)| !r.shielded);
    let within = open().any(|(_, r)| r.here);
    let far = |r: V3, p: V3| (p - (r + V3::new(0.0, TOWER_EYE, 0.0))).len();
    let mut can = none.with_if(Hint::Ring, !within && open().next().is_some());
    let mut done = none.with_if(Hint::Ring, within);
    for (_, r) in s.standing(false) {
        let d = far(r.at, at);
        can = can.with_if(Hint::Wave, (TOWER_RANGE..WAVE_M).contains(&d));
        let led = d < TOWER_RANGE && minions.clone().any(|m| far(r.at, m) < d);
        done = done.with_if(Hint::Wave, led);
    }
    (can, done)
}

/// What `f` could do of them now: on foot, its hands free, with a grenade
/// to throw, a second gun, a scope; a card to take (dead, too) or to play.
fn can(f: &Fighter) -> HintSet {
    let free = f.alive && f.riding().is_none() && !f.flag;
    let one = free && !f.dual();
    HintSet::default()
        .with_if(Hint::Take, f.offer_left > 0)
        .with_if(Hint::Play, free && (ready(f, 0) || ready(f, 1)))
        .with_if(Hint::Grenade, one && f.grenades + f.stickies > 0)
        .with_if(Hint::Melee, free)
        .with_if(Hint::Swap, one && back(f) != NONE)
        .with_if(Hint::Zoom, one && arm(f.gun().arm).zoom_levels() > 0)
}

/// The gun on `f`'s back.
fn back(f: &Fighter) -> u8 {
    f.guns[1 - (f.cur as usize & 1)].arm
}

/// What our fighter did of them from one frame to the next. A swap puts
/// the gun that was on the back in the hand: a gun picked up, a respawn and
/// Gun Game's next rung change hands too, and are none.
fn did(was: &Fighter, f: &Fighter) -> HintSet {
    let alive = was.alive && f.alive;
    let took = was.offer_left > 0 && f.offer_left == 0 && f.cards != was.cards;
    let played = |k: usize| ready(was, k) && f.cards[k] == was.cards[k] && f.card_cool[k] > 0;
    HintSet::default()
        .with_if(Hint::Take, took)
        .with_if(Hint::Play, alive && (played(0) || played(1)))
        .with_if(Hint::Grenade, alive && f.gren_cool > was.gren_cool)
        .with_if(Hint::Melee, alive && f.melee_cool > was.melee_cool)
        .with_if(
            Hint::Swap,
            alive && f.cur != was.cur && back(was) != NONE && f.gun().arm == back(was),
        )
}

/// The line over the HUD.
#[derive(Component)]
pub struct HintLine;

pub fn setup(mut commands: Commands, root: Query<Entity, With<HudRoot>>) {
    let Ok(root) = root.single() else {
        return;
    };
    commands.spawn((
        ChildOf(root),
        HintLine,
        Node {
            position_type: PositionType::Absolute,
            width: Val::Percent(100.0),
            bottom: Val::Px(BOTTOM_PX),
            justify_content: JustifyContent::Center,
            ..default()
        },
    ));
}

/// What [`draw`] keeps from frame to frame: the hints, our fighter last
/// frame in the match it was in, when it last fired, and what is drawn.
#[derive(Default)]
pub struct Watch {
    coach: Coach,
    was: Option<((u32, u32), Fighter)>,
    fired_at: f32,
    drawn: Option<(Hint, Option<&'static str>)>,
}

/// Learns what is done, and puts up what isn't.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw(
    mut commands: Commands,
    link: NonSend<LinkRes>,
    hands: Hands,
    (time, scale, screen): (Res<Time>, Res<UiScale>, Res<State<Screen>>),
    (seat, st, seen): (Res<Seat>, Res<HudState>, Res<crate::Seen>),
    (look, opts, siege): (Res<crate::Look>, Res<crate::Opts>, Res<Siege>),
    front: Option<Res<crate::front::Front>>,
    window: Query<(&CursorOptions, &Window), With<PrimaryWindow>>,
    prompt: Query<&Visibility, With<hud::PromptRow>>,
    mut settings: ResMut<Settings>,
    mut line: Query<(Entity, &mut Node), With<HintLine>>,
    mut w: Local<Watch>,
) {
    let Ok((line, mut place)) = line.single_mut() else {
        return;
    };
    let w = &mut *w;
    let now = time.elapsed_secs();
    let core = &link.0.session().core;
    let (f, at) = core.own();
    let side = core.team & 1;
    let minions = core
        .latest()
        .minions()
        .iter()
        .filter(|m| m.team & 1 == side)
        .map(|m| m.pos);
    let (field, held) = siege_now(&siege, f, at, minions);
    let was = w.was.filter(|(of, _)| seat.of == Some(*of)).map(|(_, f)| f);
    w.was = seat.of.map(|of| (of, *f));
    if was.is_some_and(|was| was.shots != f.shots) {
        w.fired_at = now;
    }
    // A picture's hints (`Opts::hints`) are up at once, the autopilot
    // playing, and teach nothing.
    let ours = seat.of.is_some() && !hands.autopilot();
    // Not in the first moment: the fighter may still be the bot's whose seat
    // it was (`Session::awaited`), a snapshot behind the stream.
    if ours && seat.since.is_some_and(|at| now - at >= SETTLED_S) {
        let done = was.map_or(HintSet::default(), |was| did(&was, f));
        let learnt = settings.learnt.or(done).or(held).with_if(Hint::Zoom, look.zoom);
        if settings.learnt != learnt {
            settings.learnt = learnt;
        }
    }
    let taken = window.single().is_ok_and(|(c, _)| c.grab_mode != CursorGrabMode::None);
    let quiet = opts.hints
        || (ours
            && front.is_some_and(|f| !crate::front::rated(f.mode))
            && (taken || !hands.mouse_needed())
            && seat.since.is_some_and(|at| now - at >= FIRST_S)
            && st.hurt_ago(now) >= UNHURT_S
            && now - w.fired_at >= HELD_FIRE_S
            && !seen.on_target
            && !st.board
            && prompt.iter().all(|v| *v == Visibility::Hidden));
    let hint = w.coach.step(&Moment {
        now,
        quiet: quiet && seat.since.is_some() && *screen.get() == Screen::Playing && core.phase() == Phase::Playing,
        can: can(f).or(field),
        learnt: settings.learnt,
    });
    if hint.is_some() {
        let tall = window.single().map_or(0.0, |(_, w)| w.height() / scale.0);
        let (offer, bar) = (f.offer_left > 0, siege.here().is_some());
        let bottom = Val::Px(if siege.on {
            crate::marks::foot(tall, offer, hands.thumbs(), bar)
        } else {
            BOTTOM_PX
        });
        if place.bottom != bottom {
            place.bottom = bottom;
        }
    }
    let want = hint.map(|h| (h, h.says(f).0.map(|a| hands.key(a))));
    if w.drawn == want {
        return;
    }
    w.drawn = want;
    commands.entity(line).despawn_related::<Children>();
    let Some((h, key)) = want else {
        return;
    };
    let px = legible(LINE_PX, scale.0);
    commands.entity(line).with_children(|c| {
        c.spawn((
            Node {
                align_items: AlignItems::Center,
                column_gap: Val::Px(px * 0.7),
                padding: UiRect::axes(Val::Px(px * 0.7), Val::Px(px * 0.4)),
                border_radius: BorderRadius::all(Val::Px(4.0)),
                ..default()
            },
            BackgroundColor(hud::KEY_BG),
        ))
        .with_children(|c| {
            if let Some(key) = key {
                c.spawn(cap(key, px, scale.0, (hud::KEY_BG, hud::KEY_EDGE, hud::INK)));
            }
            c.spawn((ui::strong(h.says(f).1, px, hud::INK), hud::SHADOW));
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::arms::{AR, BR, MAGNUM};

    fn all() -> HintSet {
        HINTS.into_iter().fold(HintSet::default(), HintSet::with)
    }

    /// What Siege tells first, done with: any other mode's hints.
    fn slayer() -> HintSet {
        HINTS[..4].iter().fold(HintSet::default(), |s, &h| s.with(h))
    }

    fn at(now: f32, learnt: HintSet) -> Moment {
        Moment {
            now,
            quiet: true,
            can: all(),
            learnt,
        }
    }

    /// One at a time and in order; one ignored makes way for the next, comes
    /// round again, and is then left alone.
    #[test]
    fn they_come_in_order_and_give_up() {
        let mut c = Coach::default();
        let none = HintSet::default();
        let mut told: Vec<Hint> = Vec::new();
        let mut t = 0.0;
        while t < 1000.0 {
            let h = c.step(&at(t, none));
            if let Some(h) = h.filter(|h| told.last() != Some(h)) {
                told.push(h);
            }
            t += 0.25;
        }
        assert_eq!(told, HINTS.repeat(TIMES as usize));
        assert_eq!(c.step(&at(t, none)), None);
    }

    /// Done, it goes that frame, and is never told again: not this match
    /// nor, off the file, in the next.
    #[test]
    fn done_is_done() {
        let mut c = Coach::default();
        assert_eq!(c.step(&at(0.0, slayer())), Some(Hint::Grenade));
        let thrown = slayer().with(Hint::Grenade);
        assert_eq!(c.step(&at(1.0, thrown)), None);
        assert_eq!(c.step(&at(1.0 + SOON_S, thrown)), Some(Hint::Melee));
        // The next match, with the rest learnt but the scope.
        let but_zoom = thrown.with(Hint::Melee).with(Hint::Swap);
        let mut c = Coach::default();
        assert_eq!(c.step(&at(0.0, but_zoom)), Some(Hint::Zoom));
        let mut c = Coach::default();
        assert_eq!(c.step(&at(0.0, all())), None);
    }

    /// A fight takes it down, and it is told again once that is over: it
    /// hasn't had its time. One that can't be done now waits.
    #[test]
    fn it_waits_for_a_quiet_moment_and_for_the_thing_to_be_possible() {
        let mut c = Coach::default();
        let none = slayer();
        assert_eq!(c.step(&at(0.0, none)), Some(Hint::Grenade));
        let hit = Moment {
            quiet: false,
            ..at(1.0, none)
        };
        assert_eq!(c.step(&hit), None);
        assert_eq!(c.step(&at(1.5, none)), None, "not straight back");
        let empty = Moment {
            can: none.with(Hint::Zoom),
            ..at(20.0, none)
        };
        assert_eq!(c.step(&empty), Some(Hint::Zoom), "no grenade to throw");
        let mut c = Coach::default();
        c.step(&at(0.0, none));
        c.step(&hit);
        assert_eq!(c.step(&at(20.0, none)), Some(Hint::Grenade));
    }

    #[test]
    fn what_a_fighter_did_and_could_do_in_siege() {
        let mut was = Fighter {
            alive: true,
            ..Fighter::default()
        };
        assert!(!can(&was).has(Hint::Take) && !can(&was).has(Hint::Play));
        (was.offer, was.offer_left) = ([card::LEAP, card::SHOCK], 90);
        assert!(can(&was).has(Hint::Take));
        let mut f = was;
        f.offer_left = 0;
        assert!(!did(&was, &f).has(Hint::Take), "it ran out");
        f.cards[0] = card::LEAP;
        assert!(did(&was, &f).has(Hint::Take) && can(&f).has(Hint::Play));
        was = f;
        f.card_cool[0] = 300;
        assert!(did(&was, &f).has(Hint::Play) && !can(&f).has(Hint::Play));
        // Their generator at the origin, ours far off; we are blue.
        let mut s = Siege::default();
        (s.on, s.team) = (true, 1);
        for (n, r) in s.rings.iter_mut().enumerate() {
            r.ours = n >= 4;
            r.broken = n != 0;
        }
        let p = |x: f32| V3::new(x, 0.0, 0.0);
        let now = |s: &Siege, me: f32, minion: f32| siege_now(s, &f, p(me), [p(minion)].into_iter());
        let (can, done) = now(&s, 50.0, 60.0);
        assert!(can.has(Hint::Ring) && can.has(Hint::Wave) && done == HintSet::default());
        let (can, done) = now(&s, 20.0, 25.0);
        assert!(!can.has(Hint::Wave) && !done.has(Hint::Wave), "ahead of them");
        assert!(now(&s, 20.0, 10.0).1.has(Hint::Wave));
        s.rings[0].here = true;
        let (can, done) = now(&s, 2.0, 60.0);
        assert!(!can.has(Hint::Ring) && done.has(Hint::Ring));
    }

    #[test]
    fn what_a_fighter_did_and_could_do() {
        let mut was = Fighter {
            alive: true,
            grenades: 2,
            ..Fighter::default()
        };
        was.guns[0].arm = AR;
        was.guns[1].arm = BR;
        assert!(can(&was).has(Hint::Grenade) && can(&was).has(Hint::Swap));
        assert!(!can(&was).has(Hint::Zoom), "the assault rifle has no scope");
        assert_eq!(did(&was, &was), HintSet::default());
        let mut f = was;
        f.cur = 1;
        assert_eq!(did(&was, &f), HintSet::default().with(Hint::Swap));
        assert!(can(&f).has(Hint::Zoom));
        f.gren_cool = 9;
        assert!(did(&was, &f).has(Hint::Grenade));
        // Dead, or a gun taken up into the other hand, is no swap.
        was.alive = false;
        assert_eq!(did(&was, &f), HintSet::default());
        was.alive = true;
        was.guns[1].arm = NONE;
        f = was;
        f.cur = 1;
        f.guns[1].arm = MAGNUM;
        assert_eq!(did(&was, &f), HintSet::default());
        assert!(!can(&was).has(Hint::Swap));
        f.ride = 1;
        assert_eq!(can(&f), HintSet::default());
    }
}
