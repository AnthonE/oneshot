//! Siege for the ear, so the match can be followed with the eyes shut: a low
//! alarm for a ring of ours being overloaded, quicker as it climbs; the
//! overload's whine near its ring; a break, and whose it was (what goes wrong
//! for us falls in pitch, what goes right climbs); a core laid open; sudden
//! death's horn; the towers' needles and the minions' shots, those at us over
//! the rest; the cards, ours and those played near us. And what the announcer
//! says of it ([`line_of`], [`Calls`]).
//!
//! The rings are `crate::siege`'s, which the HUD and the bursts read too, the
//! shots and the cards the match's events, our hands our own record. The cuts
//! are made by rule (`tools/siege_sfx.py`).

use sim::card;
use sim::consts::{ticks, GRAPPLE_MISS_COOL_MS, GRAPPLE_RANGE, MINION_SIDE, SIEGE_NODES, TICK_HZ};
use sim::fighter::Fighter;
use sim::input::{CARD_A, CARD_B};
use sim::world::{NODE_CONTESTED, NODE_RISING};

use super::*;
use crate::siege::{Cue as Change, Ring, Siege};

/// Our alarm: from one pulse to the next as the ring begins and as it is about
/// to go, seconds, and how much higher it ends. A core's is lower.
const ALARM_EVERY_S: (f32, f32) = (1.8, 0.7);
const ALARM_CLIMB: f32 = 0.12;
const ALARM_CORE_RATE: f32 = 0.8;
/// How loud in our head wherever we are, and at its ring.
const ALARM_HEAD: f32 = 0.55;
const ALARM_RING: f32 = 0.8;
/// In our head it drops to this much once it has been heard this long, until
/// the ring is this far gone: told, not nagged.
const ALARM_NAG: f32 = 0.5;
const ALARM_FRESH_S: f32 = 5.0;
const ALARM_LATE: f32 = 0.6;
/// A ring left alone this long is a new alarm when it starts again, seconds.
const ALARM_REST_S: f32 = 8.0;
const ALARM: Carry = Carry { near: 8.0, reach: 60.0 };
/// Our side has begun on one of theirs.
const PUSH_GAIN: f32 = 0.4;
/// The overload at its ring, near only: how loud and how high from its start
/// to its end, and held up by a defender.
const WHINE_GAIN: (f32, f32) = (0.6, 1.1);
const WHINE_RATE: (f32, f32) = (0.8, 1.7);
const WHINE_HELD: f32 = 0.5;
const WHINE: Carry = Carry { near: 6.0, reach: 38.0 };
/// The middle of a pylon, over its ring's foot, metres.
const PYLON_UP: f32 = 1.6;
/// A generator breaking, out there and in our head (it changes the match for
/// all of us, wherever it is); then, this much later, whose it was.
const BREAK_GAIN: f32 = 1.8;
const BREAK_HEAD: f32 = 0.45;
const BREAK: Carry = Carry {
    near: 70.0,
    reach: 500.0,
};
const WHOSE_GAIN: f32 = 0.5;
const WHOSE_AFTER_S: f32 = 0.5;
/// A core going, the biggest thing in the mode: out there, and in our head.
const CORE_GAIN: f32 = 2.0;
const CORE_HEAD: f32 = 0.7;
/// A core's shield falling, after the break that let it go.
const OPEN_GAIN: f32 = 1.5;
const OPEN_HEAD: f32 = 0.4;
const OPEN_AFTER_S: f32 = 1.1;
const HORN_GAIN: f32 = 0.75;
/// A wave leaving its base, and the least from one of a side's to its next
/// (three minions are one call).
const WAVE_GAIN: f32 = 1.2;
const WAVE: Carry = Carry {
    near: 25.0,
    reach: 80.0,
};
const WAVE_REST_S: f32 = 5.0;

/// A tower's needle and a minion's shot, at someone else and at us: ours come
/// louder and higher, and a little in our head, so neither the distance nor a
/// wall can hide that we are the one.
const NEEDLE: Carry = Carry {
    near: 10.0,
    reach: 45.0,
};
const NEEDLE_GAIN: f32 = 0.9;
const AT_US: Carry = Carry {
    near: 15.0,
    reach: 70.0,
};
const AT_US_GAIN: f32 = 1.6;
const AT_US_RATE: f32 = 1.18;
const AT_US_HEAD: f32 = 0.35;
/// At us, this many a frame at most; the rest, the nearest this many, and no
/// more than so many a second whoever fires (sixteen minions and eight towers
/// are fifty).
const AT_US_MAX: u8 = 3;
const SHOTS_MAX: usize = 3;
const SHOTS_PER_S: f32 = 8.0;
/// Minions heard ending in one frame, and how loud; ours to end, louder. Our
/// round in one ticks as in a body, quieter.
const ENDS_MAX: u8 = 2;
const END_GAIN: (f32, f32) = (0.7, 1.0);
const HIT_MINION: f32 = 0.45;

/// The hand's own sounds.
const OFFER_GAIN: f32 = 0.5;
const TAKE_GAIN: f32 = 0.45;
const READY_GAIN: f32 = 0.45;
const WAIT_GAIN: f32 = 0.6;
/// A card played by us, by someone we see, and by someone only heard.
const PLAYED_OURS: f32 = 0.75;
const PLAYED_SEEN: f32 = 1.2;
const PLAYED_HEARD: f32 = 0.7;
const PLAYED: Carry = Carry { near: 8.0, reach: 60.0 };
/// A hook's bite comes this long after it is thrown, and its line's winch,
/// lower the further it has to pull.
const BITE_AFTER_S: f32 = 0.07;
const BITE_GAIN: f32 = 0.9;
const REEL_GAIN: f32 = 0.3;
const REEL_RATE: (f32, f32) = (1.25, 0.85);
/// Our rewind: gone, then this much later come back.
const BACK_AFTER_S: f32 = 0.22;

/// A cool that moves less than this between frames is the server putting
/// right what we predicted, ticks.
const COOL_SLACK: u16 = (TICK_HZ / 6) as u16;
/// A cool that ends from more than this was never run out: the card did
/// nothing and was handed back.
const READY_FROM: u16 = (TICK_HZ / 2) as u16;

/// An attack is called this seldom, seconds, whichever ring it is on.
const ATTACK_CALL_S: f32 = 20.0;

/// What the ear keeps of Siege between frames.
#[derive(Default)]
pub(super) struct SiegeEar {
    /// Till the alarm's next pulse, how long it has been going, and how long
    /// since a ring of ours was last climbing, seconds.
    alarm: f32,
    alarmed: f32,
    rested: f32,
    whine: bool,
    reel: bool,
    /// Shots at others we may still play ([`SHOTS_PER_S`]).
    shots: f32,
    /// Till each side's next wave may call.
    waves: [f32; 2],
    hands: Option<Hands>,
    calls: Calls,
}

/// Between two values by `u`, 0 to 1.
fn between((a, b): (f32, f32), u: f32) -> f32 {
    a + (b - a) * u.clamp(0.0, 1.0)
}

/// In our head at exactly `rate` (a tone's pitch means something here), `secs`
/// from now.
fn head_at(ear: &mut Ear, name: &str, gain: f32, rate: f32, secs: f32) {
    ear.cue(name, None, gain, rate);
    let Some(clip) = ear.clip(name) else { return };
    let mut at = Place::centre(gain * ear.world);
    at.rate = rate;
    let delay = (secs * mix::RATE as f32) as u32;
    ear.cmds.push(Cmd::Play { clip, at, delay });
}

fn pylon(r: &Ring) -> Vec3 {
    v(r.at) + Vec3::Y * PYLON_UP
}

/// The rings: what has just changed, our alarm and the nearest whine.
/// `playing`: the match is on, and there is something to say of it.
pub(super) fn rings(ear: &mut Ear, ears: &Ears, siege: &Siege, dt: f32, playing: bool) {
    ear.siege.calls.tick(dt);
    for c in &siege.cues {
        changed(ear, ears, siege, *c);
        if let Some(line) = ear.siege.calls.take(*c, &siege.rings).filter(|_| playing) {
            ear.say(line);
        }
    }
    alarm(ear, ears, siege, dt, playing);
    let near = siege
        .rings
        .iter()
        .filter(|r| siege.on && playing && r.attacked() && r.load > 0.0)
        .min_by(|a, b| {
            let d = |r: &Ring| pylon(r).distance_squared(ears.at);
            d(a).total_cmp(&d(b))
        });
    let src = near.map(|r| {
        let held = if r.held == NODE_CONTESTED { WHINE_HELD } else { 1.0 };
        let gain = between(WHINE_GAIN, r.load) * held;
        (pylon(r), Vec3::ZERO, gain, between(WHINE_RATE, r.load), WHINE)
    });
    let mut on = ear.siege.whine;
    ear.hold(Some(ears), SLOT_WHINE, &mut on, "siege_whine_0", src);
    ear.siege.whine = on;
}

fn changed(ear: &mut Ear, ears: &Ears, siege: &Siege, c: Change) {
    match c {
        Change::Attacked(n) => {
            if !siege.rings[n as usize].ours {
                head_at(ear, "siege_push_0", PUSH_GAIN, 1.0, 0.0);
            }
        }
        Change::Broken(n) => {
            let r = &siege.rings[n as usize];
            if r.core {
                ear.at_rate(ears, "core_break_0", pylon(r), CORE_GAIN, BREAK, 0.0, 1.0);
                head_at(ear, "core_break_0", CORE_HEAD, 1.0, 0.0);
                return;
            }
            let rate = ear.pitch();
            ear.at_rate(ears, "gen_break_0", pylon(r), BREAK_GAIN, BREAK, 0.0, rate);
            head_at(ear, "gen_break_0", BREAK_HEAD, rate, 0.0);
            let whose = if r.ours { "siege_lost_0" } else { "siege_won_0" };
            head_at(ear, whose, WHOSE_GAIN, 1.0, WHOSE_AFTER_S);
        }
        Change::Open(n) => {
            let at = pylon(&siege.rings[n as usize]);
            ear.at_rate(ears, "core_open_0", at, OPEN_GAIN, BREAK, OPEN_AFTER_S, 1.0);
            head_at(ear, "core_open_0", OPEN_HEAD, 1.0, OPEN_AFTER_S);
        }
        Change::Sudden => head_at(ear, "sudden_horn_0", HORN_GAIN, 1.0, 0.0),
    }
}

/// The alarm of our ring nearest to going (a core's before a generator's). One
/// with a defender in it isn't climbing: it sounds there alone.
fn alarm(ear: &mut Ear, ears: &Ears, siege: &Siege, dt: f32, playing: bool) {
    let worst = siege
        .rings
        .iter()
        .filter(|r| siege.on && playing && r.ours && r.attacked())
        .max_by(|a, b| {
            let k = |r: &Ring| (r.held == NODE_RISING, r.core);
            k(a).cmp(&k(b)).then(a.load.total_cmp(&b.load))
        });
    let e = &mut ear.siege;
    e.alarm = (e.alarm - dt).max(0.0);
    let Some(r) = worst else {
        e.rested += dt;
        if e.rested > ALARM_REST_S {
            e.alarmed = 0.0;
        }
        return;
    };
    let climbing = r.held == NODE_RISING;
    if climbing {
        e.rested = 0.0;
        e.alarmed += dt;
    }
    if e.alarm > 0.0 {
        return;
    }
    let fresh = e.alarmed < ALARM_FRESH_S || r.load > ALARM_LATE;
    e.alarm = between(ALARM_EVERY_S, if climbing { r.load } else { 0.0 });
    let rate = (1.0 + ALARM_CLIMB * r.load) * if r.core { ALARM_CORE_RATE } else { 1.0 };
    ear.at_rate(ears, "siege_alarm_0", pylon(r), ALARM_RING, ALARM, 0.0, rate);
    if climbing {
        let head = ALARM_HEAD * if fresh { 1.0 } else { ALARM_NAG };
        head_at(ear, "siege_alarm_0", head, rate, 0.0);
    }
}

/// The towers', the minions' and the cards' events.
pub(super) fn events(ear: &mut Ear, ears: &Ears, list: &[proto::EventState], me: u8, dt: f32) {
    let e = &mut ear.siege;
    e.shots = (e.shots + SHOTS_PER_S * dt).min(SHOTS_MAX as f32);
    for w in &mut e.waves {
        *w = (*w - dt).max(0.0);
    }
    let (mut at_us, mut ended, mut hit) = (0, 0, false);
    // The nearest shots at others: how far, and from where, a tower's or not.
    let mut near = [(NEEDLE.reach, Vec3::ZERO, false); SHOTS_MAX];
    for e in list {
        let at = v(e.pos);
        let tower = e.kind == Kind::Tower as u8;
        let minion = e.kind == Kind::Minion as u8;
        if e.kind == Kind::Card as u8 {
            card_played(ear, ears, e, me);
        } else if tower || minion && matches!(e.part, 3 | 4) {
            let fighter = if tower { e.part == 0 } else { e.part == 3 };
            if fighter && e.a == me {
                if at_us < AT_US_MAX {
                    at_us += 1;
                    let n = needle(ear, tower);
                    let rate = AT_US_RATE * ear.pitch();
                    ear.at_rate(ears, &n, at, AT_US_GAIN, AT_US, 0.0, rate);
                    head_at(ear, &n, AT_US_HEAD, rate, 0.0);
                }
                continue;
            }
            let mut put = (at.distance(ears.at), at, tower);
            for slot in near.iter_mut() {
                if put.0 < slot.0 {
                    core::mem::swap(slot, &mut put);
                }
            }
        } else if minion && e.part == 0 {
            let ours = e.a == me;
            hit |= ours;
            if ours || ended < ENDS_MAX {
                ended += 1;
                let n = ear.take("minion_end", 2);
                ear.at(ears, &n, at, if ours { END_GAIN.1 } else { END_GAIN.0 }, SMALL);
            }
        } else if minion && e.part == 1 {
            hit |= e.a == me;
        } else if minion && e.part == 2 {
            let side = (e.b as usize / MINION_SIDE).min(1);
            if ear.siege.waves[side] <= 0.0 {
                ear.siege.waves[side] = WAVE_REST_S;
                ear.at(ears, "wave_call_0", at, WAVE_GAIN, WAVE);
            }
        }
    }
    if hit {
        ear.mine("hit_0", HIT_MINION);
    }
    for (d, at, tower) in near {
        if d < NEEDLE.reach && ear.siege.shots >= 1.0 {
            ear.siege.shots -= 1.0;
            let n = needle(ear, tower);
            ear.at(ears, &n, at, NEEDLE_GAIN, NEEDLE);
        }
    }
}

fn needle(ear: &mut Ear, tower: bool) -> ClipName {
    ear.take(if tower { "tower_needle" } else { "minion_shot" }, 3)
}

/// What a card sounds like played, all but the rewind's (it is two).
fn card_clip(c: u8) -> Option<&'static str> {
    match c {
        card::GRAPPLE => Some("grapple_shot_0"),
        card::BIRD => Some("bird_call_0"),
        card::LEAP => Some("card_leap_0"),
        card::SHOCK => Some("card_shock_0"),
        card::CLOAK => Some("camo_on_0"),
        _ => None,
    }
}

/// A card played: someone else's where it was; ours only the rewind, which is
/// the server's to do (the rest we heard as we pressed: [`hands`]).
fn card_played(ear: &mut Ear, ears: &Ears, e: &proto::EventState, me: u8) {
    let heard = e.part == HEARD;
    let ours = e.a == me && !heard;
    let gain = if heard { PLAYED_HEARD } else { PLAYED_SEEN };
    let at = v(e.pos) + Vec3::Y;
    let c = e.c as u8;
    if c == card::REWIND {
        let back = e.part == 2;
        let name = if back { "rewind_back_0" } else { "rewind_out_0" };
        if ours {
            head_at(ear, name, PLAYED_OURS, 1.0, if back { BACK_AFTER_S } else { 0.0 });
        } else {
            ear.at(ears, name, at, gain, PLAYED);
        }
    } else if !ours {
        if let Some(name) = card_clip(c) {
            ear.at(ears, name, at, gain, PLAYED);
        }
        if c == card::GRAPPLE && !heard && e.end != e.pos {
            ear.at_rate(ears, "grapple_bite_0", v(e.end), BITE_GAIN, PLAYED, BITE_AFTER_S, 1.0);
        }
    }
}

/// Our cards as they were a frame ago.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Hands {
    alive: bool,
    cards: [u8; 2],
    cool: [u16; 2],
    /// This one's cool is a missed hook's: too short to say it is over.
    short: [bool; 2],
    offer: [u8; 2],
    left: u16,
    buttons: u16,
}

/// What our hands have just done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Did {
    /// Two cards are offered.
    Offered,
    /// One is in the hand that wasn't.
    Took,
    /// One has cooled.
    Ready,
    /// One was asked for that hasn't.
    Wait,
    Played(u8),
    /// The hook met nothing.
    Missed,
}

impl Hands {
    fn of(f: &Fighter) -> Hands {
        Hands {
            alive: f.alive,
            cards: f.cards,
            cool: f.card_cool,
            short: [false; 2],
            offer: f.offer,
            left: f.offer_left,
            buttons: f.last_buttons,
        }
    }

    /// What has changed since `was`, told to `did`. A card is followed from
    /// hand to hand (a third one moves the second up). Nothing on the frame
    /// we come back to life.
    fn since(&mut self, was: &Hands, mut did: impl FnMut(Did)) {
        if self.alive && !was.alive {
            return;
        }
        if self.left > 0 && (was.left == 0 || self.offer != was.offer) {
            did(Did::Offered);
        }
        for k in 0..2 {
            let c = self.cards[k];
            if c == card::NONE {
                continue;
            }
            let Some(j) = was.cards.iter().position(|x| *x == c) else {
                did(Did::Took);
                continue;
            };
            let (from, to) = (was.cool[j], self.cool[k]);
            self.short[k] = was.short[j] && to > 0;
            if to > from.saturating_add(COOL_SLACK) {
                let missed = c == card::GRAPPLE && to as u32 <= ticks(GRAPPLE_MISS_COOL_MS);
                self.short[k] = missed;
                did(if missed { Did::Missed } else { Did::Played(c) });
            } else if to == 0 && (1..=READY_FROM).contains(&from) {
                if !was.short[j] {
                    did(Did::Ready);
                }
            } else if self.alive && j == k && from > COOL_SLACK && to > 0 {
                let key = [CARD_A, CARD_B][k];
                if self.buttons & !was.buttons & key != 0 {
                    did(Did::Wait);
                }
            }
        }
    }
}

/// Our cards, as we predict them: heard as the key goes down. And the hook's
/// line drawing in.
pub(super) fn hands(ear: &mut Ear, ears: &Ears, f: &Fighter, playing: bool) {
    let mut now = Hands::of(f);
    if let Some(was) = ear.siege.hands {
        now.since(&was, |did| match did {
            Did::Offered => ear.mine("card_offer_0", OFFER_GAIN),
            Did::Took => ear.mine("card_take_0", TAKE_GAIN),
            Did::Ready => ear.mine("card_ready_0", READY_GAIN),
            Did::Wait => ear.mine("card_wait_0", WAIT_GAIN),
            Did::Missed => ear.mine("grapple_shot_0", PLAYED_OURS * 0.7),
            Did::Played(c) => {
                if let Some(name) = card_clip(c) {
                    ear.mine(name, PLAYED_OURS);
                }
                if c == card::GRAPPLE && f.hooked > 0 {
                    ear.at_rate(ears, "grapple_bite_0", v(f.hook), BITE_GAIN, PLAYED, BITE_AFTER_S, 1.0);
                }
            }
        });
    }
    ear.siege.hands = Some(now);
    let pull = (playing && f.alive && f.hooked > 0).then(|| {
        let far = v(f.hook).distance(ears.at) / GRAPPLE_RANGE;
        (REEL_GAIN, between(REEL_RATE, far))
    });
    let mut on = ear.siege.reel;
    ear.hold_mine(SLOT_REEL, &mut on, "grapple_reel_0", pull);
    ear.siege.reel = on;
}

/// Behind the loading screen: what our hands do there is not heard, nor told
/// as news when it lifts.
pub(super) fn covered(ear: &mut Ear) {
    ear.siege.hands = None;
}

/// What the announcer says of a change: nothing of our side beginning on a
/// ring of theirs, nor of a core gone (the match's end is called).
fn line_of(c: Change, rings: &[Ring; SIEGE_NODES]) -> Option<&'static str> {
    let r = |n: u8| &rings[n as usize];
    match c {
        Change::Attacked(n) if !r(n).ours => None,
        Change::Attacked(n) if r(n).core => Some("defend_the_core"),
        Change::Attacked(_) => Some("generator_under_attack"),
        Change::Broken(n) if r(n).core => None,
        Change::Broken(n) if r(n).ours => Some("generator_lost"),
        Change::Broken(_) => Some("generator_destroyed"),
        Change::Open(n) if r(n).ours => Some("defend_the_core"),
        Change::Open(_) => Some("core_exposed"),
        Change::Sudden => Some("sudden_death"),
    }
}

/// The announcer's calls of Siege, an attack's kept apart.
#[derive(Default)]
struct Calls {
    /// Till an attack may be called again, seconds.
    wait: f32,
}

impl Calls {
    fn tick(&mut self, dt: f32) {
        self.wait = (self.wait - dt).max(0.0);
    }

    /// The line `c` gives now, if any.
    fn take(&mut self, c: Change, rings: &[Ring; SIEGE_NODES]) -> Option<&'static str> {
        let line = line_of(c, rings)?;
        let attack = matches!(c, Change::Attacked(_));
        if attack && self.wait > 0.0 {
            return None;
        }
        // Told to defend it as it is laid open, the first push on it is no
        // news.
        if attack || line == "defend_the_core" {
            self.wait = ATTACK_CALL_S;
        }
        Some(line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Red's rings then blue's, and we are blue.
    fn rings() -> [Ring; SIEGE_NODES] {
        core::array::from_fn(|n| Ring {
            ours: n >= SIEGE_NODES / 2,
            core: n % (SIEGE_NODES / 2) == SIEGE_NODES / 2 - 1,
            ..Ring::default()
        })
    }

    #[test]
    fn each_change_has_its_line() {
        let r = rings();
        let said = [
            (Change::Attacked(4), Some("generator_under_attack")),
            (Change::Attacked(7), Some("defend_the_core")),
            (Change::Attacked(0), None),
            (Change::Broken(5), Some("generator_lost")),
            (Change::Broken(1), Some("generator_destroyed")),
            (Change::Broken(3), None),
            (Change::Open(3), Some("core_exposed")),
            (Change::Open(7), Some("defend_the_core")),
            (Change::Sudden, Some("sudden_death")),
        ];
        for (c, line) in said {
            assert_eq!(line_of(c, &r), line, "{c:?}");
            assert!(line.is_none_or(|l| super::super::LINES.contains(&l)));
        }
    }

    #[test]
    fn an_attack_is_called_seldom_and_a_break_always() {
        let r = rings();
        let mut c = Calls::default();
        assert!(c.take(Change::Attacked(4), &r).is_some());
        c.tick(ATTACK_CALL_S - 1.0);
        assert_eq!(c.take(Change::Attacked(5), &r), None);
        assert!(c.take(Change::Broken(5), &r).is_some());
        assert!(c.take(Change::Broken(6), &r).is_some());
        c.tick(1.5);
        assert!(c.take(Change::Attacked(6), &r).is_some());
        c.tick(ATTACK_CALL_S + 1.0);
        assert!(c.take(Change::Open(7), &r).is_some());
        assert_eq!(c.take(Change::Attacked(7), &r), None, "told to defend it already");
    }

    fn told(was: &Hands, now: &mut Hands) -> Vec<Did> {
        let mut out = Vec::new();
        now.since(was, |d| out.push(d));
        out
    }

    #[test]
    fn the_hands_say_what_they_did_once() {
        let mut h = Hands {
            alive: true,
            cards: [card::GRAPPLE, card::SHOCK],
            ..Hands::default()
        };
        // An offer, and a third card: the hook leaves, the shock moves up.
        let mut n = Hands {
            offer: [card::LEAP, card::CLOAK],
            left: 1200,
            ..h
        };
        n.cool[1] = 900;
        assert_eq!(told(&h, &mut n), [Did::Offered, Did::Played(card::SHOCK)]);
        h = n;
        n.left -= 1;
        n.cool[1] = 899;
        assert_eq!(told(&h, &mut n), []);
        h = n;
        (n.cards, n.cool) = ([card::SHOCK, card::LEAP], [898, 0]);
        (n.offer, n.left) = ([card::NONE; 2], 0);
        assert_eq!(told(&h, &mut n), [Did::Took], "the shock is where it was, a hand along");
        // Asked for while it cools; the server a tick or two off; done.
        h = n;
        n.buttons = CARD_A;
        assert_eq!(told(&h, &mut n), [Did::Wait]);
        h = n;
        n.cool[0] = 900;
        assert_eq!(told(&h, &mut n), []);
        (h.cool[0], n.cool[0]) = (1, 0);
        assert_eq!(told(&h, &mut n), [Did::Ready]);
        // Handed back unused: nothing cooled.
        h.cool[0] = 1800;
        assert_eq!(told(&h, &mut n), []);
    }

    #[test]
    fn a_missed_hook_is_not_told_ready() {
        let mut h = Hands {
            alive: true,
            cards: [card::GRAPPLE, card::NONE],
            ..Hands::default()
        };
        let mut n = h;
        n.cool[0] = ticks(GRAPPLE_MISS_COOL_MS) as u16;
        assert_eq!(told(&h, &mut n), [Did::Missed]);
        h = n;
        n.cool[0] = 2;
        assert_eq!(told(&h, &mut n), []);
        h = n;
        n.cool[0] = 0;
        assert_eq!(told(&h, &mut n), []);
        // Nor is anything told of coming back to life.
        h = Hands::default();
        n.cards = [card::GRAPPLE, card::BIRD];
        assert_eq!(told(&h, &mut n), []);
    }
}
