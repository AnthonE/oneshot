//! The cutter: a match over is run again from its replay, twice. The first
//! time finds the kills with their medals and proves the run is the match
//! (its end hash); the second keeps a film of it ([`super::film`]) and writes
//! each kill's sketch out of it as its last tick goes by.
//!
//! A kill near the end has nothing after it in the replay: the world is
//! played on by itself, everyone keeping only the way they were walking and
//! looking, and nothing that falls then is told.

use proto::moment as named;
use proto::{medal, Msg, Name};
use sim::arms::{self, arm};
use sim::consts::{
    ticks, BIRD_RADIUS, CROUCH_EYE, EYE, GREN_RADIUS, HEAD_Y, HEAD_Y_CROUCH, MAX_FIGHTERS, MAX_VEHICLES, STICKY_RADIUS,
    SUPER_RADIUS, TICK_HZ, WRECK_RADIUS,
};
use sim::events::{Cause, Event, Kind as Ev};
use sim::geom::{aim_dir, V3};
use sim::input::{Input, CROUCH, ZOOM};
use sim::map::Map;
use sim::rewind::MAX_DEPTH_Q8;
use sim::vehicle::{spec, FLIER, SKIMMER};
use sim::world::{Phase, ProjKind, World};

use super::film::{drop_under, fallen, secs, Film, Frame, Hull, Man, CROUCHED, DEAD};
use super::json::Json;
use super::place::{self, cm, Round};
use super::{enemys, seats, Info, Moment};
use crate::medals::{Medals, MULTI_MS};
use crate::replay::{Cursor, Next};

/// What is shown before a kill, and before the first of its chain, and at
/// most; and after it. All whole eighths of a second ([`GRID`]).
const BEFORE_MS: u32 = 6_000;
const BEFORE_CHAIN_MS: u32 = 2_000;
const BEFORE_MOST_MS: u32 = 10_000;
const AFTER_MS: u32 = 2_500;
/// The ticks every rate below lands on, the kill's own among them.
const GRID: u32 = 16;
/// Ticks a frame: the killer, those they kill, and what flies; everyone else
/// and the hulls; minions; what stands still all along.
const CLOSE: u32 = 4;
const REST: u32 = 8;
const MINION: u32 = 16;
const STILL: u32 = TICK_HZ;
/// How deep a rewind reads before a window's first tick.
const REWIND: u32 = (MAX_DEPTH_Q8 >> 8) + 1;
/// The smallest change of a shield worth a line, of 100.
const SHIELD_STEP: i32 = 5;
/// Minions kept, the nearest.
const MINIONS: usize = 8;
/// How much of the way to lying as its ground does a hull rocks each frame.
const ROCK: f32 = 0.35;
/// How often the killer's way there is looked at, for the map round it.
const PATH: u32 = TICK_HZ / 2;

/// A kill to be cut.
struct Kill {
    tick: u32,
    killer: usize,
    victim: usize,
    cause: u16,
    head: bool,
    dist_cm: u32,
    /// The killer's, for this one.
    medals: Vec<u8>,
    /// The ticks of its chain's kills so far, this one last.
    chain: Vec<u32>,
    /// Everyone's name then; none for a bot.
    who: [Option<Name>; MAX_FIGHTERS],
}

impl Kill {
    fn from(&self) -> u32 {
        let first = self.chain.first().map_or(0, |t| self.tick - t);
        let back = (first + ticks(BEFORE_CHAIN_MS)).clamp(ticks(BEFORE_MS), ticks(BEFORE_MOST_MS));
        // Whole steps of the grid from the kill, and never before the match.
        let steps = back.div_ceil(GRID).min((self.tick - 1) / GRID);
        self.tick - steps * GRID
    }

    fn to(&self) -> u32 {
        self.tick + ticks(AFTER_MS)
    }

    /// Tick `t` on the sketch's clock, ms.
    fn ms(&self, t: u32) -> i32 {
        let d = (t as i64 - self.tick as i64) * 1000;
        (d as f64 / TICK_HZ as f64).round() as i32
    }
}

/// Runs a finished match's `replay` again and hands `each` every kill a person
/// made of an enemy (its last [`named::KEPT`]), in order; how many. `log` is
/// the room's of its seats. Nothing is cut of a match that doesn't re-run to
/// the server's hash.
pub fn cut(replay: &[u8], log: &[u8], info: &Info, each: &mut dyn FnMut(Moment)) -> Result<u32, String> {
    let (kills, end) = find(replay, log)?;
    // The first tick any kill from this one on needs.
    let mut from: Vec<u32> = kills.iter().map(|k| k.from().saturating_sub(REWIND)).collect();
    for i in (1..from.len()).rev() {
        from[i - 1] = from[i - 1].min(from[i]);
    }
    let (mut c, mut w) = Cursor::open(replay)?;
    let commit = proto::salt_commit([c.salt.0, c.salt.1]);
    let mut film = Film::default();
    let mut left = kills.iter().zip(&from).peekable();
    while let Some(&(_, &from)) = left.peek() {
        let played = w.tick < end;
        if played {
            if c.next(&mut w)? != Next::Tick {
                return Err("the replay ends sooner the second time".into());
            }
            w.step_with(&c.inputs, &c.lag);
        } else {
            play_on(&mut c, &mut w);
        }
        film.forget(from);
        film.see(&w, w.tick >= from, played);
        while let Some((k, _)) = left.next_if(|(k, _)| k.to() == w.tick) {
            let id = named::id(&commit, k.tick, k.killer as u8, k.victim as u8);
            let sketch = Sketch::new(k, &film, &w).and_then(|s| s.write(id, info));
            let sketch = sketch.ok_or("a kill with no film")?;
            each(Moment { id, sketch });
        }
    }
    Ok(kills.len() as u32)
}

/// A tick past the match's end. A scope stays up and a crouch down: only what
/// acts is let go.
fn play_on(c: &mut Cursor, w: &mut World) {
    w.rules.score_limit = i32::MAX;
    w.clock = u32::MAX;
    w.phase = Phase::Playing;
    c.inputs = c.inputs.map(|i| Input {
        buttons: i.buttons & (CROUCH | ZOOM),
        ..i
    });
    w.step_with(&c.inputs, &c.lag);
}

/// The first run: the kills to cut, and the tick the match was over on.
fn find(replay: &[u8], log: &[u8]) -> Result<(Vec<Kill>, u32), String> {
    let (mut c, mut w) = Cursor::open(replay)?;
    let mut names = Names::new(log);
    let mut medals = Medals::default();
    let mut chains: [Vec<u32>; MAX_FIGHTERS] = Default::default();
    let mut kills = std::collections::VecDeque::new();
    let mut over = None;
    loop {
        let had = w.events.as_slice().len();
        match c.next(&mut w)? {
            Next::Tick => {}
            Next::End { ticks, hash, score } => {
                if ticks != c.ticks || hash != w.hash() || score != w.score {
                    return Err("it doesn't re-run to the server's hash".into());
                }
                return Ok((kills.into(), over.unwrap_or(w.tick)));
            }
        }
        // Someone else in a seat: nothing of the last one's counts for them.
        for e in &w.events.as_slice()[had.min(w.events.as_slice().len())..] {
            if e.kind == Ev::Spawn {
                medals.reset(e.a as usize);
                chains[e.a as usize].clear();
            }
        }
        names.to(w.tick + 1);
        w.step_with(&c.inputs, &c.lag);
        if w.phase == Phase::Over {
            over.get_or_insert(w.tick);
        }
        let awards = medals.observe(&w);
        for e in w.events.as_slice().iter().filter(|e| e.kind == Ev::Kill) {
            let Some(dist_cm) = enemys(&w, e) else { continue };
            let chain = &mut chains[e.a as usize];
            if chain.last().is_some_and(|&t| w.tick - t > ticks(MULTI_MS)) {
                chain.clear();
            }
            chain.push(w.tick);
            if names.now[e.a as usize].is_none() {
                continue;
            }
            if kills.len() == named::KEPT {
                kills.pop_front();
            }
            kills.push_back(Kill {
                tick: w.tick,
                killer: e.a as usize,
                victim: e.b as usize,
                cause: e.c,
                head: e.part == 2,
                dist_cm,
                medals: awards
                    .iter()
                    .filter(|a| a.slot == e.a && a.victim == e.b)
                    .map(|a| a.medal)
                    .collect(),
                chain: chain.clone(),
                who: names.now,
            });
        }
    }
}

/// Who sits where, by the room's log.
struct Names {
    log: std::iter::Peekable<std::vec::IntoIter<(u32, Msg)>>,
    now: [Option<Name>; MAX_FIGHTERS],
}

impl Names {
    fn new(log: &[u8]) -> Names {
        Names {
            log: seats(log).into_iter().peekable(),
            now: [None; MAX_FIGHTERS],
        }
    }

    /// As it was when `tick` was stepped: all told before it.
    fn to(&mut self, tick: u32) {
        while let Some((_, m)) = self.log.next_if(|(t, _)| *t < tick) {
            if let Msg::Seat { slot, bot, name, .. } = m {
                if let Some(n) = self.now.get_mut(slot as usize) {
                    *n = (!bot).then_some(name);
                }
            }
        }
    }
}

fn turns(yaw: u16) -> i32 {
    ((yaw as i64 * 36_000 + 32_768) >> 16) as i32 % 36_000
}

fn tilt(pitch: i16) -> i32 {
    ((pitch as i64 * 36_000 + 32_768) >> 16) as i32
}

/// A stretch of one thing's frames: its first tick, what made it one stretch,
/// and the frames.
type Stretch<K, T> = (u32, K, Vec<T>);

struct Sketch<'a> {
    k: &'a Kill,
    film: &'a Film,
    w: &'a World,
    /// What of the map is in it. What never comes there is left out.
    near: Round,
}

impl<'a> Sketch<'a> {
    fn new(k: &'a Kill, film: &'a Film, w: &'a World) -> Option<Sketch<'a>> {
        let at = film.at(k.tick)?;
        let path: Vec<V3> = (k.from()..=k.to())
            .step_by(PATH as usize)
            .filter_map(|t| Some(film.at(t)?.men[k.killer].pos))
            .collect();
        let near = Round::new(&w.map, [at.men[k.killer].pos, at.men[k.victim].pos], &path);
        Some(Sketch { k, film, w, near })
    }

    fn write(&self, id: u64, info: &Info) -> Option<Vec<u8>> {
        let k = self.k;
        let at = self.film.at(k.tick)?;
        // The killer's own in it, one a person killed.
        let own: Vec<(&Frame, &Event)> = self
            .events()
            .filter(|(f, e)| f.tick <= k.tick && e.kind == Ev::Kill && e.a as usize == k.killer)
            .filter(|(_, e)| !(self.w.rules.teams && at.men[e.b as usize].team & 1 == at.men[k.killer].team & 1))
            .filter(|(_, e)| e.b as usize != k.killer)
            .collect();
        let close = |s: usize| s == k.killer || own.iter().any(|(_, e)| e.b as usize == s);

        let mut j = Json(Vec::with_capacity(1 << 17));
        j.open(b'{');
        j.key_num("v", 1);
        j.key_text("id", &named::text(id));
        j.key_text("at", &info.day);
        j.key_text("mode", &info.mode);
        j.key_text("mode_name", &info.mode_name);
        j.key_bool("teams", self.w.rules.teams);
        j.key_num("from", k.ms(k.from()));
        j.key_num("to", k.ms(k.to()));
        self.kill(&mut j, at);
        self.who(&mut j, at);
        self.bodies(&mut j, close);
        self.seen(&mut j, &own);
        self.arms(&mut j);
        self.shields(&mut j, close);
        self.events_of(&mut j);
        self.rounds(&mut j);
        self.hulls(&mut j);
        self.siege(&mut j, at);
        j.key("map");
        place::write(&mut j, &self.w.map, &self.near);
        j.close(b'}');
        Some(j.0)
    }

    /// The window's frames.
    fn frames(&self) -> impl Iterator<Item = &Frame> {
        (self.k.from()..=self.k.to()).filter_map(|t| self.film.at(t))
    }

    fn events(&self) -> impl Iterator<Item = (&Frame, &Event)> {
        self.frames().flat_map(|f| f.events.iter().map(move |e| (f, e)))
    }

    /// The window every `step` ticks, cut where `of` has nothing or its key
    /// changes.
    fn runs<K: PartialEq, T>(&self, step: u32, of: impl Fn(&Frame) -> Option<(K, T)>) -> Vec<Stretch<K, T>> {
        let mut out: Vec<Stretch<K, T>> = Vec::new();
        let mut on = false;
        for t in (self.k.from()..=self.k.to()).step_by(step as usize) {
            let Some((key, x)) = self.film.at(t).and_then(&of) else {
                on = false;
                continue;
            };
            match out.last_mut().filter(|r| on && r.1 == key) {
                Some(r) => r.2.push(x),
                None => out.push((t, key, vec![x])),
            }
            on = true;
        }
        out
    }

    fn head_of_run(&self, j: &mut Json, step: u32, t: u32) {
        j.key_num("hz", (TICK_HZ / step) as i32);
        j.key_num("t", self.k.ms(t));
        j.list("p");
    }

    fn kill(&self, j: &mut Json, at: &Frame) {
        let k = self.k;
        j.key("kill");
        j.open(b'{');
        j.key_num("killer", k.killer as i32);
        j.key_num("victim", k.victim as i32);
        j.key_num("cause", k.cause as i32);
        j.key_text("gun", named::gun(k.cause));
        j.key_bool("head", k.head);
        j.key_num("dist", k.dist_cm as i32);
        j.key_text("line", &named::line(&k.medals, k.cause, k.dist_cm));
        j.list("medals");
        for &m in &k.medals {
            j.text(medal::info(m).name);
        }
        j.close(b']');
        j.key("chain");
        j.row(k.chain.iter().filter(|&&t| t >= k.from()).map(|&t| k.ms(t)));
        if let Some(v) = self.seen_at(k.tick, k.victim, self.depth(k.tick, k.victim)) {
            j.key_num("aim_off", aim_off(&at.men[k.killer], &v));
        }
        j.close(b'}');
    }

    fn who(&self, j: &mut Json, at: &Frame) {
        j.list("who");
        for (s, m) in at.men.iter().enumerate().filter(|(_, m)| m.seated) {
            let name = self.k.who[s];
            j.open(b'{');
            j.key_num("s", s as i32);
            j.key_num("team", m.team as i32);
            j.key_text("name", name.as_ref().map_or("", |n| n.as_str()));
            j.key_bool("bot", name.is_none());
            j.close(b'}');
        }
        j.close(b']');
    }

    fn bodies(&self, j: &mut Json, close: impl Fn(usize) -> bool) {
        j.list("bodies");
        for s in 0..MAX_FIGHTERS {
            let step = if close(s) { CLOSE } else { REST };
            for (t, _, men) in self.runs(step, |f| f.men[s].seated.then(|| (f.men[s].run, f.men[s]))) {
                if !men.iter().any(|m| self.near.holds(m.pos)) {
                    continue;
                }
                j.open(b'{');
                j.key_num("s", s as i32);
                self.head_of_run(j, step, t);
                men.iter().for_each(|m| man(j, m));
                j.close(b']');
                j.close(b'}');
            }
        }
        j.close(b']');
    }

    /// How far back the killer saw `q` at `t`, 1/256 tick.
    fn depth(&self, t: u32, q: usize) -> u32 {
        let k = self.k.killer;
        self.film.at(t).map_or(0, |f| f.lag.seen[k].depth(f.lag.depth_q8[k], q))
    }

    /// `q` as it was `depth` before `t`; between two ticks, between them,
    /// but never over a respawn.
    fn seen_at(&self, t: u32, q: usize, depth: u32) -> Option<Man> {
        let d = depth.min(MAX_DEPTH_Q8);
        let a = self.film.at(t.checked_sub(d >> 8)?)?.men[q];
        let frac = (d & 255) as f32 / 256.0;
        if frac == 0.0 {
            return Some(a);
        }
        let b = self.film.at(t.checked_sub((d >> 8) + 1)?)?.men[q];
        if a.run != b.run {
            return Some(a);
        }
        let turn = |a: u16, b: u16| a.wrapping_add((b.wrapping_sub(a) as i16 as f32 * frac).round() as i16 as u16);
        Some(Man {
            pos: a.pos + (b.pos - a.pos) * frac,
            yaw: turn(a.yaw, b.yaw),
            pitch: turn(a.pitch as u16, b.pitch as u16) as i16,
            ..if frac < 0.5 { a } else { b }
        })
    }

    /// Those the killer kills, where the killer saw them, all through: each
    /// life of theirs as late as at the kill that ended it, one the killer had
    /// no part in as at their last.
    fn seen(&self, j: &mut Json, own: &[(&Frame, &Event)]) {
        let mut who: Vec<usize> = own.iter().map(|(_, e)| e.b as usize).collect();
        who.sort_unstable();
        who.dedup();
        j.list("seen");
        for q in who {
            // Each death by the killer: the life it ended, its tick, how late
            // they saw it, and where they saw it last.
            let ends: Vec<(u16, u32, u32, Man, f32)> = own
                .iter()
                .filter(|(_, e)| e.b as usize == q)
                .filter_map(|(f, _)| {
                    let depth = self.depth(f.tick, q);
                    let last = self.seen_at(f.tick, q, depth)?;
                    Some((f.men[q].run, f.tick, depth, last, drop_under(&self.w.map, last.pos)))
                })
                .collect();
            let Some(&(_, _, late, ..)) = ends.last() else {
                continue;
            };
            let runs = self.runs(CLOSE, |f| {
                let run = f.men[q].run;
                let end = ends.iter().find(|e| e.0 == run);
                if let Some(&(_, dies, _, last, drop)) = end.filter(|e| f.tick >= e.1) {
                    let mut m = Man { f: DEAD, ..last };
                    m.pos.y -= fallen(secs(f.tick - dies), drop);
                    return Some((run, m));
                }
                let m = self.seen_at(f.tick, q, end.map_or(late, |e| e.2))?;
                (m.seated && m.run == run).then_some((run, m))
            });
            for (t, _, men) in runs {
                j.open(b'{');
                j.key_num("s", q as i32);
                self.head_of_run(j, CLOSE, t);
                men.iter().for_each(|m| man(j, m));
                j.close(b']');
                j.close(b'}');
            }
        }
        j.close(b']');
    }

    fn arms(&self, j: &mut Json) {
        let mut names = std::collections::BTreeSet::new();
        j.list("arms");
        for s in 0..MAX_FIGHTERS {
            let mut held = None;
            for f in self.frames().filter(|f| f.men[s].seated) {
                let a = f.men[s].arm;
                if held != Some(a) {
                    held = Some(a);
                    names.insert(a);
                    j.row([self.k.ms(f.tick), s as i32, a as i32]);
                }
            }
        }
        j.close(b']');
        j.key("arm_names");
        j.open(b'{');
        for a in names.into_iter().filter(|&a| a != arms::NONE as u16) {
            j.key_text(&a.to_string(), named::gun(a));
        }
        j.close(b'}');
    }

    fn shields(&self, j: &mut Json, close: impl Fn(usize) -> bool) {
        j.list("shields");
        for s in (0..MAX_FIGHTERS).filter(|&s| close(s)) {
            let mut told = None;
            for f in self.frames().filter(|f| f.men[s].seated) {
                let v = f.men[s].shield;
                let new = told.is_none_or(|t: i32| (t - v).abs() >= SHIELD_STEP || (t != v && (v == 0 || v == 100)));
                if new {
                    told = Some(v);
                    j.row([self.k.ms(f.tick), s as i32, v]);
                }
            }
        }
        j.close(b']');
    }

    /// Shots, blasts, blows and throws, and the feed.
    fn events_of(&self, j: &mut Json) {
        let at = |v: V3| [cm(v.x), cm(v.y), cm(v.z)];
        j.list("shots");
        for f in self.frames() {
            for (i, e) in f.events.iter().enumerate().filter(|(_, e)| e.kind == Ev::Shot) {
                // What flies is in `rounds`: here it only leaves the gun.
                let ray = e.c as usize >= arms::COUNT || arm(e.c as u8).kind.ray();
                let end = if ray { e.end } else { e.pos };
                if !self.near.holds(e.pos) && !self.near.holds(end) {
                    continue;
                }
                // Whom it hurt is told right after it.
                let hit = match f.events.get(i + 1) {
                    Some(h) if ray && h.kind == Ev::Hit && h.a == e.a => 1 + (h.part >= 2) as i32,
                    _ => 0,
                };
                j.open(b'[');
                j.nums([self.k.ms(f.tick), e.a as i32, e.c as i32]);
                j.nums(at(e.pos).into_iter().chain(at(end)));
                j.num(hit);
                j.close(b']');
            }
        }
        j.close(b']');
        j.list("blasts");
        for (f, e) in self
            .events()
            .filter(|(_, e)| e.kind == Ev::Blast && self.near.holds(e.pos))
        {
            let (kind, r) = blast(e.c);
            j.open(b'[');
            j.num(self.k.ms(f.tick));
            j.text(kind);
            j.nums(at(e.pos));
            j.num(cm(r));
            j.close(b']');
        }
        j.close(b']');
        j.list("acts");
        for (f, e) in self.events() {
            let what = match e.kind {
                Ev::Throw => "throw",
                // A clash of two swords is told again after both swings.
                Ev::Melee if e.part == 2 => continue,
                Ev::Melee if e.c == arms::SWORD as u16 => "sword",
                Ev::Melee => "melee",
                _ => continue,
            };
            j.open(b'[');
            j.nums([self.k.ms(f.tick), e.a as i32]);
            j.text(what);
            j.close(b']');
        }
        j.close(b']');
        j.list("kills");
        for (f, e) in self.events().filter(|(_, e)| e.kind == Ev::Kill) {
            j.open(b'[');
            j.nums([self.k.ms(f.tick), e.a as i32, e.b as i32, e.c as i32]);
            j.bool(e.part == 2);
            j.close(b']');
        }
        j.close(b']');
    }

    fn rounds(&self, j: &mut Json) {
        let mut slots: Vec<u8> = self.frames().flat_map(|f| f.shells.iter().map(|p| p.slot)).collect();
        slots.sort_unstable();
        slots.dedup();
        j.list("rounds");
        for slot in slots {
            // A slot is used again: the round in it is told by when it was made.
            let runs = self.runs(CLOSE, |f| {
                let p = f.shells.iter().find(|p| p.slot == slot)?;
                Some(((f.tick - p.age as u32, p.kind as u8, p.owner), (p.kind, p.pos)))
            });
            for (t, (_, _, owner), ps) in runs {
                if !ps.iter().any(|(_, p)| self.near.holds(*p)) {
                    continue;
                }
                j.open(b'{');
                j.key_text("kind", shell(ps[0].0));
                j.key_num("s", owner as i32);
                self.head_of_run(j, CLOSE, t);
                j.nums(ps.iter().flat_map(|(_, p)| [cm(p.x), cm(p.y), cm(p.z)]));
                j.close(b']');
                j.close(b'}');
            }
        }
        j.close(b']');
    }

    fn hulls(&self, j: &mut Json) {
        j.list("hulls");
        for i in 0..MAX_VEHICLES {
            for (t, (driver, team), hulls) in self.runs(REST, |f| {
                let h = f.hulls[i];
                h.on.then_some(((h.driver, h.team), h))
            }) {
                if !hulls.iter().any(|h| self.near.holds(h.pos)) {
                    continue;
                }
                let h = hulls[0];
                let still = hulls.iter().all(|x| x.pos == h.pos && x.yaw == h.yaw);
                j.open(b'{');
                j.key_text(
                    "kind",
                    match h.kind {
                        SKIMMER => "skimmer",
                        FLIER => "flier",
                        _ => "truck",
                    },
                );
                j.key("team");
                or_null(j, team);
                j.key("s");
                or_null(j, driver);
                let b = spec(h.kind);
                j.key("size");
                j.row([cm(b.half_l), cm(b.h * 0.5), cm(b.half_w)]);
                let mut lean = lean(&self.w.map, &h);
                if still {
                    // One frame a second, to the end of it.
                    let secs = (hulls.len() as u32 * REST).div_ceil(STILL) as usize;
                    self.head_of_run(j, STILL, t);
                    (0..=secs).for_each(|_| hull(j, &h, lean));
                } else {
                    self.head_of_run(j, REST, t);
                    for h in &hulls {
                        // It rocks over a bump, never snaps.
                        let to = self::lean(&self.w.map, h);
                        lean = [0, 1].map(|i| lean[i] + (to[i] - lean[i]) * ROCK);
                        hull(j, h, lean);
                    }
                }
                j.close(b']');
                j.close(b'}');
            }
        }
        j.close(b']');
    }

    /// Siege's minions nearest the two, and its nodes as they stood at the
    /// kill.
    fn siege(&self, j: &mut Json, at: &Frame) {
        let two = [at.men[self.k.killer].pos, at.men[self.k.victim].pos];
        let mut near = Vec::new();
        for i in 0..at.minions.len() {
            for r in self.runs(MINION, |f| f.minions[i].on.then_some((f.minions[i].run, f.minions[i]))) {
                let d =
                    r.2.iter()
                        .flat_map(|m| two.map(|p| (m.pos - p).len()))
                        .fold(f32::MAX, f32::min);
                near.push((d, r));
            }
        }
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        near.truncate(MINIONS);
        j.list("minions");
        for (_, (t, _, ms)) in near {
            j.open(b'{');
            j.key_num("team", ms[0].team as i32);
            self.head_of_run(j, MINION, t);
            j.nums(
                ms.iter()
                    .flat_map(|m| [cm(m.pos.x), cm(m.pos.y), cm(m.pos.z), turns(m.yaw)]),
            );
            j.close(b']');
            j.close(b'}');
        }
        j.close(b']');
        if let Some(nodes) = self.w.map.siege.filter(|_| self.w.rules.siege) {
            j.list("nodes");
            for (n, p) in nodes.iter().enumerate() {
                j.open(b'[');
                j.nums([cm(p.x), cm(p.y), cm(p.z), World::node_side(n) as i32]);
                j.text(if World::is_core(n) { "core" } else { "generator" });
                j.bool(at.broken & 1 << n != 0);
                j.close(b']');
            }
            j.close(b']');
        }
    }
}

fn or_null(j: &mut Json, n: Option<u8>) {
    match n {
        Some(n) => j.num(n as i32),
        None => j.word("null"),
    }
}

fn man(j: &mut Json, m: &Man) {
    j.nums([cm(m.pos.x), cm(m.pos.y), cm(m.pos.z), turns(m.yaw), tilt(m.pitch), m.f]);
}

/// How a hull lies on the ground, its nose up and its right side down, in
/// degrees. Nobody's in the sim (its hitbox stands upright): read here off
/// the floor under its ends and sides.
fn lean(m: &Map, h: &Hull) -> [f32; 2] {
    if !h.grounded || h.kind == FLIER {
        return [0.0; 2];
    }
    let b = spec(h.kind);
    let (sn, cs) = sim::geom::yaw_sincos(h.yaw);
    // The rise a metre between two places `off` either way; up onto a wall
    // is no slope.
    let slope = |x: f32, z: f32, off: f32| {
        let y = |k: f32| m.floor(h.pos.x + x * k, h.pos.z + z * k, 0.0, h.pos.y + off * 0.7);
        let rise = (y(off) - y(-off)).clamp(-off, off);
        (rise / (2.0 * off)).atan().to_degrees()
    };
    [slope(cs, sn, b.half_l * 0.7), -slope(-sn, cs, b.half_w * 0.8)]
}

fn hull(j: &mut Json, h: &Hull, lean: [f32; 2]) {
    let [nose, side] = lean.map(|d| (d * 100.0).round() as i32);
    let pitch = if h.kind == FLIER { tilt(h.pitch) } else { nose };
    j.nums([cm(h.pos.x), cm(h.pos.y), cm(h.pos.z), turns(h.yaw), pitch, side]);
}

fn shell(k: ProjKind) -> &'static str {
    match k {
        ProjKind::Rocket => "rocket",
        ProjKind::Frag => "frag",
        ProjKind::Sticky => "sticky",
        ProjKind::Bolt => "ion",
        ProjKind::Charge => "charged",
        ProjKind::Needle => "shard",
        ProjKind::Lob => "grenade",
        ProjKind::Cannon => "ball",
        ProjKind::Bird => "bird",
    }
}

/// A blast by its cause: what went off, and how far it reaches.
fn blast(cause: u16) -> (&'static str, f32) {
    const FRAG: u16 = Cause::Grenade as u16;
    const STICKY: u16 = Cause::Sticky as u16;
    const WRECK: u16 = Cause::Wreck as u16;
    const BIRD: u16 = Cause::Bird as u16;
    const SHARDS: u16 = arms::SHARDS as u16;
    let gun = |k| (shell(k), arm(cause as u8).radius);
    match cause {
        FRAG => ("frag", GREN_RADIUS),
        STICKY => ("sticky", STICKY_RADIUS),
        WRECK => ("wreck", WRECK_RADIUS),
        BIRD => ("bird", BIRD_RADIUS),
        SHARDS => ("shard", SUPER_RADIUS),
        c if c == arms::CANNON as u16 => gun(ProjKind::Cannon),
        c if c == arms::LAUNCHER as u16 => gun(ProjKind::Lob),
        _ => gun(ProjKind::Rocket),
    }
}

/// How far off `v`, from its feet to its head, `k` was aiming, hundredths of
/// a degree.
fn aim_off(k: &Man, v: &Man) -> i32 {
    let down = |m: &Man, up: f32, low: f32| V3::new(0.0, if m.f & CROUCHED != 0 { low } else { up }, 0.0);
    let eye = k.pos + down(k, EYE, CROUCH_EYE);
    let (aim, head) = (aim_dir(k.yaw, k.pitch), down(v, HEAD_Y, HEAD_Y_CROUCH));
    let off = (0..=8)
        .map(|i| {
            (v.pos + head * (i as f32 / 8.0) - eye)
                .norm()
                .dot(aim)
                .clamp(-1.0, 1.0)
                .acos()
        })
        .fold(f32::MAX, f32::min);
    (off.to_degrees() * 100.0).round() as i32
}
