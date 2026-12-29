//! The match as its replay runs again, kept tick by tick for as long as a
//! kill yet to be cut may need: what a sketch is read out of.

use std::collections::VecDeque;

use sim::arms::{arm, NONE};
use sim::consts::{GRAVITY, MAX_FIGHTERS, MAX_MINIONS, MAX_VEHICLES, SHIELD_MAX, TICK_HZ};
use sim::events::{Event, Kind as Ev};
use sim::geom::V3;
use sim::input::ZOOM;
use sim::map::Map;
use sim::vehicle::{turret, FLIER};
use sim::world::{Lag, ProjKind, World};

/// A body's flags, as a sketch has them.
pub const CROUCHED: i32 = 1;
pub const IN_AIR: i32 = 2;
pub const SCOPED: i32 = 4;
pub const RELOADING: i32 = 8;
pub const RIDING: i32 = 16;
pub const DEAD: i32 = 32;
pub const HIDDEN: i32 = 64;

/// How far under a body its floor is looked for, m.
const DROP_M: f32 = 40.0;
/// Further than this in a tick no minion goes, m.
const STRIDE_M: f32 = 1.0;

#[derive(Clone, Copy, Default)]
pub struct Man {
    pub seated: bool,
    /// One more at each spawn, rewind card or change of who sits there: two
    /// frames with the same are one run.
    pub run: u16,
    pub team: u8,
    pub pos: V3,
    pub yaw: u16,
    pub pitch: i16,
    pub f: i32,
    /// The gun in hand, or the cause of the one it works on a hull.
    pub arm: u16,
    /// Its shields, 0 to 100.
    pub shield: i32,
}

#[derive(Clone, Copy)]
pub struct Shell {
    pub slot: u8,
    pub kind: ProjKind,
    pub owner: u8,
    pub age: u16,
    pub pos: V3,
}

#[derive(Clone, Copy, Default)]
pub struct Hull {
    pub on: bool,
    pub kind: u8,
    /// Its driver's slot, and the side of whoever is in it.
    pub driver: Option<u8>,
    pub team: Option<u8>,
    pub pos: V3,
    pub yaw: u16,
    pub pitch: i16,
    pub grounded: bool,
}

#[derive(Clone, Copy, Default)]
pub struct Walker {
    pub on: bool,
    /// One more for each that takes this slot.
    pub run: u16,
    pub team: u8,
    pub pos: V3,
    pub yaw: u16,
}

/// The world at the end of a tick, and what happened in it.
pub struct Frame {
    pub tick: u32,
    pub men: [Man; MAX_FIGHTERS],
    pub shells: Vec<Shell>,
    pub hulls: [Hull; MAX_VEHICLES],
    /// Siege's; empty in every other mode.
    pub minions: Vec<Walker>,
    /// Its nodes broken, a bit each.
    pub broken: u16,
    pub events: Vec<Event>,
    /// How far back each saw each of the others.
    pub lag: Lag,
}

/// Ticks in seconds.
pub fn secs(ticks: u32) -> f32 {
    ticks as f32 / TICK_HZ as f32
}

/// How far a body dead for `s` seconds has fallen, of `drop` to its floor.
pub fn fallen(s: f32, drop: f32) -> f32 {
    (0.5 * GRAVITY * s * s).min(drop)
}

/// How far under `at` its floor is.
pub fn drop_under(m: &Map, at: V3) -> f32 {
    // From a little up, so a floor it stands on is under it.
    const UP: f32 = 0.2;
    (m.ray(at + V3::new(0.0, UP, 0.0), V3::new(0.0, -1.0, 0.0), DROP_M + UP) - UP).max(0.0)
}

#[derive(Default)]
pub struct Film {
    pub frames: VecDeque<Frame>,
    runs: [u16; MAX_FIGHTERS],
    /// Each dead body's tick of death and drop. The world leaves it where it
    /// died, in the air too; here it falls.
    down: [Option<(u32, f32)>; MAX_FIGHTERS],
    walkers: [Walker; MAX_MINIONS],
}

impl Film {
    /// The world after a tick: kept if `keep`. `played`: before the match was
    /// over; what falls after it never happened, and nobody is told.
    pub fn see(&mut self, w: &World, keep: bool, played: bool) {
        for e in w.events.as_slice() {
            if e.kind == Ev::Spawn {
                self.runs[e.a as usize] += 1;
            }
        }
        for (s, r) in self.runs.iter_mut().enumerate() {
            *r += (w.jumped[s] == w.tick) as u16;
        }
        for (was, m) in self.walkers.iter_mut().zip(&w.minions) {
            // Nobody says so when one falls and another takes its slot at
            // once: it is somewhere else.
            let same = m.alive && was.on && (m.body.pos - was.pos).len() < STRIDE_M;
            *was = Walker {
                on: m.alive,
                run: was.run.wrapping_add(!same as u16),
                team: m.team,
                pos: m.body.pos,
                yaw: m.yaw,
            };
        }
        if !keep {
            self.down = [None; MAX_FIGHTERS];
            return;
        }
        let men = core::array::from_fn(|s| self.man(w, s));
        let shell = |(slot, p): (usize, &sim::world::Projectile)| Shell {
            slot: slot as u8,
            kind: p.kind,
            owner: p.owner,
            age: p.age,
            pos: p.pos,
        };
        let walkers = if w.rules.siege { MAX_MINIONS } else { 0 };
        self.frames.push_back(Frame {
            tick: w.tick,
            men,
            shells: w.proj.live().map(shell).collect(),
            hulls: core::array::from_fn(|i| hull(w, i)),
            minions: self.walkers[..walkers].to_vec(),
            broken: w.nodes.iter().enumerate().map(|(n, x)| (x.broken as u16) << n).sum(),
            lag: *w.lag(),
            events: w
                .events
                .as_slice()
                .iter()
                .filter(|e| played || e.kind != Ev::Kill)
                .copied()
                .collect(),
        });
    }

    fn man(&mut self, w: &World, s: usize) -> Man {
        let f = &w.fighters[s];
        let mut pos = f.body.pos;
        if f.active() {
            self.down[s] = None;
        } else if f.seated {
            let (died, drop) = *self.down[s].get_or_insert_with(|| {
                let now = w
                    .events
                    .as_slice()
                    .iter()
                    .any(|e| e.kind == Ev::Kill && e.b as usize == s);
                (if now { w.tick } else { 0 }, drop_under(&w.map, pos))
            });
            pos.y -= fallen(secs(w.tick - died), drop);
        }
        let gun = turret(f.gunning(&w.map)).map_or(f.gun().arm as u16, |t| t.1);
        let flags = [
            (CROUCHED, f.body.duck * 2 >= sim::consts::CROUCH_TICKS),
            (IN_AIR, !f.body.grounded && f.ride == 0),
            (
                SCOPED,
                f.ride == 0
                    && f.last_buttons & ZOOM != 0
                    && f.gun().arm != NONE
                    && arm(f.gun().arm).zoom > 1
                    && f.reload == 0,
            ),
            (RELOADING, f.reload > 0 || f.left_reload > 0),
            (RIDING, f.ride != 0),
            (HIDDEN, f.camo > 0 && f.flare == 0),
        ];
        Man {
            seated: f.seated,
            run: self.runs[s],
            team: f.team,
            pos,
            yaw: f.yaw,
            pitch: f.pitch,
            f: if f.alive {
                flags.iter().filter(|x| x.1).map(|x| x.0).sum()
            } else {
                DEAD
            },
            // A flag fills both hands.
            arm: if f.flag { NONE as u16 } else { gun },
            shield: (f.shield * 100 / SHIELD_MAX).clamp(0, 100),
        }
    }

    /// Lets go of all before `tick`.
    pub fn forget(&mut self, tick: u32) {
        while self.frames.front().is_some_and(|f| f.tick < tick) {
            self.frames.pop_front();
        }
    }

    pub fn at(&self, tick: u32) -> Option<&Frame> {
        let first = self.frames.front()?.tick;
        self.frames.get(tick.checked_sub(first)? as usize)
    }
}

fn hull(w: &World, i: usize) -> Hull {
    let v = &w.vehicles[i];
    let rider = v.seats.iter().find(|&&x| x != 0).map(|&x| x as usize - 1);
    Hull {
        on: v.active,
        kind: v.kind,
        driver: v.driver().map(|d| d as u8),
        team: rider.map(|q| w.fighters[q].team & 1),
        pos: v.pos,
        yaw: v.yaw,
        pitch: if v.kind == FLIER { v.pitch } else { 0 },
        grounded: v.grounded,
    }
}
