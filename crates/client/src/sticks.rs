//! A pad in a match, laid out as Halo 2's on an Xbox: the left stick moves
//! and the right one looks, the triggers fire and throw (or fire the left
//! gun), X reloads and, held, takes what is here. [`place`] is the whole of
//! it. On the game's screens a pad moves a focus instead, and Start is Esc
//! on both (`pad.rs`).
//!
//! It plays as a finger does (`touch.rs`) and decides as little: a button
//! holds its actions for `binds::Controls`, the left stick is `pump`'s `mx`
//! and `mz`, the right one a turn beside the mouse's. It is kept in
//! [`Touch`], so whatever asks what is held, or what a prompt calls a
//! control, hears of both.
//!
//! Its first press or push plays, with no mouse taken, until a key, the
//! mouse or a finger is used: whichever was last.

use bevy::input::gamepad::{ButtonSettings, Gamepad, GamepadButton, GamepadSettings};
use bevy::input::mouse::AccumulatedMouseMotion;
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};

use crate::binds::{Action, SPECS};
use crate::touch::{bit, push, Touch};
use crate::Screen;

/// A stick's dead middle, round, wider than a worn one rests off its centre;
/// and where it is full over: shares of its reach.
const DEAD: f32 = 0.18;
const FULL: f32 = 0.95;
/// A stick pushed this far takes the match over from the keys and the mouse:
/// further than one that drifts.
const TAKE: f32 = 0.5;
/// The mouse takes the match off a pad no thumb is on once it has moved this
/// far, counts, with no rest this long, seconds: less is a desk knocked.
const KNOCK: f32 = 40.0;
const KNOCK_REST_S: f32 = 0.3;
/// A trigger counts from this much of its pull, and is let go under this.
const PULL: f32 = 0.3;
const LET_GO: f32 = 0.2;

/// The view's turn sideways with the stick full over, radians a second at a
/// look speed of 1 (`Settings::pad_speed`), and the share of it up and down.
/// Part way, the square of the push: a small one aims.
const TURN: f32 = 60.0 * core::f32::consts::PI / 180.0;
const PITCH: f32 = 0.6;
/// Held hard over to a side (this much of a full push), the turn speeds up:
/// after this long, over this long, by this much of itself.
const OVER: f32 = 0.9;
const OVER_AFTER_S: f32 = 0.12;
const OVER_RAMP_S: f32 = 0.35;
const OVER_MORE: f32 = 0.6;
/// With the reticle on an enemy, in a casual match, the turn is this much
/// slower, there and gone at this rate (`1 − exp(−k·dt)` a frame). It only
/// ever slows what the thumb turns: a stick let go is still.
const SLOW: f32 = 0.3;
const SLOW_RATE: f32 = 20.0;

/// X held this long is USE; let go sooner, RELOAD.
const USE_HOLD_S: f32 = 0.25;

/// Who made it: what is printed on its buttons. They are read by where they
/// are, so a Nintendo pad's letters are two and two the other way round.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Make {
    #[default]
    Xbox,
    Sony,
    Nintendo,
}

/// The USB vendor ids that tell, and the words in its name where a browser
/// gives no id (Safari).
const MAKES: [(u16, Make, &[&str]); 2] = [
    (0x054c, Make::Sony, &["dualsense", "dualshock", "playstation"]),
    (0x057e, Make::Nintendo, &["nintendo", "joy-con", "pro controller"]),
];

impl Make {
    fn of(vendor: Option<u16>, name: &str) -> Make {
        let name = name.to_lowercase();
        let is = |(id, _, words): &&(u16, Make, &[&str])| match vendor {
            Some(v) => v == *id,
            None => words.iter().any(|w| name.contains(w)),
        };
        MAKES.iter().find(is).map_or(Make::Xbox, |m| m.1)
    }
}

/// Where `a` is on the pad, and what a prompt calls it on each [`Make`].
/// Every action is named, so a new one gets its button here or is left out
/// on purpose.
fn place(a: Action) -> (Option<GamepadButton>, [&'static str; 3]) {
    use GamepadButton as B;
    let (button, names) = match a {
        Action::Fire => (B::RightTrigger2, ["RT", "R2", "ZR"]),
        // Never both: with a gun in each hand there is no throw, with one
        // no left gun. A flier's bomb is the left gun's trigger too.
        Action::Grenade | Action::FireLeft => (B::LeftTrigger2, ["LT", "L2", "ZL"]),
        Action::Jump => (B::South, ["A", "CROSS", "B"]),
        Action::Melee => (B::East, ["B", "CIRCLE", "A"]),
        // One button: [`X`] tells its tap from its hold.
        Action::Reload => (B::West, ["X", "SQUARE", "Y"]),
        Action::Use => (B::West, ["HOLD X", "HOLD SQUARE", "HOLD Y"]),
        Action::Swap => (B::North, ["Y", "TRIANGLE", "X"]),
        // The report's, where nothing reloads and no gun is changed.
        Action::CopyLink => (B::West, ["X", "SQUARE", "Y"]),
        Action::WatchKill => (B::North, ["Y", "TRIANGLE", "X"]),
        Action::Crouch => (B::LeftThumb, ["CLICK LEFT STICK", "L3", "CLICK LEFT STICK"]),
        Action::Zoom => (B::RightThumb, ["CLICK RIGHT STICK", "R3", "CLICK RIGHT STICK"]),
        Action::GrenSwitch => (B::LeftTrigger, ["LB", "L1", "L"]),
        // A boost is for a craft's controls, a card is played on foot.
        Action::Boost | Action::CardA => (B::RightTrigger, ["RB", "R1", "R"]),
        Action::CardB => (B::DPadDown, ["D-PAD DOWN"; 3]),
        Action::PickA => (B::DPadLeft, ["D-PAD LEFT"; 3]),
        Action::PickB => (B::DPadRight, ["D-PAD RIGHT"; 3]),
        // The page's voice reads it for itself, as it does the key
        // (`web/voice.js`).
        Action::Talk => (B::DPadUp, ["D-PAD UP"; 3]),
        Action::Scores => (B::Select, ["BACK", "SHARE", "MINUS"]),
        Action::Forward | Action::Back | Action::Left | Action::Right => return (None, ["LEFT STICK"; 3]),
        // Nothing a match needs: its key's alone.
        Action::NetGraph => return (None, [""; 3]),
    };
    (Some(button), names)
}

/// X from when it goes down: a tap is RELOAD and a hold USE, as Halo's, so a
/// reload over a dropped gun never takes it. With nothing here to use it
/// reloads as it goes down, not as it comes up.
#[derive(Clone, Copy, Default)]
struct X {
    down: bool,
    held_s: f32,
    reloaded: bool,
    used: bool,
}

impl X {
    /// A frame of it: the action it presses now, by `Action` bit.
    fn step(&mut self, down: bool, pressed: bool, usable: bool, dt: f32) -> u32 {
        if pressed {
            *self = X {
                down: true,
                ..X::default()
            };
        } else {
            self.held_s += dt;
        }
        if !self.down {
            return 0;
        }
        self.down = down;
        if !self.reloaded && !self.used && !(down && usable) {
            // Nothing to wait for, or let go before it was a hold.
            self.reloaded = true;
            return bit(Action::Reload);
        }
        if down && usable && !self.used && self.held_s >= USE_HOLD_S {
            self.used = true;
            return bit(Action::Use);
        }
        0
    }
}

/// What the pads say this frame, all of them as one.
#[derive(Clone, Copy, Default)]
struct Frame {
    /// The actions whose button is down, and those whose went down this
    /// frame, by `Action` bit (X's two together).
    down: u32,
    pressed: u32,
    /// A button went down, or a stick went past [`TAKE`]: the pad is what is
    /// used. One held there is no new use, so a key takes the match and keeps
    /// it.
    used: bool,
    /// Nothing on it is held.
    rest: bool,
    left: Vec2,
    right: Vec2,
    make: Make,
}

/// A pad: whose it is, and what its sticks were last frame.
#[derive(Clone, Copy, Default)]
pub(crate) struct Known {
    make: Make,
    /// They have been seen near the middle, as a pad's are from the first,
    /// worn or not. Till then it plays nothing: a wheel's pedal or a
    /// throttle rests at one end, and would walk by itself.
    rested: bool,
    /// How far the further one was pushed.
    far: f32,
}

fn frame<'a>(pads: impl Iterator<Item = (&'a Gamepad, &'a mut Known)>) -> Frame {
    let mut f = Frame {
        rest: true,
        ..default()
    };
    for (g, was) in pads {
        let (left, right) = (g.left_stick(), g.right_stick());
        let far = left.length().max(right.length());
        let before = std::mem::replace(&mut was.far, far);
        was.rested |= far <= TAKE;
        if !was.rested {
            continue;
        }
        for s in &SPECS {
            let Some(b) = place(s.action).0 else {
                continue;
            };
            if g.pressed(b) {
                f.down |= bit(s.action);
            }
            if g.just_pressed(b) {
                f.pressed |= bit(s.action);
            }
        }
        if left.length() > f.left.length() {
            f.left = left;
        }
        if right.length() > f.right.length() {
            f.right = right;
        }
        if g.get_just_pressed().next().is_some() || (before <= TAKE && far > TAKE) {
            (f.used, f.make) = (true, was.make);
        }
        f.rest &= g.get_pressed().next().is_none() && far <= DEAD;
    }
    f
}

/// How far a stick held hard over for `t` seconds has turned the view, in
/// seconds at its plain speed: one for one, then faster (`OVER_*`). A frame
/// is the difference of two, so a turn is the same at any frame rate.
fn swept(t: f32) -> f32 {
    let u = ((t - OVER_AFTER_S) / OVER_RAMP_S).max(0.0);
    let ramp = if u < 1.0 { u * u * 0.5 } else { u - 0.5 };
    t + OVER_MORE * OVER_RAMP_S * ramp
}

/// At the wheel the stick's circle is the keys' square: steering hard costs
/// no throttle, as W and D held together are both full.
fn squared(v: Vec2) -> Vec2 {
    let most = v.x.abs().max(v.y.abs());
    if most > 0.0 {
        v * (v.length() / most)
    } else {
        v
    }
}

/// The pad as it is held this frame, beside the fingers ([`Touch::pad`]).
#[derive(Default)]
pub struct Held {
    /// The pad was the last thing used: the prompts name its buttons.
    pub on: bool,
    /// On, in a match, and it is on screen: what it holds plays.
    pub live: bool,
    /// The left stick, each way -1 to 1, forward up.
    pub walk: Vec2,
    /// The view's turn this frame, radians, right and up.
    pub turn: Vec2,
    held: u32,
    just: u32,
    /// Down since before the match had the screen (the A that pressed
    /// PLAY): nothing until let go.
    stale: u32,
    /// How far the mouse has moved of late with no thumb on the pad, and how
    /// long it has been still since ([`KNOCK`]).
    knocked: (f32, f32),
    /// The match had the screen last frame.
    playing: bool,
    x: X,
    /// How long the look stick has been hard over, seconds, left negative.
    over: f32,
    /// How much of `SLOW` is on.
    slow: f32,
    make: Make,
}

impl Held {
    /// Actions held now, by `Action` bit: a key's `pressed`.
    pub fn held(&self) -> u32 {
        self.held
    }

    /// Actions pressed this frame: a key's `just_pressed`.
    pub fn just(&self) -> u32 {
        self.just
    }

    /// Watching a match: A or the trigger, the next player.
    pub fn next(&self) -> bool {
        self.just & (bit(Action::Jump) | bit(Action::Fire)) != 0
    }

    /// What it calls `a`'s button, whether it is in use or not; empty for
    /// what isn't on it.
    pub fn name(&self, a: Action) -> &'static str {
        place(a).1[self.make as usize]
    }

    /// Which way of the D-pad `a` is while the pad is what is used, right
    /// and down: drawn as one, where its words are too long (`cards.rs`).
    pub fn way(&self, a: Action) -> Option<Vec2> {
        let way = match place(a).0? {
            GamepadButton::DPadUp => Vec2::NEG_Y,
            GamepadButton::DPadDown => Vec2::Y,
            GamepadButton::DPadLeft => Vec2::NEG_X,
            GamepadButton::DPadRight => Vec2::X,
            _ => return None,
        };
        self.on.then_some(way)
    }

    /// What it calls the button that is Esc.
    pub fn menu(&self) -> &'static str {
        ["START", "OPTIONS", "PLUS"][self.make as usize]
    }

    /// What a prompt calls `a`'s button, while the pad is what is used.
    pub fn key(&self, a: Action) -> Option<&'static str> {
        Some(self.name(a)).filter(|n| self.on && !n.is_empty())
    }

    /// A frame of what it holds: the pads as they are, whether the match
    /// has the screen, whether something else was used (`away`: a key, a
    /// button of the mouse, a finger) and how far the mouse `moved`, and
    /// whether USE would do anything here.
    fn step(&mut self, f: &Frame, playing: bool, (away, moved): (bool, f32), usable: bool, dt: f32) {
        let (far, still) = self.knocked;
        self.knocked = match (self.on && f.rest, moved > 0.0) {
            (true, true) => (far + moved, 0.0),
            (true, false) if still + dt < KNOCK_REST_S => (far, still + dt),
            _ => (0.0, 0.0),
        };
        if f.used {
            (self.on, self.make) = (true, f.make);
        } else if away || self.knocked.0 > KNOCK {
            self.on = false;
        }
        if playing && !self.playing {
            self.stale = f.down;
        }
        self.playing = playing;
        self.stale &= f.down;
        self.live = self.on && playing;
        if !self.live {
            (self.held, self.just) = (0, 0);
            (self.walk, self.turn) = (Vec2::ZERO, Vec2::ZERO);
            (self.x, self.over) = (X::default(), 0.0);
            return;
        }
        let x = bit(Action::Reload) | bit(Action::Use);
        let (down, pressed) = (f.down & !self.stale, f.pressed & !self.stale);
        self.held = down & !x;
        self.just = (pressed & !x) | self.x.step(down & x != 0, pressed & x != 0, usable, dt);
        self.walk = push(f.left, DEAD, FULL);
    }

    /// The view's turn for the look stick at `raw`, radians right and up:
    /// `gain` a second full over, `slowed` on an enemy.
    fn look(&mut self, raw: Vec2, gain: f32, slowed: bool, dt: f32) -> Vec2 {
        let v = push(raw, DEAD, FULL);
        let was = if self.over * v.x > 0.0 { self.over.abs() } else { 0.0 };
        let (over, side) = if v.x.abs() >= OVER {
            (was + dt, swept(was + dt) - swept(was))
        } else {
            (0.0, dt)
        };
        self.over = over * v.x.signum();
        let want = f32::from(slowed);
        self.slow += (want - self.slow) * (1.0 - (-SLOW_RATE * dt).exp());
        v * v.length() * Vec2::new(side, PITCH * dt) * gain * (1.0 - SLOW * self.slow)
    }
}

/// Whether the turn slows: the reticle red (`red`), in a match of a casual
/// `mode`. A mouse has no such help, so never in a rated one, nor where
/// nobody says what is played.
fn helped(mode: Option<u8>, red: bool) -> bool {
    red && mode.is_some_and(|m| !crate::front::rated(m))
}

/// A pad plugged in: its triggers go off early in their pull, not at Bevy's
/// three quarters.
pub fn plugged(mut pads: Query<&mut GamepadSettings, Added<Gamepad>>) {
    for mut s in &mut pads {
        for t in [GamepadButton::LeftTrigger2, GamepadButton::RightTrigger2] {
            let early = ButtonSettings::new(PULL, LET_GO).unwrap_or_default();
            s.button_settings.insert(t, early);
        }
    }
}

/// The pad in, after the fingers and before `pump` reads both.
#[allow(clippy::too_many_arguments)]
pub(crate) fn read(
    mut touch: ResMut<Touch>,
    pads: Query<(Entity, &Gamepad, Option<&Name>)>,
    mut known: Local<Vec<(Entity, Known)>>,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    link: NonSend<crate::LinkRes>,
    (look, seen): (Res<crate::Look>, Res<crate::Seen>),
    settings: Res<crate::settings::Settings>,
    time: Res<Time>,
    screen: Res<State<Screen>>,
    in_match: Option<Res<crate::front::InMatch>>,
    front: Option<Res<crate::front::Front>>,
    mut cursor: Query<&mut CursorOptions, With<PrimaryWindow>>,
) {
    known.retain(|k| pads.contains(k.0));
    for (e, g, name) in &pads {
        if !known.iter().any(|k| k.0 == e) {
            let make = Make::of(g.vendor_id(), name.map_or("", |n| n.as_str()));
            known.push((e, Known { make, ..default() }));
        }
    }
    let f = frame(known.iter_mut().filter_map(|(e, k)| Some((pads.get(*e).ok()?.1, k))));
    // A finger down since the pad was used is why touch is on again.
    let away = keys.get_just_pressed().next().is_some() || mouse.get_just_pressed().next().is_some() || touch.on;
    if f.used && touch.on {
        touch.off();
    }
    let playing = *screen.get() == Screen::Playing && crate::in_match(in_match) && !crate::moments::over();
    let core = &link.0.session().core;
    let usable = f.down & bit(Action::Use) != 0 && crate::items::usable(core, &seen.vehicles);
    let dt = time.delta_secs();
    let pad = &mut touch.pad;
    pad.step(&f, playing, (away, motion.delta.length()), usable, dt);
    if pad.live {
        if core.own().0.riding().is_some_and(|(_, s)| s == sim::vehicle::DRIVER) {
            pad.walk = squared(pad.walk);
        }
        // Slower behind a scope, by its zoom, as the mouse is.
        let gain = TURN * settings.pad_speed / look.drawn_mag();
        let slowed = helped(front.map(|f| f.mode), seen.on_target);
        let turn = pad.look(f.right, gain, slowed, dt);
        pad.turn = if settings.pad_invert {
            Vec2::new(turn.x, -turn.y)
        } else {
            turn
        };
    }
    // A page takes the mouse only on a click: till then its arrow is out of
    // the way while the pad plays.
    if let Ok(mut c) = cursor.single_mut() {
        if playing && c.grab_mode == CursorGrabMode::None && c.visible == pad.live {
            c.visible = !pad.live;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::Duration;

    use bevy::input::gamepad::{
        GamepadAxis, RawGamepadAxisChangedEvent, RawGamepadButtonChangedEvent, RawGamepadEvent,
    };
    use bevy::input::{InputPlugin, InputSystems};
    use bevy::state::app::StatesPlugin;
    use bevy::time::TimeUpdateStrategy;
    use bevy::ui::UiSystems;
    use client_net::session::Session;
    use sim::fighter::Fighter;
    use sim::input::*;

    use super::*;
    use crate::link::{Link, Still};

    const X_BITS: u32 = bit(Action::Reload) | bit(Action::Use);

    fn deg(rad: f32) -> f32 {
        rad.to_degrees()
    }

    /// The look stick held at `raw` for `s` seconds at `fps`: the turn, at a
    /// look speed of 1.
    fn held_over(raw: Vec2, s: f32, fps: u32, slowed: bool) -> Vec2 {
        let mut pad = Held::default();
        let n = (s * fps as f32).round() as u32;
        (0..n).map(|_| pad.look(raw, TURN, slowed, 1.0 / fps as f32)).sum()
    }

    #[test]
    fn the_dead_middle_is_round_and_the_rim_is_full() {
        for a in 0..16 {
            let way = Vec2::from_angle(a as f32 * core::f32::consts::TAU / 16.0);
            assert_eq!(push(way * (DEAD - 0.01), DEAD, FULL), Vec2::ZERO, "{way}");
            let near = push(way * (DEAD + 0.01), DEAD, FULL);
            assert!(near.length() < 0.02 && near.normalize().dot(way) > 0.999, "{near}");
            assert!(push(way, DEAD, FULL).abs_diff_eq(way, 1e-5));
        }
        // Not two bars across the middle: a turn a hair off level stays so.
        assert!(push(Vec2::new(0.9, 0.05), DEAD, FULL).y > 0.04);
    }

    #[test]
    fn a_small_push_aims_and_a_full_one_turns() {
        let full = deg(held_over(Vec2::X, 0.1, 100, false).x);
        assert!((full - 6.0).abs() < 0.01, "60 degrees a second at a speed of 1: {full}");
        let half = held_over(Vec2::X * (DEAD + FULL) * 0.5, 0.1, 100, false).x;
        assert!((deg(half) - full * 0.25).abs() < 0.01, "half over, a quarter as fast");
        let up = held_over(Vec2::Y, 0.1, 100, false);
        assert!(up.x == 0.0 && (deg(up.y) - full * PITCH).abs() < 0.01, "{up}");
    }

    #[test]
    fn a_turn_is_the_same_at_any_frame_rate() {
        for (raw, s) in [
            (Vec2::X, 1.0),
            (Vec2::new(-0.97, 0.1), 0.4),
            (Vec2::new(0.5, -0.4), 1.0),
        ] {
            let at = |fps| held_over(raw, s, fps, false);
            for fps in [20, 30, 60, 240, 500] {
                let off = (at(fps) - at(1000)).length();
                assert!(
                    off < at(1000).length() * 2e-3,
                    "{raw} at {fps}: {} for {}",
                    at(fps),
                    at(1000)
                );
            }
        }
    }

    #[test]
    fn hard_over_the_turn_speeds_up_and_the_other_way_starts_again() {
        let mut pad = Held::default();
        let dt = 0.01;
        let first = pad.look(Vec2::X, TURN, false, dt).x;
        let mut last = first;
        for _ in 0..100 {
            let now = pad.look(Vec2::X, TURN, false, dt).x;
            assert!(now >= last * 0.999, "never slower while it is held");
            last = now;
        }
        assert!((last / first - 1.0 - OVER_MORE).abs() < 1e-2, "{}", last / first);
        let back = pad.look(Vec2::NEG_X, TURN, false, dt).x;
        assert!((back + first).abs() < 1e-5, "the other way, from its plain speed");
        assert!((pad.look(Vec2::Y, TURN, false, dt).y - first * PITCH).abs() < 1e-5);
    }

    /// The help is less turn, never more, and none with the stick let go.
    #[test]
    fn an_enemy_under_the_reticle_only_slows_the_thumb() {
        let (free, slowed) = (
            held_over(Vec2::X, 1.0, 60, false).x,
            held_over(Vec2::X, 1.0, 60, true).x,
        );
        assert!(slowed < free && slowed > free * (1.0 - SLOW), "{slowed} for {free}");
        assert_eq!(held_over(Vec2::ZERO, 1.0, 60, true), Vec2::ZERO);
        assert_eq!(held_over(Vec2::splat(DEAD * 0.6), 1.0, 60, true), Vec2::ZERO);
        for m in [proto::MODE_BIG_TEAM, proto::MODE_FFA, proto::MODE_CASUAL] {
            assert!(helped(Some(m), true) && !helped(Some(m), false));
        }
        for m in [proto::MODE_DUEL, proto::MODE_DOUBLES, proto::MODE_CUP, u8::MAX] {
            assert!(!helped(Some(m), true), "rated, or no mode of ours: {m}");
        }
        assert!(!helped(None, true));
    }

    /// Halo 2's pad, and a button for every action but a key's own.
    #[test]
    fn the_buttons_are_halo_2s() {
        use GamepadButton as B;
        let of = |b: B| {
            let mut g = Gamepad::default();
            g.digital_mut().press(b);
            let f = frame([(&g, &mut Known::default())].into_iter());
            assert!(f.used && !f.rest && f.down == f.pressed);
            f.down
        };
        for (b, a) in [
            (B::RightTrigger2, bit(Action::Fire)),
            (B::LeftTrigger2, bit(Action::Grenade) | bit(Action::FireLeft)),
            (B::South, bit(Action::Jump)),
            (B::East, bit(Action::Melee)),
            (B::West, X_BITS | bit(Action::CopyLink)),
            (B::North, bit(Action::Swap) | bit(Action::WatchKill)),
            (B::LeftThumb, bit(Action::Crouch)),
            (B::RightThumb, bit(Action::Zoom)),
            (B::LeftTrigger, bit(Action::GrenSwitch)),
            (B::RightTrigger, bit(Action::Boost) | bit(Action::CardA)),
            (B::Select, bit(Action::Scores)),
            (B::Start, 0),
        ] {
            assert_eq!(of(b), a, "{b:?}");
        }
        for s in &SPECS {
            let walks = matches!(s.action, Action::Forward | Action::Back | Action::Left | Action::Right);
            let none = place(s.action).0.is_none();
            assert_eq!(none, walks || s.action == Action::NetGraph, "{}", s.token);
        }
    }

    #[test]
    fn x_tapped_reloads_and_held_uses_what_is_here() {
        let dt = 0.05;
        let run = |x: &mut X, frames: &[(bool, bool)]| -> Vec<u32> {
            let mut was = false;
            frames
                .iter()
                .map(|&(down, usable)| {
                    let a = x.step(down, down && !was, usable, dt);
                    was = down;
                    a
                })
                .collect()
        };
        let (none, reload, take) = (0, bit(Action::Reload), bit(Action::Use));
        // Nothing here: at once, once.
        let got = run(&mut X::default(), &[(true, false), (true, false), (false, false)]);
        assert_eq!(got, [reload, none, none]);
        // A gun at our feet: a tap reloads as it is let go.
        let got = run(&mut X::default(), &[(true, true), (true, true), (false, true)]);
        assert_eq!(got, [none, none, reload]);
        // Held, it is taken, once, and nothing reloads after.
        let got = run(&mut X::default(), &[&[(true, true); 9][..], &[(false, true)]].concat());
        assert_eq!(got.iter().filter(|a| **a == take).count(), 1);
        assert_eq!(got.iter().sum::<u32>(), take);
        assert_eq!(got[..5], [none; 5], "not before it is a hold");
        // Held on the way to a ride: in, as soon as it is in reach.
        let got = run(&mut X::default(), &[&[(true, false); 8][..], &[(true, true)]].concat());
        assert_eq!((got[0], got[8]), (reload, take));
        // Down and up inside one frame.
        assert_eq!(X::default().step(false, true, true, dt), reload);
    }

    #[test]
    fn whichever_was_used_last_plays() {
        let idle = Frame {
            rest: true,
            ..default()
        };
        let shot = Frame {
            down: bit(Action::Fire),
            pressed: bit(Action::Fire),
            used: true,
            ..default()
        };
        let holds = Frame {
            pressed: 0,
            used: false,
            ..shot
        };
        let mut p = Held::default();
        p.step(&idle, true, (false, 0.0), false, 0.01);
        assert!(!p.on && p.held() == 0);
        p.step(&shot, true, (false, 0.0), false, 0.01);
        assert!(p.on && p.held() == bit(Action::Fire) && p.just() == bit(Action::Fire));
        p.step(&holds, true, (false, 0.0), false, 0.01);
        assert!(p.held() == bit(Action::Fire) && p.just() == 0);
        p.step(&holds, true, (true, 0.0), false, 0.01);
        assert!(!p.on && !p.live && p.held() == 0, "a key: the pad lets go");
        assert_eq!(p.key(Action::Fire), None);
        p.step(&shot, true, (true, 0.0), false, 0.01);
        assert!(p.live, "both at once: the pad");
        p.step(&shot, false, (false, 0.0), false, 0.01);
        assert!(p.on && !p.live && p.held() == 0, "a menu took the screen");
        // The A that pressed RESUME is still down as the match comes back.
        p.step(&holds, true, (false, 0.0), false, 0.01);
        assert!(p.live && p.held() == 0);
        p.step(&idle, true, (false, 0.0), false, 0.01);
        p.step(&shot, true, (false, 0.0), false, 0.01);
        assert_eq!(p.held(), bit(Action::Fire));
    }

    /// The right stick pushed `x` of its reach to the right.
    fn over(g: &mut Gamepad, k: &mut Known, x: f32) -> Frame {
        g.analog_mut().set(GamepadAxis::RightStickX, x);
        frame([(&Gamepad::default(), &mut Known::default()), (&*g, k)].into_iter())
    }

    /// A stick that drifts leaves a mouse alone; one pushed takes over as it
    /// is, and held there takes nothing back from a key.
    #[test]
    fn a_stick_takes_over_as_it_is_pushed() {
        let (mut g, mut k) = (Gamepad::default(), Known::default());
        let f = over(&mut g, &mut k, 0.3);
        assert!(!f.used && !f.rest);
        assert!(over(&mut g, &mut k, 0.8).used);
        let f = over(&mut g, &mut k, 0.9);
        assert!(!f.used && f.right.x > 0.8);
        over(&mut g, &mut k, 0.1);
        assert!(over(&mut g, &mut k, 0.8).used, "let go and pushed again");
    }

    /// A wheel's pedal or a throttle, at one end of its axis as it is plugged
    /// in, never plays by itself, nor stands in a pad's way.
    #[test]
    fn what_rests_at_one_end_plays_nothing() {
        let (mut g, mut k) = (Gamepad::default(), Known::default());
        for _ in 0..3 {
            let f = over(&mut g, &mut k, 1.0);
            assert!(!f.used && f.rest && f.right == Vec2::ZERO);
        }
    }

    /// A desk knocked now and then is no hand on the mouse; one that moves it
    /// takes the match, but not from under a thumb.
    #[test]
    fn a_knocked_desk_takes_nothing_from_a_pad() {
        let (mut g, mut k) = (Gamepad::default(), Known::default());
        over(&mut g, &mut k, 0.0);
        let mut p = Held::default();
        p.step(&over(&mut g, &mut k, 0.8), true, (false, 0.0), false, 0.01);
        let rest = over(&mut g, &mut k, 0.0);
        for _ in 0..20 {
            p.step(&rest, true, (false, 6.0), false, 0.01);
            assert!(p.on);
            for _ in 0..40 {
                p.step(&rest, true, (false, 0.0), false, 0.01);
            }
        }
        let aims = over(&mut g, &mut k, 0.3);
        for _ in 0..20 {
            p.step(&aims, true, (false, 6.0), false, 0.01);
        }
        assert!(p.on, "a thumb is on it");
        for _ in 0..8 {
            p.step(&rest, true, (false, 6.0), false, 0.01);
        }
        assert!(!p.on, "somebody has the mouse");
    }

    #[test]
    fn a_pad_is_told_by_its_maker() {
        assert_eq!(Make::of(Some(0x045e), "Xbox 360 Controller"), Make::Xbox);
        assert_eq!(Make::of(Some(0x054c), "Wireless Controller"), Make::Sony);
        assert_eq!(Make::of(Some(0x057e), "Pro Controller"), Make::Nintendo);
        assert_eq!(
            Make::of(None, "DualSense Wireless Controller Extended Gamepad"),
            Make::Sony
        );
        assert_eq!(Make::of(None, ""), Make::Xbox);
        let mut p = Held {
            make: Make::Nintendo,
            ..default()
        };
        assert_eq!(
            (p.name(Action::Jump), p.name(Action::Use), p.menu()),
            ("B", "HOLD Y", "PLUS")
        );
        p.make = Make::Sony;
        assert_eq!((p.name(Action::Jump), p.menu()), ("CROSS", "OPTIONS"));
    }

    #[test]
    fn the_prompts_name_the_pads_buttons() {
        let b = crate::binds::Binds::default();
        let mut t = Touch::default();
        assert_eq!(crate::touch::key(&b, &t, Action::Use), "E");
        t.pad.on = true;
        assert_eq!(crate::touch::key(&b, &t, Action::Use), "HOLD X");
        assert_eq!(crate::touch::key(&b, &t, Action::Swap), "Y");
        assert_eq!(crate::touch::key(&b, &t, Action::NetGraph), "N", "the key's alone");
        t.pad.make = Make::Sony;
        assert_eq!(crate::touch::key(&b, &t, Action::Use), "HOLD SQUARE");
    }

    /// A link that keeps the controls it was last handed.
    struct Ear(Still, Rc<Cell<Input>>);

    impl Link for Ear {
        fn update(&mut self, i: Input) {
            self.1.set(i);
        }
        fn session(&self) -> &Session {
            self.0.session()
        }
        fn session_mut(&mut self) -> &mut Session {
            self.0.session_mut()
        }
        fn now_ms(&self) -> f64 {
            0.0
        }
        fn closed(&self) -> bool {
            false
        }
    }

    /// A match on `map` with a pad and nothing else, from the driver's events
    /// to what the server is sent.
    struct Table {
        app: App,
        pad: Entity,
        sent: Rc<Cell<Input>>,
    }

    impl Table {
        fn on(map: u8) -> Table {
            let sent = Rc::new(Cell::new(Input::default()));
            let mut app = App::new();
            app.add_plugins((MinimalPlugins, StatesPlugin, InputPlugin))
                .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(10)))
                .insert_state(Screen::Playing)
                .add_message::<bevy::window::CursorMoved>()
                .insert_non_send_resource(crate::LinkRes(Box::new(Ear(Still::on(map), sent.clone()))))
                .insert_resource(crate::front::InMatch(true))
                .init_resource::<Touch>()
                .init_resource::<crate::Look>()
                .init_resource::<crate::Seen>()
                .init_resource::<crate::Autoplay>()
                .init_resource::<crate::hud::HudState>()
                .init_resource::<crate::binds::Binds>()
                .insert_resource(crate::settings::Settings::default())
                // As the UI's plugin has it: the menus' half reads after the
                // input.
                .configure_sets(PreUpdate, UiSystems::Focus.after(InputSystems))
                .add_plugins(crate::pad::plugin)
                .add_systems(Update, (crate::grab, read, crate::pump).chain());
            app.world_mut().spawn((Window::default(), PrimaryWindow));
            let pad = app.world_mut().spawn(Gamepad::default()).id();
            app.update();
            Table { app, pad, sent }
        }

        fn put(&mut self, e: RawGamepadEvent) -> Input {
            self.app.world_mut().write_message(e);
            self.app.update();
            self.sent.get()
        }

        fn button(&mut self, b: GamepadButton, v: f32) -> Input {
            self.put(RawGamepadEvent::Button(RawGamepadButtonChangedEvent::new(
                self.pad, b, v,
            )))
        }

        fn axis(&mut self, a: GamepadAxis, v: f32) -> Input {
            self.put(RawGamepadEvent::Axis(RawGamepadAxisChangedEvent::new(self.pad, a, v)))
        }

        /// The server says our fighter is `own`, at `tick`.
        fn own(&mut self, tick: u32, own: Fighter) {
            let s = proto::Snapshot {
                tick,
                own: Fighter {
                    seated: true,
                    alive: true,
                    ..own
                },
                ..default()
            };
            let mut link = self.app.world_mut().non_send_resource_mut::<crate::LinkRes>();
            link.0.session_mut().core.on_snapshot(0.0, &s);
        }

        fn arrow(&mut self) -> bool {
            let w = self.app.world_mut();
            w.query::<&CursorOptions>().single(w).unwrap().visible
        }
    }

    /// With no mouse taken it walks, turns, fires at a light pull, reloads,
    /// and Start opens the menu.
    #[test]
    fn a_pad_alone_plays() {
        let mut t = Table::on(0);
        assert_eq!(t.sent.get(), Input::default());
        assert!(t.arrow());

        let i = t.axis(GamepadAxis::LeftStickY, 1.0);
        assert_eq!((i.mx, i.mz), (0, 127));
        assert!(!t.arrow(), "the arrow is out of the way");
        let i = t.axis(GamepadAxis::LeftStickY, 0.0);
        assert_eq!((i.mx, i.mz), (0, 0));

        let i = t.axis(GamepadAxis::RightStickX, 1.0);
        assert!(i.yaw > 0 && i.yaw < 1000, "a little to the right: {}", i.yaw);
        let i = t.axis(GamepadAxis::RightStickX, 0.0);
        t.app.update();
        assert_eq!(t.sent.get().yaw, i.yaw, "let go, it is still");
        let i = t.axis(GamepadAxis::RightStickY, 1.0);
        assert!(i.pitch > 0, "up is up");
        t.axis(GamepadAxis::RightStickY, 0.0);

        assert_eq!(t.button(GamepadButton::RightTrigger2, 0.4).buttons, FIRE);
        t.app.update();
        assert_eq!(t.sent.get().buttons, FIRE, "held");
        assert_eq!(t.button(GamepadButton::RightTrigger2, 0.0).buttons, 0);
        assert_eq!(t.button(GamepadButton::West, 1.0).buttons, RELOAD);
        assert_eq!(t.button(GamepadButton::West, 0.0).buttons, 0);
        assert_eq!(t.button(GamepadButton::LeftTrigger2, 1.0).buttons, GRENADE);
        t.button(GamepadButton::LeftTrigger2, 0.0);

        t.button(GamepadButton::Start, 1.0);
        t.app.update();
        assert_eq!(*t.app.world().resource::<State<Screen>>().get(), Screen::Paused);
        assert_eq!(t.button(GamepadButton::RightTrigger2, 1.0).buttons, 0, "not here");
    }

    /// Two guns, and Icefall's vehicles at their controls: the left trigger
    /// is the left gun's and the flier's bomb, a bumper a craft's boost, X
    /// held gets out, and a truck steered hard keeps its throttle.
    #[test]
    fn a_pad_drives_and_fires_two_guns() {
        use sim::vehicle::{DRIVER, FLIER, SKIMMER, TRUCK};
        let mut t = Table::on(9);
        let kinds: Vec<u8> = {
            let link = t.app.world().non_send_resource::<crate::LinkRes>();
            link.0.session().core.map.vehicles.iter().map(|v| v.kind).collect()
        };
        let mut two = Fighter::default();
        two.left.arm = sim::arms::SMG;
        t.own(1, two);
        assert_ne!(t.button(GamepadButton::LeftTrigger2, 1.0).buttons & FIRE_LEFT, 0);
        t.button(GamepadButton::LeftTrigger2, 0.0);
        for (tick, kind) in [(2, SKIMMER), (3, FLIER), (4, TRUCK)] {
            let i = kinds.iter().position(|k| *k == kind).unwrap();
            t.own(
                tick,
                Fighter {
                    ride: Fighter::ride_of(i, DRIVER),
                    ..default()
                },
            );
            let craft = kind != TRUCK;
            let boost = t.button(GamepadButton::RightTrigger, 1.0).buttons & CROUCH;
            assert_eq!(boost != 0, craft, "kind {kind}");
            t.button(GamepadButton::RightTrigger, 0.0);
            let crouch = t.button(GamepadButton::LeftThumb, 1.0).buttons & CROUCH;
            assert_eq!(crouch == 0, craft, "kind {kind}: a craft boosts on its bumper alone");
            t.button(GamepadButton::LeftThumb, 0.0);
            let bomb = t.button(GamepadButton::LeftTrigger2, 1.0).buttons & FIRE_LEFT;
            assert_eq!(bomb != 0, kind == FLIER, "kind {kind}");
            t.button(GamepadButton::LeftTrigger2, 0.0);
            t.axis(GamepadAxis::LeftStickX, 0.7);
            let i = t.axis(GamepadAxis::LeftStickY, 0.7);
            assert!(i.mx > 125 && i.mz > 125, "as W and D held are: {} {}", i.mx, i.mz);
            t.axis(GamepadAxis::LeftStickX, 0.0);
            t.axis(GamepadAxis::LeftStickY, 0.0);
            let mut out = t.button(GamepadButton::West, 1.0).buttons;
            assert_eq!(out & USE, 0, "not at a tap");
            for _ in 0..30 {
                t.app.update();
                out |= t.sent.get().buttons;
            }
            assert_eq!(out & (USE | RELOAD), USE, "held, out");
            t.button(GamepadButton::West, 0.0);
        }
    }
}
