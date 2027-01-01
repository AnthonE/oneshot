//! `oneshot-faults <map id>`: the faults a new map is most often sent back for,
//! found by walking and leaping the sim's own body over the sim's own floors
//! (`tools/maps/try.sh <name>` compiles the map and runs its tests first):
//!
//! - floor one drops into and finds no way to walk out of;
//! - room to stand, over all one walks to, that only a climber gets to;
//! - starts that face a wall;
//! - an arena whose floor stops at nothing.
//!
//! Each says where it is and what to try, and any of them exits 1. It says no
//! and never yes: a map with none of them may still be no fun.

use std::collections::HashMap;
use std::f32::consts::TAU;

use sim::consts::*;
use sim::geom::{Aabb, V3};
use sim::input::{Input, CROUCH, JUMP};
use sim::map::{Map, Spawn};
use sim::movement::{step, Body};

/// Places to stand are looked for this far apart, m.
const G: f32 = 0.5;
/// A map may have this much floor with no way out, m²;
const PIT_M2: f32 = 4.0;
/// this share of its floor again on tops this far over all of it, m;
const TOPS: f32 = 0.1;
const OVER_M: f32 = 1.0;
/// this share of its starts with a wall this near, m;
const FACED: f32 = 0.75;
const WALL_M: f32 = 5.0;
/// and, an arena, this much edge with nothing at it, m.
const OPEN_M: f32 = 2.0;
/// The run-ups a leap is tried with, ticks (0: straight up, then over).
const RUN_UPS: [u32; 3] = [20, 10, 0];

/// Every floor of a map with room over it for a body, [`G`] apart.
struct Cells<'a> {
    m: &'a Map,
    at: Vec<V3>,
    /// By column, the highest first.
    col: HashMap<(i32, i32), Vec<usize>>,
    /// Each launcher's pad, and the cell it throws to.
    throws: Vec<(Aabb, usize)>,
}

fn key(p: V3) -> (i32, i32) {
    ((p.x / G).round() as i32, (p.z / G).round() as i32)
}

/// Whether feet at `p` are on the launcher whose pad is `a`.
fn on(a: &Aabb, p: V3) -> bool {
    p.x >= a.min.x && p.x <= a.max.x && p.z >= a.min.z && p.z <= a.max.z && p.y > a.min.y - 0.01 && p.y <= a.max.y
}

impl Cells<'_> {
    fn of(m: &Map) -> Cells<'_> {
        let (at, col, throws) = (Vec::new(), HashMap::new(), Vec::new());
        let mut c = Cells { m, at, col, throws };
        for i in (m.lo.0 / G) as i32..=(m.hi.0 / G) as i32 {
            for j in (m.lo.1 / G) as i32..=(m.hi.1 / G) as i32 {
                let (x, z) = (i as f32 * G, j as f32 * G);
                let mut reach = f32::MAX;
                while m.inside(x, z, BODY_R) == (x, z) && reach > m.ground(x, z) {
                    let y = m.floor(x, z, BODY_R, reach);
                    reach = y - 0.01;
                    if !m.lost_floor(x, z, y) && !m.occupied(x, z, BODY_R, y, y + BODY_H) {
                        c.col.entry((i, j)).or_default().push(c.at.len());
                        c.at.push(V3::new(x, y, z));
                    }
                }
            }
        }
        for l in &m.launchers {
            let mid = (l.area.min + l.area.max) * 0.5;
            let pad = V3::new(mid.x, m.floor(mid.x, mid.z, BODY_R, l.area.max.y), mid.z);
            let to = lands(m, pad, |_, _| Input::default()).and_then(|p| c.near(p));
            c.throws.extend(to.map(|a| (l.area, a)));
        }
        c
    }

    /// The cell nearest where a body stands.
    fn near(&self, p: V3) -> Option<usize> {
        let (i, j) = key(p);
        let by = (0..9).filter_map(|k| self.col.get(&(i + k % 3 - 1, j + k / 3 - 1)));
        by.flatten()
            .copied()
            .filter(|&a| (self.at[a].y - p.y).abs() < STEP)
            .min_by(|&a, &b| (self.at[a] - p).len().total_cmp(&(self.at[b] - p).len()))
    }

    /// Whether it is the ground itself.
    fn ground(&self, a: usize) -> bool {
        self.at[a].y == self.m.ground(self.at[a].x, self.at[a].z)
    }

    /// Whether it is ground too steep to stand on.
    fn steep(&self, a: usize) -> bool {
        self.ground(a) && self.m.ground_normal(self.at[a].x, self.at[a].z).y < WALK_NY
    }

    /// Where a step of a walk from `a` leads, or the launcher it is on: up a
    /// step at most, down any drop with no rail to it, up no bank too steep.
    /// The bots' graph goes the same way (`sim::nav`).
    fn next(&self, a: usize) -> Vec<usize> {
        let (p, (i, j)) = (self.at[a], key(self.at[a]));
        let mut to: Vec<usize> = self.throws.iter().filter(|t| on(&t.0, p)).map(|t| t.1).collect();
        for k in [(i + 1, j), (i - 1, j), (i, j + 1), (i, j - 1)] {
            let mut col = self.col.get(&k).into_iter().flatten().copied();
            let Some(b) = col.find(|&b| self.at[b].y < p.y + STEP + 0.01 || self.ground(b)) else {
                continue;
            };
            let q = self.at[b];
            let climb = q.y - self.m.ground(p.x, p.z) > G * MAX_CLIMB;
            let bank = q.y > p.y + 0.01 && self.ground(b) && (climb || self.steep(b));
            if !bank && !self.m.occupied(q.x, q.z, BODY_R, q.y, q.y.max(p.y) + BODY_H) {
                to.push(b);
            }
        }
        to
    }

    /// `cells` in patches, each walked all over without a drop.
    fn patches(&self, cells: &[usize]) -> Vec<Vec<usize>> {
        let mut seen = vec![true; self.at.len()];
        cells.iter().for_each(|&a| seen[a] = false);
        let level = |a: usize| {
            let mut to = self.next(a);
            to.retain(|&b| (self.at[b].y - self.at[a].y).abs() < STEP + 0.01);
            to
        };
        let mut all: Vec<Vec<usize>> = cells.iter().map(|&a| spread(&mut seen, &[a], level)).collect();
        all.retain(|p| !p.is_empty());
        all
    }

    /// Where some are: the one in the middle of them.
    fn middle(&self, cells: &[usize]) -> String {
        let mid = cells.iter().fold(V3::ZERO, |s, &a| s + self.at[a]) * (1.0 / cells.len() as f32);
        let off = |a: &usize| (self.at[*a] - mid).len();
        let a = cells.iter().min_by(|a, b| off(a).total_cmp(&off(b)));
        a.map_or(String::new(), |&a| place(self.at[a]))
    }
}

fn place(p: V3) -> String {
    format!("x {:.1}, y {:.1}, z {:.1}", p.x, p.y, p.z)
}

fn area(cells: &[usize]) -> f32 {
    cells.len() as f32 * G * G
}

/// All that is got to from `from` by `next`, less what is `seen` already.
fn spread(seen: &mut [bool], from: &[usize], mut next: impl FnMut(usize) -> Vec<usize>) -> Vec<usize> {
    let (mut got, mut more) = (Vec::new(), from.to_vec());
    while let Some(a) = more.pop() {
        if !std::mem::replace(&mut seen[a], true) {
            got.push(a);
            more.extend(next(a));
        }
    }
    got
}

/// Where a body at `p` comes to stand, `keys` held until it has come down.
fn lands(m: &Map, p: V3, keys: impl Fn(&Body, u32) -> Input) -> Option<V3> {
    let mut b = Body::default();
    (b.pos, b.grounded) = (p, true);
    for t in 0..TICK_HZ * 6 {
        let held = keys(&b, t);
        step(&mut b, &held, m);
        // Once any run-up is over.
        if b.grounded && t > RUN_UPS[0] {
            break;
        }
    }
    for _ in 0..TICK_HZ / 4 {
        step(&mut b, &Input::default(), m);
    }
    (b.grounded && !b.crouched).then_some(b.pos)
}

/// How long a body going up at `vy` is in the air till it is `drop` lower, s;
/// none: it never gets up there.
fn air(vy: f32, drop: f32) -> Option<f32> {
    let left = vy * vy + 2.0 * GRAVITY * drop;
    (left >= 0.0).then(|| (vy + left.sqrt()) / GRAVITY)
}

/// Where a body at `p` lands that runs at `q` for `run` ticks and leaps for
/// it, legs tucked, steering to come down there.
fn leap(m: &Map, p: V3, q: V3, run: u32) -> Option<V3> {
    lands(m, p, |b, t| {
        let mut way = (q - b.pos).flat();
        if run == 0 && b.pos.y < q.y && b.vel.y > 0.0 {
            way = V3::ZERO;
        } else if !b.grounded {
            // What its speed lacks of being there as it comes down.
            way = way * (1.0 / air(b.vel.y, b.pos.y - q.y).unwrap_or(0.0).max(DT)) - b.vel.flat();
        }
        Input {
            yaw: (way.z.atan2(way.x) / TAU * 65536.0) as i32 as u16,
            mz: if way.len() > 0.05 { 127 } else { 0 },
            buttons: if t == run { JUMP } else { CROUCH * !b.grounded as u16 },
            ..Input::default()
        }
    })
}

/// How a body gets up on each of `tops`, leaping from the floor and then from
/// one to another: the place it leaps from, if it ever does.
fn climbs(c: &Cells, floor: &[usize], tops: &[Vec<usize>]) -> Vec<Option<V3>> {
    let mut of = HashMap::new();
    for (t, cells) in tops.iter().enumerate() {
        of.extend(cells.iter().map(|&a| (a, t)));
    }
    // Every other cell of the floor is enough.
    let mut from: Vec<V3> = floor.iter().map(|&a| c.at[a]).collect();
    from.retain(|&p| key(p).0 % 2 == 0 && key(p).1 % 2 == 0);
    let mut up = vec![None; tops.len()];
    let mut tried = vec![0; tops.len()];
    while tried.iter().zip(&up).any(|(&n, up)| up.is_none() && n < from.len()) {
        for t in 0..tops.len() {
            // From each place got to since it was last tried, at the nearest
            // of it a leap could come down on with nothing in the way.
            for i in std::mem::replace(&mut tried[t], from.len())..from.len() {
                if up[t].is_some() {
                    break;
                }
                let p = from[i];
                let pad = c.m.launchers.iter().find(|l| on(&l.area, p));
                let v = pad.map_or(V3::new(0.0, JUMP_SPEED, 0.0), |l| l.vel);
                let far = |q: V3| {
                    let secs = air(v.y, p.y + CROUCH_LIFT - q.y)?;
                    ((q - p - v * secs).flat().len() < RUN * secs + 1.0).then_some(((q - p).flat().len(), q))
                };
                let near = tops[t]
                    .iter()
                    .filter_map(|&a| far(c.at[a]))
                    .min_by(|a, b| a.0.total_cmp(&b.0));
                let to = |run: &u32| leap(c.m, p, near?.1, *run).and_then(|p| of.get(&c.near(p)?));
                for &on in RUN_UPS.iter().filter_map(to) {
                    if up[on].is_none() {
                        up[on] = Some(p);
                        from.extend(tops[on].iter().map(|&a| c.at[a]));
                    }
                }
            }
        }
    }
    up
}

fn main() {
    let id = std::env::args().nth(1).and_then(|a| a.parse::<u8>().ok());
    let Some(def) = sim::maps::ALL.iter().find(|d| Some(d.id) == id) else {
        eprintln!("oneshot-faults <map id>");
        std::process::exit(2);
    };
    let m = def.build();
    let c = Cells::of(&m);
    let mut faults = 0;
    let mut fault = |what: String, at: Vec<String>, fix: &str| {
        faults += 1;
        println!("FAIL {what}");
        at.iter().take(8).for_each(|a| println!("       {a}"));
        if at.len() > 8 {
            println!("       and {} more", at.len() - 8);
        }
        println!("     try: {fix}");
    };

    // The floor: all that is walked to from the starts, and what of it no
    // start is walked back to from.
    let starts: Vec<usize> = m.spawns.iter().filter_map(|s| c.near(s.pos)).collect();
    let mut back: Vec<Vec<usize>> = vec![Vec::new(); c.at.len()];
    let mut walked = vec![false; c.at.len()];
    let mut floor = spread(&mut walked, &starts, |a| {
        let to = c.next(a);
        to.iter().for_each(|&b| back[b].push(a));
        to
    });
    floor.retain(|&a| !c.steep(a));
    let mut home = vec![false; c.at.len()];
    spread(&mut home, &starts, |a| back[a].clone());
    let pit: Vec<usize> = floor.iter().copied().filter(|&a| !home[a]).collect();
    if area(&pit) > PIT_M2 {
        let round = |p: &Vec<usize>| format!("{:.0} m² round {}", area(p), c.middle(p));
        fault(
            format!(
                "{:.0} m² of floor one drops into and a bot finds no way to walk out of",
                area(&pit)
            ),
            c.patches(&pit).iter().map(round).collect(),
            &format!(
                "a ramp, steps of {STEP} m, a bank under {:.0}° or a launcher out of it",
                WALK_NY.acos().to_degrees()
            ),
        );
    }

    // Room to stand that is no floor, and what of it that is over all that is
    // a climber gets to.
    let hi = floor.iter().map(|&a| c.at[a].y).fold(f32::MIN, f32::max);
    let room: Vec<usize> = (0..c.at.len()).filter(|&a| !walked[a] && !c.steep(a)).collect();
    let tops = c.patches(&room);
    let up = climbs(&c, &floor, &tops);
    let mut high: Vec<(Vec<usize>, V3)> = tops.into_iter().zip(up).filter_map(|(t, p)| Some((t, p?))).collect();
    high.iter_mut().for_each(|t| t.0.retain(|&a| c.at[a].y > hi + OVER_M));
    high.retain(|t| !t.0.is_empty());
    high.sort_by_key(|t| std::cmp::Reverse(t.0.len()));
    let sum: f32 = high.iter().map(|t| area(&t.0)).sum();
    if sum > TOPS * area(&floor) {
        let round =
            |(t, p): &(Vec<usize>, V3)| format!("{:.0} m² round {}, leapt to from {}", area(t), c.middle(t), place(*p));
        let share = 100.0 * sum / area(&floor);
        fault(
            format!("one can climb onto {sum:.0} m² of tops higher than any floor one walks to: as much as {share:.0}% of the floor"),
            high.iter().map(round).collect(),
            &format!(
                "take away what one climbs by, raise the tops past a leap ({:.1} m), point them (`fin`), put a `hidden` box over them or lead stairs up",
                JUMP_SPEED * JUMP_SPEED / (2.0 * GRAVITY) + CROUCH_LIFT
            ),
        );
    }

    // Starts: how far it is to a wall, the middle of five looks ahead.
    let ahead = |s: &Spawn| {
        let mut looks = [-0.3, -0.15, 0.0, 0.15, 0.3].map(|a| {
            let yaw = s.yaw as f32 / 65536.0 * TAU + a;
            m.ray(
                s.pos + V3::new(0.0, EYE, 0.0),
                V3::new(yaw.cos(), 0.0, yaw.sin()),
                WALL_M,
            )
        });
        looks.sort_by(f32::total_cmp);
        (looks[2] < WALL_M).then(|| format!("{:.0} m ahead of {}", looks[2], place(s.pos)))
    };
    let faced: Vec<String> = m.spawns.iter().filter_map(ahead).collect();
    if faced.len() as f32 > FACED * m.spawns.len() as f32 {
        fault(
            format!(
                "{} of {} starts face a wall within {WALL_M} m",
                faced.len(),
                m.spawns.len()
            ),
            faced,
            "turn them (`yaw`) to a way out, or start them farther back",
        );
    }

    // An arena's edge: floor that runs up to the bounds, and neither
    // anything over a step high nor a bank just past them.
    let bare = |(dx, dz): (f32, f32)| {
        let open = |&a: &usize| {
            let p = c.at[a];
            let past = |k: i32| (p.x + dx * k as f32, p.z + dz * k as f32);
            let there = |(x, z): (f32, f32)| {
                let bank = m.terrain.is_some() && (m.ground(x, z) - p.y).abs() > 1.0;
                bank || m.occupied(x, z, BODY_R, p.y + STEP, p.y + BODY_H)
            };
            let (x, z) = past(1);
            m.inside(x, z, BODY_R) != (x, z) && !(1..5).map(past).any(there)
        };
        floor.iter().copied().filter(open).collect::<Vec<usize>>()
    };
    let mut edges = [(G, 0.0), (-G, 0.0), (0.0, G), (0.0, -G)].map(bare).to_vec();
    edges.retain(|e| !e.is_empty());
    let long = edges.iter().map(Vec::len).sum::<usize>() as f32 * G;
    if !m.big() && long > OPEN_M {
        let round = |e: &Vec<usize>| format!("{:.0} m round {}", e.len() as f32 * G, c.middle(e));
        fault(
            format!("{long:.0} m of the floor's edge has nothing at it: one runs on and stops dead"),
            edges.iter().map(round).collect(),
            "walls one can see just outside the `bounds`, or ground that falls into a `void`",
        );
    }
    std::process::exit((faults > 0) as i32);
}
