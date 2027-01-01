//! Every kill a person makes is cut out of its match's replay (`room::moment`):
//! the same kills the room told of, under the same names, and what the sketch
//! says of one is what the world held.

use std::collections::VecDeque;

use proto::{medal, moment, InputMsg, Look, Msg, Name};
use room::moment::{cut, log_seat, Fell, Info, Moment};
use room::replay::Recorder;
use room::Room;
use serde_json::Value;
use sim::arms::arm;
use sim::bot::Bot;
use sim::events::Kind;
use sim::geom::V3;
use sim::input::Input;
use sim::map::Map;
use sim::world::{Lag, Phase, Rules, World};

/// The name every side of the links is tested with.
const RUDE: &str = "\"><img src=x>\\";

const DEAD: i64 = 32;

fn info() -> Info {
    Info {
        mode: "slayer".into(),
        mode_name: "4v4 Slayer".into(),
        day: "2026-12-29".into(),
    }
}

/// A person whose hands are a bot's, on a line of their own: what they do
/// reaches the room as any client's inputs do, and is judged as far back.
struct Hand {
    slot: u8,
    seq: u32,
    bot: Bot,
}

impl Hand {
    fn join(r: &mut Room, name: &str) -> Hand {
        let (slot, _) = r.join(Name::new(name), Look::default()).expect("a seat");
        Hand {
            slot,
            seq: 1,
            bot: Bot::new(slot as u64 + 77, slot as usize, 0.9),
        }
    }

    fn send(&mut self, r: &mut Room) {
        let tick = r.world.tick;
        let mut m = InputMsg {
            ack_tick: tick - tick % r.snap_every(),
            playout: 7,
            first_seq: self.seq,
            n: 1,
            ..InputMsg::default()
        };
        m.frames[0] = self.bot.think(&r.world, self.slot as usize);
        self.seq += 1;
        r.on_input(self.slot, &m, tick as f64 * 7.8125);
    }
}

/// What the world held on the tick of a kill.
struct Was {
    tick: u32,
    fell: Fell,
    killer: (u8, V3, u16),
    victim: (u8, V3),
    depth: u32,
}

/// A room and what it said of its kills as they fell.
struct Match {
    room: Room,
    hands: Vec<Hand>,
    was: Vec<Was>,
}

impl Match {
    fn new(map: u8, rules: Rules, seed: u64, people: &[&str]) -> Match {
        let mut room = Room::new(sim::map::by_id(map).expect("a map"), rules, seed, (seed, !seed));
        let hands = people.iter().map(|n| Hand::join(&mut room, n)).collect();
        Match {
            room,
            hands,
            was: Vec::new(),
        }
    }

    fn step(&mut self) {
        for h in &mut self.hands {
            h.send(&mut self.room);
        }
        let (_, out) = self.room.step(self.room.world.tick as f64 * 7.8125);
        let mut fell: VecDeque<Fell> = std::mem::take(&mut self.room.fell).into();
        let w = &self.room.world;
        for (_, m) in out {
            let Msg::Kill {
                killer, victim, tick, ..
            } = m
            else {
                continue;
            };
            let id = moment::id(&self.room.salt_commit(), tick, killer, victim);
            if let Some(f) = fell.pop_front_if(|f| f.id == id) {
                let k = &w.fighters[killer as usize];
                let lag = w.lag();
                self.was.push(Was {
                    tick,
                    fell: f,
                    killer: (killer, k.body.pos, k.yaw),
                    victim: (victim, w.fighters[victim as usize].body.pos),
                    depth: lag.seen[killer as usize].depth(lag.depth_q8[killer as usize], victim as usize),
                });
            }
        }
        assert!(fell.is_empty(), "each kill told of is one everybody was sent");
    }

    fn cut(&mut self) -> Vec<(Moment, Value)> {
        let (replay, log) = (self.room.take_replay(), self.room.told.clone());
        let mut out = Vec::new();
        let n = cut(&replay, &log, &info(), &mut |m| {
            let v = serde_json::from_slice(&m.sketch).expect("JSON");
            out.push((m, v));
        });
        assert_eq!(n, Ok(out.len() as u32));
        out
    }
}

fn int(v: &Value) -> i64 {
    v.as_i64().unwrap_or_else(|| panic!("{v} is no whole number"))
}

fn list(v: &Value) -> &Vec<Value> {
    v.as_array().expect("a list")
}

/// Slot `s`'s numbers, `width` a frame, at `ms` in `runs`.
fn at(runs: &Value, s: u8, ms: f64, width: usize) -> Option<Vec<i64>> {
    list(runs).iter().filter(|r| r["s"] == s).find_map(|r| {
        let i = (ms - int(&r["t"]) as f64) * int(&r["hz"]) as f64 / 1000.0;
        let i = (i >= -0.02).then(|| i.round() as usize)?;
        let p = list(&r["p"]);
        assert_eq!(p.len() % width, 0);
        p.get(i * width..(i + 1) * width).map(|p| p.iter().map(int).collect())
    })
}

fn near(p: &[i64], at: V3, cm: f32) -> bool {
    let d = V3::new(p[0] as f32, p[1] as f32, p[2] as f32) - at * 100.0;
    d.len() <= cm
}

/// The victim from the kill to the end of it: dead where it fell, in the
/// killer's eyes too.
fn lies_there(v: &Value, killer: u8, victim: u8) {
    assert_eq!(int(&v["to"]), 2_500);
    for k in 0..=80 {
        let ms = k as f64 * 31.25;
        for runs in ["bodies", "seen"] {
            let f = at(&v[runs], victim, ms, 6).unwrap_or_else(|| panic!("no {runs} at {ms}"));
            assert_eq!(f[5], DEAD, "{runs} at {ms}");
        }
        assert!(
            at(&v["bodies"], killer, ms, 6).is_some(),
            "the killer's still there at {ms}"
        );
    }
}

#[test]
fn the_kills_cut_are_the_kills_told_and_read_as_the_world_was() {
    // Matches till one a person's kill ended.
    let (seed, mut m) = (4u64..12)
        .find_map(|seed| {
            let mut m = Match::new(0, Rules::team_slayer(), seed, &["NOVA", "BLITZ", "Vega", "DUSK"]);
            while m.room.world.phase != Phase::Over {
                m.step();
                if m.room.world.tick == 3_000 {
                    // Someone goes, a bot sits there a while, then someone else.
                    let gone = m.hands.remove(1);
                    m.room.leave(gone.slot);
                }
                if m.room.world.tick == 5_000 {
                    m.hands.push(Hand::join(&mut m.room, RUDE));
                }
            }
            let ended = m.was.last().is_some_and(|w| w.tick == m.room.world.tick);
            ended.then_some((seed, m))
        })
        .expect("a match a person ended");
    let commit = m.room.salt_commit();
    let cuts = m.cut();
    assert!(cuts.len() > 12, "{} kills", cuts.len());
    let ids = |it: &mut dyn Iterator<Item = u64>| it.collect::<Vec<_>>();
    assert_eq!(
        ids(&mut cuts.iter().map(|c| c.0.id)),
        ids(&mut m.was.iter().map(|w| w.fell.id))
    );

    let (mut shot, mut moved, mut rude) = (0, 0, 0);
    for ((c, v), was) in cuts.iter().zip(&m.was) {
        let k = &v["kill"];
        let (killer, victim) = (was.killer.0, was.victim.0);
        assert_eq!(v["id"], moment::text(c.id));
        assert_eq!((int(&k["killer"]), int(&k["victim"])), (killer as i64, victim as i64));
        assert_eq!(int(&k["cause"]), was.fell.cause as i64);
        assert_eq!(int(&k["dist"]), was.fell.dist_cm as i64);
        let medals: Vec<&str> = was.fell.medals.iter().map(|&m| medal::info(m).name).collect();
        assert_eq!(k["medals"], Value::from(medals));
        let line = moment::line(&was.fell.medals, was.fell.cause, was.fell.dist_cm);
        assert_eq!(k["line"], line);
        let who = |s: u8| list(&v["who"]).iter().find(|w| w["s"] == s).expect("seated");
        assert_eq!(who(killer)["name"], was.fell.killer.as_str());
        assert_eq!(who(killer)["bot"], false);
        assert!(!c.sketch.windows(5).any(|w| w == b"\"BOT\""), "a bot has no name");
        rude += (who(killer)["name"] == RUDE) as u32;

        // Where the two stood.
        let me = at(&v["bodies"], killer, 0.0, 6).expect("the killer");
        // (Dead already, for a kill from the grave: a body still falling.)
        assert!(near(&me, was.killer.1, if me[5] == DEAD { 5.0 } else { 1.0 }));
        let turned = (me[3] - was.killer.2 as i64 * 36_000 / 65_536).rem_euclid(36_000);
        assert!(turned.min(36_000 - turned) <= 1);
        let body = at(&v["bodies"], victim, 0.0, 6).expect("the victim");
        assert!(near(&body, was.victim.1, 1.0));
        let seen = at(&v["seen"], victim, 0.0, 6).expect("the victim as seen");

        // In the killer's eyes all along, but for the moment a new life takes
        // to reach them.
        let (mut all, mut gone) = (0, 0);
        for k in 0..=((2_500 - int(&v["from"])) * 32 / 1000) {
            all += 1;
            gone += at(&v["seen"], victim, int(&v["from"]) as f64 + k as f64 * 31.25, 6).is_none() as u32;
        }
        assert!(gone * 20 < all, "{gone} of {all} frames without them");

        // The round that killed ends on them as the killer saw them, who may
        // have run on since.
        let cause = was.fell.cause;
        if cause < 16 && arm(cause as u8).kind.ray() {
            let hit = |s: &&Value| s[0] == 0 && s[1] == killer && int(&s[9]) > 0;
            let last = list(&v["shots"]).iter().rfind(hit).expect("its shot");
            let end = [6, 7, 8].map(|i| int(&last[i]) as f32);
            let off = |b: &[i64]| (end[0] - b[0] as f32).hypot(end[2] - b[2] as f32);
            let up = end[1] - seen[1] as f32;
            assert!(
                off(&seen) <= 37.0 && (-1.0..=185.0).contains(&up),
                "{end:?} on {seen:?}"
            );
            assert!(was.depth > 5 << 8, "a real rewind: {}", was.depth);
            assert!(int(&k["aim_off"]) < 1_500, "{k}");
            shot += 1;
            moved += (off(&body) > 37.0) as u32;
        }
        // The same moment to all its lists.
        assert!(list(&v["kills"])
            .iter()
            .any(|x| x[0] == 0 && x[1] == killer && x[2] == victim));
        assert_eq!(int(&v["from"]).rem_euclid(125), 0);
    }
    assert!(shot > 8 && moved > 0, "{shot} shot, {moved} of them a rewind's alone");
    assert!(rude > 0, "the newcomer killed someone");

    // The winning one, with nothing after it in the replay.
    let (last, was) = (&cuts[cuts.len() - 1].1, &m.was[m.was.len() - 1]);
    assert_eq!(was.tick, m.room.world.tick, "it ended the match");
    lies_there(last, was.killer.0, was.victim.0);
    assert!(
        list(&last["kills"]).iter().all(|k| int(&k[0]) <= 0),
        "nothing falls after the end"
    );

    // Chains: as many kills as the medal says, the first as long ago as told.
    let mut chains = 0;
    for (i, (_, v)) in cuts.iter().enumerate() {
        let chain = list(&v["kill"]["chain"]);
        assert_eq!(chain.last(), Some(&Value::from(0)));
        let rung = m.was[i]
            .fell
            .medals
            .iter()
            .find_map(|m| medal::MULTI.iter().position(|x| x == m));
        assert_eq!(chain.len(), rung.map_or(1, |r| r + 2), "{}", v["kill"]);
        let mine = m.was[..=i].iter().rev().filter(|w| w.killer.0 == m.was[i].killer.0);
        for (w, ms) in mine.zip(chain.iter().rev()) {
            let ago = (w.tick as f64 - m.was[i].tick as f64) * 7.8125;
            assert!((int(ms) as f64 - ago).abs() <= 0.5);
        }
        let first = int(&chain[0]);
        // Six seconds before it and two before the chain, but for a match that
        // had only just begun.
        let from = (first - 2_000).clamp(-10_000, -6_000);
        let began = (1 - m.was[i].tick as i64) * 1000 / 128;
        assert!(int(&v["from"]) <= from.max(began + 125) && int(&v["from"]) >= from - 125);
        chains += (chain.len() > 1) as u32;
    }
    assert!(chains > 0, "somebody made two in a row");

    // Nothing that would tell the match by its links, or its draws.
    let secrets: Vec<Vec<u8>> = [&commit[..], &seed.to_le_bytes(), &(!seed).to_le_bytes()]
        .iter()
        .flat_map(|s| {
            let hex: String = s.iter().map(|b| format!("{b:02x}")).collect();
            [s.to_vec(), hex.to_uppercase().into_bytes(), hex.into_bytes()]
        })
        .chain([(!seed).to_string().into_bytes()])
        .collect();
    for (c, _) in &cuts {
        for s in &secrets {
            assert!(!c.sketch.windows(s.len()).any(|w| w == &s[..]));
        }
    }
}

/// The last person leaves a second after their kill: what a room of bots
/// hands over then. Nobody knows what came next, but the two of them do lie
/// and stand there to the end of it.
#[test]
fn a_kill_a_second_before_everyone_left_is_whole() {
    let mut m = Match::new(0, Rules::team_slayer(), 9, &["NOVA"]);
    while m.was.is_empty() {
        m.step();
    }
    for _ in 0..128 {
        m.step();
    }
    m.room.leave(0);
    let cuts = m.cut();
    assert_eq!(cuts.len(), m.was.len());
    let (v, was) = (&cuts[0].1, &m.was[0]);
    lies_there(v, was.killer.0, was.victim.0);
    let name = |v: &Value| list(&v["who"]).iter().find(|w| w["s"] == 0).map(|w| w["name"].clone());
    assert_eq!(name(v), Some("NOVA".into()), "as it was then, not since");
}

/// A Siege on its core's last tick: out of time at once so that every core is
/// open, blue but for one of them standing still. Its replay, and how long
/// before the end the last enemy fell; none if the core stood.
fn siege(seed: u64) -> Option<(Vec<u8>, u32)> {
    let rules = Rules {
        time_limit_ms: 20_000,
        ..Rules::siege()
    };
    let mut w = World::new(sim::map::by_id(9).expect("Icefall"), rules, seed, (1, 2));
    let mut rec = Recorder::new(seed, (1, 2), &rules, 9);
    let mut bots: [Bot; 16] = std::array::from_fn(|s| Bot::new(seed, s, 0.6));
    for s in 0..16 {
        w.seat(s, s as u8 & 1);
        rec.seat(s, s as u8 & 1);
    }
    let mut fell = 0;
    while w.phase != Phase::Over {
        let mut inputs = [Input::default(); 16];
        for (s, b) in bots.iter_mut().enumerate().filter(|(s, _)| s % 2 == 0 || *s == 15) {
            inputs[s] = b.think(&w, s);
        }
        rec.step(&inputs, &Lag::past([0; 16]));
        w.step(&inputs, &[0; 16]);
        if w.events.as_slice().iter().any(|e| e.kind == Kind::Kill && e.a != e.b) {
            fell = w.tick;
        }
    }
    let core = (0..w.nodes.len()).any(|n| World::is_core(n) && w.nodes[n].broken);
    core.then(|| (rec.finish(&w), w.tick - fell))
}

/// It ends on that core, not on a score: the kill just before it is whole all
/// the same.
#[test]
fn a_siege_won_on_its_core_has_its_last_kill_whole() {
    let close = (10..40).filter_map(siege).find(|(_, before)| *before < 256);
    let (replay, _) = close.expect("one with a kill just before the core broke");
    let mut log = Vec::new();
    for slot in 0..16 {
        let seat = Msg::Seat {
            slot,
            team: slot & 1,
            bot: false,
            name: Name::new("someone"),
            skin: 0,
            emblem: 0,
            headwear: 0,
            footwear: 0,
        };
        log_seat(&mut log, 0, &seat);
    }
    let mut last = Value::Null;
    let n = cut(&replay, &log, &info(), &mut |m| {
        let v: Value = serde_json::from_slice(&m.sketch).expect("JSON");
        assert_eq!(list(&v["nodes"]).len(), 8);
        assert!(list(&v["minions"]).len() <= 8);
        last = v;
    });
    assert!(n > Ok(3), "{n:?}");
    let k = &last["kill"];
    lies_there(&last, int(&k["killer"]) as u8, int(&k["victim"]) as u8);
}

/// A replay that isn't the match it says gives nothing at all.
#[test]
fn nothing_is_cut_of_a_match_that_does_not_re_run() {
    let mut m = Match::new(0, Rules::team_slayer(), 9, &["NOVA"]);
    while m.was.is_empty() {
        m.step();
    }
    let mut replay = m.room.take_replay();
    let n = replay.len();
    // A byte of the end's score.
    replay[n - 3] ^= 1;
    let mut any = false;
    assert!(cut(&replay, &m.room.told, &info(), &mut |_| any = true).is_err());
    assert!(!any);
    // And of one with no person's kill, nothing, and no complaint.
    let mut bots = Room::new(Map::proving_grounds(), Rules::team_slayer(), 9, (1, 2));
    for t in 0..4_000 {
        bots.step(t as f64);
    }
    assert_eq!(cut(&bots.replay(), &bots.told, &info(), &mut |_| any = true), Ok(0));
    assert!(!any);
}
