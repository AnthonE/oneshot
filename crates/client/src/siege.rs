//! What Siege's rings are doing, read once a frame for all that shows or
//! sounds it (the HUD's marks and strip, the alarm and the announcer, the
//! bursts): each generator and core as it is, and what has just changed
//! ([`Cue`]), so they all say the same thing in the same frame. Off the
//! newest snapshot, which tells everybody the same of every ring
//! (`room::add_nodes`). It reads; what a ring does is the sim's
//! (`World::nodes_tick`).

use bevy::prelude::*;
use sim::consts::{ticks, SIEGE_GENS, SIEGE_NODES, SIEGE_SUDDEN_DEATH_MS, TICK_HZ};
use sim::geom::V3;
use sim::world::{in_ring, Phase, World, NODE_CONTESTED, NODE_QUIET, NODE_RISING};

/// A ring overloaded again within this long of the last time is the same
/// attack, seconds: one call for a push that is shot off it and comes back.
const SAME_ATTACK_S: f32 = 8.0;

/// A generator or a core.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ring {
    /// Its foot, the middle of its ring.
    pub at: V3,
    /// Whose it is, and whether that is us.
    pub side: u8,
    pub ours: bool,
    pub core: bool,
    pub broken: bool,
    /// A core whose shield is up: nothing done in its ring counts.
    pub shielded: bool,
    /// How far overloaded, 0 to 1.
    pub load: f32,
    /// `sim::world::NODE_QUIET` and the rest.
    pub held: u8,
    /// We stand in it, alive and on foot.
    pub here: bool,
}

impl Default for Ring {
    fn default() -> Self {
        Ring {
            at: V3::ZERO,
            side: 0,
            ours: false,
            core: false,
            broken: false,
            shielded: false,
            load: 0.0,
            held: NODE_QUIET,
            here: false,
        }
    }
}

impl Ring {
    /// Its enemy is in it, getting on with it or held up.
    pub fn attacked(&self) -> bool {
        !self.broken && !self.shielded && matches!(self.held, NODE_RISING | NODE_CONTESTED)
    }
}

/// What has just changed, by the node it is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cue {
    /// Its enemy has begun on it.
    Attacked(u8),
    Broken(u8),
    /// This core's shield has fallen: its side's generators are all broken.
    Open(u8),
    /// The clock is out: every core's shield has fallen.
    Sudden,
}

/// Siege as it is this frame.
#[derive(Resource, Default)]
pub struct Siege {
    /// A Siege match is on, countdown and end included.
    pub on: bool,
    /// Our side.
    pub team: u8,
    /// Red's generators, red's core, then blue's (`World::nodes`).
    pub rings: [Ring; SIEGE_NODES],
    /// Whole seconds each side has spent overloading the other's.
    pub pushed: [u16; 2],
    /// Sudden death is on, and its whole seconds left (none if it was on
    /// already when we came).
    pub sudden: bool,
    pub sudden_left: Option<u32>,
    /// What changed this frame.
    pub cues: Vec<Cue>,
    /// The match it was last read in; the tick its clock runs out, and the
    /// one sudden death began; when each ring was last being overloaded,
    /// seconds.
    of: Option<(u32, u32)>,
    runs_out: Option<u32>,
    sudden_at: Option<u32>,
    risen: [Option<f32>; SIEGE_NODES],
}

/// A node's letter among its side's: its generators' A, B and C.
pub fn letter(n: usize) -> char {
    (b'A' + (n % (SIEGE_GENS + 1)) as u8) as char
}

/// What it is called, its side aside: GENERATOR B, CORE.
pub fn name(n: usize) -> String {
    if World::is_core(n) {
        "CORE".into()
    } else {
        format!("GENERATOR {}", letter(n))
    }
}

/// What a frame's reading needs of the session.
pub struct Look<'a> {
    pub snap: &'a proto::Snapshot,
    pub at: &'a [V3; SIEGE_NODES],
    pub team: u8,
    /// Where we stand, if that could count in a ring.
    pub feet: Option<V3>,
    pub now: f32,
}

impl Siege {
    /// The match's rings that can still be broken, ours or theirs.
    pub fn standing(&self, ours: bool) -> impl Iterator<Item = (usize, &Ring)> {
        self.rings
            .iter()
            .enumerate()
            .filter(move |(_, r)| r.ours == ours && !r.broken)
    }

    /// The ring we stand in, if there is anything to do in it.
    pub fn here(&self) -> Option<(usize, &Ring)> {
        self.rings.iter().enumerate().find(|(_, r)| r.here && !r.broken)
    }

    /// Reads a frame. `fresh`: the first of a match, which has changed
    /// nothing.
    fn read(&mut self, l: &Look, fresh: bool) {
        self.cues.clear();
        let playing = l.snap.phase == Phase::Playing as u8;
        let sudden = playing && l.snap.clock == 0;
        if fresh {
            (self.runs_out, self.sudden_at) = (None, None);
            self.risen = [None; SIEGE_NODES];
        } else if sudden && !self.sudden {
            // As the clock said, however late we look: a page hidden in
            // another tab reads nothing till it is back.
            self.sudden_at = Some(self.runs_out.map_or(l.snap.tick, |t| t.min(l.snap.tick)));
            self.cues.push(Cue::Sudden);
        }
        if playing && !sudden {
            self.runs_out = l.snap.tick.checked_add(l.snap.clock);
        }
        let was = self.rings;
        self.team = l.team & 1;
        self.pushed = l.snap.pushed;
        for (n, x) in l.snap.nodes().iter().enumerate() {
            let side = World::node_side(n) as u8;
            let r = Ring {
                at: l.at[n],
                side,
                ours: side == self.team,
                core: World::is_core(n),
                broken: x.broken,
                shielded: crate::nodes::shielded(l.snap, n),
                load: x.load as f32 / proto::NODE_LOAD_MAX as f32,
                held: x.held,
                here: l.feet.is_some_and(|p| in_ring(p, l.at[n])),
            };
            if !fresh {
                if r.broken && !was[n].broken {
                    self.cues.push(Cue::Broken(n as u8));
                } else if was[n].shielded && !r.shielded && !sudden {
                    self.cues.push(Cue::Open(n as u8));
                }
            }
            if playing && r.attacked() && r.held == NODE_RISING {
                if self.risen[n].is_none_or(|t| l.now - t > SAME_ATTACK_S) {
                    self.cues.push(Cue::Attacked(n as u8));
                }
                self.risen[n] = Some(l.now);
            }
            self.rings[n] = r;
        }
        self.sudden = sudden;
        self.sudden_left = self.sudden_at.filter(|_| sudden).map(|at| {
            let gone = l.snap.tick.wrapping_sub(at);
            ticks(SIEGE_SUDDEN_DEATH_MS).saturating_sub(gone).div_ceil(TICK_HZ)
        });
    }
}

/// Reads the session's rings, before anything draws or sounds them.
pub fn read(
    link: NonSend<crate::LinkRes>,
    gen: Option<Res<crate::front::LinkGen>>,
    time: Res<Time>,
    mut siege: ResMut<Siege>,
) {
    let s = link.0.session();
    let core = &s.core;
    let at = core.map.siege.filter(|_| s.ready && core.rules.siege);
    let snap = core.latest();
    let Some(at) = at.filter(|_| snap.nodes().len() == SIEGE_NODES) else {
        if siege.on {
            *siege = Siege::default();
        } else if !siege.cues.is_empty() {
            siege.cues.clear();
        }
        return;
    };
    let of = Some((gen.map_or(0, |g| g.0), s.welcomes));
    let fresh = !siege.on || siege.of != of;
    let (f, p) = core.own();
    let look = Look {
        snap,
        at: &at,
        team: core.team,
        feet: (f.active() && f.riding().is_none() && !s.watch).then_some(p),
        now: time.elapsed_secs(),
    };
    siege.on = true;
    siege.of = of;
    siege.read(&look, fresh);
}

#[cfg(test)]
mod tests {
    use super::*;
    use proto::{NodeState, Snapshot, NODE_LOAD_MAX};

    const AT: [V3; SIEGE_NODES] = [V3::ZERO; SIEGE_NODES];

    /// A match under way, every node whole.
    fn snap() -> Snapshot {
        Snapshot {
            phase: Phase::Playing as u8,
            clock: 1000,
            n_nodes: SIEGE_NODES as u8,
            ..Snapshot::default()
        }
    }

    fn read(s: &mut Siege, snap: &Snapshot, now: f32, fresh: bool) -> Vec<Cue> {
        s.on = true;
        let look = Look {
            snap,
            at: &AT,
            team: 1,
            feet: None,
            now,
        };
        s.read(&look, fresh);
        s.cues.clone()
    }

    /// One call for an attack, however often it is shot off the ring; another
    /// for the next; and one each for a break, a core laid open and the clock.
    #[test]
    fn each_change_is_told_once() {
        let mut s = Siege::default();
        let mut x = snap();
        assert_eq!(read(&mut s, &x, 0.0, true), []);
        x.nodes[4].held = NODE_RISING;
        assert_eq!(read(&mut s, &x, 1.0, false), [Cue::Attacked(4)]);
        assert!(s.rings[4].ours && s.rings[4].attacked());
        assert_eq!(read(&mut s, &x, 1.1, false), []);
        x.nodes[4].held = NODE_QUIET;
        read(&mut s, &x, 3.0, false);
        x.nodes[4].held = NODE_RISING;
        assert_eq!(read(&mut s, &x, 6.0, false), [], "the same push, back");
        x.nodes[4].held = NODE_QUIET;
        read(&mut s, &x, 7.0, false);
        x.nodes[4].held = NODE_RISING;
        assert_eq!(read(&mut s, &x, 20.0, false), [Cue::Attacked(4)]);
        let broken = NodeState {
            broken: true,
            load: NODE_LOAD_MAX,
            held: NODE_QUIET,
        };
        x.nodes[4] = broken;
        assert_eq!(read(&mut s, &x, 21.0, false), [Cue::Broken(4)]);
        (x.nodes[5], x.nodes[6]) = (broken, broken);
        assert!(s.rings[7].shielded);
        assert_eq!(
            read(&mut s, &x, 22.0, false),
            [Cue::Broken(5), Cue::Broken(6), Cue::Open(7)]
        );
        assert!(!s.rings[7].shielded && s.rings[3].shielded);
        (x.clock, x.tick) = (0, 500);
        assert_eq!(read(&mut s, &x, 23.0, false), [Cue::Sudden], "not the other core's too");
        assert!(!s.rings[3].shielded);
        assert_eq!(s.sudden_left, Some(SIEGE_SUDDEN_DEATH_MS / 1000));
        x.tick += TICK_HZ * 5;
        assert_eq!(read(&mut s, &x, 28.0, false), []);
        assert_eq!(s.sudden_left, Some(SIEGE_SUDDEN_DEATH_MS / 1000 - 5));
    }

    /// Whoever comes in the middle is told of nothing that was already so,
    /// but for an attack under way.
    #[test]
    fn a_match_joined_late_starts_quiet() {
        let mut s = Siege::default();
        let mut x = snap();
        x.clock = 0;
        x.nodes[0].broken = true;
        x.nodes[1].held = NODE_RISING;
        assert_eq!(read(&mut s, &x, 0.0, true), [Cue::Attacked(1)]);
        assert!(s.sudden && s.sudden_left.is_none());
    }
}
