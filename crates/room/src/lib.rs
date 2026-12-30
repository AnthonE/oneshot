//! A match as the server runs it, with no transport in it: the world, the
//! seats (people and bots), each client's input buffer, the rewind depth
//! the server chooses for it, and the snapshots it is sent
//! (docs/DESIGN.md §4, §7, §10). `crates/server` puts this behind
//! WebTransport; the netcode tests drive it directly.

pub mod assist;
pub mod bubble;
pub mod decoy;
pub mod fog;
pub mod genome;
pub mod medals;
pub mod moment;
pub mod replay;
pub mod spectate;
pub mod watch;
pub mod window;

use std::collections::VecDeque;

use proto::MAX_SNAP_VEHICLES;
use proto::{
    encode_snapshot, DropState, VehState, MAX_DATAGRAM, MAX_REMOTES, MAX_SNAP_DROPS, MAX_SNAP_EVENTS, MAX_SNAP_PADS,
    MAX_SNAP_PROJ,
};
use proto::{EventState, InputMsg, Msg, Name, NearHull, PadState, ProjState, Remote, Snapshot};
use sim::bot::Bot;
use sim::consts::{ticks, MAX_FIGHTERS, MAX_PADS, MAX_VEHICLES, TICK_HZ};
use sim::events::{Event, Kind as Ev};
use sim::geom::V3;
use sim::input::{Input, FIRE, FIRE_LEFT, JUMP, ZOOM};
use sim::map::Map;
use sim::world::{Lag, Phase, Rules, Seen, World};

/// Input frames a client may have waiting; past this the oldest go, so a
/// client can never bank inputs. (It can never step faster: one runs a tick.)
pub const MAX_DEPTH: u32 = 16;
/// Frames held by seq.
const BUF: usize = 32;
/// A frame that hasn't come runs as the last one that did, held as it was,
/// for this long: past jitter, and past the gap between a slow page's
/// bursts once [`MAX_DEPTH`] has run dry (a page at 3 frames a second
/// still plays as it pressed), so only frames that stopped coming let go.
pub const LOST_HOLD_MS: u32 = 250;
/// Then the triggers, the scope and jump let go and the stick comes back
/// to still over this long: a player whose frames stopped (a hidden tab, a
/// cut cable) stands where they were rather than running and firing until
/// the session times out.
pub const LOST_STOP_MS: u32 = 150;
/// The most a shot is rewound: 160 ms (docs/DESIGN.md §7).
pub const MAX_FAVOUR_MS: u32 = 160;
/// The playout a client may claim, in ticks.
pub const PLAYOUT_MIN: u32 = 2;
pub const PLAYOUT_MAX: u32 = 12;
/// What an honest client's favour may add over its link's round trip: its
/// send interval, a tick's processing, a little jitter. The ack and the
/// playout a client sends are its own words; the link's round trip is
/// measured by the transport, so the favour they ask for is held to what
/// the link could justify ([`ClientNet::set_link`]).
pub const FAVOUR_SLACK_MS: u32 = 40;
/// Snapshots go out every this many ticks.
pub const SNAP_EVERY: u32 = 2;
/// Departed players' aim numbers kept for the review ([`Room::departed`]).
pub const MAX_DEPARTED: usize = 64;
/// Snapshot send times kept, for RTT: 4 s of ticks, so a high ping's acks
/// still find theirs.
const SENT: usize = 512;
/// A seat's first input frame is taken only this soon after the tick it
/// was seated at (its client counts from the welcome's tick, a level's load
/// and all): frames from a match it was in before (a cup's last heat, still
/// on their way) are another clock's.
pub const FIRST_INPUT_WITHIN: u32 = ticks(30_000);

/// The frame run for the `n`th tick in a row (from 1) whose frame hasn't
/// come, `last` being the last that did (docs/DESIGN.md §4): held as it
/// was for [`LOST_HOLD_MS`], then the triggers, the scope and jump let go
/// and the stick comes back to still over [`LOST_STOP_MS`]. Taps stay as
/// they were ([`Input::repeated`]), and so does a crouch, a pose and not
/// an act; the view stays where it was.
pub fn lost_frame(last: Input, n: u32) -> Input {
    let hold = ticks(LOST_HOLD_MS);
    let held = last.repeated();
    if n <= hold {
        return held;
    }
    let stop = ticks(LOST_STOP_MS) as i32;
    let left = (stop - (n - hold).min(stop as u32) as i32).max(0);
    let ease = |v: i8| (v as i32 * left / stop) as i8;
    Input {
        buttons: held.buttons & !(FIRE | FIRE_LEFT | ZOOM | JUMP),
        mx: ease(held.mx),
        mz: ease(held.mz),
        ..held
    }
}

/// What a client had been shown when it made a frame: its newest snapshot
/// (as the server accepted its ack) and how far behind that it drew
/// everyone else. Taken from the datagram a frame first came in, so a
/// frame run later is rewound to its own moment, not to the newest ack's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct View {
    acked: Option<u32>,
    playout: u8,
}

/// One client's netcode state on the server (after Gates' `ClientNetState`).
#[derive(Clone)]
pub struct ClientNet {
    frames: [Option<(u32, Input, View)>; BUF],
    /// The next seq to run; set by the first frame that arrives.
    cursor: Option<u32>,
    newest_seq: Option<u32>,
    /// The last frame that came, and the ticks run in a row since without
    /// one.
    last: Input,
    dry: u32,
    /// The seq the last tick ran (a real frame or a repeat in its place).
    pub last_seq: u32,
    /// The newest snapshot tick this client has acked, as the server saw.
    pub acked: Option<u32>,
    /// The tick it was seated at: it was sent no snapshot of that tick or
    /// before, so an ack of one (a first `ack_tick: 0`) is refused rather
    /// than taken as a view that old.
    pub joined: u32,
    /// Its level is all there (`Msg::Loaded`), since this tick: the
    /// countdown no longer waits for it ([`Room::wait_loads`]).
    pub loaded: bool,
    loaded_at: u32,
    /// The bot that plays in its seat of a match being played till its
    /// level is there ([`Room::take_over`]): the one whose seat it took, or
    /// one of its own, the match having begun without it ([`Room::cover`]).
    /// Nobody stands behind a loading screen to be shot, and their side
    /// isn't one short meanwhile.
    stand_in: Option<Bot>,
    pub playout: u8,
    /// The view of the frame last run (a repeat's: the newest).
    ran: View,
    sent: [(u32, f64); SENT],
    pub rtt_ms: f64,
    /// The most favour (ticks) the link justifies, from its measured round
    /// trip ([`ClientNet::set_link`]); None until the transport says.
    favour_cap: Option<u32>,
    /// Frames that came after their tick had run, and ticks run on a
    /// repeat ([`lost_frame`]) because a frame hadn't come.
    pub late: u32,
    pub repeats: u32,
    /// The fewest frames waiting behind the one run, over the ticks since
    /// the last snapshot (−1: a tick had none). What the client's clock
    /// steers on: a page that draws slowly sends in bursts, and it is the
    /// low point between bursts that starves the server.
    low: Option<i32>,
    /// Events since the last snapshot to this client.
    pending: Vec<Event>,
    /// What this client was told of them, until it acks a snapshot that
    /// carried it.
    pub queue: EventQueue,
    /// What it was sent, cut into records: the bases of its deltas.
    bases: Box<proto::delta::Ring>,
    /// Snapshots since each other seat was last updated in one, while it
    /// stays in view; [`UNSEEN`] while it isn't (`update_every`); and what
    /// that update said, repeated while it is held.
    since: [u8; MAX_FIGHTERS],
    updates: [Remote; MAX_FIGHTERS],
    /// The hulls this client is sent exactly, to predict on its timeline
    /// (`bubble`).
    pub bubble: bubble::Bubble,
}

/// A seat not in this client's last snapshot: updated the moment it is.
pub const UNSEEN: u8 = u8::MAX;

/// A client's events as it may be told them (filtered by `room::build`),
/// each sent in every snapshot from the first that carries it until the
/// client acks one of those (docs/DESIGN.md §10). Oldest first; one is
/// skipped only when it is dropped (counted in `dropped`) or fog no longer
/// lets it be told before it was first sent. The client keeps an event by
/// its id and drops repeats.
#[derive(Clone, Debug, Default)]
pub struct EventQueue {
    /// Each with the tick of the first snapshot that carried it: those are
    /// given oldest first, so the acked ones are always at the front.
    list: VecDeque<(Option<u32>, EventState)>,
    next_id: u16,
    /// Events dropped: past [`MAX_QUEUED_EVENTS`] (a client stopped
    /// acking), or one the wire can't carry (which would otherwise wait at
    /// the front of every snapshot, never sent).
    pub dropped: u32,
}

/// Events a client may have waiting: past this the oldest go.
pub const MAX_QUEUED_EVENTS: usize = 256;

impl EventQueue {
    fn push(&mut self, mut e: EventState) {
        let mut b = [0u8; 32];
        if proto::Pack::pack(&e, &mut proto::bits::BitWriter::new(&mut b)).is_err() {
            self.dropped += 1;
            return;
        }
        e.id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        if self.list.len() >= MAX_QUEUED_EVENTS {
            self.list.pop_front();
            self.dropped += 1;
        }
        self.list.push_back((None, e));
    }

    /// The client has every snapshot up to `tick`: what those carried is
    /// home.
    pub fn ack(&mut self, tick: u32) {
        while self
            .list
            .front()
            .is_some_and(|(since, _)| since.is_some_and(|t| t <= tick))
        {
            self.list.pop_front();
        }
        debug_assert!(self.list.iter().all(|(since, _)| since.is_none_or(|t| t > tick)));
    }

    /// Waiting, oldest first.
    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }
}

impl Default for ClientNet {
    fn default() -> Self {
        ClientNet {
            frames: [None; BUF],
            cursor: None,
            newest_seq: None,
            last: Input::default(),
            dry: 0,
            last_seq: 0,
            acked: None,
            joined: 0,
            loaded: false,
            loaded_at: 0,
            stand_in: None,
            playout: PLAYOUT_MIN as u8,
            ran: View::default(),
            sent: [(u32::MAX, 0.0); SENT],
            rtt_ms: 0.0,
            favour_cap: None,
            late: 0,
            repeats: 0,
            low: None,
            pending: Vec::new(),
            queue: EventQueue::default(),
            bases: Box::default(),
            since: [UNSEEN; MAX_FIGHTERS],
            updates: [Remote::default(); MAX_FIGHTERS],
            bubble: bubble::Bubble::default(),
        }
    }
}

impl ClientNet {
    /// An input datagram arrived at `now_ms`; `last_sent` is the newest
    /// snapshot tick this client has been sent.
    pub fn on_input(&mut self, m: &InputMsg, now_ms: f64, last_sent: Option<u32>) {
        // Acks: only ever forward, never past what was sent, and never of a
        // tick from before it was seated. A client that claims an older ack
        // changes nothing.
        if let Some(sent) = last_sent {
            let ack = m.ack_tick;
            if ack <= sent && ack > self.joined && self.acked.is_none_or(|a| ack > a) {
                self.acked = Some(ack);
                self.queue.ack(ack);
                let (t, at) = self.sent[ack as usize % SENT];
                if t == ack {
                    let rtt = now_ms - at;
                    self.rtt_ms = if self.rtt_ms == 0.0 {
                        rtt
                    } else {
                        self.rtt_ms + (rtt - self.rtt_ms) / 8.0
                    };
                }
            }
        }
        self.playout = m.playout;
        let view = View {
            acked: self.acked,
            playout: m.playout,
        };
        for (i, f) in m.frames().iter().enumerate() {
            let seq = m.first_seq.wrapping_add(i as u32);
            if self.cursor.is_none() && seq.wrapping_sub(self.joined) > FIRST_INPUT_WITHIN {
                self.late += 1;
                continue;
            }
            let cursor = *self.cursor.get_or_insert(seq);
            let ahead = seq.wrapping_sub(cursor);
            if ahead >= 0x8000_0000 {
                // Already run.
                self.late += 1;
                continue;
            }
            if ahead >= BUF as u32 {
                // The client's clock jumped ahead (it stalled and skipped):
                // follow it. Still one frame a tick; what it skipped is lost.
                self.cursor = Some(seq);
                self.frames = [None; BUF];
                self.newest_seq = None;
            }
            // Sent again (every datagram carries what isn't acked): it
            // keeps the view it first came with.
            let slot = &mut self.frames[seq as usize % BUF];
            if !slot.is_some_and(|(s, ..)| s == seq) {
                *slot = Some((seq, f.sanitized(), view));
            }
            if self.newest_seq.is_none_or(|n| seq.wrapping_sub(n) < 0x8000_0000) {
                self.newest_seq = Some(seq);
            }
        }
    }

    /// The frame for this tick: the one at the cursor, or if it hasn't
    /// come, the last that did winding down ([`lost_frame`]).
    pub fn take_frame(&mut self) -> Input {
        let Some(mut cursor) = self.cursor else {
            return Input::default();
        };
        // Too much waiting: drop the oldest. Stepping is the server's.
        if let Some(n) = self.newest_seq {
            let depth = n.wrapping_sub(cursor);
            if depth < 0x8000_0000 && depth > MAX_DEPTH {
                cursor = n.wrapping_sub(MAX_DEPTH);
            }
        }
        let slot = &mut self.frames[cursor as usize % BUF];
        let (inp, spare) = match slot.take() {
            Some((s, f, view)) if s == cursor => {
                let n = self.newest_seq.unwrap_or(cursor);
                self.ran = view;
                self.last = f;
                self.dry = 0;
                (f, n.wrapping_sub(cursor) as i32)
            }
            _ => {
                self.repeats += 1;
                self.dry = self.dry.saturating_add(1);
                // How far behind the client is: frames it hasn't sent yet
                // count against it, so its clock can jump rather than crawl.
                let behind = self.newest_seq.map_or(-1, |n| (n.wrapping_sub(cursor) as i32).min(-1));
                self.ran = View {
                    acked: self.acked,
                    playout: self.playout,
                };
                (lost_frame(self.last, self.dry), behind)
            }
        };
        self.low = Some(self.low.map_or(spare, |l| l.min(spare)));
        self.last_seq = cursor;
        self.cursor = Some(cursor.wrapping_add(1));
        inp
    }

    /// Frames waiting past the one last run.
    pub fn depth(&self) -> i8 {
        match self.newest_seq {
            Some(n) => (n.wrapping_sub(self.last_seq) as i32).clamp(-127, 127) as i8,
            None => 0,
        }
    }

    /// The low point of [`ClientNet::depth`] since the last call, for the
    /// snapshot.
    pub fn take_low(&mut self) -> i8 {
        let d = self.low.take().unwrap_or_else(|| self.depth() as i32);
        d.clamp(-127, 127) as i8
    }

    fn sent_snapshot(&mut self, tick: u32, now_ms: f64) {
        self.sent[tick as usize % SENT] = (tick, now_ms);
    }

    /// How far back the frame last taken ([`Self::take_frame`]) has this
    /// client's hitscan checked at `tick`, in 1/256 tick: how old the
    /// newest snapshot it had acked when it sent that frame is, plus how
    /// far behind that it drew others then, capped. The newest ack instead
    /// would rewind a frame that waited in the buffer to a later moment
    /// than its shooter saw (a frame or two of ticks: a strafing target
    /// ten centimetres on).
    /// What this client saw of each target when it made the frame last
    /// run: the shares of the snapshot it had then (`bubble`).
    pub fn seen(&self) -> Seen {
        self.bubble.seen(self.ran.acked)
    }

    pub fn rewind_q8(&self, tick: u32) -> u32 {
        let Some(acked) = self.ran.acked else {
            return 0;
        };
        let age = tick.saturating_sub(acked);
        let play = (self.ran.playout as u32).clamp(PLAYOUT_MIN, PLAYOUT_MAX);
        let favour = (age + play).min(ticks(MAX_FAVOUR_MS));
        // A client that acks late or names a long playout asks for more
        // than its link could need: it gets what the link justifies.
        self.favour_cap.map_or(favour, |cap| favour.min(cap)) << 8
    }

    /// The transport's measured round trip to this client, with snapshots
    /// `snap_every` ticks apart: bounds the favour its acks and playout
    /// may ask for to that trip, [`FAVOUR_SLACK_MS`], and two snapshots'
    /// interpolation.
    pub fn set_link(&mut self, rtt_ms: f32, snap_every: u32) {
        let rtt = rtt_ms.clamp(0.0, MAX_FAVOUR_MS as f32) as u32;
        self.favour_cap = Some(ticks(rtt + FAVOUR_SLACK_MS) + 2 * snap_every.max(1));
    }
}

/// What sits in a seat.
#[derive(Clone)]
pub enum Seat {
    Empty,
    Bot(Bot),
    Person(Box<ClientNet>, Name),
}

/// The longest whoever has loaded waits in the countdown for the others
/// seated in it ([`Room::wait_loads`]): people coming one after another, or a
/// page that never says it has (a shader that never compiles), don't hold
/// them for ever.
pub const LOAD_WAIT_MS: u32 = 30_000;
/// And while nobody seated in it has loaded yet: a newcomer on a slow line
/// is who the match is for, and bots don't mind waiting. A bot plays in the
/// seat of whoever is still loading in a match begun no longer than that.
pub const LOAD_ALONE_MS: u32 = 90_000;

/// Stream messages to send: to one seat, or to everyone.
pub type Outbox = Vec<(Option<u8>, Msg)>;

pub struct Room {
    pub world: World,
    pub seats: [Seat; MAX_FIGHTERS],
    /// Seats the rules use: 2 for a duel, 4 for doubles, 8 for a free for
    /// all, 16 for Big Team.
    pub size: usize,
    /// Bots stand still and never fire: for tests that need a target.
    pub passive_bots: bool,
    /// The countdown waits for each person seated in it to say its level is
    /// there ([`Room::loaded`]), each only so long from its seat
    /// ([`LOAD_WAIT_MS`], [`LOAD_ALONE_MS`]): the server's rooms. Off,
    /// people are taken as loaded (tests).
    pub wait_loads: bool,
    seed: u64,
    phase: Phase,
    /// The tick play began (the countdown over), once it has.
    pub began: Option<u32>,
    /// The match's secret, kept here only to publish its commitment at the
    /// start and the salt itself at the end (docs/DESIGN.md §9).
    salt: (u64, u64),
    fogs: [fog::Fog; MAX_FIGHTERS],
    /// Every call that moves the world, for the replay.
    rec: replay::Recorder,
    /// A ranked room: people only, no bots, nobody joins after the start.
    pub ranked: bool,
    /// The aim review's numbers, for every seat.
    watch: watch::Watch,
    /// People who left before the end: their seat, name and aim's numbers
    /// as they left (the seat's own start again for whoever is next).
    pub departed: Vec<(u8, Name, watch::Stats)>,
    /// Medals and the carnage report, for every seat.
    medals: medals::Medals,
    /// The skin and emblem each person wears, checked by the server against
    /// their wallet before they were seated. Cosmetic: never reaches the world.
    looks: [proto::Look; MAX_FIGHTERS],
    /// What its watchers are shown, late (`spectate`); None with nobody
    /// watching.
    pub spectate: Option<Box<spectate::Line>>,
    /// Ticks between snapshots: [`SNAP_EVERY`] unless the server gives a
    /// mode its own rate ([`Room::set_snap_every`]).
    snap_every: u32,
    /// Snapshots go as deltas against what each client acked, when that
    /// is smaller (`proto::delta`); off, every one goes whole.
    pub deltas: bool,
    /// Each client is sent the hulls near it exactly, with their sticks,
    /// to predict (`bubble`); off, every hull goes coarse.
    pub bubbles: bool,
    /// The hulls in a bubble are drawn on the client's present and rewound
    /// by their share (`bubble`); off, every share is whole: they are
    /// predicted, but drawn and met in the past as everything else is.
    pub bubble_live: bool,
    /// Those on foot by a hull in a bubble are in it too; off, only hulls.
    pub bubble_foot: bool,
    /// What each seat's snapshot work made this tick, before it is sent in
    /// seat order (`SeatOut`).
    outs: Box<[SeatOut; MAX_FIGHTERS]>,
    /// On a wide map, others far from a client are updated every few
    /// snapshots (`update_every`); off, or on any other, every snapshot.
    pub far_rates: bool,
    /// Whether this is a wide map ([`WIDE_M`]).
    wide: bool,
    /// People seated from which seats' snapshots are worked on side by side
    /// ([`PARALLEL_FROM`]); fewer, one after another. The bytes are the
    /// same either way.
    pub parallel_from: usize,
    /// Events dropped from the queues of people who have since left.
    dropped_gone: u64,
    /// For the links of its kills (`moment`): who sat where, as everyone was
    /// told it, and each kill a person made since the server last looked.
    pub told: Vec<u8>,
    pub fell: Vec<moment::Fell>,
}

/// One seat's snapshot as its own thread made it: the snapshot, its bytes
/// on the wire (whole or a delta), and its records' scratch.
struct SeatOut {
    snap: Snapshot,
    wire: [u8; MAX_DATAGRAM],
    delta: [u8; MAX_DATAGRAM],
    keyed: proto::delta::Keyed,
    /// Which of `wire` and `delta` goes, and how many bytes; None: no
    /// snapshot this tick.
    sent: Option<(bool, usize)>,
}

impl Default for SeatOut {
    fn default() -> Self {
        SeatOut {
            snap: Snapshot::default(),
            wire: [0; MAX_DATAGRAM],
            delta: [0; MAX_DATAGRAM],
            keyed: proto::delta::Keyed::default(),
            sent: None,
        }
    }
}

impl SeatOut {
    fn bytes(&self) -> Option<&[u8]> {
        self.sent
            .map(|(d, n)| if d { &self.delta[..n] } else { &self.wire[..n] })
    }
}

/// People seated before a snapshot's seats are worked on side by side.
/// Measured on 8v8 Dry Fork: a seat's fog and snapshot is about 15 µs,
/// about what waking the pool's threads costs, and the server already
/// steps rooms side by side, so 16 seats gain nothing; a bigger room does.
pub const PARALLEL_FROM: usize = 24;

impl Room {
    /// A room with bots in every seat until people come.
    pub fn new(map: Map, rules: Rules, seed: u64, salt: (u64, u64)) -> Room {
        let mut r = Room::empty(map, rules, seed, salt);
        for s in 0..r.size {
            r.seat_bot(s);
        }
        r
    }

    /// A ranked room: its seats are filled with [`Room::seat_person`], and
    /// one whose person leaves stays empty (its fighter stands still).
    pub fn ranked(map: Map, rules: Rules, seed: u64, salt: (u64, u64)) -> Room {
        Room {
            ranked: true,
            ..Room::empty(map, rules, seed, salt)
        }
    }

    fn empty(map: Map, rules: Rules, seed: u64, salt: (u64, u64)) -> Room {
        let size = (rules.seats as usize).clamp(1, MAX_FIGHTERS);
        let map_id = map.id;
        Room {
            rec: replay::Recorder::new(seed, salt, &rules, map.id),
            world: World::new(map, rules, seed, salt),
            seats: core::array::from_fn(|_| Seat::Empty),
            size,
            passive_bots: false,
            wait_loads: false,
            seed,
            phase: Phase::Countdown,
            began: None,
            salt,
            fogs: Default::default(),
            ranked: false,
            watch: watch::Watch::default(),
            departed: Vec::new(),
            medals: medals::Medals::default(),
            looks: [proto::Look::default(); MAX_FIGHTERS],
            spectate: None,
            snap_every: SNAP_EVERY,
            deltas: true,
            bubbles: true,
            bubble_live: true,
            bubble_foot: true,
            outs: Box::new(core::array::from_fn(|_| SeatOut::default())),
            parallel_from: PARALLEL_FROM,
            far_rates: true,
            wide: sim::maps::ALL
                .iter()
                .any(|d| d.id == map_id && d.big() && d.hi.0 - d.lo.0 > WIDE_M),
            dropped_gone: 0,
            told: Vec::new(),
            fell: Vec::new(),
        }
    }

    /// Events lost since the match began: past the sim's cap in a tick
    /// (`sim::events::Events::dropped`), and from people's queues
    /// ([`EventQueue::dropped`]), those who left included.
    pub fn events_dropped(&self) -> u64 {
        let queues: u64 = self
            .seats
            .iter()
            .map(|x| match x {
                Seat::Person(c, _) => c.queue.dropped as u64,
                _ => 0,
            })
            .sum();
        self.world.events.dropped as u64 + queues + self.dropped_gone
    }

    /// Snapshots every `n` ticks from now on (2 to 8), on the ticks that are
    /// multiples of it: a mode's own rate. What the world does is the same
    /// at any rate; only what is sent. A delta's bases are kept at any of
    /// them (`proto::delta::Ring` has a slot for every two ticks).
    pub fn set_snap_every(&mut self, n: u32) {
        self.snap_every = n.clamp(2, 8);
    }

    /// Ticks between snapshots.
    pub fn snap_every(&self) -> u32 {
        self.snap_every
    }

    /// Someone watches: the line starts (if it hasn't), a ranked match
    /// shown later than a casual one. Returns what the watcher is sent
    /// first: a welcome to the shown tick, as `follow`'s seat, and every
    /// seat's name.
    pub fn spectate_welcome(&mut self, follow: u8) -> Vec<Msg> {
        let ms = if self.ranked {
            spectate::DELAY_RANKED_MS
        } else {
            spectate::DELAY_CASUAL_MS
        };
        let line = self
            .spectate
            .get_or_insert_with(|| Box::new(spectate::Line::new(ticks(ms), self.world.tick)));
        let tick = line.shown_tick(self.world.tick);
        let mut out = vec![Msg::Welcome {
            slot: follow,
            team: self.team_of(follow as usize),
            tick,
            tick_hz: TICK_HZ as u16,
            map: self.world.map.id,
            rules: self.world.rules,
            salt_commit: self.salt_commit(),
        }];
        // Who sat where at the shown tick (a seat taken since is told when
        // the line gets to it).
        for q in 0..self.size {
            let now = self.seat_msg(q);
            let shown = self.spectate.as_mut().map_or(now, |l| l.shown_name(q, now));
            out.push(shown);
        }
        out
    }

    /// The seat a new watcher follows: the first person, else the first
    /// seated.
    pub fn spectate_first(&self) -> u8 {
        let person = (0..self.size).find(|&s| self.there(s));
        person
            .or_else(|| (0..self.size).find(|&s| self.world.fighters[s].seated))
            .unwrap_or(0) as u8
    }

    /// The seat after `s` a watcher may follow (seated), wrapping.
    pub fn spectate_next(&self, s: u8) -> u8 {
        (1..=self.size)
            .map(|k| (s as usize + k) % self.size)
            .find(|&q| self.world.fighters[q].seated)
            .unwrap_or(s as usize) as u8
    }

    /// The replay so far (the whole match once it is over).
    pub fn replay(&self) -> Vec<u8> {
        self.rec.finish(&self.world)
    }

    /// The match's replay, handed over without a copy once it is over: the
    /// room records nothing after (`replay::Recorder::take`).
    pub fn take_replay(&mut self) -> Vec<u8> {
        self.rec.take(&self.world)
    }

    /// The aim review's numbers so far.
    pub fn watch(&self) -> &watch::Watch {
        &self.watch
    }

    /// Medals and the carnage report so far.
    pub fn medals(&self) -> &medals::Medals {
        &self.medals
    }

    /// Seat `s`'s carnage report as the stream gives it: the medals' tally
    /// and the aim review's rounds.
    pub fn carnage(&self, s: usize) -> Msg {
        let t = self.medals.tally(s);
        let c16 = |x: u32| x.min(u16::MAX as u32) as u16;
        let mut medals = [0u8; proto::medal::COUNT];
        for (m, &n) in medals.iter_mut().zip(&t.medals) {
            *m = n.min(u8::MAX as u16) as u8;
        }
        Msg::Carnage {
            slot: s as u8,
            kills: t.kills,
            deaths: t.deaths,
            assists: t.assists,
            betrayals: t.betrayals,
            shots: c16(t.shots),
            hits: c16(t.hits),
            heads: c16(t.heads),
            damage: c16(t.damage),
            taken: c16(t.taken),
            best_spree: t.best_spree,
            gens: t.gens,
            ring_s: t.ring_s(),
            cards: t.cards,
            best_multi: t.best_multi,
            medals,
        }
    }

    /// The commitment to this match's salt.
    pub fn salt_commit(&self) -> [u8; 32] {
        proto::salt_commit([self.salt.0, self.salt.1])
    }

    fn world_seat(&mut self, s: usize, team: u8) {
        self.rec.seat(s, team);
        self.world.seat(s, team);
        self.medals.reset(s);
        self.watch.reset(s);
        // Someone new, at a spawn: nobody's fog holds the last one's place.
        for f in &mut self.fogs {
            f.forget(s);
        }
        if let Some(l) = self.spectate.as_mut() {
            l.forget(s);
        }
    }

    fn team_of(&self, s: usize) -> u8 {
        (s & 1) as u8
    }

    fn bot_skill(&self) -> f32 {
        if self.world.rules.siege {
            sim::consts::SIEGE_BOT_SKILL
        } else {
            sim::consts::BOT_SKILL
        }
    }

    fn seat_bot(&mut self, s: usize) {
        self.seats[s] = Seat::Bot(Bot::new(self.seed, s, self.bot_skill()));
        self.looks[s] = proto::Look::default();
        let t = self.team_of(s);
        self.world_seat(s, t);
    }

    /// A person takes the first seat a bot holds, wearing `look` (one the
    /// server checked). Returns the seat and the stream messages: a welcome
    /// for them, the seats for everyone.
    pub fn join(&mut self, name: Name, look: proto::Look) -> Option<(u8, Outbox)> {
        self.join_team(name, look, None)
    }

    /// [`Room::join`], on `team`'s side while it has a seat (a party sits
    /// together; the sides are the seats' parity).
    pub fn join_team(&mut self, name: Name, look: proto::Look, team: Option<u8>) -> Option<(u8, Outbox)> {
        if self.ranked {
            return None;
        }
        let s = (0..self.size)
            .find(|&s| self.open(s) && team.is_none_or(|t| self.team_of(s) == t))
            .or_else(|| (0..self.size).find(|&s| self.open(s)))?;
        Some((s as u8, self.seat_person(s, name, look)))
    }

    /// Whether a person plays in seat `s`: not one still loading, whose bot
    /// plays on.
    pub fn there(&self, s: usize) -> bool {
        matches!(self.seats[s], Seat::Person(..)) && !self.awaited(s)
    }

    /// Whether whoever has seat `s` is still loading, a bot playing in it.
    fn awaited(&self, s: usize) -> bool {
        matches!(&self.seats[s], Seat::Person(c, _) if c.stand_in.is_some())
    }

    /// Whether a person could take seat `s` (a bot holds it, or nobody).
    fn open(&self, s: usize) -> bool {
        matches!(self.seats[s], Seat::Bot(_) | Seat::Empty)
    }

    /// Seats a person could take, on `team`'s side or anywhere.
    pub fn open_seats(&self, team: Option<u8>) -> usize {
        (0..self.size)
            .filter(|&s| self.open(s) && team.is_none_or(|t| self.team_of(s) == t))
            .count()
    }

    /// A person in seat `s`: the welcome for them, the seats for everyone.
    /// In a match being played the bot there plays on till they have loaded,
    /// and only then is anyone told ([`Room::take_over`]).
    pub fn seat_person(&mut self, s: usize, name: Name, look: proto::Look) -> Outbox {
        let stand_in = match &self.seats[s] {
            Seat::Bot(b) if self.wait_loads && self.world.phase == Phase::Playing => Some(*b),
            _ => None,
        };
        let waits = stand_in.is_some();
        self.seats[s] = Seat::Person(
            Box::new(ClientNet {
                joined: self.world.tick,
                stand_in,
                ..ClientNet::default()
            }),
            name,
        );
        self.looks[s] = proto::Look {
            skin: if (look.skin as usize) < proto::SKINS.len() {
                look.skin
            } else {
                proto::SKIN_STANDARD
            },
            emblem: proto::emblem_valid(look.emblem),
            headwear: proto::gear_valid(&proto::HEADWEAR, look.headwear),
            footwear: proto::gear_valid(&proto::FOOTWEAR, look.footwear),
        };
        self.fogs[s] = fog::Fog::default();
        let team = self.team_of(s);
        if !waits {
            self.world_seat(s, team);
        }
        let mut out: Outbox = vec![(
            Some(s as u8),
            Msg::Welcome {
                slot: s as u8,
                team,
                tick: self.world.tick,
                tick_hz: TICK_HZ as u16,
                map: self.world.map.id,
                rules: self.world.rules,
                salt_commit: self.salt_commit(),
            },
        )];
        for q in 0..self.size {
            out.push((Some(s as u8), self.seat_msg(q)));
        }
        if !waits {
            out.push((None, self.tell_seat(s)));
        }
        self.note(&out);
        out
    }

    /// The match has begun without those still loading: a bot plays in the
    /// seat of each till they are there ([`Room::take_over`]), rather than
    /// nobody. Not in a ranked match, which has no bots.
    fn cover(&mut self, out: &mut Outbox) {
        if !self.wait_loads || self.ranked {
            return;
        }
        let skill = self.bot_skill();
        for s in 0..self.size {
            let Seat::Person(c, _) = &mut self.seats[s] else {
                continue;
            };
            if !c.loaded && c.stand_in.is_none() {
                c.stand_in = Some(Bot::new(self.seed, s, skill));
                out.push((None, self.tell_seat(s)));
            }
        }
    }

    /// Whoever's level is there by now takes their seat from the bot that
    /// played on in it, at a spawn of their own and with nothing to their
    /// name; so does a page that never says, after [`LOAD_ALONE_MS`].
    fn take_over(&mut self, out: &mut Outbox) {
        if self.world.phase != Phase::Playing {
            return;
        }
        let tick = self.world.tick;
        for s in 0..self.size {
            let Seat::Person(c, _) = &mut self.seats[s] else {
                continue;
            };
            let ready = c.loaded || tick.wrapping_sub(c.joined) >= ticks(LOAD_ALONE_MS);
            if !ready || c.stand_in.take().is_none() {
                continue;
            }
            let team = self.team_of(s);
            self.world_seat(s, team);
            out.push((None, self.tell_seat(s)));
        }
    }

    /// Messages made outside the tick (a seat taken or left) join the
    /// watchers' line too.
    fn note(&mut self, out: &Outbox) {
        if let Some(l) = self.spectate.as_mut() {
            let now: Outbox = out
                .iter()
                .filter(|(_, m)| !matches!(m, Msg::Welcome { .. }))
                .copied()
                .collect();
            l.observe_msgs(self.world.tick, &now);
        }
    }

    /// A person left: a bot takes the seat, or in a ranked room nobody does
    /// and the fighter stands where it was.
    pub fn leave(&mut self, s: u8) -> Outbox {
        // Gone before they were there: nobody was told, and the bot that
        // played on just does.
        if let Seat::Person(c, _) = &mut self.seats[s as usize] {
            if let Some(bot) = c.stand_in.take() {
                self.dropped_gone += c.queue.dropped as u64;
                self.seats[s as usize] = Seat::Bot(bot);
                self.looks[s as usize] = proto::Look::default();
                return Outbox::new();
            }
        }
        if let Seat::Person(c, name) = &self.seats[s as usize] {
            self.dropped_gone += c.queue.dropped as u64;
            // Their aim's numbers stay for the review, under their name;
            // a long casual room keeps the newest [`MAX_DEPARTED`], so a
            // join-and-leave loop can't grow it.
            if self.departed.len() >= MAX_DEPARTED {
                self.departed.remove(0);
            }
            self.departed.push((s, *name, self.watch.stats[s as usize].clone()));
        }
        if self.ranked {
            self.seats[s as usize] = Seat::Empty;
            self.looks[s as usize] = proto::Look::default();
        } else {
            self.seat_bot(s as usize);
        }
        let out = vec![(None, self.tell_seat(s as usize))];
        self.note(&out);
        out
    }

    /// [`Room::seat_msg`], for everyone: kept with the tick it is told at.
    fn tell_seat(&mut self, s: usize) -> Msg {
        let m = self.seat_msg(s);
        moment::log_seat(&mut self.told, self.world.tick, &m);
        m
    }

    fn seat_msg(&self, s: usize) -> Msg {
        let (bot, name, look) = match &self.seats[s] {
            Seat::Person(_, n) if self.there(s) => (false, *n, self.looks[s]),
            _ => (true, Name::new("BOT"), proto::Look::default()),
        };
        Msg::Seat {
            slot: s as u8,
            team: self.team_of(s),
            bot,
            name,
            skin: look.skin,
            emblem: look.emblem,
            headwear: look.headwear,
            footwear: look.footwear,
        }
    }

    pub fn client(&mut self, s: u8) -> Option<&mut ClientNet> {
        match self.seats.get_mut(s as usize)? {
            Seat::Person(c, _) => Some(c),
            _ => None,
        }
    }

    /// Seat `s` has its level there: the countdown stops waiting for it, or
    /// it takes its place in the match being played.
    pub fn loaded(&mut self, s: u8) {
        let tick = self.world.tick;
        if let Some(c) = self.client(s).filter(|c| !c.loaded) {
            (c.loaded, c.loaded_at) = (true, tick);
        }
    }

    /// Someone seated in the countdown is still loading, and within
    /// [`LOAD_ALONE_MS`] of their seat; [`LOAD_WAIT_MS`] once somebody is
    /// there to be kept waiting, who waits no longer than that in all,
    /// however many come after them.
    fn loading(&self) -> bool {
        if !self.wait_loads || self.world.phase != Phase::Countdown {
            return false;
        }
        let people = || {
            self.seats.iter().filter_map(|x| match x {
                Seat::Person(c, _) => Some(c),
                _ => None,
            })
        };
        let tick = self.world.tick;
        let waited = people()
            .filter(|c| c.loaded)
            .map(|c| tick.wrapping_sub(c.loaded_at))
            .max();
        let most = match waited {
            Some(t) if t >= ticks(LOAD_WAIT_MS) => return false,
            Some(_) => ticks(LOAD_WAIT_MS),
            None => ticks(LOAD_ALONE_MS),
        };
        people().any(|c| !c.loaded && tick.wrapping_sub(c.joined) < most)
    }

    /// The transport's round trip to seat `s` ([`ClientNet::set_link`]).
    pub fn set_link(&mut self, s: u8, rtt_ms: f32) {
        let every = self.snap_every;
        if let Some(c) = self.client(s) {
            c.set_link(rtt_ms, every);
        }
    }

    /// An input datagram from seat `s`.
    pub fn on_input(&mut self, s: u8, m: &InputMsg, now_ms: f64) {
        let last_sent = self.last_snapshot_tick();
        if let Some(c) = self.client(s) {
            c.on_input(m, now_ms, last_sent);
        }
    }

    /// The newest tick snapshots went out on.
    fn last_snapshot_tick(&self) -> Option<u32> {
        let t = self.world.tick;
        let n = self.snap_every;
        (t >= n).then(|| t - t % n)
    }

    /// One tick. Returns the snapshots to send (on snapshot ticks) and the
    /// stream messages.
    pub fn step(&mut self, now_ms: f64) -> (Vec<(u8, Snapshot)>, Outbox) {
        let (mut snaps, mut out) = (Vec::new(), Vec::new());
        self.step_into(now_ms, &mut out, |s, snap, _| snaps.push((s, *snap)));
        (snaps, out)
    }

    /// [`Room::step`] for the server: the stream messages go onto `out`
    /// (cleared first), and each snapshot is handed to `send` with its
    /// seat and its bytes on the wire (empty if it can't fit a datagram),
    /// encoded once.
    pub fn step_into(&mut self, now_ms: f64, out: &mut Outbox, mut send: impl FnMut(u8, &Snapshot, &[u8])) {
        out.clear();
        self.take_over(out);
        let mut inputs = [Input::default(); MAX_FIGHTERS];
        let mut rewind = [0u32; MAX_FIGHTERS];
        let mut seen = [Seen::PAST; MAX_FIGHTERS];
        let next = self.world.tick.wrapping_add(1);
        for s in 0..MAX_FIGHTERS {
            match &mut self.seats[s] {
                Seat::Bot(b) => {
                    if !self.passive_bots {
                        inputs[s] = b.think(&self.world, s);
                    }
                }
                Seat::Person(c, _) => {
                    let frame = c.take_frame();
                    match &mut c.stand_in {
                        None => {
                            inputs[s] = frame;
                            rewind[s] = c.rewind_q8(next);
                            seen[s] = c.seen();
                        }
                        Some(b) if !self.passive_bots => inputs[s] = b.think(&self.world, s),
                        Some(_) => {}
                    }
                }
                Seat::Empty => {}
            }
        }
        if self.loading() {
            self.rec.hold();
            self.world.hold_countdown();
        }
        // Each seat's shots rewound as far as its depth, each target by its
        // share of it: whole for what it draws on the render tick, less for
        // what is in its bubble (`bubble`). Bots see everything whole.
        let lag = Lag { depth_q8: rewind, seen };
        self.rec.step(&inputs, &lag);
        self.world.step_with(&inputs, &lag);
        let (fogs, tick) = (&self.fogs, self.world.tick);
        let mut plain = fog::Plain::default();
        // The review is of people (`watch`): a bot's sight is nobody's to read.
        let mask = |is: &dyn Fn(usize) -> bool| (0..MAX_FIGHTERS).filter(|&s| is(s)).fold(0u16, |m, s| m | 1 << s);
        let people = mask(&|s| self.there(s));
        let awaited = mask(&|s| self.awaited(s));
        self.watch
            .observe_with(&self.world, &mut plain, people, |v, t| fogs[v].shows(t, tick));

        let mut fell = Vec::new();
        for e in self.world.events.as_slice() {
            if e.kind == Ev::Kill {
                if let (Some(dist_cm), Some(Seat::Person(_, name))) =
                    (moment::enemys(&self.world, e), self.seats.get(e.a as usize))
                {
                    if people & 1 << e.a != 0 {
                        fell.push((e.a, e.b, e.c, dist_cm, *name));
                    }
                }
                out.push((
                    None,
                    Msg::Kill {
                        killer: e.a,
                        victim: e.b,
                        cause: e.c,
                        head: e.part == 2,
                        tick: self.world.tick,
                    },
                ));
            }
        }
        // After the feed's lines: a medal to its earner, or to everyone if
        // it says no more than the feed.
        for a in self.medals.observe(&self.world) {
            let to = (!proto::medal::info(a.medal).public).then_some(a.slot);
            // Not to whoever waits for the seat: their bot's.
            if to.is_some_and(|q| awaited & 1 << q != 0) {
                continue;
            }
            out.push((
                to,
                Msg::Medal {
                    slot: a.slot,
                    medal: a.medal,
                    victim: a.victim,
                },
            ));
        }
        for (killer, victim, cause, dist_cm, name) in fell {
            let for_it = |m: &(Option<u8>, Msg)| match m.1 {
                Msg::Medal { slot, medal, victim: v } if slot == killer && v == victim => Some(medal),
                _ => None,
            };
            // A match too long to keep a replay of can't be cut.
            if self.fell.len() >= proto::moment::KEPT || self.rec.full() {
                break;
            }
            self.fell.push(moment::Fell {
                id: proto::moment::id(&self.salt_commit(), self.world.tick, killer, victim),
                killer: name,
                cause,
                dist_cm,
                medals: out.iter().filter_map(for_it).collect(),
            });
        }
        if self.world.phase != self.phase {
            self.phase = self.world.phase;
            if self.phase == Phase::Playing {
                self.began = Some(self.world.tick);
            }
            out.push((
                None,
                Msg::Phase {
                    phase: self.phase as u8,
                    winner: self.world.winner,
                },
            ));
            if self.phase == Phase::Playing {
                self.cover(out);
            }
            if self.phase == Phase::Over {
                // The carnage report: everyone's, now nothing in it can
                // help anyone.
                for q in 0..self.size {
                    if self.world.fighters[q].seated {
                        out.push((None, self.carnage(q)));
                    }
                }
                // The match is decided: the salt can be checked now.
                out.push((
                    None,
                    Msg::Reveal {
                        salt: [self.salt.0, self.salt.1],
                    },
                ));
            }
        }
        let events = self.world.events.as_slice();
        for seat in self.seats.iter_mut() {
            if let Seat::Person(c, _) = seat {
                c.pending.extend_from_slice(events);
            }
        }

        if self.world.tick.is_multiple_of(self.snap_every) {
            // Each person's fog, snapshot and delta: one seat's state each,
            // the world read-only, so seats are worked on side by side and
            // the snapshots are the same as one after another. Sent after,
            // in seat order.
            let Room {
                world,
                seats,
                fogs,
                outs,
                snap_every,
                deltas,
                bubbles,
                bubble_live,
                bubble_foot,
                parallel_from,
                far_rates,
                wide,
                ..
            } = self;
            let rated = *far_rates && *wide;
            let near = match (*bubbles, *bubble_live) {
                (false, _) => None,
                (true, live) => Some((live, *bubble_foot)),
            };
            let (world, plain, snap_every, deltas) = (&*world, &plain, *snap_every, (*deltas, near));
            let work = |(s, ((seat, f), o)): (usize, ((&mut Seat, &mut fog::Fog), &mut SeatOut))| {
                o.sent = None;
                if let Seat::Person(c, _) = seat {
                    seat_snapshot(world, s, c, f, o, plain, (snap_every, rated), deltas, now_ms);
                }
            };
            let people = seats.iter().filter(|x| matches!(x, Seat::Person(..))).count();
            if people >= *parallel_from {
                use rayon::prelude::*;
                seats
                    .par_iter_mut()
                    .zip(fogs.par_iter_mut())
                    .zip(outs.par_iter_mut())
                    .enumerate()
                    .for_each(work);
            } else {
                seats
                    .iter_mut()
                    .zip(fogs.iter_mut())
                    .zip(outs.iter_mut())
                    .enumerate()
                    .for_each(work);
            }
            for (s, o) in self.outs.iter().enumerate() {
                if let Some(b) = o.bytes() {
                    send(s as u8, &o.snap, b);
                }
            }
        }
        if let Some(l) = self.spectate.as_mut() {
            // Each seat's fog for its watchers looks as far ahead as the
            // seat's own would at the line's rate.
            let leads = core::array::from_fn(|s| match &self.seats[s] {
                Seat::Person(c, _) => fog::lead_s(c.rtt_ms, c.playout as u32, spectate::WATCH_EVERY),
                _ => fog::lead_s(0.0, PLAYOUT_MIN, spectate::WATCH_EVERY),
            });
            l.observe(&self.world, out, &mut plain, &leads);
        }
    }
}

/// Seat `s`'s snapshot on a snapshot tick, on whichever thread: its fog
/// looks again, its snapshot is built and encoded, and, against the newest
/// one it acked if both ends still keep it and that is smaller, made a
/// delta; it then joins the seat's bases. Into `o`.
#[allow(clippy::too_many_arguments)]
fn seat_snapshot(
    world: &World,
    s: usize,
    c: &mut ClientNet,
    f: &mut fog::Fog,
    o: &mut SeatOut,
    plain: &fog::Plain,
    (snap_every, rated): (u32, bool),
    (deltas, bubble): (bool, Option<(bool, bool)>),
    now_ms: f64,
) {
    let tick = world.tick;
    let lead = fog::lead_s(c.rtt_ms, c.playout as u32, snap_every);
    f.update_with(world, s, lead, tick, plain, snap_every);
    let low = c.take_low();
    let (snap, n) = build_encoded(
        world,
        s,
        (c.last_seq, low),
        &c.pending,
        &mut c.queue,
        |q| f.shows(q, tick),
        |i| f.shows_vehicle(i, tick),
        |i| f.shows_drop(i, tick),
        rated.then_some((&mut c.since, &mut c.updates)),
        bubble.map(|(live, foot)| {
            c.bubble.foot_max = if foot { bubble::MAX_NEAR_FOOT } else { 0 };
            (&mut c.bubble, c.rtt_ms, snap_every, live)
        }),
        &mut o.wire,
    );
    c.pending.clear();
    c.sent_snapshot(tick, now_ms);
    o.snap = snap;
    o.sent = Some((false, n));
    if n > 0 && deltas && o.keyed.fill(&snap).is_ok() {
        let base = c
            .acked
            .filter(|&a| tick.wrapping_sub(a) < proto::delta::DELTA_WINDOW)
            .and_then(|a| c.bases.get(a));
        if let Some(m) = base.and_then(|b| proto::delta::encode_delta(&o.keyed, b, &mut o.delta).ok()) {
            if m < n {
                o.sent = Some((true, m));
            }
        }
        core::mem::swap(c.bases.slot(tick), &mut o.keyed);
    }
}

/// The snapshot seat `s` is sent: its own fighter exactly, the others it
/// may see coarsely. `(last_seq, depth)` are the client's last input seq
/// run and the low point of its input buffer (`ClientNet::take_low`);
/// `visible(q)`, `vehicle_visible(i)` and `drop_visible(i)` are fog of
/// war's to answer; everything else here is what any client may know.
#[allow(clippy::too_many_arguments)]
pub fn build(
    w: &World,
    s: usize,
    (last_seq, depth): (u32, i8),
    events: &[Event],
    queue: &mut EventQueue,
    visible: impl Fn(usize) -> bool,
    vehicle_visible: impl Fn(usize) -> bool,
    drop_visible: impl Fn(usize) -> bool,
) -> Snapshot {
    let mut wire = [0u8; MAX_DATAGRAM];
    build_encoded(
        w,
        s,
        (last_seq, depth),
        events,
        queue,
        visible,
        vehicle_visible,
        drop_visible,
        None,
        None,
        &mut wire,
    )
    .0
}

/// [`build`], and the snapshot's bytes in `wire`: how many (0 if even with
/// no events it is over a datagram, which `tests/budget.rs` rules out).
#[allow(clippy::too_many_arguments)]
fn build_encoded(
    w: &World,
    s: usize,
    (last_seq, depth): (u32, i8),
    events: &[Event],
    queue: &mut EventQueue,
    visible: impl Fn(usize) -> bool,
    vehicle_visible: impl Fn(usize) -> bool,
    drop_visible: impl Fn(usize) -> bool,
    mut rates: Option<Rates>,
    mut near: Option<(&mut bubble::Bubble, f64, u32, bool)>,
    wire: &mut [u8; MAX_DATAGRAM],
) -> (Snapshot, usize) {
    let mut snap = Snapshot {
        tick: w.tick,
        last_seq,
        depth,
        own: w.fighters[s],
        phase: w.phase as u8,
        clock: w.clock,
        winner: w.winner,
        score: w.score,
        n_score: if w.rules.teams { 2 } else { w.rules.seats },
        ..Snapshot::default()
    };
    // What this client may know: itself, its side, and whom fog shows it.
    let me = &w.fighters[s];
    let eye = me.eye();
    // Nobody (an event's `a` past the seats: `proto::NOBODY`) is never known.
    let known =
        |q: usize| q < MAX_FIGHTERS && (q == s || (w.rules.teams && w.fighters[q].team == me.team) || visible(q));
    // The hulls it is sent exactly to predict, at their shares: none to a
    // watcher.
    let mut members = [None; MAX_VEHICLES];
    let mut foot = [None; MAX_FIGHTERS];
    if let Some((b, rtt_ms, every, live)) = near.as_mut() {
        let shown = |i| vehicle_shown(w, s, i, &known, &vehicle_visible);
        // Who is on foot near a hull in: only one this snapshot sends.
        let sent = |q: usize| q != s && w.fighters[q].seated && visible(q);
        b.update(w, s, &known, &sent, &shown, *rtt_ms, *every, *live);
        for (i, m) in members.iter_mut().enumerate() {
            *m = b.has(i).then(|| b.share(i));
        }
        for (q, m) in foot.iter_mut().enumerate() {
            *m = b.has_foot(q).then(|| b.foot_share(q));
        }
    }
    // Every kind, each by its own rule; no wildcard, so a new kind must
    // say what this client may see of it.
    for k in sim::thing::Kind::ALL {
        match k {
            sim::thing::Kind::Fighter => add_fighters(&mut snap, w, s, &visible, rates.as_mut(), foot),
            sim::thing::Kind::Projectile => add_projectiles(&mut snap, w, s, eye, &known, &vehicle_visible),
            sim::thing::Kind::Pad => add_pads(&mut snap, w),
            sim::thing::Kind::Vehicle => add_vehicles(&mut snap, w, s, &known, &vehicle_visible, members),
            sim::thing::Kind::Drop => add_drops(&mut snap, w, eye, &drop_visible),
            sim::thing::Kind::Flag => add_flags(&mut snap, w),
            sim::thing::Kind::Node => add_nodes(&mut snap, w),
            sim::thing::Kind::Minion => add_minions(&mut snap, w, s, eye),
        }
    }
    // What this client may be told of the new events joins its queue; the
    // queue goes out oldest first, as many as fit.
    for e in events {
        if let Some(e) = filter_event(w, s, eye, e, &known) {
            queue.push(e);
        }
    }
    // What still waits for its first snapshot (a firefight's backlog) is
    // told as fog has it now: who went out of sight while it waited is
    // only heard, or not told at all.
    queue.list.retain_mut(|(since, e)| since.is_some() || refog(e, &known));
    for (_, e) in queue.list.iter().take(MAX_SNAP_EVENTS) {
        snap.events[snap.n_events as usize] = *e;
        snap.n_events += 1;
    }
    // Over a datagram, the snapshot would be dropped whole: the newest
    // events wait for the next instead. It only grows with its events, so
    // the most that fit are found in a few encodes, not one per event.
    let n = match encode_snapshot(&snap, wire) {
        Ok(n) => n,
        Err(_) => {
            let fits = |snap: &mut Snapshot, k: u8, wire: &mut [u8]| {
                snap.n_events = k;
                encode_snapshot(snap, wire).is_ok()
            };
            // `lo` fits (or is 0), `hi` doesn't.
            let (mut lo, mut hi) = (0u8, snap.n_events);
            while hi - lo > 1 {
                let mid = lo + (hi - lo) / 2;
                if fits(&mut snap, mid, wire) {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            snap.n_events = lo;
            encode_snapshot(&snap, wire).unwrap_or(0)
        }
    };
    for (since, _) in queue.list.iter_mut().take(snap.n_events as usize) {
        since.get_or_insert(w.tick);
    }
    if let (Some((b, ..)), true) = (near, n > 0) {
        b.sent(w, w.tick);
    }
    (snap, n)
}

/// The others fog shows this client, coarsely.
/// With `rates` (a wide map's), each is updated every [`update_every`]
/// snapshots, `rates` counting the snapshots since and keeping that update;
/// between, it is held (`Snapshot::held`): its last update, repeated, as
/// long as nothing but where it is and faces has changed.
fn add_fighters(
    snap: &mut Snapshot,
    w: &World,
    s: usize,
    visible: &impl Fn(usize) -> bool,
    mut rates: Option<&mut Rates>,
    foot: [Option<u8>; MAX_FIGHTERS],
) {
    let me = &w.fighters[s];
    for (q, f) in w.fighters.iter().enumerate() {
        let shown = q != s && f.seated && visible(q);
        if !shown || snap.n_remote as usize >= MAX_REMOTES {
            if let Some((since, _)) = rates.as_deref_mut() {
                since[q] = UNSEEN;
            }
            continue;
        }
        let mut r = Remote::of(q as u8, f);
        // In our bubble on foot: exact, with the input it last ran (what a
        // client predicts it on), and never held.
        if let Some(share) = foot[q] {
            let ran = w.ran(q);
            r.near = Some(proto::NearBody {
                duck: f.body.duck,
                mx: ran.mx,
                mz: ran.mz,
                jump: ran.held(sim::input::JUMP),
                crouch: ran.held(sim::input::CROUCH),
                share,
            });
        }
        if let (Some((since, last)), true) = (rates.as_deref_mut(), r.near.is_some()) {
            // Updated every snapshot it is in: what holding repeats after
            // it leaves is this, never an older one.
            since[q] = 0;
            last[q] = Remote { near: None, ..r };
        } else if let Some((since, last)) = rates.as_deref_mut() {
            // Only where it is and faces is ever held: a death, a cloak, a
            // shield, a gun, a crouch or a flag goes out the moment it is.
            let moved_only = Remote {
                pos: r.pos,
                vel: r.vel,
                yaw: r.yaw,
                pitch: r.pitch,
                ..last[q]
            } == r;
            if since[q] == UNSEEN || !moved_only || since[q].saturating_add(1) >= update_every(me, f) {
                since[q] = 0;
                last[q] = r;
            } else {
                since[q] += 1;
                r = last[q];
                snap.held |= 1 << q;
            }
        }
        snap.remotes[snap.n_remote as usize] = r;
        snap.n_remote += 1;
    }
}

/// A client's counts of snapshots since each seat's last update, and those
/// updates (`add_fighters`).
type Rates<'a> = (&'a mut [u8; MAX_FIGHTERS], &'a mut [Remote; MAX_FIGHTERS]);

/// A big map (`sim::map::Def::big`) this far across or less holds nobody:
/// they are seldom far enough off for long, and saying who is held costs
/// what it saves.
pub const WIDE_M: f32 = 200.0;
/// Past this, another fighter is updated every other snapshot on a wide map.
pub const FAR_M: f32 = 60.0;
/// Past this, every fourth.
pub const FARTHER_M: f32 = 120.0;
/// Firing within this of the line to a viewer: shooting at it.
pub const AT_ME_DEG: f32 = 15.0;

/// How many snapshots apart `them` is updated for `me` on a wide map: every
/// one near, riding, or firing toward `me`; every other past [`FAR_M`];
/// every fourth past [`FARTHER_M`].
pub fn update_every(me: &sim::fighter::Fighter, them: &sim::fighter::Fighter) -> u8 {
    let to_me = me.body.pos + V3::new(0.0, 1.1, 0.0) - them.eye();
    let far = to_me.len();
    if far <= FAR_M || them.riding().is_some() {
        return 1;
    }
    let firing = them.last_buttons & FIRE != 0;
    let aim = sim::geom::aim_dir(them.yaw, them.pitch);
    // cos 15°, written out: trig is the sim's to do (`sim::fmath`).
    const COS_AT_ME: f32 = 0.965_925_8;
    if firing && aim.dot(to_me) >= COS_AT_ME * far {
        return 1;
    }
    if far <= FARTHER_M {
        2
    } else {
        4
    }
}

/// A projectile flies in the open: sent if its owner is known to this
/// client, or it is in clear line of sight. A sticky stuck to someone, or
/// to a vehicle, goes where they go: sent only while they would be
/// ([`stuck_shown`]), so it never tells where a hidden enemy is.
fn add_projectiles(
    snap: &mut Snapshot,
    w: &World,
    s: usize,
    eye: V3,
    known: &impl Fn(usize) -> bool,
    vehicle_visible: &impl Fn(usize) -> bool,
) {
    // Everything this client may see, then the most relevant to it first
    // when there are more than a snapshot holds (as Halo: Reach ranked by
    // relevance a client at a time): on the stack, ties by slot.
    let mut seen = [(0.0f32, 0usize); sim::consts::MAX_PROJ];
    let mut n = 0;
    let ride = w.fighters[s].riding().map(|(v, _)| v);
    for (i, p) in w.proj.live() {
        if !known(p.owner as usize) && !w.map.clear(eye, p.pos) {
            continue;
        }
        if !stuck_shown(w, s, p, known, vehicle_visible) {
            continue;
        }
        seen[n] = (proj_rank(p, s, eye, ride), i);
        n += 1;
    }
    let seen = &mut seen[..n];
    if n > MAX_SNAP_PROJ {
        seen.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    }
    for &(_, i) in seen.iter().take(MAX_SNAP_PROJ) {
        let p = &w.proj[i];
        snap.proj[snap.n_proj as usize] = ProjState {
            kind: p.kind as u8,
            owner: p.owner,
            pos: p.pos,
            vel: p.vel,
        };
        snap.n_proj += 1;
    }
}

/// How far a round closing on the eye counts, against its distance: one
/// coming at you is worth seeing before one as near going away.
pub const PROJ_CLOSING: f32 = 0.5;

/// A round's place in client `s`'s queue, lowest first: its own rounds and
/// any about it (homing on it or the hull it rides, stuck to it) before
/// anything, then the rest by distance from its eye, a round closing on it
/// as [`PROJ_CLOSING`] as far.
fn proj_rank(p: &sim::world::Projectile, s: usize, eye: V3, ride: Option<usize>) -> f32 {
    if p.owner as usize == s || p.target as usize == s || ride.is_some_and(|i| p.target as usize == MAX_FIGHTERS + i) {
        return -1.0;
    }
    let to_eye = eye - p.pos;
    let far = to_eye.len();
    // A landed round's `vel` is where it sits on what it struck.
    if !p.landed && p.vel.dot(to_eye) > 0.0 {
        far * PROJ_CLOSING
    } else {
        far
    }
}

/// Whether what a projectile is stuck to may be shown to client `s`:
/// always for one not stuck to anything; for a sticky on a fighter, only
/// if it is known; on a vehicle, only if that vehicle is sent
/// ([`vehicle_shown`]).
fn stuck_shown(
    w: &World,
    s: usize,
    p: &sim::world::Projectile,
    known: &impl Fn(usize) -> bool,
    vehicle_visible: &impl Fn(usize) -> bool,
) -> bool {
    if !(p.kind == sim::world::ProjKind::Sticky && p.landed && p.target != sim::world::NO_TARGET) {
        return true;
    }
    let t = p.target as usize;
    if t < MAX_FIGHTERS {
        known(t)
    } else {
        vehicle_shown(w, s, t - MAX_FIGHTERS, known, vehicle_visible)
    }
}

/// Whether vehicle `i` goes to client `s`: the one it rides, one someone
/// it knows rides, or one fog shows it.
fn vehicle_shown(
    w: &World,
    s: usize,
    i: usize,
    known: &impl Fn(usize) -> bool,
    visible: &impl Fn(usize) -> bool,
) -> bool {
    let Some(v) = w.vehicles.get(i).filter(|v| v.active) else {
        return false;
    };
    let mine = w.fighters[s].riding().is_some_and(|(r, _)| r == i);
    mine || v.seats.iter().any(|&x| x != 0 && known(x as usize - 1)) || visible(i)
}

pub use fog::{DROP_LOOK_Y, SEE_DROP_M};

/// The guns on the floor this client sees, nearest first: those fog shows
/// it (`drop_visible`: [`fog::Fog::shows_drop`], a clear line from its eye
/// within [`SEE_DROP_M`]). Never by who left it, so a fresh one (where
/// someone fell) never tells where a hidden enemy died.
fn add_drops(snap: &mut Snapshot, w: &World, eye: V3, drop_visible: &impl Fn(usize) -> bool) {
    let mut seen = [(f32::INFINITY, 0usize); sim::consts::MAX_DROPS];
    let mut n = 0;
    for (i, d) in w.drops.live() {
        if drop_visible(i) {
            seen[n] = ((d.pos - eye).len(), i);
            n += 1;
        }
    }
    let seen = &mut seen[..n];
    seen.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    for &(_, i) in seen.iter().take(MAX_SNAP_DROPS) {
        let d = &w.drops[i];
        snap.drops[snap.n_drops as usize] = DropState {
            slot: i as u8,
            arm: d.gun.arm,
            pos: d.pos,
        };
        snap.n_drops += 1;
    }
}

/// The vehicle this client rides in, exactly; the others fog shows it
/// (`visible`: [`fog::Fog::shows_vehicle`]), or that someone it knows
/// rides in; and a seat's rider only when it may know them.
fn add_vehicles(
    snap: &mut Snapshot,
    w: &World,
    s: usize,
    known: &impl Fn(usize) -> bool,
    visible: &impl Fn(usize) -> bool,
    members: [Option<u8>; MAX_VEHICLES],
) {
    let me = &w.fighters[s];
    if let Some((i, seat)) = me.riding() {
        snap.own_vehicle = Some(w.vehicles[i]);
        // Behind someone, the stick it drives by: what the hull is
        // predicted on. A rider sees its driver at the wheel anyway, friend
        // or foe; the stick is only what the hull does a tick on.
        if seat != sim::vehicle::DRIVER {
            snap.drive = w.drive_stick(i);
        }
    }
    for (i, v) in w.vehicles.live() {
        if snap.n_vehicles as usize >= MAX_SNAP_VEHICLES {
            break;
        }
        if !vehicle_shown(w, s, i, known, visible) {
            continue;
        }
        let seat = |x: u8| if x != 0 && known(x as usize - 1) { x } else { 0 };
        snap.vehicles[snap.n_vehicles as usize] = VehState {
            slot: i as u8,
            pos: v.pos,
            vel: v.vel,
            yaw: v.yaw,
            health: (v.health.max(0) as i64 * 255 / v.spec().health as i64) as u8,
            seats: [seat(v.seats[0]), seat(v.seats[1])],
            // In its bubble: exact, with the stick it is driven by (its
            // driver known, or nobody at the wheel: `bubble`).
            near: members[i].map(|share| NearHull {
                grounded: v.grounded,
                // Its driver's, if it may know them; else as if parked.
                stick: w.drive_stick(i).filter(|_| v.driver().is_none_or(known)),
                share,
                boost: v.boost,
                rest: v.rest,
                trick_cool: v.trick_cool,
                jump: v.jump,
            }),
            // How a one-seater looks, which anyone who sees it sees.
            kind: v.kind,
            pitch: v.pitch,
            trick: v.trick,
            boosting: v.boosting,
            stalled: v.stall > 0,
        };
        snap.n_vehicles += 1;
    }
}

/// Capture the Flag's flags: at home or on the floor, where (public, as
/// Halo's waypoints are); carried, by whom, never where.
fn add_flags(snap: &mut Snapshot, w: &World) {
    if !w.rules.ctf {
        return;
    }
    for (t, f) in w.flags.iter().enumerate() {
        let held = f.state == sim::world::FLAG_HELD;
        snap.flags[t] = proto::FlagState {
            state: f.state,
            carrier: if held { f.carrier } else { 0 },
            pos: if held { V3::ZERO } else { f.pos },
            // Its clock, or its defenders' return if that is sooner.
            down_s: f.home_in.div_ceil(TICK_HZ).min(63) as u8,
        };
    }
    snap.n_flags = 2;
}

/// Siege's nodes are public, as Halo's territories are: how far each is
/// overloaded, and whether its ring is being overloaded, held or wound back
/// (the HUD's "under attack"), never by whom or how many; and how long each
/// side has been at the other's.
fn add_nodes(snap: &mut Snapshot, w: &World) {
    if !w.rules.siege || w.map.siege.is_none() {
        return;
    }
    for (n, node) in w.nodes.iter().enumerate() {
        let full = World::node_full(n) as u64;
        let max = proto::NODE_LOAD_MAX as u64;
        snap.nodes[n] = proto::NodeState {
            load: (node.load as u64 * max / full).min(max) as u8,
            broken: node.broken,
            held: node.held,
        };
    }
    snap.n_nodes = sim::consts::SIEGE_NODES as u8;
    snap.pushed = w.pushed.map(|t| (t / TICK_HZ).min(proto::PUSHED_MAX as u32) as u16);
}

/// Whether seat `s` (its eye at `eye`) may see minion `i`: its own side's,
/// or one in clear line of its eye (its head or its chest).
pub fn sees_minion(w: &World, s: usize, eye: V3, i: usize) -> bool {
    let m = &w.minions[i];
    if !m.alive {
        return false;
    }
    if w.rules.teams && m.team == w.fighters[s].team & 1 {
        return true;
    }
    let p = m.body.pos;
    w.map.clear(eye, p + V3::new(0.0, sim::consts::MINION_EYE, 0.0)) || w.map.clear(eye, p + V3::new(0.0, 0.9, 0.0))
}

/// Siege's minions this client may see ([`sees_minion`]), the nearest
/// [`proto::MAX_SNAP_MINIONS`].
fn add_minions(snap: &mut Snapshot, w: &World, s: usize, eye: V3) {
    if !w.rules.siege {
        return;
    }
    let mut seen = [(f32::INFINITY, 0usize); sim::consts::MAX_MINIONS];
    let mut n = 0;
    for i in 0..sim::consts::MAX_MINIONS {
        if sees_minion(w, s, eye, i) {
            seen[n] = ((w.minions[i].body.pos - eye).len(), i);
            n += 1;
        }
    }
    let seen = &mut seen[..n];
    seen.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    for &(_, i) in seen.iter().take(proto::MAX_SNAP_MINIONS) {
        let m = &w.minions[i];
        snap.minions[snap.n_minions as usize] = proto::MinionState {
            slot: i as u8,
            team: m.team,
            pos: m.body.pos,
            yaw: (m.yaw >> 10) as u8,
        };
        snap.n_minions += 1;
    }
}

/// Pad timers are public: they say when a gun is back, not who is near.
fn add_pads(snap: &mut Snapshot, w: &World) {
    let n = w.map.pads.len().min(MAX_PADS).min(MAX_SNAP_PADS);
    for i in 0..n {
        snap.pads[i] = PadState {
            empty_s: (w.pads[i].empty_for.div_ceil(TICK_HZ)).min(proto::PAD_S_MAX as u32) as u16,
        };
    }
    snap.n_pads = n as u8;
}

/// A minion's death this client may be told of: one of its side's, or one
/// that fell in clear line of its eye (it is gone, so `sees_minion` can't
/// say).
fn dead_seen(w: &World, s: usize, eye: V3, e: &Event) -> bool {
    let i = e.b as usize;
    e.part == 0
        && i < sim::consts::MAX_MINIONS
        && ((w.rules.teams && w.minions[i].team == w.fighters[s].team & 1)
            || w.map.clear(eye, e.pos + V3::new(0.0, 0.9, 0.0)))
}

/// A shot heard is placed only to this grid, with no direction.
pub const HEARD_GRID_M: f32 = 2.0;
/// How far gunfire and blasts carry.
pub const HEAR_SHOT_M: f32 = 60.0;
/// How far a grenade's throw carries.
pub const HEAR_THROW_M: f32 = 30.0;
/// `part` on a Shot or Throw that was heard, not seen.
pub const HEARD: u8 = 1;

fn coarse(p: V3) -> V3 {
    let g = HEARD_GRID_M;
    V3::new((p.x / g).round() * g, (p.y / g).round() * g, (p.z / g).round() * g)
}

/// A hit on a fighter this client may not know of: that something was
/// hit, and no more. Who ([`proto::NOBODY`]), where they stood, what it
/// struck (shield, body, head) and how hard would each place or track an
/// enemy behind a wall by the splash of a grenade or a rocket.
fn hide_victim(e: &mut EventState) {
    e.b = proto::NOBODY;
    e.part = 0;
    e.c = 0;
    e.pos = V3::ZERO;
}

/// An event filtered when it happened, again for a snapshot later: `false`
/// if it may no longer be told at all. Only ever tells less.
fn refog(e: &mut EventState, known: &impl Fn(usize) -> bool) -> bool {
    use sim::events::Kind as Ev;
    let a = e.a as usize;
    // A rewind is told by its places, not by who may be known.
    let card = |k: u8| k == Ev::Card as u8 && e.c != sim::card::REWIND as u16;
    match e.kind {
        k if (k == Ev::Shot as u8 || k == Ev::Throw as u8 || card(k)) && e.part != HEARD && !known(a) => {
            let at = coarse(e.pos);
            e.part = HEARD;
            e.pos = at;
            e.end = at;
            true
        }
        k if k == Ev::Hit as u8 => {
            if !known(e.b as usize) {
                hide_victim(e);
            }
            true
        }
        k if k == Ev::Kill as u8 => {
            if !known(e.b as usize) {
                e.pos = V3::ZERO;
            }
            true
        }
        k if k == Ev::Spawn as u8 || k == Ev::Pickup as u8 || k == Ev::Melee as u8 || k == Ev::Ride as u8 => known(a),
        // Siege: a tower's needle at someone gone from sight is dropped; a
        // minion's shot at them loses its end.
        k if k == Ev::Tower as u8 && e.part == 0 => known(a),
        k if k == Ev::Minion as u8 && e.part == 3 => {
            if !known(a) {
                e.end = e.pos;
            }
            true
        }
        _ => true,
    }
}

/// What client `s` may be told of an event: all of it, a heard version
/// (rounded place, no direction), or nothing (docs/DESIGN.md §8).
fn filter_event(w: &World, s: usize, eye: V3, e: &Event, known: &impl Fn(usize) -> bool) -> Option<EventState> {
    let a = e.a as usize;
    let full = EventState {
        // The client's queue numbers it.
        id: 0,
        kind: e.kind as u8,
        a: e.a,
        b: e.b,
        part: e.part,
        c: e.c,
        pos: e.pos,
        end: e.end,
    };
    let heard = |range: f32| {
        ((e.pos - eye).len() <= range).then(|| {
            let at = coarse(e.pos);
            EventState {
                part: HEARD,
                pos: at,
                end: at,
                ..full
            }
        })
    };
    match e.kind {
        // Hits are the two fighters' business; where the victim stood is
        // told only if this client may know it.
        Ev::Hit => {
            if a != s && e.b as usize != s {
                return None;
            }
            let mut hit = full;
            if !known(e.b as usize) {
                hide_victim(&mut hit);
            }
            Some(hit)
        }
        Ev::Shot if known(a) => Some(EventState { part: 0, ..full }),
        Ev::Shot => heard(HEAR_SHOT_M),
        Ev::Throw if known(a) => Some(full),
        Ev::Throw => heard(HEAR_THROW_M),
        Ev::Blast if known(a) || w.map.clear(eye, e.pos) => Some(full),
        Ev::Blast => heard(HEAR_SHOT_M),
        Ev::Kill => {
            let pos = if known(e.b as usize) { e.pos } else { V3::ZERO };
            Some(EventState { pos, ..full })
        }
        // Where someone spawned, picked up, swung, or got in or out: only if
        // seen.
        Ev::Spawn | Ev::Pickup | Ev::Melee | Ev::Ride => known(a).then_some(full),
        // A hull hit: the hitter's business and its riders'.
        Ev::VehicleHit => {
            let rides = w.fighters[s].riding().is_some_and(|(i, _)| i == e.part as usize);
            (a == s || rides).then_some(full)
        }
        // A wreck seen (its blast is sent as a Blast, heard or seen).
        Ev::Wreck => (known(a) || w.map.clear(eye, e.pos)).then_some(full),
        // A flag taken, dropped, returned or scored is announced to
        // everyone; where is a base or the flag's own public place.
        Ev::Flag => Some(full),
        // A node broken, a core's shield down, sudden death: everyone's;
        // who broke it is named (a kill feed's line) but never placed.
        Ev::Node => Some(full),
        // A card played: whole to whoever may know who played it (a hook is a
        // rope to where it bit), heard near by the rest. A rewind is told
        // where it can be seen: the place left and the place come back to
        // each by its own clear line, never one by the other.
        Ev::Card => {
            let seen = if e.c == sim::card::REWIND as u16 {
                a == s || w.map.clear(eye, e.pos + V3::new(0.0, 0.9, 0.0))
            } else {
                known(a)
            };
            if seen {
                Some(full)
            } else {
                heard(HEAR_THROW_M)
            }
        }
        // A tower's needle: only if this client may know whom it was at
        // (where it ends is where they are).
        Ev::Tower => {
            // Alive: one it just killed is in no snapshot's bodies.
            let seen = if e.part == 0 {
                a < MAX_FIGHTERS && known(a) && w.fighters[a].alive
            } else {
                sees_minion(w, s, eye, a)
            };
            seen.then_some(full)
        }
        // A minion: come out, hit, killed, or firing, as this client may
        // see it (a hit by them, always); a shot's end only if they may
        // know whom it was at.
        Ev::Minion => {
            let i = e.b as usize;
            let mine = e.part == 1 && a == s;
            if !mine && !(i < sim::consts::MAX_MINIONS && (sees_minion(w, s, eye, i) || dead_seen(w, s, eye, e))) {
                return None;
            }
            let end_ok = match e.part {
                3 => a < MAX_FIGHTERS && known(a) && w.fighters[a].alive,
                4 => a < sim::consts::MAX_MINIONS && sees_minion(w, s, eye, a),
                _ => true,
            };
            Some(if end_ok {
                full
            } else {
                EventState { end: e.pos, ..full }
            })
        }
        Ev::None => None,
    }
}
