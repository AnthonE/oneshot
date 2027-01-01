//! A match: the fighters, what they fire, the pads, the vehicles, the score
//! and the clock.
//! [`World::step`] is the server's tick. The browser never runs it for
//! anyone but itself (docs/DESIGN.md §4–5).

use crate::arms::{arm, Arm, Head, Kind, NONE};
use crate::consts::*;
use crate::contact::{Crashes, Man, Scene, Sticks, Witness};
use crate::events::{Cause, Event, Events, Kind as Ev};
use crate::fighter::{Fighter, Gun, Local};
use crate::geom::{aim_dir, ray_cylinder, ray_sphere, V3};
use crate::hash::Fnv;
use crate::input::Input;
use crate::map::{Map, ANY_TEAM};
use crate::nav::Nav;
use crate::pool::Pool;
use crate::rewind::{Pose, Rewind};
use crate::rng::{sip24, Pcg32};
use crate::thing::{self, hash_all, Thing};
use crate::vehicle::{VPose, Vehicle, DRIVER};

/// No winner (yet, or a draw).
pub const NO_WINNER: u8 = 255;

/// What a blow that kills whatever does (from behind, a sticky worn, a
/// shard burst, a splatter): more than the most a body can hold.
const KILL_PTS: i32 = HEALTH_MAX + OVERSHIELD_MAX;

/// Whether a body standing at `at` is on the pad at `pad`.
fn on_pad(pad: V3, at: V3) -> bool {
    let d = pad - at;
    crate::fmath::fabs(d.x) < PAD_REACH && crate::fmath::fabs(d.z) < PAD_REACH && crate::fmath::fabs(d.y) < 1.5
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rules {
    /// Red against blue; otherwise everyone for themselves.
    pub teams: bool,
    pub score_limit: i32,
    /// 0 for no clock.
    pub time_limit_ms: u32,
    /// The guns everyone spawns with: in hand, then on the back.
    pub loadout: [u8; 2],
    /// Seats the mode fills: 2 for a duel, 4 for doubles, 8 for a free for
    /// all, 16 for Big Team; at most `MAX_FIGHTERS`.
    pub seats: u8,
    /// Gun Game: everyone carries the gun of their rung on
    /// [`crate::arms::LADDER`], a kill moves the killer up a rung, pads are
    /// off, and the score is the rung.
    pub gun_game: bool,
    /// With sides: rounds, blasts and blows hurt teammates too, and a
    /// teammate killed costs the side a point (ranked, as MLG plays). Nobody
    /// homes on, lunges at or is magnetised toward a teammate either way.
    pub friendly_fire: bool,
    /// Capture the Flag (with sides, on a map with flag bases): the score
    /// is captures, not kills.
    pub ctf: bool,
    /// Siege (with sides, on a map with nodes; docs/DESIGN.md §18): the
    /// score is the enemy's generators broken; breaking their core wins.
    pub siege: bool,
}

impl Rules {
    /// 1v1 Slayer: first to 15, or the most kills at 10 minutes.
    pub fn duel() -> Rules {
        Rules {
            teams: false,
            score_limit: 15,
            time_limit_ms: 600_000,
            loadout: [crate::arms::BR, crate::arms::MAGNUM],
            seats: 2,
            gun_game: false,
            friendly_fire: false,
            ctf: false,
            siege: false,
        }
    }

    /// 2v2 Team Slayer: first side to 30, or the most at 12 minutes.
    /// Ranked, so friendly fire is on.
    pub fn doubles() -> Rules {
        Rules {
            teams: true,
            score_limit: 30,
            time_limit_ms: 720_000,
            loadout: [crate::arms::BR, crate::arms::MAGNUM],
            seats: 4,
            gun_game: false,
            friendly_fire: true,
            ctf: false,
            siege: false,
        }
    }

    /// Free for all, eight seats: first to 25, or the most at 10 minutes.
    /// Casual with bots in the empty seats; a cup's heat.
    pub fn ffa() -> Rules {
        Rules {
            teams: false,
            score_limit: 25,
            time_limit_ms: 600_000,
            loadout: [crate::arms::BR, crate::arms::MAGNUM],
            seats: 8,
            gun_game: false,
            friendly_fire: false,
            ctf: false,
            siege: false,
        }
    }

    /// Big Team, 8v8 Team Slayer: first side to 50, or the most at 15
    /// minutes. Casual, bots in the empty seats. Out with the assault
    /// rifle: the better guns are the map's to find.
    pub fn big_team() -> Rules {
        Rules {
            teams: true,
            score_limit: 50,
            time_limit_ms: 900_000,
            loadout: [crate::arms::AR, crate::arms::MAGNUM],
            seats: MAX_FIGHTERS as u8,
            gun_game: false,
            friendly_fire: false,
            ctf: false,
            siege: false,
        }
    }

    /// Team Slayer, four a side on the arenas: first side to 50, or the
    /// most at 10 minutes. Casual, bots in the empty seats.
    pub fn team_slayer() -> Rules {
        Rules {
            time_limit_ms: 600_000,
            loadout: [crate::arms::BR, crate::arms::MAGNUM],
            seats: 8,
            ..Rules::big_team()
        }
    }

    /// Big Team by flags, not as it is served (`big_team`): Capture the
    /// Flag at its sixteen seats, first side to 3 captures, or the most at
    /// 15 minutes.
    pub fn big_ctf() -> Rules {
        Rules {
            score_limit: 3,
            ctf: true,
            ..Rules::big_team()
        }
    }

    /// Gun Game, eight seats: up the ladder, a kill a rung; the first kill
    /// with the last gun wins.
    pub fn gun_game() -> Rules {
        Rules {
            score_limit: crate::arms::LADDER.len() as i32,
            loadout: [crate::arms::LADDER[0], NONE],
            gun_game: true,
            ..Rules::ffa()
        }
    }

    /// Capture the Flag, four a side: first to 3 captures, or the most at
    /// 15 minutes. Casual, bots in the empty seats.
    pub fn ctf() -> Rules {
        Rules {
            score_limit: 3,
            time_limit_ms: 900_000,
            loadout: [crate::arms::BR, crate::arms::MAGNUM],
            seats: 8,
            ctf: true,
            ..Rules::big_team()
        }
    }

    /// Siege, Big Team's sixteen seats: overload the enemy's generators by
    /// standing in their rings, then their core; or, at 25 minutes, sudden
    /// death with every core open. Casual, bots in the empty seats.
    pub fn siege() -> Rules {
        Rules {
            score_limit: SIEGE_GENS as i32 + 1,
            time_limit_ms: 1_500_000,
            siege: true,
            ..Rules::big_team()
        }
    }

    /// Whether the score is an objective's, not kills: a kill counts only
    /// for the fighter.
    pub fn objective(&self) -> bool {
        self.ctf || self.siege
    }

    /// How long a fighter killed is down before it is back: Slayer's
    /// quick, Capture the Flag's longer, Big Team's longer again.
    pub fn respawn_ms(&self) -> u32 {
        match (self.ctf, self.seats as usize > MAX_FIGHTERS / 2) {
            (false, _) => RESPAWN_MS,
            (true, false) => CTF_RESPAWN_MS,
            (true, true) => BIG_CTF_RESPAWN_MS,
        }
    }

    /// How long a flag lies on the floor before it goes home, the only way
    /// it does ([`FLAG_RESET_MS`]).
    pub fn flag_reset_ms(&self) -> u32 {
        if self.seats as usize > MAX_FIGHTERS / 2 {
            BIG_FLAG_RESET_MS
        } else {
            FLAG_RESET_MS
        }
    }

    /// The gun on rung `score` of Gun Game's ladder.
    pub fn rung(score: i32) -> u8 {
        let l = &crate::arms::LADDER;
        l[score.clamp(0, l.len() as i32 - 1) as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Everyone stands at their spawn; nothing moves.
    Countdown,
    Playing,
    Over,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProjKind {
    #[default]
    Rocket,
    Frag,
    /// An ion bolt; a charged one.
    Bolt,
    Charge,
    /// A shard (`arms::SHARDS`).
    Needle,
    /// A launcher's grenade.
    Lob,
    /// An ion cannon's ball.
    Cannon,
    /// A sticky grenade.
    Sticky,
    /// Siege's frost bird (`card::BIRD`): slow, steered by its holder's aim.
    Bird,
}

/// A projectile homing on nobody.
pub const NO_TARGET: u8 = 255;

/// A grenade's fuse lit at `age` ticks from the throw: `after_ms` from now,
/// but never sooner than `arm_ms` from the throw (Halo 2's).
fn fuse(age: u16, after_ms: u32, arm_ms: u32) -> u16 {
    ticks(after_ms).max(ticks(arm_ms).saturating_sub(age as u32)) as u16
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Projectile {
    pub active: bool,
    pub kind: ProjKind,
    pub owner: u8,
    pub pos: V3,
    pub vel: V3,
    /// Ticks left: a rocket's life, a frag's fuse.
    pub ttl: u16,
    /// Ticks alive, so a rocket clears its owner.
    pub age: u16,
    /// The gun it came from (a frag's is `arms::NONE`).
    pub arm: u8,
    /// The seat it homes on, or [`NO_TARGET`]. A sticky stuck to a
    /// fighter names its seat; to a vehicle, `MAX_FIGHTERS` + its slot (and
    /// then `vel` is where on it, from its feet or its middle).
    pub target: u8,
    /// A lob has touched something: its fuse is lit.
    pub landed: bool,
}

impl Thing for Projectile {
    fn live(&self) -> bool {
        self.active
    }

    fn hash(&self, h: &mut Fnv) {
        h.bool(self.active);
        h.u8(self.kind as u8);
        h.u8(self.owner);
        h.v3(self.pos);
        h.v3(self.vel);
        h.u16(self.ttl);
        h.u16(self.age);
        h.u8(self.arm);
        h.u8(self.target);
        h.bool(self.landed);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pad {
    /// Ticks until the gun is back; 0 means it's there.
    pub empty_for: u32,
}

impl Thing for Pad {
    /// A pad is part of its map: always there, with a gun or without.
    fn live(&self) -> bool {
        true
    }

    fn hash(&self, h: &mut Fnv) {
        h.u32(self.empty_for);
    }
}

/// A gun on the floor, with what was left in it, or the grenades someone
/// carried (`gun.arm` [`NONE`]): left by the dead, and by a hand that let
/// go for another gun. USE takes the gun as a pad's; walking over one takes
/// its rounds for a gun of the same kind carried, and its grenades.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Dropped {
    pub active: bool,
    pub gun: Gun,
    pub frags: u8,
    pub stickies: u8,
    /// On the floor, on the grid; or in the air, thrown by a blast or out
    /// of a falling hand.
    pub pos: V3,
    /// Zero lying still; otherwise it flies and bounces as a frag does
    /// ([`World::fly_drops`]) until it settles.
    pub vel: V3,
    /// Ticks till it goes.
    pub ttl: u32,
}

impl Dropped {
    /// Nothing left to take: no rounds in the gun, no grenades.
    fn spent(&self) -> bool {
        (self.gun.arm == NONE || self.gun.spent()) && self.frags == 0 && self.stickies == 0
    }

    /// Within reach of a body standing at `at`.
    pub fn reach(&self, at: V3) -> bool {
        let d = self.pos - at;
        crate::fmath::fabs(d.x) < DROP_REACH && crate::fmath::fabs(d.z) < DROP_REACH && crate::fmath::fabs(d.y) < 1.5
    }
}

impl Thing for Dropped {
    fn live(&self) -> bool {
        self.active
    }

    fn hash(&self, h: &mut Fnv) {
        h.bool(self.active);
        h.u8(self.gun.arm);
        h.u16(self.gun.mag);
        h.u16(self.gun.reserve);
        h.u16(self.gun.heat);
        h.u8(self.frags);
        h.u8(self.stickies);
        h.v3(self.pos);
        h.v3(self.vel);
        h.u32(self.ttl);
    }
}

/// Where a flag is.
pub const FLAG_HOME: u8 = 0;
/// In an enemy's hands (`Flag::carrier`).
pub const FLAG_HELD: u8 = 1;
/// On the floor where its carrier fell or let go.
pub const FLAG_DOWN: u8 = 2;

/// Capture the Flag's flag: index 0 is red's, 1 blue's, played as Halo 3
/// played it. An enemy on foot in reach takes it with USE; its carrier
/// walks slower, can't shoot or throw, kills with a swing of it, may ride
/// a vehicle's passenger seat (never drive), and lets go with SWAP, which
/// tosses it ahead: nobody takes it till it lands, so a carrier can
/// juggle it (drop, run on at full speed, take it up again), at the cost
/// of having it on the floor. Scored when the carrier reaches its own
/// base while its own flag is home. On the floor it goes home on its
/// clock alone ([`Rules::flag_reset_ms`]): no touch return, so its
/// defenders hold it where it lies.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Flag {
    pub state: u8,
    /// The seat carrying it, while held.
    pub carrier: u8,
    /// Where it is: its base, its carrier's feet, or where it fell.
    pub pos: V3,
    /// Down and still in the air (tossed, or falling from a carrier who
    /// died off the ground), at `vel`.
    pub flying: bool,
    pub vel: V3,
    /// On the floor, ticks till it goes home on its own (what the HUD
    /// shows).
    pub home_in: u32,
}

impl Thing for Flag {
    fn live(&self) -> bool {
        true
    }

    fn hash(&self, h: &mut Fnv) {
        h.u8(self.state);
        h.u8(self.carrier);
        h.v3(self.pos);
        h.bool(self.flying);
        h.v3(self.vel);
        h.u32(self.home_in);
    }
}

/// A Siege node: a generator or a core (`World::nodes`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Node {
    /// Overload so far, in one enemy's ticks, of [`World::node_full`].
    pub load: u32,
    pub broken: bool,
    /// What its ring holds this tick: [`NODE_QUIET`] and the rest.
    pub held: u8,
    /// Ticks till its tower fires again.
    pub cool: u16,
}

/// Nobody in a node's ring (or a core with its shield up).
pub const NODE_QUIET: u8 = 0;
/// Enemies alone in it: the overload climbs.
pub const NODE_RISING: u8 = 1;
/// Both sides in it: it holds.
pub const NODE_CONTESTED: u8 = 2;
/// Its defenders alone in it, the overload not yet gone: it winds back.
pub const NODE_FALLING: u8 = 3;

impl Thing for Node {
    /// A node is part of its map: always there, broken or not.
    fn live(&self) -> bool {
        true
    }

    fn hash(&self, h: &mut Fnv) {
        h.u32(self.load);
        h.bool(self.broken);
        h.u8(self.held);
        h.u16(self.cool);
    }
}

/// A Siege minion: a weak walker of side `team` (`World::minions`; slots
/// red's first). See `MINION_*` in consts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Minion {
    pub alive: bool,
    pub team: u8,
    pub body: crate::movement::Body,
    pub yaw: u16,
    pub hp: i32,
    /// Ticks till it may fire again.
    pub cool: u16,
    /// Ticks it has pushed at something going nowhere, and how often that has
    /// stopped it: from the first on it goes by the map's waypoints, not
    /// straight (`World::minion_way`), and first walks `along` what did for
    /// as many ticks, the other way each time.
    pub stuck: u16,
    pub stops: u8,
    pub along: u16,
}

impl Thing for Minion {
    fn live(&self) -> bool {
        self.alive
    }

    fn hash(&self, h: &mut Fnv) {
        h.bool(self.alive);
        h.u8(self.team);
        h.v3(self.body.pos);
        h.v3(self.body.vel);
        h.bool(self.body.grounded);
        h.u16(self.yaw);
        h.i32(self.hp);
        h.u16(self.cool);
        h.u16(self.stuck);
        h.u8(self.stops);
        h.u16(self.along);
    }
}

/// A place the rewind may go back to: the tick it was kept, the feet, the
/// shields and health then.
type Kept = (u32, V3, i32, i32);

/// `Clone`, so a match can be forked and each branch stepped on (the aim
/// windows' twins, `tools/aim`); the server never clones one.
#[derive(Clone)]
pub struct World {
    pub tick: u32,
    pub map: Map,
    pub rules: Rules,
    pub fighters: [Fighter; MAX_FIGHTERS],
    pub proj: Pool<Projectile, MAX_PROJ>,
    pub pads: [Pad; MAX_PADS],
    /// By slot: slot `i` is always the map's vehicle `i` (`Map::vehicles`).
    pub vehicles: Pool<Vehicle, MAX_VEHICLES>,
    pub drops: Pool<Dropped, MAX_DROPS>,
    /// Capture the Flag's, red's then blue's; at home and still otherwise.
    pub flags: [Flag; 2],
    /// Siege's nodes, as the map's (`Map::siege`): red's generators, red's
    /// core, then blue's; untouched outside that mode.
    pub nodes: [Node; SIEGE_NODES],
    /// Ticks each side has had someone in a ring of the other's, overloading
    /// it (one ring or more at once is the same; its minions alone are not
    /// someone), what was wound back after counted too: who has been pushing.
    pub pushed: [u32; 2],
    /// Siege's minions, red's slots then blue's ([`MINION_SIDE`] each), and
    /// ticks till the next wave.
    pub minions: [Minion; MAX_MINIONS],
    pub wave_in: u32,
    pub phase: Phase,
    /// Ticks left of the countdown, or of the match's clock.
    pub clock: u32,
    /// Each fighter's score (everyone for themselves) or each side's.
    pub score: [i32; MAX_FIGHTERS],
    pub winner: u8,
    /// Ticks of sudden death played, the clock run out (`SUDDEN_DEATH_MS`).
    pub overtime: u32,
    pub events: Events,
    /// How many of `events` the last tick made (read by now): the rest
    /// came between ticks and go with the next.
    events_read: usize,
    /// The projectile slot [`Self::projectiles`] is at (`MAX_PROJ`
    /// outside it): a full pool never gives that slot to a new round.
    flying: usize,
    rewind: Box<Rewind<Pose, MAX_FIGHTERS>>,
    vrewind: Box<Rewind<VPose, MAX_VEHICLES>>,
    rng: Pcg32,
    /// The match's secret: keys every spread draw. Never leaves the server
    /// while the match runs (docs/DESIGN.md §9).
    salt: (u64, u64),
    /// Each seat's input as the last tick ran it, sanitized: what a hull's
    /// driver drove it by ([`Self::drive_stick`]). Not hashed: it is the
    /// inputs', which a replay has.
    ran: [Input; MAX_FIGHTERS],
    /// How far back each seat's shots are checked this tick, and against
    /// what it saw of each target ([`Self::step_with`]). Not hashed: it is
    /// the step's argument, which a replay has.
    lag: Lag,
    /// Each seat killed on foot lately: the tick, and the fighter as it
    /// died, run on on the seat's input, for what it fires before its
    /// death can have reached its player's screen ([`Self::play`]). Not
    /// hashed: what it fires is.
    ghosts: [Option<(u32, Fighter)>; MAX_FIGHTERS],
    /// Siege's cards: what each seat's play has earned toward its next
    /// offer, and its ticks overloading an enemy ring toward the next
    /// merit's worth.
    pub merit: [u16; MAX_FIGHTERS],
    ring_t: [u16; MAX_FIGHTERS],
    /// Where each seat stood, kept every `REWIND_EVERY_MS` for the rewind:
    /// the tick, its feet, its shields and health. The tick its life began.
    /// Not hashed: it is the fighters', which are.
    kept: Box<[[Kept; REWIND_KEPT]; MAX_FIGHTERS]>,
    born: [u32; MAX_FIGHTERS],
    /// The tick a rewind last took each seat somewhere else (0: none): who
    /// saw it leave didn't see where it went (`room::fog`). Not hashed, as
    /// `kept`.
    pub jumped: [u32; MAX_FIGHTERS],
}

/// What one shooter saw of each target (by [`TARGETS`] index): its share of
/// the shooter's rewind, of [`SHARE_FULL`]. [`Self::PAST`] for all of it, as
/// for a target drawn between snapshots on the render tick; 0 for one drawn
/// on the shooter's own present (predicted), met where it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen {
    pub share: [u8; TARGETS],
}

impl Seen {
    pub const PAST: Seen = Seen {
        share: [SHARE_FULL; TARGETS],
    };

    /// Target `t`'s rewind, of a shooter's `depth` (any unit, any size:
    /// the whole share is the whole depth, exactly).
    pub fn depth(&self, depth: u32, t: usize) -> u32 {
        (depth as u64 * self.share[t] as u64 / SHARE_FULL as u64) as u32
    }
}

/// A tick's lag compensation, chosen by the server (docs/DESIGN.md §7):
/// each seat's rewind depth in 1/256 tick, and what it saw of each target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lag {
    pub depth_q8: [u32; MAX_FIGHTERS],
    pub seen: [Seen; MAX_FIGHTERS],
}

impl Lag {
    /// Everyone sees everything in the past, rewound by its whole depth.
    pub fn past(depth_q8: [u32; MAX_FIGHTERS]) -> Lag {
        Lag {
            depth_q8,
            seen: [Seen::PAST; MAX_FIGHTERS],
        }
    }
}

impl World {
    pub fn new(map: Map, rules: Rules, seed: u64, salt: (u64, u64)) -> World {
        // A minion's way, there before the first tick asks for it.
        if rules.siege {
            Nav::of(&map);
        }
        let mut vehicles = Pool::default();
        for (i, v) in map.vehicles.iter().enumerate().take(MAX_VEHICLES) {
            vehicles[i] = Vehicle::new_kind(v.pos, v.yaw, i as u8, v.turret, v.kind);
        }
        let mut flags = [Flag::default(); 2];
        if let Some(bases) = map.flags {
            for (f, b) in flags.iter_mut().zip(bases) {
                f.pos = b;
            }
        }
        World {
            flags,
            nodes: [Node::default(); SIEGE_NODES],
            pushed: [0; 2],
            minions: [Minion::default(); MAX_MINIONS],
            wave_in: ticks(MINION_FIRST_MS),
            tick: 0,
            map,
            rules,
            fighters: [Fighter::default(); MAX_FIGHTERS],
            proj: Pool::default(),
            pads: [Pad::default(); MAX_PADS],
            vehicles,
            drops: Pool::default(),
            phase: Phase::Countdown,
            clock: ticks(COUNTDOWN_MS),
            score: [0; MAX_FIGHTERS],
            winner: NO_WINNER,
            overtime: 0,
            events: Events::default(),
            events_read: 0,
            flying: MAX_PROJ,
            rewind: Box::default(),
            vrewind: Box::default(),
            rng: Pcg32::new(seed, 1),
            salt,
            ran: [Input::default(); MAX_FIGHTERS],
            lag: Lag::past([0; MAX_FIGHTERS]),
            ghosts: [None; MAX_FIGHTERS],
            merit: [OFFER_MERIT; MAX_FIGHTERS],
            ring_t: [0; MAX_FIGHTERS],
            kept: Box::new([[(0, V3::ZERO, 0, 0); REWIND_KEPT]; MAX_FIGHTERS]),
            born: [0; MAX_FIGHTERS],
            jumped: [0; MAX_FIGHTERS],
        }
    }

    /// The lag compensation the last tick ran with.
    pub fn lag(&self) -> &Lag {
        &self.lag
    }

    /// Seat `q`'s input as the last tick ran it, sanitized.
    pub fn ran(&self, q: usize) -> Input {
        self.ran[q]
    }

    /// The stick vehicle `i`'s driver drove it by on the last tick
    /// (`vehicle::stick`: a truck's `mx`, `mz`; a one-seater's aim and
    /// boost and roll too): what its passenger, or someone by it, predicts
    /// it on, as kept on (the only part of an input
    /// [`Vehicle::step_local`] reads). None if nobody drives it, or its
    /// engine is stalled (either way it steps parked:
    /// [`Vehicle::step_parked`]), as [`Self::step`] will next tick.
    pub fn drive_stick(&self, i: usize) -> Option<Input> {
        let v = self.vehicles.get(i).filter(|v| v.active && v.stall == 0)?;
        let d = v.driver().filter(|&d| self.fighters[d].active())?;
        Some(crate::vehicle::stick(v.kind, &self.ran[d]))
    }

    /// Seats a fighter and puts it at a spawn point. Whoever sat there
    /// before is gone first ([`Self::vacate`]).
    pub fn seat(&mut self, slot: usize, team: u8) {
        self.vacate(slot);
        self.fighters[slot] = Fighter {
            seated: true,
            team,
            ..Fighter::default()
        };
        // Everyone for themselves: the seat's score is the newcomer's own.
        if !self.rules.teams {
            self.score[slot] = 0;
        }
        self.merit[slot] = OFFER_MERIT;
        self.ring_t[slot] = 0;
        self.respawn(slot);
    }

    /// Seat `slot`'s fighter leaves the match: out of its vehicle, the
    /// flag let go where it stands, and nothing still names the seat (a
    /// round homing on it, a sticky stuck to it, a lunge at it, the credit
    /// for its fall, its poses), so whoever sits there next inherits none
    /// of it.
    fn vacate(&mut self, slot: usize) {
        self.ghosts[slot] = None;
        self.leave_vehicle(slot);
        self.drop_flag(slot, false, false);
        // Its own rounds still in the air go out with it: nobody else's kill.
        for p in self.proj.iter_mut().filter(|p| p.active && p.owner as usize == slot) {
            p.active = false;
        }
        for p in self.proj.iter_mut().filter(|p| p.active && p.target as usize == slot) {
            p.target = NO_TARGET;
            // Stuck to them: it falls, its fuse running, as off the dead.
            if p.landed && p.kind == ProjKind::Sticky {
                p.vel = V3::ZERO;
                p.landed = false;
            }
        }
        for s in 0..MAX_FIGHTERS {
            if self.fighters[s].lunge as usize == slot + 1 {
                self.end_lunge(s);
            }
            if self.fighters[s].hurt_by as usize == slot + 1 {
                self.fighters[s].hurt_by = 0;
                self.fighters[s].hurt_t = 0;
            }
        }
        self.rewind.forget(slot);
    }

    /// The countdown held at its start, for the tick about to be stepped:
    /// someone seated is still loading the level (`room`). A no-op once
    /// play has begun.
    pub fn hold_countdown(&mut self) {
        if self.phase == Phase::Countdown {
            self.clock = ticks(COUNTDOWN_MS) + 1;
        }
    }

    /// One tick. `inputs` is each seat's frame for this tick (repeated by
    /// the server when one never came); `rewind_q8` is how far back each
    /// seat's hitscan is checked, in 1/256 tick, chosen by the server from
    /// what it saw of that client's acks (docs/DESIGN.md §7).
    pub fn step(&mut self, inputs: &[Input; MAX_FIGHTERS], rewind_q8: &[u32; MAX_FIGHTERS]) {
        self.step_with(inputs, &Lag::past(*rewind_q8));
    }

    /// [`Self::step`], each seat's shots checked against what it saw of
    /// each target: a target's share of the seat's depth ([`Seen`]).
    pub fn step_with(&mut self, inputs: &[Input; MAX_FIGHTERS], lag: &Lag) {
        self.lag = *lag;
        let rewind_q8 = &lag.depth_q8;
        // Last tick's events were read; any since (a seat taken between
        // ticks: a flag let go, a seat left) are this tick's.
        self.events.drop_first(self.events_read);
        self.tick = self.tick.wrapping_add(1);
        for (r, inp) in self.ran.iter_mut().zip(inputs) {
            *r = inp.sanitized();
        }
        match self.phase {
            Phase::Countdown => {
                for (f, inp) in self.fighters.iter_mut().zip(inputs) {
                    f.step_in(Phase::Countdown, &inp.sanitized(), &self.map);
                }
                self.clock -= 1;
                if self.clock == 0 {
                    self.phase = Phase::Playing;
                    self.clock = if self.rules.time_limit_ms == 0 {
                        u32::MAX
                    } else {
                        ticks(self.rules.time_limit_ms)
                    };
                }
            }
            Phase::Playing => self.play(inputs, rewind_q8),
            Phase::Over => {}
        }
        let mut poses = [Pose::default(); MAX_FIGHTERS];
        for (p, f) in poses.iter_mut().zip(&self.fighters) {
            *p = pose(f);
        }
        self.rewind.write(self.tick, &poses);
        let mut vposes = [VPose::default(); MAX_VEHICLES];
        for (p, v) in vposes.iter_mut().zip(self.vehicles.iter()) {
            *p = VPose::of(v);
        }
        self.vrewind.write(self.tick, &vposes);
        self.events_read = self.events.as_slice().len();
    }

    fn play(&mut self, inputs: &[Input; MAX_FIGHTERS], rewind_q8: &[u32; MAX_FIGHTERS]) {
        // Everyone moves first, then what they fired is resolved against
        // where everyone now is, so seat order never decides a trade.
        let mut locals = [Local::default(); MAX_FIGHTERS];
        for (s, l) in locals.iter_mut().enumerate() {
            let left = self.fighters[s].left;
            *l = self.fighters[s].step_in(Phase::Playing, &inputs[s].sanitized(), &self.map);
            // A melee or a swap let go of the left gun (the fighter's own
            // tick, which the client predicts): it falls here.
            let f = &self.fighters[s];
            if left.arm != NONE && f.left.arm == NONE && f.active() {
                self.spill(left, 0, 0, f.body.pos + V3::new(DROP_APART, 0.0, 0.0), V3::ZERO);
            }
        }
        // Killed since the tick its player was drawing: what it fires now
        // it fired alive, on its own screen, so its rounds go (a trade:
        // the shooter favoured as far as its rewind, no further). Its guns
        // only, from itself as it died, run on on its input.
        let mut ghosted = [Local::default(); MAX_FIGHTERS];
        for (s, l) in ghosted.iter_mut().enumerate() {
            let Some((died, mut g)) = self.ghosts[s] else {
                continue;
            };
            let since = self.tick.wrapping_sub(died);
            if self.fighters[s].alive || since as usize > REWIND_TICKS {
                self.ghosts[s] = None;
                continue;
            }
            let ran = g.step_in(Phase::Playing, &inputs[s].sanitized(), &self.map);
            if (since as u64) << 8 < rewind_q8[s] as u64 {
                *l = ran;
            }
            self.ghosts[s] = Some((died, g));
        }
        // The contact step (`sim::contact`: what a client predicts by),
        // the world's own decisions between its stages: hulls driven under
        // their drivers' sticks and crashed (the damage here), everyone
        // riding seated, the void, then run down (met where the driver saw
        // them; the damage here).
        let spare = self.rules.teams && !self.rules.friendly_fire;
        let sticks: Sticks = core::array::from_fn(|i| self.drive_stick(i));
        let mut sc = Scene::take(&self.fighters, &self.vehicles, spare);
        sc.drive(&sticks, &self.map);
        let crashed = sc.crash(&self.map);
        sc.put(&mut self.fighters, &mut self.vehicles);
        self.crash_damage(&crashed);
        let mut sc = Scene::take(&self.fighters, &self.vehicles, spare);
        sc.seat();
        sc.put(&mut self.fighters, &mut self.vehicles);
        self.falls();
        let mut sc = Scene::take(&self.fighters, &self.vehicles, spare);
        sc.run_down(&mut Rewound {
            w: self,
            depth: rewind_q8,
        });
        if SOLID_HULLS {
            sc.push_out(&self.map);
        }
        sc.put(&mut self.fighters, &mut self.vehicles);
        for (s, l) in locals.iter().enumerate() {
            if l.card != 0 || l.pick != 0 {
                self.cards_play(s, l.card, l.pick);
            }
        }
        for (s, l) in locals.iter().enumerate() {
            if l.fired || l.fired_left || l.melee || l.throw || l.mounted || l.bombed {
                self.unveil(s);
            }
            if l.mounted {
                self.fire_turret(s, rewind_q8[s]);
            }
            if l.bombed {
                self.drop_bomb(s);
            }
            if l.fired {
                self.fire(s, rewind_q8[s], l.charged, false);
            }
            if l.fired_left {
                self.fire(s, rewind_q8[s], l.charged_left, true);
            }
            if let Some((_, g)) = self.ghosts[s] {
                let gl = ghosted[s];
                for (fired, charged, left) in [(gl.fired, gl.charged, false), (gl.fired_left, gl.charged_left, true)] {
                    let id = if left { g.left.arm } else { g.gun().arm };
                    if fired && arm(id).kind != Kind::Sword {
                        self.fire_as(s, g, rewind_q8[s], charged, left);
                    }
                }
            }
            if l.melee {
                self.melee(s, rewind_q8[s]);
            }
            if l.throw {
                self.throw(s, l.sticky);
            }
            // A carrier's SWAP lets go of the flag, tossed ahead. USE takes
            // a flag in reach, else gets in (or out of) a vehicle, else
            // takes a gun off a pad; a carrier takes no gun.
            if l.drop_flag {
                self.drop_flag(s, false, true);
            }
            if l.use_pad
                && self.fighters[s].active()
                && !self.take_flag(s)
                && !self.use_vehicle(s)
                && !self.fighters[s].flag
            {
                self.pickup(s);
            }
        }
        self.lunges();
        self.projectiles();
        for s in 0..MAX_FIGHTERS {
            self.loot(s);
            self.powers(s);
        }
        for s in 0..MAX_FIGHTERS {
            self.recover(s);
        }
        for i in 0..MAX_VEHICLES {
            self.vehicle_back(i);
        }
        for p in self.pads.iter_mut() {
            p.empty_for = p.empty_for.saturating_sub(1);
        }
        self.fly_drops();
        self.flags_tick();
        self.nodes_tick();
        self.cards_tick();
        if self.siege_on() && self.phase == Phase::Playing {
            self.towers();
            self.minions_tick();
        }
        for d in self.drops.iter_mut().filter(|d| d.active) {
            d.ttl = d.ttl.saturating_sub(1);
            if d.ttl == 0 {
                d.active = false;
            }
        }
        // The limit is judged once the tick is settled: a trade on the
        // winning tick counts both ways, and nothing scores after the end.
        if self.at_limit() {
            self.end();
        }
        if self.phase == Phase::Playing {
            self.clock = self.clock.saturating_sub(1);
            if self.clock == 0 {
                // Sudden death (Capture the Flag): a flag away from home
                // when time runs out plays on till it is settled. Siege's:
                // every core open, till one falls or it runs out.
                if self.siege_on() && self.overtime < ticks(SIEGE_SUDDEN_DEATH_MS) {
                    if self.overtime == 0 {
                        self.node_event(2, NO_WINNER, 0);
                    }
                    self.overtime += 1;
                } else if self.flag_out() && self.overtime < ticks(SUDDEN_DEATH_MS) {
                    self.overtime += 1;
                } else {
                    self.end();
                }
            }
        }
    }

    /// `s` fires the gun in its right hand, or its `left`.
    fn fire(&mut self, s: usize, depth: u32, charged: bool, left: bool) {
        self.fire_as(s, self.fighters[s], depth, charged, left);
    }

    /// [`Self::fire`], seat `s`'s round fired as `f` (itself, or its ghost).
    fn fire_as(&mut self, s: usize, f: Fighter, depth: u32, charged: bool, left: bool) {
        let id = if left { f.left.arm } else { f.gun().arm };
        let a = arm(id);
        // Dual, each gun's cone is its dual one; the left's draws apart
        // from the right's (both count in `shots` the same tick).
        let cone = if f.dual() { a.dual_spread } else { a.spread };
        let pk = if left { 64 } else { 0 };
        let eye = f.eye();
        let base = aim_dir(f.yaw, f.pitch);
        match a.kind {
            Kind::Hitscan => {
                for k in 0..a.pellets {
                    let dir = spread(base, cone, self.salt, s, f.shots, pk + k);
                    self.hitscan(s, eye, dir, a, id as u16, depth, eye);
                }
            }
            Kind::Sword => self.swing(s, depth, true),
            Kind::Rocket | Kind::Cannon | Kind::Bolt | Kind::Needle | Kind::Lob => {
                let dir = spread(base, cone, self.salt, s, f.shots, pk);
                let (kind, speed) = match a.kind {
                    Kind::Rocket => (ProjKind::Rocket, a.speed),
                    Kind::Cannon => (ProjKind::Cannon, a.speed),
                    Kind::Needle => (ProjKind::Needle, a.speed),
                    Kind::Lob => (ProjKind::Lob, a.speed),
                    _ if charged => (ProjKind::Charge, a.charge_speed),
                    _ => (ProjKind::Bolt, a.speed),
                };
                // A homing round locks on whoever the aim was on, as seen; a
                // rocket only on a hull, a charged bolt on one if no body.
                let mut target = NO_TARGET;
                if matches!(kind, ProjKind::Needle | ProjKind::Charge) {
                    target = self.lock(s, eye, base, a, depth);
                }
                if matches!(kind, ProjKind::Rocket | ProjKind::Charge) && target == NO_TARGET {
                    target = self.lock_hull(s, eye, base, a.aim_range, depth);
                }
                // A round that flies straight lives as long as its range
                // takes; one that blows up, till it lands.
                let ttl = match kind {
                    ProjKind::Rocket | ProjKind::Lob | ProjKind::Cannon => ticks(5000),
                    _ => ticks((a.range / speed * 1000.0) as u32).max(1),
                };
                let made = self.launch(
                    Projectile {
                        kind,
                        arm: id,
                        target,
                        pos: eye + dir * 0.4,
                        vel: dir * speed,
                        ttl: ttl as u16,
                        ..Projectile::default()
                    },
                    s,
                );
                if made {
                    self.events.push(Event {
                        kind: Ev::Shot,
                        a: s as u8,
                        c: id as u16,
                        pos: eye,
                        end: eye + dir,
                        ..Event::default()
                    });
                }
            }
        }
    }

    /// `s` fires the turret it guns (or its one-seater's guns): from its
    /// eye along its aim (its cone the gun's), the round drawn from the
    /// gun's muzzle.
    fn fire_turret(&mut self, s: usize, depth: u32) {
        let f = self.fighters[s];
        let Some((i, _)) = f.riding() else { return };
        let v = self.vehicles[i];
        let Some((a, cause)) = crate::vehicle::turret(f.gunning(&self.map)) else {
            return;
        };
        let eye = f.eye();
        let base = aim_dir(f.yaw, f.pitch);
        let dir = spread(base, a.cone(f.mount.heat), self.salt, s, f.shots, 0);
        self.hitscan(s, eye, dir, a, cause, depth, v.gun_at(base, f.shots));
    }

    /// `s`, a flier's pilot, drops its bomb: an ion cannon's round from
    /// under the nose, along its aim.
    fn drop_bomb(&mut self, s: usize) {
        let f = self.fighters[s];
        let Some((i, _)) = f.riding() else { return };
        let v = self.vehicles[i];
        let a = arm(crate::arms::CANNON);
        let dir = aim_dir(f.yaw, f.pitch);
        let from = v.bomb_at();
        let made = self.launch(
            Projectile {
                kind: ProjKind::Cannon,
                arm: crate::arms::CANNON,
                target: NO_TARGET,
                pos: from,
                vel: dir * a.speed + v.vel,
                ttl: ticks(5000) as u16,
                ..Projectile::default()
            },
            s,
        );
        if made {
            self.events.push(Event {
                kind: Ev::Shot,
                a: s as u8,
                c: crate::arms::CANNON as u16,
                pos: from,
                end: from + dir,
                ..Event::default()
            });
        }
    }

    /// The nearest fighter (or vehicle) a ray from `eye` meets that `s` may
    /// hurt, where the server says the shooter saw them, and how far. With
    /// `lock` (homing, a lunge) a teammate is never the one, friendly fire
    /// or not.
    #[allow(clippy::too_many_arguments)]
    fn trace(&self, s: usize, eye: V3, dir: V3, reach: f32, depth: u32, pad: f32, lock: bool) -> Option<(Target, f32)> {
        let mut best: Option<(Target, f32)> = None;
        let mut near = reach;
        // Whoever rides with `s` is never in its way.
        let ride = self.fighters[s].riding().map(|(i, _)| i);
        for (q, v) in self.fighters.iter().enumerate() {
            if q == s || !v.active() || (if lock { self.mate(s, q) } else { self.spared(s, q) }) {
                continue;
            }
            if ride.is_some() && v.riding().map(|(i, _)| i) == ride {
                continue;
            }
            let p = self
                .rewind
                .pose_at(self.tick, q, self.lag.seen[s].depth(depth, q), &pose(v));
            if !p.alive {
                continue;
            }
            let hy = crate::movement::ducked(p.duck, HEAD_Y, HEAD_Y_CROUCH);
            let top = crate::movement::ducked(p.duck, HIT_TOP, HIT_TOP_CROUCH);
            if let Some(t) = ray_sphere(eye, dir, p.pos + V3::new(0.0, hy, 0.0), HEAD_R + pad, near) {
                if t < near || best.is_none() {
                    near = t;
                    best = Some((Target::Fighter(q, true), t));
                }
            }
            if let Some(t) = ray_cylinder(eye, dir, p.pos, HIT_R + pad, top, near) {
                if t < near {
                    near = t;
                    best = Some((Target::Fighter(q, false), t));
                }
            }
        }
        // Hulls, rewound like bodies. A rider hit before its hull is hit.
        for (i, v) in self.vehicles.iter().enumerate() {
            if !v.active || ride == Some(i) || self.spares(s, v) {
                continue;
            }
            let p = self.vrewind.pose_at(
                self.tick,
                i,
                self.lag.seen[s].depth(depth, MAX_FIGHTERS + i),
                &VPose::of(v),
            );
            if !p.alive {
                continue;
            }
            if let Some(t) = p.as_vehicle().ray(eye, dir, near) {
                if t < near {
                    near = t;
                    best = Some((Target::Vehicle(i), t));
                }
            }
        }
        // Minions, where they are (they walk; none is rewound). Homing and
        // lunges never take one.
        if !lock {
            if let Some((i, t)) = self.minion_ray(self.fighters[s].team, eye, dir, near, pad) {
                best = Some((Target::Minion(i), t));
            }
        }
        best
    }

    /// The nearest minion not of side `team` (with sides) a ray from `eye`
    /// along `dir` meets nearer than `reach`, its body grown by `pad`.
    fn minion_ray(&self, team: u8, eye: V3, dir: V3, reach: f32, pad: f32) -> Option<(usize, f32)> {
        let mut best = None;
        let mut near = reach;
        for (i, m) in self.minions.iter().enumerate() {
            if !m.alive || (self.rules.teams && m.team == team & 1) {
                continue;
            }
            if let Some(t) = ray_cylinder(eye, dir, m.body.pos, HIT_R + pad, m.body.height(), near) {
                near = t;
                best = Some((i, t));
            }
        }
        best
    }

    /// Whether `q` is on `att`'s side (never `att` itself).
    fn mate(&self, att: usize, q: usize) -> bool {
        self.rules.teams && q != att && self.fighters[q].team == self.fighters[att].team
    }

    /// Whether `att` may not hurt `q`: a teammate, with friendly fire off.
    fn spared(&self, att: usize, q: usize) -> bool {
        !self.rules.friendly_fire && self.mate(att, q)
    }

    /// Whether `att` may not hurt `v`: with sides and friendly fire off, a
    /// teammate of theirs rides in it.
    fn spares(&self, att: usize, v: &Vehicle) -> bool {
        let team = self.fighters[att].team;
        self.rules.teams
            && !self.rules.friendly_fire
            && v.seats
                .iter()
                .any(|&x| x != 0 && x as usize - 1 != att && self.fighters[x as usize - 1].team == team)
    }

    /// Whom a homing round from `eye` along `dir` locks on, as `s` saw
    /// them: of the enemies within `aim_range` whose body, widened by
    /// [`HOMING_CONE`] at its distance, the aim passes through, the one
    /// nearest in angle, in clear line (Halo's red reticle locks the
    /// needler, not a dead-on aim); else whoever the aim meets within
    /// `range`, padded by [`HOMING_PAD`]. Never a teammate.
    fn lock(&self, s: usize, eye: V3, dir: V3, a: &Arm, depth: u32) -> u8 {
        let mut best: Option<(f32, usize)> = None;
        for (q, v) in self.fighters.iter().enumerate() {
            if q == s || !v.active() || self.mate(s, q) {
                continue;
            }
            let p = self
                .rewind
                .pose_at(self.tick, q, self.lag.seen[s].depth(depth, q), &pose(v));
            if !p.alive {
                continue;
            }
            let top = crate::movement::ducked(p.duck, HIT_TOP, HIT_TOP_CROUCH);
            let pad = (p.pos - eye).len() * HOMING_CONE;
            if ray_cylinder(eye, dir, p.pos, HIT_R + pad, top, a.aim_range).is_none() {
                continue;
            }
            let c = p.pos + V3::new(0.0, crate::movement::ducked(p.duck, CHEST_Y, CHEST_Y_CROUCH), 0.0);
            let to = c - eye;
            let t = to.dot(dir);
            if t <= 0.0 {
                continue;
            }
            let off = (to - dir * t).len() / t;
            if best.is_some_and(|b| b.0 <= off) {
                continue;
            }
            if self.map.clear(eye, c) {
                best = Some((off, q));
            }
        }
        if let Some((_, q)) = best {
            return q as u8;
        }
        match self.trace(s, eye, dir, a.range, depth, HOMING_PAD, true) {
            Some((Target::Fighter(q, _), _)) => q as u8,
            _ => NO_TARGET,
        }
    }

    /// Which hull a rocket or a charged bolt from `eye` along `dir` locks
    /// on, as `s` saw it: of those an enemy of `s` rides, within `reach`,
    /// whose middle the aim passes within [`VEH_LOCK_CONE`] of (widened by
    /// its half length at its distance), the nearest in angle, in clear
    /// line. `MAX_FIGHTERS` + its slot, as a sticky on it names it, or
    /// [`NO_TARGET`].
    fn lock_hull(&self, s: usize, eye: V3, dir: V3, reach: f32, depth: u32) -> u8 {
        let ride = self.fighters[s].riding().map(|(i, _)| i);
        let mut best: Option<(f32, usize)> = None;
        for (i, v) in self.vehicles.iter().enumerate() {
            if !v.active || ride == Some(i) {
                continue;
            }
            let foe = v.seats.iter().any(|&x| {
                x != 0 && x as usize - 1 != s && self.fighters[x as usize - 1].active() && !self.mate(s, x as usize - 1)
            });
            if !foe {
                continue;
            }
            let p = self.vrewind.pose_at(
                self.tick,
                i,
                self.lag.seen[s].depth(depth, MAX_FIGHTERS + i),
                &VPose::of(v),
            );
            if !p.alive {
                continue;
            }
            let c = p.pos + V3::new(0.0, v.spec().h * 0.5, 0.0);
            let to = c - eye;
            let t = to.dot(dir);
            if t <= 0.0 || t > reach {
                continue;
            }
            let off = (to - dir * t).len() / t;
            if off > VEH_LOCK_CONE + v.spec().half_l / t || best.is_some_and(|b| b.0 <= off) {
                continue;
            }
            if self.map.clear(eye, c) {
                best = Some((off, i));
            }
        }
        best.map_or(NO_TARGET, |(_, i)| (MAX_FIGHTERS + i) as u8)
    }

    /// Bullet magnetism: of the enemies a ray from `eye` along `dir`
    /// misses, those whose rewound body, widened by `a`'s magnetism at its
    /// distance ([`Arm::magnet_zone`], the red reticle's too), it passes
    /// through within `aim_range` and nearer than `limit`; of them the one
    /// nearest in angle, in clear line: the way to the body's middle at the
    /// height the ray passed, between the hips and the chest, so a miss
    /// wide of the legs, the hips or the shoulder is bent alike. Only
    /// + − × ÷ and sqrt; never the head.
    #[allow(clippy::too_many_arguments)]
    fn magnet(&self, s: usize, eye: V3, dir: V3, a: &Arm, depth: u32, limit: f32) -> Option<V3> {
        let me = &self.fighters[s];
        let reach = a.aim_range.min(limit);
        let flat = dir.x * dir.x + dir.z * dir.z;
        let mut best: Option<(f32, V3)> = None;
        for (q, v) in self.fighters.iter().enumerate() {
            if q == s || !v.active() || (self.rules.teams && v.team == me.team) {
                continue;
            }
            let p = self
                .rewind
                .pose_at(self.tick, q, self.lag.seen[s].depth(depth, q), &pose(v));
            if !p.alive {
                continue;
            }
            let top = crate::movement::ducked(p.duck, HIT_TOP, HIT_TOP_CROUCH);
            if a.magnet_zone(eye, dir, p.pos, top, reach).is_none() {
                continue;
            }
            // How high the ray is where it passes nearest the body's axis.
            let chest = crate::movement::ducked(p.duck, CHEST_Y, CHEST_Y_CROUCH);
            let hip = crate::movement::ducked(p.duck, HIP_Y, HIP_Y_CROUCH);
            let y = if flat > 0.0 {
                let th = (((p.pos.x - eye.x) * dir.x + (p.pos.z - eye.z) * dir.z) / flat).max(0.0);
                eye.y + dir.y * th - p.pos.y
            } else {
                chest
            };
            let c = p.pos + V3::new(0.0, y.max(hip).min(chest), 0.0);
            let to = c - eye;
            let t = to.dot(dir);
            if t <= 0.0 {
                continue;
            }
            let off = (to - dir * t).len() / t;
            if best.is_some_and(|b| b.0 <= off) {
                continue;
            }
            if self.map.clear(eye, c) {
                best = Some((off, c));
            }
        }
        best.map(|(_, c)| (c - eye).norm())
    }

    /// A round of gun `a` from `eye` along `dir`, its shot and its hurt
    /// carrying `id` (an arm id, or a turret's cause), drawn from `from`.
    #[allow(clippy::too_many_arguments)]
    fn hitscan(&mut self, s: usize, eye: V3, dir: V3, a: &Arm, id: u16, depth: u32, from: V3) {
        let mut wall = self.map.ray(eye, dir, a.range);
        let mut hit = self.trace(s, eye, dir, wall, depth, 0.0, false);
        let mut dir = dir;
        if MAGNETISM && a.magnet > 0.0 && !matches!(hit, Some((Target::Fighter(..), _))) {
            if let Some(bent) = self.magnet(s, eye, dir, a, depth, hit.map_or(wall, |h| h.1)) {
                dir = bent;
                wall = self.map.ray(eye, dir, a.range);
                hit = self.trace(s, eye, dir, wall, depth, 0.0, false);
            }
        }
        let t = hit.map_or(wall, |h| h.1);
        self.events.push(Event {
            kind: Ev::Shot,
            a: s as u8,
            c: id,
            pos: from,
            end: eye + dir * t,
            ..Event::default()
        });
        if let Some((target, t)) = hit {
            let k = if t <= a.falloff {
                1.0
            } else {
                let u = ((t - a.falloff) / (a.range - a.falloff)).min(1.0);
                1.0 + (a.falloff_min - 1.0) * u
            };
            let pts = (a.dmg * PT) as f32 * k;
            match target {
                Target::Fighter(q, head) => self.damage(s, q, pts as i32, head, a.head, id),
                Target::Vehicle(i) => self.damage_vehicle(s, i, (pts * a.hull_k) as i32),
                Target::Minion(i) => self.hurt_minion(s as u8, i, pts as i32),
            }
        }
    }

    fn melee(&mut self, s: usize, depth: u32) {
        let f = self.fighters[s];
        // With a sword in hand the melee is the sword's swing, no lunge (a
        // carrier's hands are on the flag: the flag's swing).
        if !f.flag && arm(f.gun().arm).kind == Kind::Sword {
            self.swing(s, depth, false);
            return;
        }
        let eye = f.eye();
        let dir = aim_dir(f.yaw, f.pitch);
        let wall = self.map.ray(eye, dir, MELEE_RANGE);
        self.events.push(Event {
            kind: Ev::Melee,
            a: s as u8,
            pos: eye,
            ..Event::default()
        });
        let hit = self.trace(s, eye, dir, wall, depth, 0.25, false);
        if let Some((Target::Vehicle(i), _)) = hit {
            self.damage_vehicle(s, i, MELEE_DMG * PT);
        }
        if let Some((Target::Minion(i), _)) = hit {
            self.hurt_minion(s as u8, i, MELEE_DMG * PT);
        }
        if let Some((Target::Fighter(q, _), _)) = hit {
            self.blow(s, q);
            return;
        }
        if hit.is_some() || f.ride != 0 {
            return;
        }
        // Past reach but near, with the aim on them: the lunge (Halo 2's),
        // and the blow when it gets there (`lunges`).
        let wall = self.map.ray(eye, dir, MELEE_LUNGE_RANGE);
        if let Some((Target::Fighter(q, _), _)) = self.trace(s, eye, dir, wall, depth, MELEE_LUNGE_PAD, true) {
            let me = &mut self.fighters[s];
            me.lunge = q as u8 + 1;
            me.lunge_left = ticks(MELEE_LUNGE_MS) as u16;
            me.lunge_melee = true;
            self.steer_lunge(s, q);
        }
    }

    /// A melee lands on `q`: from behind it kills, else it's a blow.
    fn blow(&mut self, s: usize, q: usize) {
        let v = &self.fighters[q];
        let (sy, cy) = crate::geom::yaw_sincos(v.yaw);
        let toward = (v.body.pos - self.fighters[s].body.pos).flat().norm();
        if V3::new(cy, 0.0, sy).dot(toward) > BEHIND_COS {
            self.damage(s, q, KILL_PTS, false, Head::None, Cause::Behind as u16);
        } else if self.fighters[s].flag {
            // A swing of the flag kills (Halo 2's "massive" flag hit).
            self.damage(s, q, KILL_PTS, false, Head::None, Cause::Melee as u16);
        } else {
            self.damage(s, q, MELEE_DMG * PT, false, Head::None, Cause::Melee as u16);
        }
    }

    /// A sword pulled (or swung, without `lunge`): whoever the aim is on,
    /// their body grown by [`LUNGE_PAD`] and where `s` saw them, dies if in
    /// [`SWORD_REACH`]; farther, to [`LUNGE_RANGE`], `s` lunges at them.
    /// A hull in reach is cut; a hull is never lunged at.
    fn swing(&mut self, s: usize, depth: u32, lunge: bool) {
        let f = self.fighters[s];
        let eye = f.eye();
        let dir = aim_dir(f.yaw, f.pitch);
        self.events.push(Event {
            kind: Ev::Melee,
            a: s as u8,
            c: crate::arms::SWORD as u16,
            pos: eye,
            ..Event::default()
        });
        let reach = if lunge { LUNGE_RANGE } else { SWORD_REACH };
        let wall = self.map.ray(eye, dir, reach);
        match self.trace(s, eye, dir, wall, depth, LUNGE_PAD, false) {
            Some((Target::Vehicle(i), t)) if t <= SWORD_REACH => {
                let pts = arm(crate::arms::SWORD).dmg * PT;
                self.damage_vehicle(s, i, pts);
            }
            Some((Target::Fighter(q, _), t)) if t <= SWORD_REACH => self.strike(s, q),
            Some((Target::Minion(i), t)) if t <= SWORD_REACH => self.hurt_minion(s as u8, i, KILL_PTS),
            Some((Target::Fighter(q, _), _)) if lunge && !self.mate(s, q) => {
                let me = &mut self.fighters[s];
                me.lunge = q as u8 + 1;
                me.lunge_left = ticks(LUNGE_MS) as u16;
                self.steer_lunge(s, q);
            }
            _ => {}
        }
    }

    /// Every lunge: on, at the target as it is now, till it is reached
    /// (the kill), the time runs out, or either is gone.
    fn lunges(&mut self) {
        for s in 0..MAX_FIGHTERS {
            let f = self.fighters[s];
            if f.lunge == 0 {
                continue;
            }
            let q = f.lunge as usize - 1;
            let v = self.fighters[q];
            let armed = f.lunge_melee || f.gun().arm == crate::arms::SWORD;
            let on = f.active() && f.ride == 0 && v.active() && v.ride == 0 && armed;
            if !on {
                self.end_lunge(s);
                continue;
            }
            let d = v.body.pos - f.body.pos;
            let chest = v.body.pos + V3::new(0.0, 0.9, 0.0);
            if d.flat().len() <= STRIKE_R && crate::fmath::fabs(d.y) < BODY_H && self.map.clear(f.eye(), chest) {
                self.end_lunge(s);
                if f.lunge_melee {
                    self.blow(s, q);
                } else {
                    self.strike(s, q);
                }
                continue;
            }
            self.fighters[s].lunge_left -= 1;
            if self.fighters[s].lunge_left == 0 {
                self.end_lunge(s);
            } else {
                self.steer_lunge(s, q);
            }
        }
    }

    /// `s`'s body driven straight at `q`'s at [`LUNGE_SPEED`] (a melee's
    /// at [`MELEE_LUNGE_SPEED`]).
    fn steer_lunge(&mut self, s: usize, q: usize) {
        let to = self.fighters[q].body.pos - self.fighters[s].body.pos;
        let len = to.len();
        if len <= 0.0 {
            return;
        }
        let speed = if self.fighters[s].lunge_melee {
            MELEE_LUNGE_SPEED
        } else {
            LUNGE_SPEED
        };
        let v = to * (speed / len);
        let b = &mut self.fighters[s].body;
        b.vel = V3::new(
            crate::movement::quant(v.x),
            crate::movement::quant(v.y),
            crate::movement::quant(v.z),
        );
        if v.y > 0.0 {
            b.grounded = false;
        }
    }

    /// A lunge over: the body stops where it got to (falling, if it was).
    fn end_lunge(&mut self, s: usize) {
        let f = &mut self.fighters[s];
        if f.lunge != 0 && f.active() {
            let v = f.body.vel;
            f.body.vel = V3::new(0.0, v.y.min(0.0), 0.0);
        }
        f.unlunge();
    }

    /// The sword lands on `q`: a kill, unless `q` was lunging back at `s`
    /// (a clash: both thrown apart, nobody hurt).
    fn strike(&mut self, s: usize, q: usize) {
        if self.fighters[q].lunge == s as u8 + 1 && !self.fighters[q].lunge_melee {
            self.end_lunge(q);
            let away = (self.fighters[q].body.pos - self.fighters[s].body.pos).flat().norm();
            for (k, dir) in [(s, away * -1.0), (q, away)] {
                let b = &mut self.fighters[k].body;
                b.vel = dir * CLASH_PUSH + V3::new(0.0, 3.0, 0.0);
                b.grounded = false;
            }
            // Thrown off an edge by it: the other's doing.
            self.mark_hurt(s, q);
            self.mark_hurt(q, s);
            self.events.push(Event {
                kind: Ev::Melee,
                a: s as u8,
                part: 2,
                c: crate::arms::SWORD as u16,
                pos: self.fighters[s].eye(),
                ..Event::default()
            });
            return;
        }
        let pts = arm(crate::arms::SWORD).dmg * PT;
        self.damage(s, q, pts, false, Head::None, crate::arms::SWORD as u16);
    }

    fn throw(&mut self, s: usize, sticky: bool) {
        let f = self.fighters[s];
        let dir = aim_dir(f.yaw, f.pitch);
        let vel = dir * GREN_SPEED + V3::new(0.0, 2.0, 0.0);
        // A grenade's fuse is lit when it sticks or comes down; till then,
        // long.
        let (kind, ttl) = if sticky {
            (ProjKind::Sticky, ticks(10_000))
        } else {
            (ProjKind::Frag, ticks(GREN_LIFE_MS))
        };
        // Never from the far side of a wall it was thrown up against.
        let reach = self.map.ray(f.eye(), dir, 0.4);
        let out = if reach < 0.4 { (reach - 0.05).max(0.0) } else { 0.4 };
        let made = self.launch(
            Projectile {
                kind,
                pos: f.eye() + dir * out,
                vel,
                ttl: ttl as u16,
                target: NO_TARGET,
                ..Projectile::default()
            },
            s,
        );
        if made {
            self.events.push(Event {
                kind: Ev::Throw,
                a: s as u8,
                c: sticky as u16,
                pos: f.eye(),
                ..Event::default()
            });
        }
    }

    /// A sticky's tick: riding what it is stuck to, or still where it stuck
    /// to the map; else flying, sticking to the first thing it meets. Whether
    /// it is still about (it goes off at the end of its fuse).
    fn sticky(&mut self, p: &mut Projectile) -> bool {
        if p.landed {
            if p.target != NO_TARGET {
                let t = p.target as usize;
                let on = if t < MAX_FIGHTERS {
                    let v = &self.fighters[t];
                    v.active().then_some(v.body.pos)
                } else {
                    let v = &self.vehicles[t - MAX_FIGHTERS];
                    v.active.then_some(v.pos)
                };
                match on {
                    Some(at) => p.pos = at + p.vel,
                    // What it was on is gone: it falls, its fuse running, and
                    // sticks to what it meets.
                    None => {
                        p.target = NO_TARGET;
                        p.vel = V3::ZERO;
                        p.landed = false;
                    }
                }
            }
        } else {
            p.vel.y -= GRAVITY * DT;
            let speed = p.vel.len();
            let d = if speed > 0.0 { p.vel * (1.0 / speed) } else { V3::ZERO };
            match self.flight_hit(p, d, speed * DT, false) {
                (t, true, Some(who @ (Target::Fighter(..) | Target::Vehicle(_)))) => {
                    let (target, base) = match who {
                        Target::Fighter(q, _) => (q as u8, self.fighters[q].body.pos),
                        Target::Vehicle(i) => ((MAX_FIGHTERS + i) as u8, self.vehicles[i].pos),
                        Target::Minion(_) => unreachable!(),
                    };
                    p.target = target;
                    p.pos = p.pos + d * t;
                    p.vel = p.pos - base;
                    p.landed = true;
                    p.ttl = p.ttl.min(fuse(p.age, STICKY_FUSE_MS, STICKY_ARM_MS));
                }
                // On a minion it sticks where it met it, as on the floor.
                (t, true, None | Some(Target::Minion(_))) => {
                    p.pos = p.pos + d * (t - STICKY_OFF_M).max(0.0);
                    p.vel = V3::ZERO;
                    p.landed = true;
                    p.ttl = p.ttl.min(fuse(p.age, STICKY_FUSE_MS, STICKY_ARM_MS));
                }
                _ => p.pos = p.pos + p.vel * DT,
            }
        }
        if p.ttl > 0 {
            return true;
        }
        // Off: the one it is stuck to dies (unless a teammate of the
        // thrower's, as with every blast), then the blast.
        let owner = p.owner as usize;
        if p.landed && (p.target as usize) < MAX_FIGHTERS {
            let q = p.target as usize;
            if !self.spared(owner, q) {
                self.damage(owner, q, KILL_PTS, false, Head::None, Cause::Sticky as u16);
            }
        }
        self.blast(
            p.pos + V3::new(0.0, 0.05, 0.0),
            owner,
            STICKY_DMG,
            STICKY_RADIUS,
            STICKY_FULL,
            STICKY_EDGE,
            1.0,
            Cause::Sticky as u16,
        );
        false
    }

    /// `p` into flight, `s`'s. Whether it was made: a full pool gives it
    /// the slot of the oldest shard or bolt in flight (never a rocket's, a
    /// grenade's or a charged bolt's, nor the one being flown); with none,
    /// it isn't.
    fn launch(&mut self, p: Projectile, s: usize) -> bool {
        self.fill(Projectile {
            active: true,
            owner: s as u8,
            age: 0,
            landed: false,
            ..p
        })
    }

    /// `p` into the first free projectile slot, or into the oldest shard's
    /// or bolt's as [`Self::launch`] says. Whether it went in.
    fn fill(&mut self, p: Projectile) -> bool {
        if self.proj.alloc(p).is_some() {
            return true;
        }
        let mut old: Option<usize> = None;
        for (i, q) in self.proj.iter().enumerate() {
            let small = matches!(q.kind, ProjKind::Needle | ProjKind::Bolt);
            if q.active && small && i != self.flying && old.is_none_or(|o| q.age > self.proj[o].age) {
                old = Some(i);
            }
        }
        let Some(i) = old else {
            return false;
        };
        self.proj[i] = p;
        true
    }

    /// What a ray from `pos` along `d` (unit) meets first within `reach`:
    /// a fighter (its body grown by 0.1 m), a hull, or the map (None), and
    /// how far. A round clears its owner (and the hull it rides) for its
    /// first 16 ticks; one that `spares` sides flies through teammates.
    fn flight_hit(&self, p: &Projectile, d: V3, reach: f32, spares: bool) -> (f32, bool, Option<Target>) {
        let mut t = self.map.ray(p.pos, d, reach);
        let mut met = t < reach;
        let mut who = None;
        let owner = p.owner as usize;
        for (q, v) in self.fighters.iter().enumerate() {
            if !v.active() || (q == owner && p.age < 16) {
                continue;
            }
            if spares && self.spared(owner, q) {
                continue;
            }
            if let Some(h) = ray_cylinder(
                p.pos,
                d,
                v.body.pos,
                HIT_R + 0.1,
                crate::movement::ducked(v.body.duck, BODY_H, CROUCH_H),
                t,
            ) {
                if h < t || !met {
                    t = h;
                    met = true;
                    who = Some(Target::Fighter(q, false));
                }
            }
        }
        let own = self.fighters[owner].riding().map(|(i, _)| i);
        for (k, v) in self.vehicles.iter().enumerate() {
            if !v.active || (own == Some(k) && p.age < 16) || (spares && self.spares(owner, v)) {
                continue;
            }
            if let Some(h) = v.ray(p.pos, d, t) {
                if h < t || !met {
                    t = h;
                    met = true;
                    who = Some(Target::Vehicle(k));
                }
            }
        }
        // Minions: one that spares sides flies through its own side's.
        for (i, m) in self.minions.iter().enumerate() {
            if !m.alive || (spares && self.rules.teams && m.team == self.fighters[owner].team & 1) {
                continue;
            }
            if let Some(h) = ray_cylinder(p.pos, d, m.body.pos, HIT_R + 0.1, m.body.height(), t) {
                if h < t || !met {
                    t = h;
                    met = true;
                    who = Some(Target::Minion(i));
                }
            }
        }
        (t, met, who)
    }

    /// A round that flies straight (bent by its gravity, turned at its
    /// target, its speed eased toward its top): one tick of it. Whether it
    /// is still flying.
    fn fly(&mut self, p: &mut Projectile) -> bool {
        let a = arm(p.arm);
        let t = p.target as usize;
        // Where it homes, and how fast it turns: a body's chest, or a
        // hull's middle (a rocket's own rate; a charged bolt's its gun's).
        let homing = if a.homing > 0.0 && t < MAX_FIGHTERS {
            let v = self.fighters[t];
            let chest = crate::movement::ducked(v.body.duck, CHEST_Y, CHEST_Y_CROUCH);
            v.active().then(|| (v.body.pos + V3::new(0.0, chest, 0.0), a.homing))
        } else if (MAX_FIGHTERS..MAX_FIGHTERS + MAX_VEHICLES).contains(&t)
            && matches!(p.kind, ProjKind::Rocket | ProjKind::Charge)
        {
            let v = self.vehicles[t - MAX_FIGHTERS];
            let rate = if p.kind == ProjKind::Rocket {
                ROCKET_VEH_HOMING
            } else {
                a.homing
            };
            v.active.then(|| (v.pos + V3::new(0.0, v.spec().h * 0.5, 0.0), rate))
        } else if p.kind == ProjKind::Bird {
            self.bird_steer(p)
        } else {
            None
        };
        if let Some((at, rate)) = homing {
            let speed = p.vel.len();
            if speed > 0.0 {
                let to = (at - p.pos).norm();
                let d = p.vel * (1.0 / speed);
                let chord = (to - d).len();
                let turn = rate * DT;
                let nd = if chord <= turn {
                    to
                } else {
                    (d + (to - d) * (turn / chord)).norm()
                };
                p.vel = nd * speed;
            }
        }
        if a.gravity > 0.0 {
            p.vel.y -= GRAVITY * a.gravity * DT;
        }
        let speed = p.vel.len();
        if speed <= 0.0 {
            return false;
        }
        let d = p.vel * (1.0 / speed);
        let step = speed * DT;
        let blasts = matches!(p.kind, ProjKind::Rocket | ProjKind::Cannon | ProjKind::Bird);
        let (t, met, who) = self.flight_hit(p, d, step, !blasts);
        if met || p.ttl == 0 {
            let at = p.pos + d * (t - 0.05).max(0.0);
            self.impact(p, at, if met { who } else { None });
            return false;
        }
        p.pos = p.pos + p.vel * DT;
        // Eased by the metre toward its top speed (faster for a rocket,
        // slower for a launcher's or a cannon's round).
        if a.speed_max > 0.0 {
            let k = (a.speed_max - a.speed) / a.ramp;
            if k * (a.speed_max - speed) > 0.0 {
                let to = speed + k * step;
                let to = if k > 0.0 {
                    to.min(a.speed_max)
                } else {
                    to.max(a.speed_max)
                };
                p.vel = d * to;
            }
        }
        true
    }

    /// A round lands at `at`, on `who` if anyone.
    fn impact(&mut self, p: &Projectile, at: V3, who: Option<Target>) {
        let a = arm(p.arm);
        let owner = p.owner as usize;
        let cause = p.arm as u16;
        match (p.kind, who) {
            (ProjKind::Rocket | ProjKind::Cannon | ProjKind::Lob, _) => {
                self.blast(at, owner, a.dmg, a.radius, a.full, 0, 0.5, cause);
            }
            (ProjKind::Bird, _) => {
                self.blast(at, owner, BIRD_DMG, BIRD_RADIUS, BIRD_FULL, 0, 0.5, Cause::Bird as u16);
            }
            (ProjKind::Bolt, Some(Target::Fighter(q, _))) => {
                self.damage_k(owner, q, a.dmg * PT, false, Head::None, cause, a.shield_k);
            }
            (ProjKind::Charge, Some(Target::Fighter(q, _))) => self.strip(owner, q),
            (ProjKind::Needle, Some(Target::Fighter(q, _))) => {
                self.damage_k(owner, q, a.dmg * PT, false, Head::None, cause, a.shield_k);
                self.stick(owner, q, p.arm);
            }
            (ProjKind::Bolt | ProjKind::Needle, Some(Target::Vehicle(i))) => {
                self.damage_vehicle(owner, i, a.dmg * PT);
            }
            (ProjKind::Charge, Some(Target::Vehicle(i))) => {
                self.damage_vehicle(owner, i, CHARGE_VEH_DMG * PT);
                let v = &mut self.vehicles[i];
                if v.active {
                    v.stall = ticks(VEH_STALL_MS) as u16;
                    v.boosting = false;
                }
            }
            (ProjKind::Bolt | ProjKind::Needle | ProjKind::Charge, Some(Target::Minion(i))) => {
                self.hurt_minion(owner as u8, i, a.dmg.max(CHARGE_VEH_DMG) * PT);
            }
            _ => {}
        }
    }

    /// A charged bolt takes every shield `vic` has and nothing else.
    fn strip(&mut self, att: usize, vic: usize) {
        let v = &mut self.fighters[vic];
        if !v.alive {
            return;
        }
        let took = v.shield;
        v.shield = 0;
        v.charging = false;
        v.since_hit = 0;
        if v.camo > 0 {
            v.flare = ticks(CAMO_FLARE_MS) as u16;
        }
        self.events.push(Event {
            kind: Ev::Hit,
            a: att as u8,
            b: vic as u8,
            part: 0,
            c: hp(took),
            pos: v.body.pos,
            ..Event::default()
        });
    }

    /// A shard sticks in `vic`; at the gun's `stick` they go off together.
    fn stick(&mut self, att: usize, vic: usize, id: u8) {
        let v = &mut self.fighters[vic];
        if !v.alive {
            return;
        }
        v.needles += 1;
        v.needle_t = 0;
        if v.needles < arm(id).stick {
            return;
        }
        v.needles = 0;
        let at = v.body.pos + V3::new(0.0, 1.0, 0.0);
        // The splash first (its Blast event comes before the kill, which
        // the client's rag doll reads), then the one they were in.
        let cause = id as u16;
        self.blast_push(
            at,
            att,
            SUPER_SPLASH,
            SUPER_RADIUS,
            SUPER_FULL,
            SUPER_EDGE,
            1.0,
            cause,
            SUPER_SHIELD_K,
            SUPER_PUSH,
        );
        self.damage_k(att, vic, SUPER_DMG * PT, false, Head::None, cause, SUPER_SHIELD_K);
    }

    /// One tick of a thrown thing under `g`, off what it meets: whether it
    /// touched anything, and whether that was a floor (the map's, a box's
    /// top, a solid's), not a wall.
    fn bounce(&self, p: &mut Projectile, g: f32) -> (bool, bool) {
        self.bounce_at(&mut p.pos, &mut p.vel, g, GREN_BOUNCE, GREN_SLIDE)
    }

    /// [`Self::bounce`] for anything at `pos` moving at `vel`: `bounce` of
    /// the speed into a surface comes back, `slide` of the speed along a
    /// floor is kept.
    fn bounce_at(&self, pos: &mut V3, vel: &mut V3, g: f32, bounce: f32, slide: f32) -> (bool, bool) {
        let mut touched = false;
        let mut ground = false;
        vel.y -= g * DT;
        let mut n = *pos + *vel * DT;
        // Profile solids are met below, along their own normals.
        let floor = self.map.floor_flat(n.x, n.z, 0.0, pos.y + 0.001);
        if n.y < floor {
            touched = true;
            ground = true;
            n.y = floor;
            if self.map.terrain.is_some() && floor == self.map.ground(n.x, n.z) {
                // Off a slope: the part into the ground bounces back, the
                // part along it slides on.
                let gn = self.map.ground_normal(n.x, n.z);
                let into = vel.dot(gn);
                let along = *vel - gn * into;
                *vel = along * slide - gn * (into * bounce);
            } else {
                *vel = V3::new(vel.x * slide, -vel.y * bounce, vel.z * slide);
            }
        }
        // Only what is near the way from `pos` to `n`: a bounce moves `n`
        // back toward `pos` (a box's face, a solid's top or bottom), off a
        // profile's surface by a centimetre, or out through a solid's
        // nearest side, at most as far as it went in, so the footprint of
        // the step, widened by that much and the grid's margin, holds every
        // box and solid any `n` below can be in.
        let reach = (n - *pos).flat().len() + 0.01 + crate::grid::MARGIN;
        let lo = (pos.x.min(n.x) - reach, pos.z.min(n.z) - reach);
        let hi = (pos.x.max(n.x) + reach, pos.z.max(n.z) + reach);
        self.map.each_box_in(lo, hi, |b| {
            if !b.contains(n) {
                return;
            }
            touched = true;
            if pos.x <= b.min.x || pos.x >= b.max.x {
                n.x = if pos.x <= b.min.x {
                    b.min.x - 0.01
                } else {
                    b.max.x + 0.01
                };
                vel.x = -vel.x * bounce;
            } else if pos.z <= b.min.z || pos.z >= b.max.z {
                n.z = if pos.z <= b.min.z {
                    b.min.z - 0.01
                } else {
                    b.max.z + 0.01
                };
                vel.z = -vel.z * bounce;
            } else if pos.y <= b.min.y {
                n.y = b.min.y - 0.01;
                vel.y = -vel.y * bounce;
            }
        });
        self.map.each_solid_in(lo, hi, |s| {
            if s.is_profile() {
                if !s.contains(n) {
                    return;
                }
                touched = true;
                let step = n - *pos;
                let l = step.len();
                let hit = if l > 0.0 {
                    s.ray_hit(*pos, step * (1.0 / l), l)
                } else {
                    None
                };
                match hit {
                    Some((t, piece)) if piece != crate::profile::Piece::Inside => {
                        // Off the surface as it is there: along the part
                        // into it, back out; on ground it can stand on, the
                        // rest slides on as on a slope.
                        let h = *pos + step * (t / l);
                        let nn = s.normal(piece, h);
                        n = h + nn * 0.01;
                        let into = vel.dot(nn);
                        if nn.y >= crate::consts::WALK_NY {
                            ground = true;
                            let along = *vel - nn * into;
                            *vel = along * slide - nn * (into * bounce);
                        } else if into < 0.0 {
                            *vel = *vel - nn * (into * (1.0 + bounce));
                        }
                    }
                    _ => {
                        // It started inside: up out of the top.
                        ground = true;
                        n.y = s.top_at(n.x, n.z) + 0.01;
                        *vel = V3::new(vel.x * slide, -vel.y * bounce, vel.z * slide);
                    }
                }
                return;
            }
            let top = s.top_at(n.x, n.z);
            if !(n.y > s.y0 && n.y < top && s.over(n.x, n.z, 0.0)) {
                return;
            }
            touched = true;
            if pos.y >= s.top_at(pos.x, pos.z) - 0.05 {
                // Onto its top (a slope moves up under a projectile): it
                // skids there as on any floor.
                ground = true;
                n.y = top + 0.01;
                *vel = V3::new(vel.x * slide, -vel.y * bounce, vel.z * slide);
            } else if pos.y <= s.y0 {
                n.y = s.y0 - 0.01;
                vel.y = -vel.y * bounce;
            } else if let Some((x, z, ux, uz)) = s.push(n.x, n.z, 0.01) {
                // Off its side: the part into the face back out.
                n.x = x;
                n.z = z;
                let into = vel.x * ux + vel.z * uz;
                if into < 0.0 {
                    vel.x -= ux * into * (1.0 + bounce);
                    vel.z -= uz * into * (1.0 + bounce);
                }
            }
        });
        *pos = n;
        (touched, ground)
    }

    fn projectiles(&mut self) {
        for i in 0..MAX_PROJ {
            let mut p = self.proj[i];
            if !p.active {
                continue;
            }
            self.flying = i;
            p.age = p.age.saturating_add(1);
            p.ttl = p.ttl.saturating_sub(1);
            match p.kind {
                ProjKind::Frag => {
                    // Its fuse lit on first coming down on a floor.
                    if self.bounce(&mut p, GRAVITY).1 && !p.landed {
                        p.landed = true;
                        p.ttl = p.ttl.min(fuse(p.age, GREN_FUSE_MS, GREN_ARM_MS));
                    }
                    if p.ttl == 0 {
                        self.proj[i].active = false;
                        self.blast_k(
                            p.pos + V3::new(0.0, 0.05, 0.0),
                            p.owner as usize,
                            GREN_DMG,
                            GREN_RADIUS,
                            GREN_FULL,
                            GREN_EDGE,
                            1.0,
                            Cause::Grenade as u16,
                            GREN_SHIELD_K,
                        );
                        continue;
                    }
                }
                ProjKind::Lob => {
                    // Off on a body it meets; else its fuse, lit on first
                    // touching anything.
                    let a = arm(p.arm);
                    let speed = p.vel.len();
                    if speed > 0.0 {
                        let d = p.vel * (1.0 / speed);
                        if let (t, true, Some(Target::Fighter(..) | Target::Vehicle(_) | Target::Minion(_))) =
                            self.flight_hit(&p, d, speed * DT, true)
                        {
                            self.proj[i].active = false;
                            let at = p.pos + d * (t - 0.05).max(0.0);
                            self.impact(&p, at, None);
                            continue;
                        }
                    }
                    if self.bounce(&mut p, GRAVITY * a.gravity).0 && !p.landed {
                        p.landed = true;
                        p.ttl = p.ttl.min(ticks(a.fuse_ms) as u16);
                    }
                    if p.ttl == 0 {
                        self.proj[i].active = false;
                        self.impact(&p, p.pos + V3::new(0.0, 0.05, 0.0), None);
                        continue;
                    }
                }
                ProjKind::Sticky => {
                    if !self.sticky(&mut p) {
                        self.proj[i].active = false;
                        continue;
                    }
                }
                _ => {
                    if !self.fly(&mut p) {
                        self.proj[i].active = false;
                        continue;
                    }
                }
            }
            // Into the void: gone, never going off where nobody stands.
            if p.pos.y < self.map.void {
                self.proj[i].active = false;
                continue;
            }
            p.pos = V3::new(
                crate::movement::quant(p.pos.x),
                crate::movement::quant(p.pos.y),
                crate::movement::quant(p.pos.z),
            );
            p.vel = V3::new(
                crate::movement::quant(p.vel.x),
                crate::movement::quant(p.vel.y),
                crate::movement::quant(p.vel.z),
            );
            self.proj[i] = p;
        }
        self.flying = MAX_PROJ;
    }

    /// A blast of `dmg` at `at`: whole to `full`, then down to `edge` at
    /// `radius` (0 for most; Halo 2's grenades still do 50 there), nothing
    /// past it or through the map.
    #[allow(clippy::too_many_arguments)]
    fn blast(&mut self, at: V3, owner: usize, dmg: i32, radius: f32, full: f32, edge: i32, self_k: f32, cause: u16) {
        self.blast_k(at, owner, dmg, radius, full, edge, self_k, cause, 1.0);
    }

    /// [`Self::blast`] with shields taking `shield_k` of it: a grenade's.
    #[allow(clippy::too_many_arguments)]
    fn blast_k(
        &mut self,
        at: V3,
        owner: usize,
        dmg: i32,
        radius: f32,
        full: f32,
        edge: i32,
        self_k: f32,
        cause: u16,
        shield_k: f32,
    ) {
        self.blast_push(at, owner, dmg, radius, full, edge, self_k, cause, shield_k, BLAST_PUSH);
    }

    /// [`Self::blast_k`] throwing bodies `push` m/s at its middle (a
    /// grenade's or a rocket's [`BLAST_PUSH`]).
    #[allow(clippy::too_many_arguments)]
    fn blast_push(
        &mut self,
        at: V3,
        owner: usize,
        dmg: i32,
        radius: f32,
        full: f32,
        edge: i32,
        self_k: f32,
        cause: u16,
        shield_k: f32,
        push: f32,
    ) {
        let rim = edge as f32 / dmg.max(1) as f32;
        let falloff = |dist: f32| {
            if dist <= full {
                1.0
            } else {
                1.0 - (dist - full) / (radius - full) * (1.0 - rim)
            }
        };
        self.events.push(Event {
            kind: Ev::Blast,
            a: owner as u8,
            c: cause,
            pos: at,
            ..Event::default()
        });
        for q in 0..MAX_FIGHTERS {
            let v = self.fighters[q];
            if !v.active() || self.spared(owner, q) {
                continue;
            }
            let chest = v.body.pos + V3::new(0.0, 0.9, 0.0);
            let d = chest - at;
            let dist = d.len();
            if dist >= radius || !self.map.clear(at, chest) {
                continue;
            }
            let k = falloff(dist);
            let mut pts = (dmg * PT) as f32 * k;
            if q == owner {
                pts *= self_k;
            }
            let away = if dist > 0.0 {
                d * (1.0 / dist)
            } else {
                V3::new(0.0, 1.0, 0.0)
            };
            let b = &mut self.fighters[q].body;
            b.vel = b.vel + away * (push * k);
            if away.y > 0.0 {
                b.grounded = false;
            }
            self.damage_k(owner, q, pts as i32, false, Head::None, cause, shield_k);
        }
        for i in 0..MAX_VEHICLES {
            let v = self.vehicles[i];
            if !v.active || self.spares(owner, &v) {
                continue;
            }
            let mid = v.pos + V3::new(0.0, v.spec().h * 0.5, 0.0);
            let d = mid - at;
            let dist = d.len();
            if dist >= radius || !self.map.clear(at, mid) {
                continue;
            }
            let k = falloff(dist);
            let away = if dist > 0.0 {
                d * (1.0 / dist)
            } else {
                V3::new(0.0, 1.0, 0.0)
            };
            // Thrown, by how big a charge it was (a rocket's whole): along
            // the ground away from it, and up off its wheels. How it turns
            // over in the air is the renderer's (`look/truck.rs`).
            let heft = (dmg as f32 / VEH_LIFT_DMG as f32).min(1.0) * k;
            let veh = &mut self.vehicles[i];
            let flat = V3::new(away.x, 0.0, away.z);
            let up = (veh.vel.y.max(0.0) + VEH_BLAST_LIFT * heft).min(VEH_LIFT_MAX);
            veh.vel = veh.vel + flat * (BLAST_PUSH * VEH_PUSH_K * heft);
            veh.vel.y = up;
            veh.grounded = false;
            self.damage_vehicle(owner, i, ((dmg * PT) as f32 * k) as i32);
        }
        // Minions in it (never its owner's side's, with sides).
        for i in 0..MAX_MINIONS {
            let m = self.minions[i];
            if !m.alive || (self.rules.teams && m.team == self.fighters[owner].team & 1) {
                continue;
            }
            let chest = m.body.pos + V3::new(0.0, 0.9, 0.0);
            let dist = (chest - at).len();
            if dist >= radius || !self.map.clear(at, chest) {
                continue;
            }
            self.hurt_minion(owner as u8, i, ((dmg * PT) as f32 * falloff(dist)) as i32);
        }
        // Guns and grenades on the floor (the blast's own dead's among
        // them) go flying.
        for i in 0..MAX_DROPS {
            let d = self.drops[i];
            if !d.active {
                continue;
            }
            let mid = d.pos + V3::new(0.0, DROP_MID, 0.0);
            let off = mid - at;
            let dist = off.len();
            if dist >= radius || !self.map.clear(at, mid) {
                continue;
            }
            let k = falloff(dist);
            let away = if dist > 0.0 {
                off * (1.0 / dist)
            } else {
                V3::new(0.0, 1.0, 0.0)
            };
            let d = &mut self.drops[i];
            d.vel = d.vel + away * (BLAST_PUSH * DROP_PUSH_K * k) + V3::new(0.0, DROP_LIFT * k, 0.0);
            // Grenades lying in it cook off, a pile of a kind as one.
            let (frags, stickies, pos) = (d.frags > 0, d.stickies > 0, d.pos);
            d.frags = 0;
            d.stickies = 0;
            if d.spent() {
                d.active = false;
            }
            if frags {
                self.cook_off(ProjKind::Frag, pos, owner);
            }
            if stickies {
                self.cook_off(ProjKind::Sticky, pos, owner);
            }
        }
        // Grenades in its reach go off a moment after it, each its own
        // thrower's; one not stuck to anything is thrown by it too.
        for j in 0..MAX_PROJ {
            let g = self.proj[j];
            if !g.active || !matches!(g.kind, ProjKind::Frag | ProjKind::Sticky | ProjKind::Lob) {
                continue;
            }
            let off = g.pos - at;
            let dist = off.len();
            if dist >= radius || !self.map.clear(at, g.pos) {
                continue;
            }
            let away = if dist > 0.0 {
                off * (1.0 / dist)
            } else {
                V3::new(0.0, 1.0, 0.0)
            };
            let g = &mut self.proj[j];
            g.ttl = g.ttl.min(ticks(GREN_CHAIN_MS) as u16);
            if !(g.kind == ProjKind::Sticky && g.landed) {
                g.vel = g.vel + away * (BLAST_PUSH * falloff(dist));
            }
        }
    }

    /// A grenade going off where it lies, `owner`'s doing.
    fn cook_off(&mut self, kind: ProjKind, pos: V3, owner: usize) {
        // A full pool with no shard or bolt to give leaves it unlit.
        self.fill(Projectile {
            active: true,
            kind,
            owner: owner as u8,
            pos: pos + V3::new(0.0, DROP_MID, 0.0),
            ttl: ticks(GREN_CHAIN_MS) as u16,
            target: NO_TARGET,
            landed: true,
            ..Projectile::default()
        });
    }

    /// Drops in the air: a tick of each under gravity, off the floors and
    /// walls as a frag goes, until one lies still on a floor. Kept on the
    /// map's floor plan; one that falls out of the world is gone.
    fn fly_drops(&mut self) {
        for i in 0..MAX_DROPS {
            let mut d = self.drops[i];
            if !d.active || d.vel == V3::ZERO {
                continue;
            }
            let (_, ground) = self.bounce_at(&mut d.pos, &mut d.vel, GRAVITY, DROP_BOUNCE, DROP_SLIDE);
            if ground {
                let flat = d.vel.flat();
                let speed = flat.len();
                let k = if speed > DROP_GRIP * DT {
                    1.0 - DROP_GRIP * DT / speed
                } else {
                    0.0
                };
                d.vel = V3::new(d.vel.x * k, d.vel.y, d.vel.z * k);
            }
            let (x, z) = (
                d.pos.x.clamp(self.map.lo.0, self.map.hi.0),
                d.pos.z.clamp(self.map.lo.1, self.map.hi.1),
            );
            if x != d.pos.x {
                d.vel.x = 0.0;
            }
            if z != d.pos.z {
                d.vel.z = 0.0;
            }
            d.pos.x = x;
            d.pos.z = z;
            if ground && d.vel.len() < DROP_SETTLE {
                d.vel = V3::ZERO;
                d.pos = V3::new(
                    crate::movement::quant(d.pos.x),
                    crate::movement::quant(d.pos.y),
                    crate::movement::quant(d.pos.z),
                );
            }
            if d.pos.y < DROP_LOST_Y.max(self.map.void) {
                d.active = false;
            }
            self.drops[i] = d;
        }
    }

    /// `att` hurts vehicle `i` for `pts`; at nothing left it blows up.
    fn damage_vehicle(&mut self, att: usize, i: usize, pts: i32) {
        let v = &mut self.vehicles[i];
        if !v.active || pts <= 0 {
            return;
        }
        v.health -= pts;
        let pos = v.pos;
        let dead = v.health <= 0;
        self.events.push(Event {
            kind: Ev::VehicleHit,
            a: att as u8,
            part: i as u8,
            c: hp(pts),
            pos,
            ..Event::default()
        });
        if dead {
            self.wreck(i, att);
        }
    }

    /// Vehicle `i` blows up, `att`'s doing: whoever rides in it dies, a
    /// blast around it, back at its spawn after the map says.
    fn wreck(&mut self, i: usize, att: usize) {
        let v = self.lose_vehicle(i, att as u8);
        for &x in &v.seats {
            if x != 0 {
                let q = x as usize - 1;
                if self.fighters[q].alive {
                    self.kill(att, q, Cause::Wreck as u16, false);
                }
            }
        }
        self.blast(
            v.pos + V3::new(0.0, 0.8, 0.0),
            att,
            WRECK_DMG,
            WRECK_RADIUS,
            WRECK_FULL,
            0,
            1.0,
            Cause::Wreck as u16,
        );
    }

    /// Vehicle `i` is gone (`by`'s doing, or [`NO_WINNER`]'s: nobody's):
    /// everyone out of it, the Wreck, and its countdown to coming back at
    /// its spawn after the map says. What it was, riders and all.
    fn lose_vehicle(&mut self, i: usize, by: u8) -> Vehicle {
        let v = self.vehicles[i];
        for &x in &v.seats {
            let q = (x as usize).wrapping_sub(1);
            if x != 0 && self.fighters[q].riding().is_some_and(|(r, _)| r == i) {
                self.leave_vehicle(q);
            }
        }
        let back = self.map.vehicles.get(v.home as usize).map_or(30_000, |d| d.respawn_ms);
        self.vehicles[i] = Vehicle {
            active: false,
            respawn: ticks(back).max(1),
            home: v.home,
            pos: v.pos,
            yaw: v.yaw,
            kind: v.kind,
            ..Vehicle::default()
        };
        self.events.push(Event {
            kind: Ev::Wreck,
            a: by,
            part: i as u8,
            pos: v.pos,
            ..Event::default()
        });
        v
    }

    /// A destroyed vehicle counts down to coming back at its spawn.
    fn vehicle_back(&mut self, i: usize) {
        let v = &mut self.vehicles[i];
        if v.active || v.respawn == 0 {
            return;
        }
        v.respawn -= 1;
        if v.respawn == 0 {
            if let Some(d) = self.map.vehicles.get(v.home as usize) {
                *v = Vehicle::new_kind(d.pos, d.yaw, v.home, d.turret, d.kind);
            }
        }
    }

    /// USE: out of the vehicle `s` rides, or into the nearest in reach
    /// with a seat free (the driver's first). Whether it did either.
    fn use_vehicle(&mut self, s: usize) -> bool {
        if let Some((i, seat)) = self.fighters[s].riding() {
            // With no room anywhere round it, they stay in their seat.
            if let Some((at, vel, grounded)) = self.way_out(i, seat) {
                self.leave_vehicle(s);
                let b = &mut self.fighters[s].body;
                b.pos = at;
                b.vel = vel;
                b.grounded = grounded;
            }
            return true;
        }
        let at = self.fighters[s].body.pos;
        // A flag carrier rides, never drives (Halo 3's): only a free
        // passenger seat will do.
        let carrier = self.fighters[s].flag;
        let mut best: Option<(usize, usize)> = None;
        let mut near = ENTER_R;
        for (i, v) in self.vehicles.iter().enumerate() {
            let d = (v.pos - at).flat().len();
            let seat = crate::vehicle::boards(v.kind, v.turret, v.seats, (at - v.pos).dot(v.axes().0), carrier);
            let reached = v.active && d < near && crate::vehicle::in_reach(&self.map, v.kind, v.pos, at);
            if let (true, Some(seat)) = (reached, seat) {
                near = d;
                best = Some((i, seat));
            }
        }
        let Some((i, seat)) = best else {
            return false;
        };
        self.vehicles[i].seats[seat] = s as u8 + 1;
        let f = &mut self.fighters[s];
        f.ride = Fighter::ride_of(i, seat);
        f.reload = 0;
        f.burst_left = 0;
        f.body = self.vehicles[i].seat_body(seat);
        self.events.push(Event {
            kind: Ev::Ride,
            a: s as u8,
            b: seat as u8,
            part: i as u8,
            pos: self.vehicles[i].pos,
            ..Event::default()
        });
        true
    }

    /// Where whoever gets out of `seat` of vehicle `i` is put (their feet,
    /// how they move, whether they stand): beside it on their own side (the
    /// wheel's is the left, the bed's the tail), else wherever round it
    /// there is room, else on top of it. A level place before a drop: over
    /// one they fall from the hull's height, as they do out of a flier in
    /// the air. None: there is no room.
    ///
    /// Room is where a body fits, clear of every hull, with no wall between
    /// it and the vehicle ([`crate::vehicle::open_to`]). They used to be put
    /// on their own side whatever was there: inside a wall, where nothing
    /// could hit them and their grenades still flew out.
    fn way_out(&self, i: usize, seat: usize) -> Option<(V3, V3, bool)> {
        let v = &self.vehicles[i];
        let sp = v.spec();
        let (f, r) = v.axes();
        let (off, right, ahead) = (f * sp.hull_off, r * (sp.half_w + EXIT_GAP), f * (sp.half_l + EXIT_GAP));
        let (left, back) = (right * -1.0, ahead * -1.0);
        let round = if seat == DRIVER {
            [
                left,
                left + off,
                left - off,
                right,
                right + off,
                right - off,
                back,
                ahead,
            ]
        } else {
            [
                back,
                left - off,
                right - off,
                left,
                right,
                left + off,
                right + off,
                ahead,
            ]
        };
        use crate::movement::{quant, quant_down, quant_up};
        let room = |at: V3| {
            !self.map.occupied(at.x, at.z, BODY_R, at.y, at.y + BODY_H)
                && crate::vehicle::open_to(&self.map, v.kind, v.pos, at)
                && !self.vehicles.iter().any(|o| o.active && o.touches(at, BODY_R, BODY_H))
        };
        let aloft = v.kind == crate::vehicle::FLIER && !v.grounded;
        for drop in [false, true] {
            for d in round {
                let (x, z) = self.map.inside(v.pos.x + d.x, v.pos.z + d.z, BODY_R);
                let floor = self.map.floor(x, z, BODY_R, v.pos.y + EXIT_STEP);
                let falls = aloft || floor < v.pos.y - EXIT_STEP;
                if falls != drop || floor > v.pos.y + EXIT_STEP {
                    continue;
                }
                // Standing, on the floor; falling, from the hull's height, or
                // as near it as a head fits under what is over it.
                let mut y = quant_up(floor);
                if falls {
                    let over = self.map.ceiling(x, z, BODY_R, v.pos.y.max(floor));
                    y = y.max(quant_down(v.pos.y.min(over - BODY_H)));
                }
                let at = V3::new(quant(x), y, quant(z));
                if room(at) {
                    // Out of the air they keep the hull's way, and of its
                    // climb what ends under its ceiling: a boost up a cliff
                    // threw its pilot over the top, out of everybody's reach.
                    let climb = (2.0 * GRAVITY * (v.ceiling(&self.map) - at.y).max(0.0)).sqrt();
                    let way = V3::new(v.vel.x, v.vel.y.min(quant_down(climb)), v.vel.z);
                    return Some((at, if aloft { way } else { V3::ZERO }, !falls));
                }
            }
        }
        let top = V3::new(v.pos.x, crate::contact::top(v), v.pos.z);
        (!aloft && room(top)).then_some((top, V3::ZERO, true))
    }

    /// `s` is no longer in its vehicle (if any); where it stands is the
    /// caller's.
    fn leave_vehicle(&mut self, s: usize) {
        if let Some((i, seat)) = self.fighters[s].riding() {
            self.vehicles[i].seats[seat] = 0;
            self.fighters[s].ride = 0;
            self.events.push(Event {
                kind: Ev::Ride,
                a: s as u8,
                b: seat as u8,
                c: 1,
                part: i as u8,
                pos: self.vehicles[i].pos,
                ..Event::default()
            });
        }
    }

    /// On a map with a void: `att` hurt (or threw) `vic`, so a fall soon
    /// after is `att`'s kill ([`FALL_CREDIT_MS`]).
    fn mark_hurt(&mut self, att: usize, vic: usize) {
        if self.map.void > f32::NEG_INFINITY && att != vic && att < MAX_FIGHTERS {
            let v = &mut self.fighters[vic];
            v.hurt_by = att as u8 + 1;
            v.hurt_t = ticks(FALL_CREDIT_MS) as u16;
        }
    }

    /// The void: a fighter whose feet are under it has fallen to its death,
    /// the kill of whoever last hurt it if that was within
    /// [`FALL_CREDIT_MS`] on its feet (and they're still here), else its
    /// own; a vehicle under it is lost (its riders fell first), a Wreck by
    /// nobody, back at its spawn after the map says. The credit's clock
    /// runs here too, on the ground only.
    fn falls(&mut self) {
        let void = self.map.void;
        if void == f32::NEG_INFINITY {
            return;
        }
        for s in 0..MAX_FIGHTERS {
            let f = &mut self.fighters[s];
            if !f.active() {
                continue;
            }
            if f.body.pos.y >= void {
                if f.body.grounded && f.hurt_by != 0 {
                    f.hurt_t = f.hurt_t.saturating_sub(1);
                    if f.hurt_t == 0 {
                        f.hurt_by = 0;
                    }
                }
                continue;
            }
            let by = f.hurt_by as usize;
            let att = if by != 0 && self.fighters[by - 1].seated {
                by - 1
            } else {
                s
            };
            self.kill(att, s, Cause::Fall as u16, false);
        }
        for i in 0..MAX_VEHICLES {
            let v = self.vehicles[i];
            if v.active && v.pos.y < void {
                self.lose_vehicle(i, NO_WINNER);
            }
        }
    }

    /// What the contact step's crashes deal (`Scene::crash`): each hull's
    /// worst, by the other's driver (else its own), unless a teammate of
    /// theirs rides it.
    fn crash_damage(&mut self, crash: &Crashes) {
        for (i, &(pts, by)) in crash.iter().enumerate() {
            let Some(att) = by else {
                continue;
            };
            if pts > 0 && !self.spares(att, &self.vehicles[i]) {
                self.damage_vehicle(att, i, pts);
            }
        }
    }

    fn damage(&mut self, att: usize, vic: usize, pts: i32, head: bool, rule: Head, cause: u16) {
        self.damage_k(att, vic, pts, head, rule, cause, 1.0);
    }

    /// [`Self::damage`] with the shields taking `pts × shield_k`; what gets
    /// past them reaches health as itself.
    #[allow(clippy::too_many_arguments)]
    fn damage_k(&mut self, att: usize, vic: usize, pts: i32, head: bool, rule: Head, cause: u16, shield_k: f32) {
        if !self.fighters[vic].alive || pts <= 0 {
            return;
        }
        self.mark_hurt(att, vic);
        let v = &mut self.fighters[vic];
        v.since_hit = 0;
        if v.camo > 0 {
            v.flare = ticks(CAMO_FLARE_MS) as u16;
        }
        let lethal = head && (rule == Head::Always || (rule == Head::Unshielded && v.shield == 0));
        let part = if lethal {
            v.shield = 0;
            v.health = 0;
            2
        } else {
            let on_shield = if shield_k == 1.0 {
                pts
            } else {
                (pts as f32 * shield_k) as i32
            };
            let soak = on_shield.min(v.shield);
            // The share of `pts` the shields used up.
            let used = if on_shield > 0 {
                (soak as i64 * pts as i64 / on_shield as i64) as i32
            } else {
                0
            };
            v.shield -= soak;
            v.health -= pts - used;
            match (head, pts > used) {
                (true, true) => 2,
                (false, true) => 1,
                // A head hit the shields took whole: told apart from a body
                // hit for the server's aim review (room/src/watch.rs).
                (true, false) => 3,
                (false, false) => 0,
            }
        };
        let dead = v.health <= 0;
        self.events.push(Event {
            kind: Ev::Hit,
            a: att as u8,
            b: vic as u8,
            part,
            c: hp(pts),
            pos: v.body.pos,
            ..Event::default()
        });
        if dead {
            self.kill(att, vic, cause, part == 2);
        }
    }

    /// `att` killed `vic` with `cause`; `head`: the blow was to the head.
    fn kill(&mut self, att: usize, vic: usize, cause: u16, head: bool) {
        // On foot and not gone into the void (that, its player saw coming):
        // what it fires before it can know, it fired alive.
        if self.fighters[vic].ride == 0 && cause != crate::events::Cause::Fall as u16 {
            self.ghosts[vic] = Some((self.tick, self.fighters[vic]));
        }
        // Run down by a hull nobody drove: nobody's kill, and no suicide
        // either (Halo's "killed by the Guardians").
        let nobody = att == vic && cause == crate::events::Cause::Splatter as u16;
        self.leave_vehicle(vic);
        // Off the map, the flag goes home; otherwise it falls with them.
        self.drop_flag(vic, cause == crate::events::Cause::Fall as u16, false);
        if self.cards_on() && att != vic && att < MAX_FIGHTERS && !self.mate(att, vic) {
            self.merit[att] = self.merit[att].saturating_add(MERIT_KILL);
        }
        let respawn = self.respawn_ticks();
        let v = &mut self.fighters[vic];
        v.alive = false;
        v.health = 0;
        v.shield = 0;
        v.charging = false;
        v.camo = 0;
        v.flare = 0;
        v.unhook();
        // What they held leaves their hands with some of how they moved.
        let toss = v.body.vel * DROP_CARRY + V3::new(0.0, DROP_TOSS, 0.0);
        v.body.vel = V3::ZERO;
        v.needles = 0;
        v.respawn = respawn;
        v.deaths += 1;
        let vteam = v.team;
        let pos = v.body.pos;
        // What they held falls where they fell (Gun Game's ladder guns
        // aren't for the taking).
        let (hand, left, frags, stickies) = (*v.gun(), v.left, v.grenades, v.stickies);
        // Fallen into the void, what they held went with them.
        if !self.rules.gun_game && pos.y >= self.map.void {
            self.spill(hand, 0, 0, pos, toss);
            self.spill(left, 0, 0, pos + V3::new(DROP_APART, 0.0, 0.0), toss);
            self.spill(
                Gun::default(),
                frags,
                stickies,
                pos + V3::new(0.0, 0.0, DROP_APART),
                toss,
            );
        }
        let k = &mut self.fighters[att];
        let own = att == vic || (self.rules.teams && k.team == vteam);
        let side = if self.rules.teams { k.team as usize & 1 } else { att };
        let gun_game = self.rules.gun_game;
        if self.rules.objective() {
            // Captures (or generators) score; a kill only counts for the
            // fighter.
            if !own {
                k.kills += 1;
                k.grenades = (k.grenades + 1).min(GREN_MAX);
            }
        } else if own {
            if !nobody {
                // A rung is never lost below the first.
                self.score[side] -= 1;
                if gun_game {
                    self.score[side] = self.score[side].max(0);
                }
            }
        } else {
            k.kills += 1;
            k.grenades = (k.grenades + 1).min(GREN_MAX);
            self.score[side] += 1;
            if gun_game && k.alive && self.score[side] < self.rules.score_limit {
                // Up a rung, at once: the new gun full and in hand.
                k.guns = [Gun::full(Rules::rung(self.score[side])), Gun::default()];
                k.drop_left();
                k.cur = 0;
                k.reload = 0;
                k.burst_left = 0;
                k.refire = k.refire.max(ticks(crate::arms::SWAP_MS) as u16);
            }
        }
        self.events.push(Event {
            kind: Ev::Kill,
            a: att as u8,
            b: vic as u8,
            part: if head { 2 } else { 0 },
            c: cause,
            pos,
            ..Event::default()
        });
    }

    /// Capture the Flag's tick: carried flags follow their carriers (in a
    /// passenger seat too) and score at home; a tossed flag flies till it
    /// lands; a flag on the floor goes home on its clock.
    fn flags_tick(&mut self) {
        let Some(bases) = self.map.flags.filter(|_| self.rules.ctf && self.rules.teams) else {
            return;
        };
        for t in 0..2 {
            let fl = self.flags[t];
            match fl.state {
                FLAG_HELD => {
                    let c = fl.carrier as usize;
                    let at = self.fighters[c].body.pos;
                    self.flags[t].pos = at;
                    let own = t ^ 1;
                    // Riding, the hull on the base's ring is the carrier there.
                    let there = touches(at, bases[own])
                        || self.fighters[c]
                            .riding()
                            .is_some_and(|(i, _)| self.vehicles[i].touches(bases[own], 0.0, FLAG_RISE));
                    if self.flags[own].state == FLAG_HOME && there {
                        self.fighters[c].flag = false;
                        self.flags[t] = Flag {
                            pos: bases[t],
                            ..Flag::default()
                        };
                        self.flag_event(3, c as u8, t, bases[own]);
                        self.score[own] += 1;
                    }
                }
                FLAG_DOWN => {
                    if fl.flying {
                        self.fly_flag(t);
                    }
                    let fl = self.flags[t];
                    // Out of the world, home.
                    if fl.pos.y < self.map.void {
                        self.flag_home(t, NO_WINNER);
                        continue;
                    }
                    let left = fl.home_in.saturating_sub(1);
                    self.flags[t].home_in = left;
                    if left == 0 {
                        self.flag_home(t, NO_WINNER);
                    }
                }
                _ => {}
            }
        }
    }

    /// One tick of tossed flag `t`'s flight: it falls, stops at a wall and
    /// lands on the floor.
    fn fly_flag(&mut self, t: usize) {
        let fl = self.flags[t];
        let mut vel = fl.vel;
        vel.y -= GRAVITY * DT;
        let flat = V3::new(vel.x, 0.0, vel.z);
        let run = flat.len() * DT;
        let mut at = fl.pos;
        if run > 0.0 {
            let dir = flat * (1.0 / flat.len());
            let lift = V3::new(0.0, 0.3, 0.0);
            let room = self.map.ray(at + lift, dir, run + 0.2) - 0.2;
            if room < run {
                // A wall: it drops down it.
                at = at + dir * room.max(0.0);
                vel.x = 0.0;
                vel.z = 0.0;
            } else {
                at = at + dir * run;
            }
        }
        at.x = at.x.clamp(self.map.lo.0, self.map.hi.0);
        at.z = at.z.clamp(self.map.lo.1, self.map.hi.1);
        let floor = self.map.floor(at.x, at.z, 0.2, at.y.max(fl.pos.y) + 0.1);
        at.y += vel.y * DT;
        let f = &mut self.flags[t];
        if at.y <= floor {
            at.y = floor;
            f.flying = false;
            f.vel = V3::ZERO;
        } else {
            f.vel = vel;
        }
        f.pos = at;
    }

    /// Seat `s` takes a flag in reach with USE: the enemy's, on foot, with
    /// no flag already and the flag not in the air. Taken or not.
    fn take_flag(&mut self, s: usize) -> bool {
        if !self.rules.ctf || !self.rules.teams || self.map.flags.is_none() {
            return false;
        }
        let f = self.fighters[s];
        if !f.active() || f.flag || f.riding().is_some() {
            return false;
        }
        let t = (f.team as usize & 1) ^ 1;
        let fl = self.flags[t];
        if fl.state == FLAG_HELD || fl.flying || !touches(f.body.pos, fl.pos) {
            return false;
        }
        self.fighters[s].flag = true;
        self.flags[t] = Flag {
            state: FLAG_HELD,
            carrier: s as u8,
            pos: f.body.pos,
            ..Flag::default()
        };
        self.flag_event(0, s as u8, t, fl.pos);
        true
    }

    /// Seat `s` lets go of the flag it carries, if any: home if `home`,
    /// tossed ahead if `toss`, else falling from where they are.
    fn drop_flag(&mut self, s: usize, home: bool, toss: bool) {
        if !self.fighters[s].flag {
            return;
        }
        self.fighters[s].flag = false;
        let Some(t) = (0..2).find(|&t| self.flags[t].state == FLAG_HELD && self.flags[t].carrier as usize == s) else {
            return;
        };
        if home {
            self.flag_home(t, NO_WINNER);
            return;
        }
        let f = &self.fighters[s];
        let at = f.body.pos;
        let vel = if toss {
            let (sy, cy) = crate::geom::yaw_sincos(f.yaw);
            let mut v = V3::new(cy * FLAG_TOSS, FLAG_TOSS_UP, sy * FLAG_TOSS);
            // On top of how they move (or the vehicle they ride).
            let carry = match f.riding() {
                Some((i, _)) => self.vehicles[i].vel,
                None => f.body.vel,
            };
            v = v + V3::new(carry.x, carry.y.max(0.0), carry.z);
            v
        } else {
            V3::ZERO
        };
        self.flags[t] = Flag {
            state: FLAG_DOWN,
            pos: at,
            home_in: ticks(self.rules.flag_reset_ms()),
            flying: true,
            vel,
            ..Flag::default()
        };
        // Lying on the floor already (it was dropped standing), it is down.
        self.fly_flag(t);
        self.flag_event(1, s as u8, t, at);
    }

    /// Clock run out: a flag is away from home, so it is sudden death.
    fn flag_out(&self) -> bool {
        self.rules.ctf && self.map.flags.is_some() && self.flags.iter().any(|f| f.state != FLAG_HOME)
    }

    /// Flag `t` goes home: returned by seat `by`, or by its clock
    /// ([`NO_WINNER`]).
    fn flag_home(&mut self, t: usize, by: u8) {
        let Some(bases) = self.map.flags else {
            return;
        };
        let at = self.flags[t].pos;
        self.flags[t] = Flag {
            pos: bases[t],
            ..Flag::default()
        };
        self.flag_event(2, by, t, at);
    }

    /// Siege is played here: the mode, sides and a map with nodes.
    fn siege_on(&self) -> bool {
        self.rules.siege && self.rules.teams && self.map.siege.is_some()
    }

    /// Siege's cards are dealt here (docs/DESIGN.md §18, phase 1).
    pub fn cards_on(&self) -> bool {
        self.siege_on()
    }

    /// How long one killed now is down: the mode's
    /// ([`Rules::respawn_ms`]); in Siege, longer as the match goes on (a
    /// second more each `SIEGE_RESPAWN_STEP_MS` played, to
    /// `SIEGE_RESPAWN_MAX_MS`), and longest in sudden death, so a late
    /// push can be answered.
    pub fn respawn_ticks(&self) -> u16 {
        let base = self.rules.respawn_ms();
        if !self.siege_on() {
            return ticks(base) as u16;
        }
        let played = ticks(self.rules.time_limit_ms).saturating_sub(self.clock) + self.overtime;
        let steps = played / ticks(SIEGE_RESPAWN_STEP_MS);
        let ms = if self.overtime > 0 {
            SIEGE_RESPAWN_MAX_MS
        } else {
            (base + steps * 1000).min(SIEGE_RESPAWN_MAX_MS)
        };
        ticks(ms) as u16
    }

    /// Seat `s`'s cards played this tick (`played`, a bit a hand; the
    /// grapple and the leap have moved it already, the rest are done here),
    /// each told as it is (`Ev::Card`), and an offer's pick (`pick`, a bit
    /// each for its first and second card).
    fn cards_play(&mut self, s: usize, played: u8, pick: u8) {
        if !self.cards_on() {
            return;
        }
        let f = self.fighters[s];
        if pick != 0 && f.offer_left > 0 && f.seated {
            let k = if pick & 1 != 0 { 0 } else { 1 };
            self.take_card(s, f.offer[k]);
        }
        for k in 0..2 {
            if played & (1 << k) == 0 || !self.fighters[s].active() {
                continue;
            }
            let c = f.cards[k];
            let mut told = Event {
                kind: Ev::Card,
                a: s as u8,
                b: NO_WINNER,
                c: c as u16,
                pos: self.fighters[s].body.pos,
                end: self.fighters[s].body.pos,
                ..Event::default()
            };
            match c {
                // Played out of a lunge, it is where the hook or the leap
                // takes it, not at its target still. (One that bit at arm's
                // length has let go already.)
                crate::card::GRAPPLE | crate::card::LEAP => {
                    let f = &mut self.fighters[s];
                    f.unlunge();
                    if f.hooked > 0 {
                        told.end = f.hook;
                    }
                }
                crate::card::REWIND => {
                    if !self.rewind_to(s) {
                        // Nowhere to go back to: the card waits for none.
                        self.fighters[s].card_cool[k] = 0;
                        continue;
                    }
                    self.events.push(told);
                    let at = self.fighters[s].body.pos;
                    told = Event {
                        part: 2,
                        pos: at,
                        end: at,
                        ..told
                    };
                }
                crate::card::SHOCK => self.shock(s),
                crate::card::CLOAK => {
                    let f = &mut self.fighters[s];
                    f.camo = f.camo.max(ticks(CLOAK_MS) as u16);
                    f.flare = 0;
                }
                crate::card::BIRD => {
                    let eye = f.eye();
                    let dir = aim_dir(f.yaw, f.pitch);
                    let made = self.launch(
                        Projectile {
                            kind: ProjKind::Bird,
                            arm: crate::arms::NONE,
                            target: NO_TARGET,
                            pos: eye + dir * 0.6,
                            vel: dir * BIRD_SPEED,
                            ttl: ticks(BIRD_MS) as u16,
                            ..Projectile::default()
                        },
                        s,
                    );
                    if !made {
                        self.fighters[s].card_cool[k] = 0;
                        continue;
                    }
                }
                _ => {}
            }
            self.events.push(told);
        }
    }

    /// Seat `s`'s shock: every enemy on foot in reach and clear line (and
    /// every minion of theirs) thrown away from it and up, out of a lunge
    /// too, hurting nobody.
    /// Whoever stands on the same spot goes the way `s` faces; whoever it
    /// throws off the map is `s`'s kill, as by a blast.
    fn shock(&mut self, s: usize) {
        let me = self.fighters[s];
        let mid = V3::new(0.0, 0.9, 0.0);
        let (sn, cs) = crate::geom::yaw_sincos(me.yaw);
        let thrown = |map: &Map, body: &crate::movement::Body| -> Option<V3> {
            let d = body.pos - me.body.pos;
            if d.len() >= SHOCK_RADIUS || !map.clear(me.body.pos + mid, body.pos + mid) {
                return None;
            }
            let flat = d.flat();
            let n = flat.len();
            let away = if n > 0.05 {
                flat * (1.0 / n)
            } else {
                V3::new(cs, 0.0, sn)
            };
            // On the wire's grid, as every speed told.
            let v = away * SHOCK_PUSH;
            let q = crate::movement::quant;
            Some(V3::new(q(v.x), q(SHOCK_UP), q(v.z)))
        };
        for q in 0..MAX_FIGHTERS {
            let f = self.fighters[q];
            if q == s || !f.active() || f.riding().is_some() || self.mate(s, q) {
                continue;
            }
            if let Some(v) = thrown(&self.map, &f.body) {
                let f = &mut self.fighters[q];
                f.body.vel = v;
                f.body.grounded = false;
                f.unhook();
                f.unlunge();
                f.hurt_by = s as u8 + 1;
                f.hurt_t = ticks(FALL_CREDIT_MS) as u16;
            }
        }
        for m in self.minions.iter_mut() {
            if !m.alive || (self.rules.teams && m.team == me.team & 1) {
                continue;
            }
            if let Some(v) = thrown(&self.map, &m.body) {
                m.body.vel = v;
                m.body.grounded = false;
            }
        }
    }

    /// Seat `s` takes `card` from its offer: into an empty hand, else in
    /// place of the one held longer (the first; the second moves up). The
    /// offer closes.
    fn take_card(&mut self, s: usize, card: u8) {
        let f = &mut self.fighters[s];
        f.offer = [crate::card::NONE; 2];
        f.offer_left = 0;
        if card == crate::card::NONE || f.cards.contains(&card) {
            return;
        }
        match f.cards.iter().position(|&c| c == crate::card::NONE) {
            Some(k) => {
                f.cards[k] = card;
                f.card_cool[k] = 0;
            }
            None => {
                f.cards = [f.cards[1], card];
                f.card_cool = [f.card_cool[1], 0];
            }
        }
    }

    /// Seat `s` back where it stood `REWIND_MS` ago in this life (its
    /// oldest place kept, if it has lived less), its shields and health
    /// what they were then if more. Whether there was anywhere to go.
    fn rewind_to(&mut self, s: usize) -> bool {
        let from = self.tick.saturating_sub(ticks(REWIND_MS)).max(self.born[s]);
        let mut best: Option<(u32, V3, i32, i32)> = None;
        for &k in self.kept[s].iter() {
            if k.0 >= from && k.0 != 0 && best.is_none_or(|b| k.0 < b.0) {
                best = Some(k);
            }
        }
        let Some((_, at, shield, health)) = best else {
            return false;
        };
        let f = &mut self.fighters[s];
        f.body.pos = at;
        f.body.vel = V3::ZERO;
        f.body.grounded = false;
        f.unhook();
        f.unlunge();
        f.shield = f.shield.max(shield);
        f.health = f.health.max(health);
        self.jumped[s] = self.tick;
        true
    }

    /// Where a frost bird turns (its holder alive), at `BIRD_TURN`: onto
    /// its holder's line of sight, at `BIRD_LEAD` past how far it is from
    /// the eye (never past what the aim meets), so it flies down whatever
    /// its holder looks at. None: it flies on.
    fn bird_steer(&self, p: &Projectile) -> Option<(V3, f32)> {
        let f = &self.fighters[p.owner as usize];
        if !f.active() {
            return None;
        }
        let eye = f.eye();
        let dir = aim_dir(f.yaw, f.pitch);
        let meets = self.map.ray(eye, dir, BIRD_STEER_RANGE);
        let t = ((p.pos - eye).len() + BIRD_LEAD).min(meets);
        Some((eye + dir * t, BIRD_TURN))
    }

    /// Siege's cards' tick: each offer runs down; where everyone stands is
    /// kept for the rewind; overloading an enemy ring earns, and so does
    /// standing in one both sides are in; and whoever has earned an offer,
    /// with none open, is dealt one, dead or alive: two cards from the deck
    /// it doesn't hold, keyed by the salt (nothing a client could know
    /// before).
    fn cards_tick(&mut self) {
        if !self.cards_on() || self.phase != Phase::Playing {
            return;
        }
        let keep = self.tick.is_multiple_of(ticks(REWIND_EVERY_MS));
        let slot = (self.tick / ticks(REWIND_EVERY_MS)) as usize % REWIND_KEPT;
        let rings = self.map.siege;
        for s in 0..MAX_FIGHTERS {
            let f = self.fighters[s];
            if !f.seated {
                continue;
            }
            if f.offer_left > 0 {
                let f = &mut self.fighters[s];
                f.offer_left -= 1;
                if f.offer_left == 0 {
                    f.offer = [crate::card::NONE; 2];
                }
            }
            if keep && f.active() && f.riding().is_none() {
                self.kept[s][slot] = (self.tick, f.body.pos, f.shield, f.health);
            }
            if let Some(at) = rings {
                if self.contends(&f, &at) {
                    self.ring_t[s] += 1;
                    if self.ring_t[s] as u32 >= ticks(MERIT_RING_MS) {
                        self.ring_t[s] = 0;
                        self.merit[s] = self.merit[s].saturating_add(1);
                    }
                }
            }
            if self.merit[s] >= OFFER_MERIT && self.fighters[s].offer_left == 0 {
                self.merit[s] -= OFFER_MERIT;
                let held = self.fighters[s].cards;
                let h = sip24(
                    self.salt.0,
                    self.salt.1,
                    (0x0FFE_u64 << 40) | ((s as u64) << 32) | self.tick as u64,
                    0,
                );
                let a = crate::card::deal(h as u32, [held[0], held[1], crate::card::NONE]);
                let b = crate::card::deal((h >> 32) as u32, [held[0], held[1], a]);
                let f = &mut self.fighters[s];
                f.offer = [a, b];
                f.offer_left = if a == crate::card::NONE {
                    0
                } else {
                    crate::card::offer_ticks(held) as u16
                };
            }
        }
    }

    /// Whether `f` is on foot in a ring that is being fought for: an enemy's
    /// it is overloading, or either side's with both in it.
    pub fn contends(&self, f: &Fighter, at: &[V3; SIEGE_NODES]) -> bool {
        f.active()
            && f.riding().is_none()
            && (0..SIEGE_NODES).any(|n| {
                let theirs = Self::node_side(n) != f.team as usize & 1;
                !self.nodes[n].broken
                    && (self.nodes[n].held == NODE_CONTESTED || theirs && self.nodes[n].held == NODE_RISING)
                    && in_ring(f.body.pos, at[n])
            })
    }

    /// Ticks of one enemy's overload that break node `n`.
    pub fn node_full(n: usize) -> u32 {
        if Self::is_core(n) {
            ticks(CORE_OVERLOAD_MS)
        } else {
            ticks(GEN_OVERLOAD_MS)
        }
    }

    /// Whether node `n` is a core (else a generator).
    pub fn is_core(n: usize) -> bool {
        n % (SIEGE_GENS + 1) == SIEGE_GENS
    }

    /// The side node `n` belongs to: 0 red, 1 blue.
    pub fn node_side(n: usize) -> usize {
        n / (SIEGE_GENS + 1)
    }

    /// Whether side `side`'s core can be overloaded: its shield is down,
    /// every generator of its side broken, or it is sudden death.
    pub fn core_open(&self, side: usize) -> bool {
        let first = side * (SIEGE_GENS + 1);
        self.overtime > 0 || self.nodes[first..first + SIEGE_GENS].iter().all(|n| n.broken)
    }

    /// Siege's tick: each node's ring, on foot and alive, counted by side;
    /// enemies alone climb its overload, defenders alone wind it back, both
    /// hold it. A generator overloaded breaks for good and scores; the core,
    /// once open, breaks and wins.
    fn nodes_tick(&mut self) {
        let Some(at) = self.map.siege.filter(|_| self.siege_on()) else {
            return;
        };
        let mut rose = [false; 2];
        for (n, &ring) in at.iter().enumerate() {
            if self.nodes[n].broken {
                continue;
            }
            let side = Self::node_side(n);
            if Self::is_core(n) && !self.core_open(side) {
                self.nodes[n].held = NODE_QUIET;
                continue;
            }
            let (mut ours, mut theirs, mut first) = (0u32, 0u32, NO_WINNER);
            for (s, f) in self.fighters.iter().enumerate() {
                if !f.active() || f.riding().is_some() || !in_ring(f.body.pos, ring) {
                    continue;
                }
                if f.team as usize & 1 == side {
                    ours += 1;
                } else {
                    theirs += 1;
                    if first == NO_WINNER {
                        first = s as u8;
                    }
                }
            }
            let someone = theirs > 0;
            // Minions in it count as one more of their side, however many.
            let (mut our_m, mut their_m) = (false, false);
            for m in self.minions.iter().filter(|m| m.alive && in_ring(m.body.pos, ring)) {
                if m.team as usize == side {
                    our_m = true;
                } else {
                    their_m = true;
                }
            }
            ours += our_m as u32;
            theirs += their_m as u32;
            let node = &mut self.nodes[n];
            let (load, held) = match (ours, theirs) {
                (0, 0) => (node.load, NODE_QUIET),
                (0, t) => (node.load + t.min(NODE_PUSHERS), NODE_RISING),
                (_, 0) if node.load > 0 => (node.load.saturating_sub(ours.min(NODE_PUSHERS)), NODE_FALLING),
                (_, 0) => (0, NODE_QUIET),
                _ => (node.load, NODE_CONTESTED),
            };
            let full = Self::node_full(n);
            node.load = load.min(full);
            node.held = held;
            if held == NODE_RISING && someone && !rose[side ^ 1] {
                rose[side ^ 1] = true;
                self.pushed[side ^ 1] += 1;
            }
            if load < full {
                continue;
            }
            node.broken = true;
            node.held = NODE_QUIET;
            let by = side ^ 1;
            if self.cards_on() && !Self::is_core(n) {
                for s in 0..MAX_FIGHTERS {
                    let f = &self.fighters[s];
                    if f.active() && f.riding().is_none() && f.team as usize & 1 == by && in_ring(f.body.pos, ring) {
                        self.merit[s] = self.merit[s].saturating_add(MERIT_BREAK);
                    }
                }
            }
            self.node_event(0, first, n);
            self.score[by] += 1;
            if Self::is_core(n) {
                if self.phase == Phase::Playing {
                    self.phase = Phase::Over;
                    self.winner = by as u8;
                }
                return;
            }
            if self.core_open(side) && self.overtime == 0 {
                self.node_event(1, NO_WINNER, side * (SIEGE_GENS + 1) + SIEGE_GENS);
            }
        }
    }

    /// Minion `i` takes `pts` from seat `att` (255: a tower or a minion);
    /// at none left, it is gone.
    fn hurt_minion(&mut self, att: u8, i: usize, pts: i32) {
        let m = &mut self.minions[i];
        if !m.alive || pts <= 0 {
            return;
        }
        m.hp -= pts;
        let (pos, dead) = (m.body.pos, m.hp <= 0);
        if dead {
            m.alive = false;
        }
        self.events.push(Event {
            kind: Ev::Minion,
            a: att,
            b: i as u8,
            part: if dead { 0 } else { 1 },
            c: (pts / PT).min(u16::MAX as i32) as u16,
            pos,
            ..Event::default()
        });
    }

    /// Every tower (a generator standing, a core) fires at the nearest
    /// enemy in reach and clear line, minions first: a needle that hits as
    /// it leaves. A fighter it kills is nobody's kill.
    fn towers(&mut self) {
        let Some(at) = self.map.siege else {
            return;
        };
        for (n, &node) in at.iter().enumerate() {
            if self.nodes[n].broken {
                continue;
            }
            if self.nodes[n].cool > 0 {
                self.nodes[n].cool -= 1;
                continue;
            }
            let side = Self::node_side(n);
            let eye = node + V3::new(0.0, TOWER_EYE, 0.0);
            let near = |p: V3| {
                let d = (p - eye).len();
                (d < TOWER_RANGE).then_some(d)
            };
            let mut minion: Option<(usize, f32, V3)> = None;
            for (i, m) in self.minions.iter().enumerate() {
                let chest = m.body.pos + V3::new(0.0, 0.9, 0.0);
                if !m.alive || m.team as usize == side {
                    continue;
                }
                if let Some(d) = near(chest).filter(|&d| minion.is_none_or(|b| d < b.1)) {
                    if self.map.clear(eye, chest) {
                        minion = Some((i, d, chest));
                    }
                }
            }
            let mut fighter: Option<(usize, f32, V3)> = None;
            if minion.is_none() {
                for (q, f) in self.fighters.iter().enumerate() {
                    let chest = f.body.pos + V3::new(0.0, 0.9, 0.0);
                    if !f.active() || f.team as usize & 1 == side {
                        continue;
                    }
                    if let Some(d) = near(chest).filter(|&d| fighter.is_none_or(|b| d < b.1)) {
                        if self.map.clear(eye, chest) {
                            fighter = Some((q, d, chest));
                        }
                    }
                }
            }
            let (who, part, end) = match (minion, fighter) {
                (Some((i, _, c)), _) => (i, 1, c),
                (None, Some((q, _, c))) => (q, 0, c),
                (None, None) => continue,
            };
            self.nodes[n].cool = ticks(TOWER_EVERY_MS) as u16;
            self.events.push(Event {
                kind: Ev::Tower,
                a: who as u8,
                b: n as u8,
                part,
                pos: eye,
                end,
                ..Event::default()
            });
            if part == 1 {
                self.hurt_minion(NO_WINNER, who, TOWER_MINION_DMG * PT);
            } else {
                self.damage(who, who, TOWER_DMG * PT, false, Head::None, Cause::Tower as u16);
            }
        }
    }

    /// Siege's minions: a wave from each base on its clock, then each one's
    /// tick: shoot an enemy in sight and reach, else walk on to its node.
    fn minions_tick(&mut self) {
        let Some(at) = self.map.siege else {
            return;
        };
        self.wave_in = self.wave_in.saturating_sub(1);
        if self.wave_in == 0 {
            self.wave_in = ticks(MINION_WAVE_MS);
            for side in 0..2 {
                self.wave(side, &at);
            }
        }
        for i in 0..MAX_MINIONS {
            if self.minions[i].alive {
                self.minion_step(i, &at);
            }
        }
    }

    /// Side `side`'s wave: up to [`MINION_WAVE`] into its free slots, in a
    /// row out in front of its core, facing the enemy's.
    fn wave(&mut self, side: usize, at: &[V3; SIEGE_NODES]) {
        let per = SIEGE_GENS + 1;
        let core = at[side * per + SIEGE_GENS];
        let dir = (at[(side ^ 1) * per + SIEGE_GENS] - core).flat().norm();
        let across = V3::new(-dir.z, 0.0, dir.x);
        let mut k = 0;
        for i in side * MINION_SIDE..(side + 1) * MINION_SIDE {
            if k == MINION_WAVE {
                break;
            }
            if self.minions[i].alive {
                continue;
            }
            let p = core + dir * 12.0 + across * ((k as f32 - 1.0) * 1.6);
            let y = self.map.floor(p.x, p.z, BODY_R, core.y + 6.0);
            self.minions[i] = Minion {
                alive: true,
                team: side as u8,
                body: crate::movement::Body {
                    pos: V3::new(p.x, y, p.z),
                    grounded: true,
                    ..Default::default()
                },
                yaw: crate::geom::rad_to_yaw(crate::fmath::atan2(dir.z, dir.x)),
                hp: MINION_HP,
                ..Minion::default()
            };
            self.events.push(Event {
                kind: Ev::Minion,
                a: NO_WINNER,
                b: i as u8,
                part: 2,
                pos: self.minions[i].body.pos,
                ..Event::default()
            });
            k += 1;
        }
    }

    /// Where minion `m` steers for its place `goal` in node `n`'s ring:
    /// straight, or by a roam point it sees. To a core, or once stopped, by
    /// the waypoints, which know the way round a rock and in at a base's
    /// door, and straight for the last of it.
    fn minion_way(&self, m: &Minion, n: usize, goal: V3) -> V3 {
        let p = m.body.pos;
        let by = m.stops > 0 || Self::is_core(n);
        let nav = by.then(|| Nav::of(&self.map)).flatten();
        let Some(nav) = nav else {
            return crate::bot::Bot::toward_by(self, p, goal, m.stops > 0);
        };
        if (goal - p).flat().len() < 2.0 * NODE_REACH && nav.foot.clear(&self.map, p, goal) {
            return goal;
        }
        let mut near = u16::MAX;
        let on = nav.foot.toward(&self.map, nav.siege(n), p, &mut near);
        on.unwrap_or(goal)
    }

    /// One tick of minion `i`.
    fn minion_step(&mut self, i: usize, at: &[V3; SIEGE_NODES]) {
        let m = self.minions[i];
        let side = m.team as usize;
        let eye = m.body.pos + V3::new(0.0, MINION_EYE, 0.0);
        // The nearest enemy in sight and reach: a fighter or a minion.
        let mut best: Option<(f32, V3, Target)> = None;
        for (q, f) in self.fighters.iter().enumerate() {
            let chest = f.body.pos + V3::new(0.0, 0.9, 0.0);
            let d = (chest - eye).len();
            if !f.active() || f.team as usize & 1 == side || d >= MINION_RANGE || best.is_some_and(|b| d >= b.0) {
                continue;
            }
            if self.map.clear(eye, chest) {
                best = Some((d, chest, Target::Fighter(q, false)));
            }
        }
        for (j, o) in self.minions.iter().enumerate() {
            let chest = o.body.pos + V3::new(0.0, 0.9, 0.0);
            let d = (chest - eye).len();
            if !o.alive || o.team as usize == side || d >= MINION_RANGE || best.is_some_and(|b| d >= b.0) {
                continue;
            }
            if self.map.clear(eye, chest) {
                best = Some((d, chest, Target::Minion(j)));
            }
        }
        // Where it is going: what its side pushes (their core last, sudden
        // death or not), so whoever goes in behind the wave goes with their
        // side; each a little apart in the ring.
        let n = crate::bot::push_target(self, side);
        let a = i as f32 * 1.3;
        let goal = at[n] + V3::new(crate::fmath::cos(a) * 1.8, 0.0, crate::fmath::sin(a) * 1.8);
        // It walks on whatever it sees (a wave pushes; it is for the
        // other side to stop it), and shoots on the way.
        let mut inp = Input::default();
        if (goal - m.body.pos).flat().len() > 0.8 {
            let way = self.minion_way(&m, n, goal) - m.body.pos;
            inp.yaw = crate::geom::rad_to_yaw(crate::fmath::atan2(way.z, way.x));
            if m.along > 0 {
                let quarter = 1 << 14;
                inp.yaw = inp
                    .yaw
                    .wrapping_add(if m.stops & 1 == 1 { quarter } else { 3 * quarter });
            }
            inp.mz = MINION_WALK;
        }
        let mut body = m.body;
        crate::movement::step(&mut body, &inp, &self.map);
        let walking = inp.mz != 0;
        // It never jumps: up off the ground, a lift has thrown it. The one
        // in the enemy's door throws it back where it came from, for ever:
        // such a one it walks over.
        let thrown = m.body.grounded && !body.grounded && body.vel.y > 0.0;
        if thrown && body.vel.flat().dot(goal - m.body.pos) < 0.0 {
            body.vel = m.body.vel;
            body.grounded = true;
        }
        // It faces what it shoots at, else the way it walks.
        let (face, fire) = match best {
            Some((_, chest, who)) => {
                let to = chest - eye;
                let face = crate::geom::rad_to_yaw(crate::fmath::atan2(to.z, to.x));
                (face, (m.cool == 0).then_some((chest, who)))
            }
            None if walking => (inp.yaw, None),
            None => (m.yaw, None),
        };
        let mm = &mut self.minions[i];
        mm.body = body;
        mm.yaw = face;
        mm.cool = mm.cool.saturating_sub(1);
        mm.along = mm.along.saturating_sub(1);
        // Pushing at a wall going nowhere.
        if walking && body.grounded && body.vel.flat().len() < 0.5 {
            mm.stuck += 1;
            if mm.stuck as u32 > TICK_HZ / 2 {
                mm.stuck = 0;
                // Odd and even for ever, and never none again.
                mm.stops = if mm.stops == u8::MAX { 2 } else { mm.stops + 1 };
                mm.along = ticks(MINION_ALONG_MS) as u16;
            }
        } else {
            mm.stuck = 0;
        }
        if body.pos.y < self.map.void {
            mm.alive = false;
            return;
        }
        let Some((chest, who)) = fire else {
            return;
        };
        mm.cool = ticks(MINION_FIRE_MS) as u16;
        let hit = self.rng.next_bounded(100) < MINION_HIT_PCT;
        let (a, part) = match who {
            Target::Fighter(q, _) => (q as u8, 3),
            Target::Minion(j) => (j as u8, 4),
            Target::Vehicle(_) => return,
        };
        // `part` 3 fired at seat `a`, 4 at minion `a`; `c` 1 if it hit.
        self.events.push(Event {
            kind: Ev::Minion,
            a,
            b: i as u8,
            part,
            c: hit as u16,
            pos: eye,
            end: chest,
        });
        if !hit {
            return;
        }
        match who {
            Target::Fighter(q, _) => self.damage(q, q, MINION_DMG * PT, false, Head::None, Cause::Minion as u16),
            Target::Minion(j) => self.hurt_minion(NO_WINNER, j, MINION_DMG * PT),
            Target::Vehicle(_) => {}
        }
    }

    /// `part`: 0 node `n` broken (`a` the first enemy in its ring), 1 a
    /// core's shield down, 2 sudden death.
    fn node_event(&mut self, part: u8, a: u8, n: usize) {
        let pos = self.map.siege.map_or(V3::ZERO, |at| at[n]);
        self.events.push(Event {
            kind: Ev::Node,
            a,
            b: n as u8,
            part,
            pos,
            ..Event::default()
        });
    }

    /// `part`: 0 taken, 1 dropped, 2 returned, 3 captured; `a` who, `b` the
    /// flag's side, at `pos`.
    fn flag_event(&mut self, part: u8, a: u8, t: usize, pos: V3) {
        self.events.push(Event {
            kind: Ev::Flag,
            a,
            b: t as u8,
            part,
            pos,
            ..Event::default()
        });
    }

    /// A side (a team, or a seated fighter for themselves) has the score
    /// limit.
    fn at_limit(&self) -> bool {
        let n = if self.rules.teams { 2 } else { MAX_FIGHTERS };
        (0..n).any(|i| (self.rules.teams || self.fighters[i].seated) && self.score[i] >= self.rules.score_limit)
    }

    fn end(&mut self) {
        self.phase = Phase::Over;
        let mut best = i32::MIN;
        let mut who = NO_WINNER;
        let n = if self.rules.teams { 2 } else { MAX_FIGHTERS };
        for (i, &sc) in self.score.iter().enumerate().take(n) {
            if !self.rules.teams && !self.fighters[i].seated {
                continue;
            }
            if sc > best {
                best = sc;
                who = i as u8;
            } else if sc == best {
                who = NO_WINNER;
            }
        }
        // Siege level on what was broken: the side that spent longer pushing.
        if who == NO_WINNER && self.siege_on() && self.pushed[0] != self.pushed[1] {
            who = (self.pushed[1] > self.pushed[0]) as u8;
        }
        self.winner = who;
    }

    /// USE on foot: the nearest pad holding its gun, or gun on the floor,
    /// in reach. What a hand lets go of for it falls at `s`'s feet.
    fn pickup(&mut self, s: usize) {
        if self.rules.gun_game {
            return;
        }
        let at = self.fighters[s].body.pos;
        // How far, a pad (or a drop), its index.
        let mut best: Option<(f32, bool, usize)> = None;
        for (i, def) in self.map.pads.iter().enumerate().take(MAX_PADS) {
            let far = (def.pos - at).flat().len();
            let near = on_pad(def.pos, at) && !crate::arms::power(def.arm);
            if near && self.pads[i].empty_for == 0 && best.is_none_or(|b| far < b.0) {
                best = Some((far, true, i));
            }
        }
        for (i, d) in self.drops.live() {
            let far = (d.pos - at).flat().len();
            if d.gun.arm != NONE && d.reach(at) && best.is_none_or(|b| far < b.0) {
                best = Some((far, false, i));
            }
        }
        let Some((_, pad, i)) = best else {
            return;
        };
        let (gun, pos) = if pad {
            let def = &self.map.pads[i];
            self.pads[i].empty_for = ticks(def.respawn_ms);
            (Gun::full(def.arm), def.pos)
        } else {
            let d = &mut self.drops[i];
            let gun = d.gun;
            d.gun = Gun::default();
            d.active = !d.spent();
            (gun, d.pos)
        };
        let gone = self.equip(s, gun, pad);
        let feet = self.fighters[s].body.pos;
        self.spill(gone[0], 0, 0, feet + V3::new(DROP_APART, 0.0, 0.0), V3::ZERO);
        self.spill(gone[1], 0, 0, feet, V3::ZERO);
        self.events.push(Event {
            kind: Ev::Pickup,
            a: s as u8,
            c: gun.arm as u16,
            pos,
            ..Event::default()
        });
    }

    /// `s` takes `g` by a pickup's rules, and gives back what its hands let
    /// go of for it: the left hand's gun, then the one in hand. A
    /// one-handed gun beside another goes in the left hand; a gun for two
    /// hands empties the left. A gun of a kind carried is `refill`ed (a
    /// pad's, full), or from the floor the fuller of the two is kept.
    fn equip(&mut self, s: usize, g: Gun, refill: bool) -> [Gun; 2] {
        let f = &mut self.fighters[s];
        let a = arm(g.arm);
        let swap = ticks(crate::arms::SWAP_MS) as u16;
        let mut gone = [Gun::default(); 2];
        if a.dual && arm(f.gun().arm).dual {
            gone[0] = f.left;
            f.left = g;
            f.left_reload = 0;
            f.left_charge = 0;
            f.left_refire = swap;
        } else {
            if f.dual() {
                gone[0] = f.left;
                f.drop_left();
            }
            let cur = f.cur as usize & 1;
            let rounds = |g: &Gun| g.mag as u32 + g.reserve as u32;
            if let Some(h) = f.guns.iter_mut().find(|h| h.arm == g.arm) {
                if refill || rounds(&g) > rounds(h) {
                    if !refill {
                        gone[1] = *h;
                    }
                    *h = g;
                } else {
                    gone[1] = g;
                }
            } else if f.guns[1].arm == NONE {
                f.guns[1] = g;
                f.cur = 1;
            } else {
                gone[1] = f.guns[cur];
                f.guns[cur] = g;
            }
        }
        f.reload = 0;
        f.burst_left = 0;
        f.refire = f.refire.max(swap);
        gone
    }

    /// A gun (with what's left in it) and grenades onto the floor under
    /// `at`. Nothing for nothing (an empty hand, a spent gun); with the
    /// floor full, the oldest drop gives its slot.
    fn spill(&mut self, gun: Gun, frags: u8, stickies: u8, at: V3, vel: V3) {
        let gun = if gun.arm == NONE || gun.spent() {
            Gun::default()
        } else {
            gun
        };
        let x = at.x.clamp(self.map.lo.0, self.map.hi.0);
        let z = at.z.clamp(self.map.lo.1, self.map.hi.1);
        let y = self.map.floor(x, z, 0.1, at.y + STEP);
        let d = Dropped {
            active: true,
            gun,
            frags,
            stickies,
            pos: V3::new(
                crate::movement::quant(x),
                crate::movement::quant(y),
                crate::movement::quant(z),
            ),
            vel,
            ttl: ticks(DROP_MS),
        };
        if d.spent() || self.drops.alloc(d).is_some() {
            return;
        }
        let mut old = 0;
        for i in 1..MAX_DROPS {
            if self.drops[i].ttl < self.drops[old].ttl {
                old = i;
            }
        }
        self.drops[old] = d;
    }

    /// Walking over the floor: a dropped gun's rounds into the reserve of
    /// the same kind of gun carried (a battery isn't poured: that's a
    /// swap), and grenades up to what may be carried.
    fn loot(&mut self, s: usize) {
        let f = &self.fighters[s];
        if !f.active() || f.riding().is_some() || self.rules.gun_game {
            return;
        }
        let at = f.body.pos;
        for i in 0..MAX_DROPS {
            let mut d = self.drops[i];
            if !d.active || !d.reach(at) {
                continue;
            }
            let f = &mut self.fighters[s];
            let frags = d.frags.min(GREN_MAX.saturating_sub(f.grenades));
            let stickies = d.stickies.min(GREN_MAX.saturating_sub(f.stickies));
            if frags + stickies > 0 {
                f.grenades += frags;
                f.stickies += stickies;
                d.frags -= frags;
                d.stickies -= stickies;
            }
            // What the event names: the gun whose rounds were taken, else
            // the grenades (`events::Kind::Pickup`).
            let gun = d.gun.arm;
            let mut rounds = false;
            let a = arm(d.gun.arm);
            if d.gun.arm != NONE && !a.hot() {
                for h in f.guns.iter_mut().chain(core::iter::once(&mut f.left)) {
                    if h.arm != d.gun.arm || h.reserve >= a.reserve {
                        continue;
                    }
                    let want = a.reserve - h.reserve;
                    let from_reserve = want.min(d.gun.reserve);
                    let from_mag = (want - from_reserve).min(d.gun.mag);
                    h.reserve += from_reserve + from_mag;
                    d.gun.reserve -= from_reserve;
                    d.gun.mag -= from_mag;
                    rounds |= from_reserve + from_mag > 0;
                }
            }
            if !rounds && frags + stickies == 0 {
                continue;
            }
            if d.gun.arm != NONE && d.gun.spent() {
                d.gun = Gun::default();
            }
            d.active = !d.spent();
            self.drops[i] = d;
            let c = if rounds {
                gun
            } else if frags > 0 {
                crate::arms::FRAGS
            } else {
                crate::arms::STICKIES
            };
            self.events.push(Event {
                kind: Ev::Pickup,
                a: s as u8,
                c: c as u16,
                pos: d.pos,
                ..Event::default()
            });
        }
    }

    /// Walking onto a pad holding a power-up takes it: the overshield
    /// starts to climb (health whole), or the camouflage is on, full; or
    /// grenades, as many as fit.
    fn powers(&mut self, s: usize) {
        let f = &self.fighters[s];
        if !f.active() || f.riding().is_some() || self.rules.gun_game {
            return;
        }
        let at = f.body.pos;
        for i in 0..self.map.pads.len().min(MAX_PADS) {
            let def = self.map.pads[i];
            if !crate::arms::power(def.arm) || self.pads[i].empty_for != 0 || !on_pad(def.pos, at) {
                continue;
            }
            let f = &mut self.fighters[s];
            match def.arm {
                crate::arms::OVERSHIELD => {
                    f.charging = true;
                    f.health = HEALTH_MAX;
                }
                crate::arms::CAMO => {
                    f.camo = ticks(CAMO_MS) as u16;
                    f.flare = 0;
                }
                kind => {
                    // Left lying for whoever has room.
                    let have = if kind == crate::arms::FRAGS {
                        &mut f.grenades
                    } else {
                        &mut f.stickies
                    };
                    if *have >= GREN_MAX {
                        continue;
                    }
                    *have = (*have + GREN_PAD_GIVES).min(GREN_MAX);
                }
            }
            self.pads[i].empty_for = ticks(def.respawn_ms);
            self.events.push(Event {
                kind: Ev::Pickup,
                a: s as u8,
                c: def.arm as u16,
                pos: def.pos,
                ..Event::default()
            });
        }
    }

    /// `s` fired, threw or swung: its camouflage shows it a while.
    fn unveil(&mut self, s: usize) {
        let f = &mut self.fighters[s];
        if f.camo > 0 {
            f.flare = ticks(CAMO_FLARE_MS) as u16;
        }
    }

    /// Shields and health come back; the dead come back.
    fn recover(&mut self, s: usize) {
        let f = &mut self.fighters[s];
        if !f.seated {
            return;
        }
        if !f.alive {
            f.respawn = f.respawn.saturating_sub(1);
            if f.respawn == 0 {
                self.respawn(s);
            }
            return;
        }
        f.since_hit = f.since_hit.saturating_add(1);
        // Shards not added to for a while fall out.
        if f.needles > 0 {
            f.needle_t = f.needle_t.saturating_add(1);
            if f.needle_t as u32 >= ticks(NEEDLE_KEEP_MS) {
                f.needles = 0;
                f.needle_t = 0;
            }
        }
        f.camo = f.camo.saturating_sub(1);
        f.flare = if f.camo == 0 { 0 } else { f.flare.saturating_sub(1) };
        // The overshield climbs whatever hits it, then drains to full.
        if f.charging {
            f.shield = (f.shield + OVERSHIELD_RATE * PT / TICK_HZ as i32).min(OVERSHIELD_MAX);
            f.charging = f.shield < OVERSHIELD_MAX;
        } else if f.shield > SHIELD_MAX {
            f.shield = (f.shield - OVERSHIELD_DRAIN * PT / TICK_HZ as i32).max(SHIELD_MAX);
        }
        if f.since_hit >= ticks(SHIELD_DELAY_MS) {
            if f.shield < SHIELD_MAX {
                f.shield = (f.shield + SHIELD_RATE * PT / TICK_HZ as i32).min(SHIELD_MAX);
            } else if f.health < HEALTH_MAX {
                f.health = (f.health + HEALTH_RATE * PT / TICK_HZ as i32).min(HEALTH_MAX);
            }
        }
    }

    /// Back at the spawn its side may use that is safest: farthest from the
    /// nearest living enemy (to [`SPAWN_FAR_M`], or [`SPAWN_FAR_BIG_M`]),
    /// out of every living enemy's sight, near a teammate but not in a
    /// crowd of them nor on anyone, with a little chance
    /// (`SPAWN_JITTER_M`) between close calls.
    fn respawn(&mut self, s: usize) {
        let team = self.fighters[s].team;
        let teams = self.rules.teams;
        let far_cap = if self.map.big() { SPAWN_FAR_BIG_M } else { SPAWN_FAR_M };
        let mut pick = 0usize;
        let mut best = f32::NEG_INFINITY;
        for i in 0..self.map.spawns.len() {
            let sp = self.map.spawns[i];
            if teams && sp.team != team && sp.team != ANY_TEAM {
                continue;
            }
            let nodes = self.map.siege.filter(|_| self.siege_on());
            if nodes.is_some_and(|at| at.iter().any(|n| (sp.pos - *n).len() < SPAWN_NODE_M)) {
                continue;
            }
            let eye = sp.pos + V3::new(0.0, EYE, 0.0);
            let mut near = far_cap;
            let mut seen = false;
            let mut mate = false;
            let mut crowd = 0.0;
            for (q, v) in self.fighters.iter().enumerate() {
                if q == s || !v.active() {
                    continue;
                }
                let far = (v.body.pos - sp.pos).len();
                if far < SPAWN_TAKEN_R {
                    crowd += SPAWN_TAKEN_M;
                }
                if teams && v.team == team {
                    mate = mate || far < SPAWN_MATE_R;
                    if far < SPAWN_CROWD_R {
                        crowd += SPAWN_CROWD_M;
                    }
                    continue;
                }
                near = near.min(far);
                seen = seen || self.map.clear(v.eye(), eye);
            }
            let luck = self.rng.next_bounded(1024) as f32 * (SPAWN_JITTER_M / 1024.0);
            let score =
                near - if seen { SPAWN_SEEN_M } else { 0.0 } + if mate { SPAWN_MATE_M } else { 0.0 } - crowd + luck;
            if score > best {
                best = score;
                pick = i;
            }
        }
        let sp = self.map.spawns[pick];
        let loadout = if self.rules.gun_game {
            [Rules::rung(self.score[s]), NONE]
        } else {
            self.rules.loadout
        };
        self.fighters[s].spawn(sp.pos, sp.yaw, loadout);
        self.born[s] = self.tick;
        // A practice map is for feeling them: all that can be carried.
        if self.map.practice {
            self.fighters[s].grenades = GREN_MAX;
            self.fighters[s].stickies = GREN_MAX;
        }
        self.rewind.forget(s);
        self.events.push(Event {
            kind: Ev::Spawn,
            a: s as u8,
            pos: sp.pos,
            ..Event::default()
        });
    }

    /// The state's hash, the same native and wasm.
    pub fn hash(&self) -> u64 {
        let mut h = Fnv::default();
        h.u32(self.tick);
        h.u8(self.phase as u8);
        h.u32(self.clock);
        h.u8(self.winner);
        // Only once there is any, so every golden stands.
        if self.overtime != 0 {
            h.u32(self.overtime);
        }
        for &s in &self.score {
            h.i32(s);
        }
        // Every kind, every slot; no wildcard, so a new kind must be added.
        for k in thing::Kind::ALL {
            match k {
                thing::Kind::Fighter => hash_all(&self.fighters, &mut h),
                thing::Kind::Projectile => hash_all(&*self.proj, &mut h),
                thing::Kind::Pad => hash_all(&self.pads, &mut h),
                thing::Kind::Vehicle => hash_all(&*self.vehicles, &mut h),
                thing::Kind::Drop => hash_all(&*self.drops, &mut h),
                // Only in its mode, so every other mode's golden stands.
                thing::Kind::Flag => {
                    if self.rules.ctf {
                        hash_all(&self.flags, &mut h)
                    }
                }
                thing::Kind::Node => {
                    if self.rules.siege {
                        hash_all(&self.nodes, &mut h);
                        h.u32(self.pushed[0]);
                        h.u32(self.pushed[1]);
                    }
                }
                thing::Kind::Minion => {
                    if self.rules.siege {
                        hash_all(&self.minions, &mut h);
                        h.u32(self.wave_in);
                    }
                    // Siege's cards' earnings, only where they are dealt.
                    if self.cards_on() {
                        for s in 0..MAX_FIGHTERS {
                            h.u16(self.merit[s]);
                            h.u16(self.ring_t[s]);
                        }
                    }
                }
            }
        }
        let (a, b) = self.rng.state();
        h.u64(a);
        h.u64(b);
        for e in self.events.as_slice() {
            h.u8(e.kind as u8);
            h.u8(e.a);
            h.u8(e.b);
            h.u8(e.part);
            h.u16(e.c);
            h.v3(e.pos);
            h.v3(e.end);
        }
        h.finish()
    }
}

/// What a ray (a shot, a swing) meets: a fighter (and whether in the head),
/// or a vehicle's hull.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Fighter(usize, bool),
    Vehicle(usize),
    /// A Siege minion.
    Minion(usize),
}

/// A body at `at` stands in the ring of a node at `node`.
pub fn in_ring(at: V3, node: V3) -> bool {
    let d = at - node;
    d.flat().len() < NODE_REACH && crate::fmath::fabs(d.y) < NODE_RISE
}

/// A body at `at` touches a flag at `flag`.
fn touches(at: V3, flag: V3) -> bool {
    let d = at - flag;
    d.flat().len() < FLAG_REACH && crate::fmath::fabs(d.y) < FLAG_RISE
}

fn pose(f: &Fighter) -> Pose {
    Pose {
        pos: f.body.pos,
        duck: f.body.duck,
        alive: f.active(),
    }
}

/// A round's direction: `base` turned off-axis by up to `cone` radians,
/// uniform over the cone's disc, from a draw keyed by the match's salt. A
/// client that knows its own shot counter still can't name the draw.
pub fn spread(base: V3, cone: f32, salt: (u64, u64), slot: usize, shot: u32, pellet: u8) -> V3 {
    if cone == 0.0 {
        return base;
    }
    let h = sip24(salt.0, salt.1, ((slot as u64) << 32) | shot as u64, pellet as u64);
    let u = (h & 0xff_ffff) as f32 * (1.0 / 16_777_216.0);
    let v = ((h >> 24) & 0xff_ffff) as f32 * (1.0 / 16_777_216.0);
    let r = cone * u.sqrt();
    let th = core::f32::consts::TAU * v;
    let up = if crate::fmath::fabs(base.y) > 0.99 {
        V3::new(1.0, 0.0, 0.0)
    } else {
        V3::new(0.0, 1.0, 0.0)
    };
    let right = base.cross(up).norm();
    let up2 = right.cross(base);
    let (sr, cr) = crate::fmath::sin_cos(r);
    let (st, ct) = crate::fmath::sin_cos(th);
    (base * cr + (right * ct + up2 * st) * sr).norm()
}

/// Damage in points as the whole hit points an event carries: rounded, and
/// never 0 for a hit that did some (a glancing blow still hurt, and counts).
fn hp(pts: i32) -> u16 {
    if pts <= 0 {
        return 0;
    }
    ((pts + PT / 2) / PT).clamp(1, u16::MAX as i32) as u16
}

/// The server's witness to a run-down (`Scene::run_down`): where the driver
/// saw them, rewound by its depth as a shot is, and the damage: at
/// [`SPLAT_KILL`] dead, slower hurt by the share of the way there (of a
/// whole fighter's shields and health); its driver's doing (or nobody
/// drove: then the fighter's own death).
struct Rewound<'a> {
    w: &'a mut World,
    depth: &'a [u32; MAX_FIGHTERS],
}

impl Witness for Rewound<'_> {
    fn then(&self, i: usize, q: usize) -> Option<V3> {
        let w = &*self.w;
        // The driver's depth, of this one's share as the driver saw it.
        let depth = w.vehicles[i]
            .driver()
            .map_or(0, |d| w.lag.seen[d].depth(self.depth[d], q));
        let p = w.rewind.pose_at(w.tick, q, depth, &pose(&w.fighters[q]));
        p.alive.then_some(p.pos)
    }

    fn run_down(&mut self, i: usize, q: usize, closing: f32, m: &mut Man) {
        let w = &mut *self.w;
        w.fighters[q].body = m.body;
        let driver = w.vehicles[i].driver();
        let share = ((closing - SPLAT_SPEED) / (SPLAT_KILL - SPLAT_SPEED)).min(1.0);
        let pts = if closing >= SPLAT_KILL {
            KILL_PTS
        } else {
            ((HEALTH_MAX + SHIELD_MAX) as f32 * share) as i32
        };
        w.damage(driver.unwrap_or(q), q, pts, false, Head::None, Cause::Splatter as u16);
        *m = Man::of(&w.fighters[q]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Three in an open map, the countdown run out: 0 shoots, 1 is at the
    /// origin, 2 stands a metre from it.
    fn three() -> World {
        let mut w = World::new(Map::open(), Rules::ffa(), 1, (0, 0));
        for s in 0..3 {
            w.seat(s, s as u8);
        }
        let idle = [Input::default(); MAX_FIGHTERS];
        while w.phase == Phase::Countdown {
            w.step(&idle, &[0; MAX_FIGHTERS]);
        }
        w.fighters[0].body.pos = V3::new(-10.0, 0.0, 0.0);
        w.fighters[1].body.pos = V3::ZERO;
        w.fighters[2].body.pos = V3::new(0.0, 0.0, 1.0);
        w
    }

    #[test]
    fn the_eighth_shard_kills_and_splashes_who_stands_by() {
        let id = crate::arms::SHARDS;
        let mut w = three();
        for _ in 0..arm(id).stick {
            w.stick(0, 1, id);
        }
        assert!(!w.fighters[1].alive);
        let by = w.fighters[2];
        assert!(by.alive && by.shield < SHIELD_MAX && by.health == HEALTH_MAX);
        // An overshield outlasts it, as Halo 2's did.
        let mut w = three();
        w.fighters[1].shield = OVERSHIELD_MAX;
        for _ in 0..arm(id).stick {
            w.stick(0, 1, id);
        }
        let v = w.fighters[1];
        assert!(v.alive && v.needles == 0 && v.shield > 0, "{}", v.shield);
    }

    #[test]
    fn a_full_pool_gives_the_oldest_shard_s_slot_and_never_a_rocket_s() {
        let mut w = World::new(Map::open(), Rules::ffa(), 1, (0, 0));
        for (i, p) in w.proj.iter_mut().enumerate() {
            let kind = if i % 2 == 0 { ProjKind::Rocket } else { ProjKind::Needle };
            *p = Projectile {
                active: true,
                kind,
                age: (i as u16 * 7) % 50,
                ..Projectile::default()
            };
        }
        let oldest = (0..MAX_PROJ)
            .filter(|&i| i % 2 == 1)
            .max_by_key(|&i| (w.proj[i].age, MAX_PROJ - i))
            .unwrap();
        let frag = Projectile {
            kind: ProjKind::Frag,
            ..Projectile::default()
        };
        assert!(w.launch(frag, 3));
        assert_eq!((w.proj[oldest].kind, w.proj[oldest].owner), (ProjKind::Frag, 3));
        // Being flown, a shard keeps its slot.
        let next = (0..MAX_PROJ)
            .filter(|&i| w.proj[i].kind == ProjKind::Needle)
            .max_by_key(|&i| (w.proj[i].age, MAX_PROJ - i))
            .unwrap();
        w.flying = next;
        assert!(w.launch(frag, 4));
        assert_eq!(w.proj[next].kind, ProjKind::Needle);
        w.flying = MAX_PROJ;
        for p in w.proj.iter_mut() {
            p.kind = ProjKind::Rocket;
        }
        assert!(!w.launch(frag, 5), "no shard or bolt to give: not made");
    }

    /// A hemisphere 2 m round at the origin, a flat floor round it.
    fn dome() -> Map {
        crate::map::Def {
            id: 250,
            community: false,
            practice: true,
            modes: 0,
            name: "dome",
            by: "",
            lo: (-10.0, -10.0),
            hi: (10.0, 10.0),
            void: f32::NEG_INFINITY,
            boxes: &[],
            looks: &[],
            spawns: &[([-8.0, 0.0, 0.0], 0, 0), ([8.0, 0.0, 0.0], 0, 1)],
            pads: &[],
            roam: &[],
            terrain: None,
            launchers: &[],
            vehicles: &[],
            solids: &[],
            solid_looks: &[],
            dress: &[],
            dress_solids: &[],
            profiles: &[(
                3,
                [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                &[
                    [0.0, 0.0, 2.0],
                    [0.7, 0.0, 1.873],
                    [1.2, 0.0, 1.6],
                    [1.6, 0.0, 1.2],
                    [1.873, 0.0, 0.7],
                    [2.0, 0.0, 0.0],
                ],
                0,
            )],
            dress_profiles: &[],
            light: crate::map::LightDef::DAY,
            flags: &[],
            siege: &[],
        }
        .build()
    }

    #[test]
    fn a_grenade_bounces_off_a_dome_along_its_normal() {
        let w = World::new(dome(), Rules::ffa(), 1, (0, 0));
        // Straight down onto its flank where it is 60° steep: off it,
        // outward.
        let until = |mut pos: V3, mut vel: V3| {
            for _ in 0..TICK_HZ {
                let (touched, ground) = w.bounce_at(&mut pos, &mut vel, 0.0, 0.5, 0.8);
                if touched {
                    return (pos, vel, ground);
                }
            }
            panic!("never met it: {pos:?}");
        };
        let (pos, vel, ground) = until(V3::new(1.75, 2.5, 0.0), V3::new(0.0, -10.0, 0.0));
        assert!(!ground && vel.x > 3.0 && vel.y > -8.0, "{pos:?} {vel:?}");
        assert!(!w.map.solids[0].contains(pos), "out of it: {pos:?}");
        // Down onto its crown: it lands, as on a floor, rolling outward
        // off the crown's slope.
        let (pos, vel, ground) = until(V3::new(0.1, 2.5, 0.0), V3::new(0.0, -6.0, 0.0));
        assert!(ground && vel.y > 0.0 && vel.x > 0.0 && vel.x < 2.0, "{pos:?} {vel:?}");
    }
}
