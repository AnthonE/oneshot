//! The sketches of kills (`room::moment`), out of bots' matches.
//!
//! `cargo run --release -p room --example moments -- cost`: a match of each
//! mode cut whole: how long it takes beside one run of the replay, and how big
//! the sketches are.
//!
//! `... -- samples <folder>`: the page's own (`crates/client/web/test/k`), a
//! kill of each kind it must show, some of the bots passed off as people.

use std::collections::VecDeque;
use std::time::Instant;

use proto::{Look, Msg, Name};
use room::moment::{cut, log_seat, Info, Moment};
use room::replay::{verify, Recorder};
use serde_json::Value;
use sim::arms::{self, arm};
use sim::bot::Bot;
use sim::consts::MAX_FIGHTERS;
use sim::events::Cause;
use sim::geom::{aim_dir, rad_to_yaw, V3};
use sim::input::{Input, FIRE, ZOOM};
use sim::world::{Lag, Phase, Rules, World};

const DAY: &str = "2026-12-29";
/// The seats with a person in them, by the log; the rest are bots.
const PEOPLE: [&str; MAX_FIGHTERS] = [
    "NOVA", "BLITZ", "Kestrel", "", "mossy", "Vega", "", "RIFF", "Ada", "", "", "DUSK", "Halcyon", "", "OTTO", "wren",
];
/// The name every side's tests put on their page.
const RUDE: &str = "\"><img src=x>\\";

struct Match {
    replay: Vec<u8>,
    log: Vec<u8>,
    info: Info,
    secs: f32,
}

/// A bots' match, [`RUDE`] sitting in seat `rude`. Whoever holds a sniper's
/// gun plays it as a person on a slow line would ([`Scope`]).
fn play(mode: &str, map: u8, rules: Rules, seed: u64, rude: Option<usize>) -> Match {
    let salt = (seed ^ 0x5eed, seed.wrapping_mul(77));
    let mut w = World::new(sim::map::by_id(map).expect("a map"), rules, seed, salt);
    let mut rec = Recorder::new(seed, salt, &rules, map);
    let mut log = Vec::new();
    let mut bots = [Bot::new(seed, 0, 0.5); MAX_FIGHTERS];
    for (s, b) in bots.iter_mut().enumerate().take(rules.seats as usize) {
        let team = (s & 1) as u8;
        w.seat(s, team);
        rec.seat(s, team);
        *b = Bot::new(seed, s, 0.55 + 0.1 * (s % 4) as f32);
        let name = if rude == Some(s) { RUDE } else { PEOPLE[s] };
        let look = Look::default();
        let seat = Msg::Seat {
            slot: s as u8,
            team,
            bot: name.is_empty(),
            name: Name::new(if name.is_empty() { "BOT" } else { name }),
            skin: look.skin,
            emblem: look.emblem,
            headwear: look.headwear,
            footwear: look.footwear,
        };
        log_seat(&mut log, 0, &seat);
    }
    let mut inputs = [Input::default(); MAX_FIGHTERS];
    let mut hands = [Scope::default(); MAX_FIGHTERS];
    let mut past: VecDeque<[V3; MAX_FIGHTERS]> = VecDeque::new();
    while w.phase != Phase::Over && w.tick < 128 * 1800 {
        past.push_front(w.fighters.map(|f| f.eye()));
        past.truncate(LATE as usize + 1);
        let mut depth = [0; MAX_FIGHTERS];
        for (s, b) in bots.iter_mut().enumerate().take(rules.seats as usize) {
            inputs[s] = b.think(&w, s);
            if let Some(i) = past.back().and_then(|was| hands[s].aim(&w, s, was)) {
                inputs[s] = i;
                depth[s] = LATE << 8;
            }
        }
        let lag = Lag::past(depth);
        rec.step(&inputs, &lag);
        w.step_with(&inputs, &lag);
    }
    Match {
        replay: rec.finish(&w),
        log,
        info: Info {
            mode: mode.split(' ').next_back().unwrap_or("").to_lowercase(),
            mode_name: mode.into(),
            day: DAY.into(),
        },
        secs: w.tick as f32 / 128.0,
    }
}

/// How late the ones with a scope see everybody, ticks.
const LATE: u32 = 9;

/// Someone looking through a scope: the bots never do, and shoot no further
/// than a room. It turns onto the head of whoever it sees far off, as it saw
/// them [`LATE`] ticks ago, and fires once it has been on it a moment.
#[derive(Clone, Copy, Default)]
struct Scope {
    on: Option<usize>,
    held: u32,
    steady: u32,
}

impl Scope {
    fn aim(&mut self, w: &World, s: usize, was: &[V3; MAX_FIGHTERS]) -> Option<Input> {
        let f = &w.fighters[s];
        let able = f.active() && f.ride == 0 && arm(f.gun().arm).zoom >= 5 && f.gun().mag > 0 && f.reload == 0;
        let head = |q: usize| was[q] + V3::new(0.0, 0.05, 0.0);
        let sees = |q: usize| {
            let v = &w.fighters[q];
            let far = (head(q) - f.eye()).len();
            v.active()
                && v.team != f.team
                && v.ride == 0
                && (25.0..160.0).contains(&far)
                && w.map.clear(f.eye(), head(q))
        };
        let dir = aim_dir(f.yaw, f.pitch);
        if !able || self.on.is_some_and(|q| !sees(q)) {
            self.on = None;
        }
        if self.on.is_none() {
            *self = Scope::default();
            let ahead = |q: &usize| (head(*q) - f.eye()).norm().dot(dir);
            self.on = (0..MAX_FIGHTERS)
                .filter(|&q| able && sees(q))
                .max_by(|a, b| ahead(a).total_cmp(&ahead(b)));
        }
        let to = head(self.on?) - f.eye();
        self.held += 1;
        let yaw = rad_to_yaw(to.z.atan2(to.x));
        let pitch = rad_to_yaw(to.y.atan2(to.flat().len())) as i16;
        // A share of what is left to turn, as a hand slows onto it.
        let ease = |by: i16| (by as f32 * 0.09).round().clamp(-420.0, 420.0) as i16;
        let off = to.norm().dot(dir).clamp(-1.0, 1.0).acos() * to.len();
        self.steady = if off < 0.09 { self.steady + 1 } else { 0 };
        let fire = self.held > 90 && self.steady > 12 && f.refire == 0;
        Some(Input {
            buttons: ZOOM | if fire { FIRE } else { 0 },
            yaw: f.yaw.wrapping_add(ease(yaw.wrapping_sub(f.yaw) as i16) as u16),
            pitch: f.pitch.wrapping_add(ease(pitch.wrapping_sub(f.pitch))),
            ..Input::default()
        })
    }
}

fn sketches(m: &Match) -> Vec<Moment> {
    let mut out = Vec::new();
    cut(&m.replay, &m.log, &m.info, &mut |x| out.push(x)).expect("cut");
    out
}

/// The best of `n` seeds' kills by `good` (higher is better; none: not at all).
fn best(n: u64, of: impl Fn(u64) -> Match, good: impl Fn(&Value) -> Option<f64>) -> Option<Vec<u8>> {
    let mut best: Option<(f64, Vec<u8>)> = None;
    for seed in 1..=n {
        for m in sketches(&of(seed)) {
            let v: Value = serde_json::from_slice(&m.sketch).expect("JSON");
            if let Some(g) = good(&v).filter(|_| lives(&v)) {
                if best.as_ref().is_none_or(|b| g > b.0) {
                    println!("  seed {seed}: {g:.0} {} {} cm", v["kill"]["line"], v["kill"]["dist"]);
                    best = Some((g, m.sketch));
                }
            }
        }
    }
    best.map(|b| b.1)
}

fn n(v: &Value) -> f64 {
    v.as_f64().unwrap_or(0.0)
}

/// The killer is on its feet from before the chain to a while after: eyes
/// anyone can look out of.
fn lives(v: &Value) -> bool {
    let (from, to) = (n(&v["kill"]["chain"][0]) - 1_500.0, 1_500.0);
    let mine = |r: &&Value| r["s"] == v["kill"]["killer"];
    v["bodies"].as_array().is_some_and(|b| {
        b.iter().filter(mine).any(|r| {
            let p = r["p"].as_array().expect("frames");
            let ms = |i: usize| n(&r["t"]) + i as f64 * 1000.0 / n(&r["hz"]);
            let dead = |(i, f): (usize, &[Value])| ms(i) >= from && ms(i) <= to && f[5] == 32;
            ms(0) <= from && ms(p.len() / 6) > to && !p.chunks(6).enumerate().any(dead)
        })
    })
}

fn has(v: &Value, medal: &str) -> bool {
    v["kill"]["medals"]
        .as_array()
        .is_some_and(|a| a.iter().any(|m| m == medal))
}

fn samples(dir: &str, only: Option<&str>) {
    let keep = |name: &str, s: &dyn Fn() -> Option<Vec<u8>>| {
        if only.is_some_and(|o| o != name) {
            return;
        }
        match s() {
            Some(s) => {
                let to = format!("{dir}/{name}.json");
                std::fs::write(format!("{to}.part"), &s).expect("write");
                std::fs::rename(format!("{to}.part"), &to).expect("rename");
                println!("{to}: {} B", s.len());
            }
            None => println!("{name}: none found"),
        }
    };
    let cause = |v: &Value| v["kill"]["cause"].as_u64().unwrap_or(0) as u16;
    let far_head = |v: &Value| {
        let k = &v["kill"];
        let ok = cause(v) == arms::SNIPER as u16 && k["head"] == true;
        ok.then(|| n(&k["dist"]))
    };
    keep("sniper", &|| {
        best(8, |s| play("Big Team Slayer", 3, Rules::big_team(), s, None), far_head)
    });
    keep("triple", &|| {
        best(
            120,
            |s| play("4v4 Slayer", 6, Rules::team_slayer(), s, None),
            |v| {
                let me = &v["kill"]["killer"];
                let chain = v["kill"]["chain"].as_array()?.len();
                let nade = v["kills"].as_array()?.iter().any(|k| {
                    let c = k[3].as_u64().unwrap_or(0) as u16;
                    k[1] == *me && n(&k[0]) <= 0.0 && (c == Cause::Grenade as u16 || c == Cause::Sticky as u16)
                });
                // The last of them shot.
                let shot = cause(v) < arms::COUNT as u16;
                (has(v, "Triple Kill") && chain == 3 && nade && shot).then(|| n(&v["kill"]["dist"]) + 1.0)
            },
        )
    });
    // Of the one with the rude name, for the page to say it.
    let struck = |rude: usize| {
        let of = |s| play("4v4 Slayer", 2, Rules::team_slayer(), s, Some(rude));
        best(40, of, |v| {
            let c = cause(v);
            let ok = c == Cause::Melee as u16 || c == Cause::Behind as u16;
            (ok && v["kill"]["victim"] == rude).then_some(1.0 + (c == Cause::Behind as u16) as u8 as f64)
        })
    };
    keep("melee", &|| (0..8).find_map(struck));
    keep("truck", &|| {
        best(
            4,
            |s| play("Big Team Slayer", 3, Rules::big_team(), s, None),
            |v| match cause(v) {
                c if c == Cause::Splatter as u16 => Some(1000.0 + n(&v["kill"]["dist"])),
                c if c == Cause::Minigun as u16 => Some(1.0),
                _ => None,
            },
        )
    });
    keep("siege", &|| {
        best(
            1,
            |s| play("Siege", 9, Rules::siege(), s, None),
            |v| Some(v["minions"].as_array()?.len() as f64 * 10.0 + v["kill"]["medals"].as_array()?.len() as f64),
        )
    });
}

fn cost() {
    let modes: [(&str, u8, Rules); 5] = [
        ("4v4 Slayer", 0, Rules::team_slayer()),
        ("4v4 Slayer", 6, Rules::team_slayer()),
        ("Big Team Slayer", 3, Rules::big_team()),
        ("Big Team Slayer", 9, Rules::big_team()),
        ("Siege", 9, Rules::siege()),
    ];
    for (mode, map, rules) in modes {
        let m = play(mode, map, rules, 5, None);
        let t = Instant::now();
        verify(&m.replay).expect("replays");
        let once = t.elapsed();
        let t = Instant::now();
        let all = sketches(&m);
        let took = t.elapsed();
        let mut sizes: Vec<usize> = all.iter().map(|m| m.sketch.len()).collect();
        sizes.sort_unstable();
        println!(
            "{mode} on map {map}: {:.0} s played, {} kills; one run {once:.0?}, the cut {took:.0?} ({:.1}x); \
             a sketch {} kB, the biggest {} kB",
            m.secs,
            all.len(),
            took.as_secs_f64() / once.as_secs_f64(),
            sizes.get(sizes.len() / 2).unwrap_or(&0) / 1000,
            sizes.last().unwrap_or(&0) / 1000,
        );
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["samples", dir] => samples(dir, None),
        ["samples", dir, only] => samples(dir, Some(only)),
        _ => cost(),
    }
}
