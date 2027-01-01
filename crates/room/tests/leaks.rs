//! The leak gate (docs/DESIGN.md §17): whole matches (Doubles, an
//! eight-seat Gun Game, a sixteen-seat Big Team, Capture the Flag) with
//! one person seat (played by a bot, through the same input path a client
//! uses), every snapshot and stream message it is sent checked against the
//! server's true world. Fails if the client is told where an enemy is when
//! it could not see them, if fog hides an enemy in plain sight, if an
//! unseen fighter's shot carries a place or a direction, if a hidden
//! fighter's projectile (or a sticky stuck to someone unseen) is sent out
//! of sight, if an event tells more than fog allows (a hit or a hull hit
//! to anyone but its own, where an unseen victim stood, an unseen
//! fighter's spawn, pickup, swing or ride, a blast neither seen nor heard,
//! a wreck out of sight), if any bit of the salt crosses the wire before
//! the match is over, or if a medal tells more than the kill feed did.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};

use proto::{encode_msg, encode_snapshot, salt_commit, InputMsg, Msg, Name, Snapshot, MAX_DATAGRAM};
use room::fog::{plainly_sees, sees};
use room::{Room, HEARD, HEARD_GRID_M};
use sim::bot::Bot;
use sim::consts::{MAX_FIGHTERS, SHARE_FULL, SIEGE_NODES, TICK_HZ};
use sim::events::Kind as Ev;
use sim::fighter::Fighter;
use sim::geom::V3;
use sim::map::{Def, Map};
use sim::maps::ALL;
use sim::world::{Phase, Rules};

const SALT: (u64, u64) = (0x5a17_0123_4567_89ab, 0xfeed_beef_cafe_d00d);
/// The skin the person seat wears (the server checked it owns it).
const SKIN: u8 = 3;
const EMBLEM: proto::Emblem = proto::emblem(3, 2, 5, 9);
const HEADWEAR: u8 = 1;
const FOOTWEAR: u8 = 1;

/// Whether the 64 bits of `w` appear in `buf` at any bit offset (the wire
/// is bit-packed, so a leak need not be byte-aligned).
fn contains_bits(buf: &[u8], w: u64) -> bool {
    if buf.len() < 8 {
        return false;
    }
    for start in 0..=buf.len() - 8 {
        let mut window = 0u128;
        for (k, &b) in buf[start..(start + 9).min(buf.len())].iter().enumerate() {
            window |= (b as u128) << (8 * k);
        }
        for shift in 0..8 {
            if (window >> shift) as u64 == w {
                return true;
            }
        }
    }
    false
}

fn on_grid(v: f32) -> bool {
    let k = v / HEARD_GRID_M;
    (k - k.round()).abs() < 1e-4
}

struct Gate {
    room: Room,
    me: usize,
    history: VecDeque<[Fighter; MAX_FIGHTERS]>,
    vhistory: VecDeque<[sim::vehicle::Vehicle; sim::consts::MAX_VEHICLES]>,
    sent: Vec<Vec<u8>>,
    over: bool,
    revealed: Option<[u64; 2]>,
    commit: [u8; 32],
    checked: usize,
    hidden_seen: usize,
    proj_seen: usize,
    vehicles_seen: usize,
    drops_seen: usize,
    /// Others held in view (updated in an earlier snapshot), checked.
    held_seen: usize,
    /// Ticks between the room's snapshots.
    every: u32,
    /// The id of the next event not yet checked, and how many were.
    next_event: u16,
    events_seen: usize,
    stuck_seen: usize,
    /// Hulls sent in our bubble, checked, and those not drawn wholly in
    /// the past.
    near_seen: usize,
    /// Snapshots our fighter held a card in (Siege).
    cards_seen: usize,
    /// Cards told as they were played, ours or anyone's.
    plays_seen: usize,
    share_seen: usize,
    foot_seen: usize,
    /// The last snapshot's: each hull's share if near, which were sent,
    /// the one we rode.
    near_last: [Option<u8>; sim::consts::MAX_VEHICLES],
    shown_last: u8,
    mine_last: Option<usize>,
}

impl Gate {
    fn check_snapshot(&mut self, s: &Snapshot) {
        let c = self.room.client(self.me as u8).map(|c| (c.rtt_ms, c.playout as u32));
        let fog_lead = c.map_or(0.0, |(rtt, play)| room::fog::lead_s(rtt, play, self.every));
        let w = &self.room.world;
        let me = &w.fighters[self.me];
        let now = &self.history[0];
        // In view: updated in this snapshot, or held (a far one on a big
        // map, its last update repeated): a held one is one sent, and held
        // to the same checks.
        let sent: Vec<usize> = s.remotes().iter().map(|r| r.slot as usize).collect();
        assert!(
            (0..MAX_FIGHTERS).all(|q| s.held & (1 << q) == 0 || sent.contains(&q)),
            "tick {}: held {:016b} beyond {sent:?}",
            w.tick,
            s.held
        );
        self.held_seen += s.held.count_ones() as usize;
        let mate = |q: usize| q != self.me && w.rules.teams && w.fighters[q].team == me.team;
        // Nobody (`proto::NOBODY`, an event's fighter past the seats) is
        // never known.
        let known = |q: usize| q < MAX_FIGHTERS && (q == self.me || mate(q) || sent.contains(&q));
        // 22. Siege's cards ride our own record alone: ours, as the server
        // has them; an offer is told to nobody else (no other record has a
        // field for a card).
        let mine = &w.fighters[self.me];
        assert_eq!(
            (s.own.cards, s.own.offer, s.own.offer_left, s.own.hooked),
            (mine.cards, mine.offer, mine.offer_left, mine.hooked),
            "tick {}: our cards",
            w.tick
        );
        self.cards_seen += (mine.cards != [0; 2]) as usize;
        // Every kind on the wire has its check; no wildcard, so a new kind
        // doesn't compile until it has one.
        for k in sim::thing::Kind::ALL {
            match k {
                // 11. A fighter sent shows its overshield and camouflage
                // as they are now, and nothing more (never the
                // camouflage's time left).
                sim::thing::Kind::Fighter => {
                    for r in s.remotes() {
                        let t = proto::Remote::of(r.slot, &w.fighters[r.slot as usize]);
                        assert_eq!(
                            (r.over, r.cloak),
                            (t.over, t.cloak),
                            "tick {}: seat {}'s overshield or camouflage",
                            w.tick,
                            r.slot
                        );
                        // 21. One on foot in our bubble only while we live,
                        // on foot itself, exact as the server has it; 18.
                        // with the input it last ran.
                        if let Some(n) = r.near {
                            let f = &w.fighters[r.slot as usize];
                            self.foot_seen += 1;
                            assert!(me.active() && f.active() && f.ride == 0, "tick {}: near {r:?}", w.tick);
                            assert_eq!(
                                (r.pos, r.vel, n.duck),
                                (f.body.pos, f.body.vel, f.body.duck),
                                "tick {}: seat {} not exact",
                                w.tick,
                                r.slot
                            );
                            let ran = w.ran(r.slot as usize);
                            assert_eq!(
                                (n.mx, n.mz, n.jump, n.crouch),
                                (ran.mx, ran.mz, ran.held(sim::input::JUMP), ran.held(sim::input::CROUCH)),
                                "tick {}: seat {}'s input",
                                w.tick,
                                r.slot
                            );
                            assert!(s.held & (1 << r.slot) == 0, "tick {}: a held one near", w.tick);
                        }
                    }
                }
                // 8. A projectile is sent only if its owner is known to
                // this client or it is in clear line of sight.
                sim::thing::Kind::Projectile => {
                    let eye = me.eye();
                    for p in s.proj() {
                        self.proj_seen += 1;
                        let truth = w
                            .proj
                            .live()
                            .filter(|(_, t)| t.owner == p.owner && (t.pos - p.pos).len() < 0.05)
                            // Two of one owner's can lie a hair apart (both
                            // stickies thrown at one spot): the one sent.
                            .min_by(|a, b| (a.1.pos - p.pos).len().total_cmp(&(b.1.pos - p.pos).len()))
                            .map(|(_, t)| *t);
                        let t = truth.unwrap_or_else(|| panic!("tick {}: {p:?} is in no true projectile", w.tick));
                        assert!(
                            known(p.owner as usize) || w.map.clear(eye, t.pos),
                            "tick {}: a hidden fighter's projectile out of sight was sent: {p:?}",
                            w.tick
                        );
                        // 15. A sticky stuck to someone, or to a vehicle,
                        // only while they are sent: it goes where they go.
                        if t.kind == sim::world::ProjKind::Sticky && t.landed && t.target != sim::world::NO_TARGET {
                            self.stuck_seen += 1;
                            let on = t.target as usize;
                            let shown = if on < MAX_FIGHTERS {
                                known(on)
                            } else {
                                s.vehicles().iter().any(|v| v.slot as usize == on - MAX_FIGHTERS)
                            };
                            assert!(shown, "tick {}: a sticky on someone unseen: {p:?} on {on}", w.tick);
                        }
                    }
                }
                // Pad timers are public (room::build).
                sim::thing::Kind::Pad => {}
                // 11. Capture the Flag: a flag at home or on the floor is
                // public, where it truly is (its base, or where its
                // carrier fell or let go: told to everyone, as Halo's
                // waypoint is); a carried one names its carrier, never
                // where they are.
                sim::thing::Kind::Flag => {
                    assert_eq!(s.flags().len(), if w.rules.ctf { 2 } else { 0 });
                    for (t, f) in s.flags().iter().enumerate() {
                        let truth = &w.flags[t];
                        assert_eq!(f.state, truth.state, "tick {}: flag {t}", w.tick);
                        if f.state == sim::world::FLAG_HELD {
                            assert_eq!(f.carrier, truth.carrier);
                            assert_eq!(f.pos, V3::ZERO, "tick {}: a carried flag's place was sent", w.tick);
                        } else {
                            assert!(
                                (f.pos - truth.pos).len() < 0.05,
                                "tick {}: {f:?} is not where flag {t} is",
                                w.tick
                            );
                        }
                    }
                }
                // 12. Siege: a node's overload, whether it is broken and
                // what its ring holds are public, as Halo's territories
                // are; never who or how many stand in it.
                sim::thing::Kind::Node => {
                    let siege = w.rules.siege && w.map.siege.is_some();
                    assert_eq!(s.nodes().len(), if siege { SIEGE_NODES } else { 0 });
                    let pushed = if siege {
                        w.pushed.map(|p| (p / TICK_HZ) as u16)
                    } else {
                        [0; 2]
                    };
                    assert_eq!(s.pushed, pushed, "tick {}: how long each side has pushed", w.tick);
                    for (n, x) in s.nodes().iter().enumerate() {
                        let truth = &w.nodes[n];
                        assert_eq!(x.broken, truth.broken, "tick {}: node {n}", w.tick);
                        if !x.broken {
                            assert_eq!(x.held, truth.held, "tick {}: node {n}", w.tick);
                        }
                    }
                }
                // 13. Siege's minions: a true one, where it is; one of this
                // client's side, or one in clear line of its eye.
                sim::thing::Kind::Minion => {
                    if !w.rules.siege {
                        assert_eq!(s.minions().len(), 0);
                    }
                    let eye = me.eye();
                    for x in s.minions() {
                        let m = &w.minions[x.slot as usize];
                        assert!(m.alive && m.team == x.team, "tick {}: {x:?} is no minion", w.tick);
                        assert!(
                            (m.body.pos - x.pos).len() < 0.05,
                            "tick {}: {x:?} not where it is",
                            w.tick
                        );
                        let ours = w.rules.teams && m.team == me.team & 1;
                        let head = m.body.pos + V3::new(0.0, sim::consts::MINION_EYE, 0.0);
                        let chest = m.body.pos + V3::new(0.0, 0.9, 0.0);
                        assert!(
                            ours || w.map.clear(eye, head) || w.map.clear(eye, chest),
                            "tick {}: an enemy minion out of sight was sent: {x:?}",
                            w.tick
                        );
                    }
                }
                // 10. A gun on the floor only if it is a true one, in clear
                // line of this client's eye: one lying still from the eye
                // at some tick of the hold (where it lies was seen, and
                // stays known), one flying from the eye now; never by who
                // dropped it, so never where a hidden enemy fell. Or one it
                // stood in reach of in the hold: what it can take, it sees.
                sim::thing::Kind::Drop => {
                    let eye = me.eye();
                    for d in s.drops() {
                        self.drops_seen += 1;
                        let t = &w.drops[d.slot as usize];
                        assert!(
                            t.active && t.gun.arm == d.arm && (t.pos - d.pos).len() < 0.05,
                            "tick {}: {d:?} is no true drop",
                            w.tick
                        );
                        let look = t.pos + V3::new(0.0, room::DROP_LOOK_Y, 0.0);
                        let seen = if t.vel == V3::ZERO {
                            self.history.iter().any(|h| w.map.clear(h[self.me].eye(), look))
                        } else {
                            w.map.clear(eye, look)
                        } || self
                            .history
                            .iter()
                            .any(|h| h[self.me].active() && t.reach(h[self.me].body.pos));
                        assert!(seen, "tick {}: a drop out of sight was sent: {d:?}", w.tick);
                    }
                }
                // 9. A vehicle only if it is ours, someone we know rides
                // it, or it was in clear line in the last 16 ticks (from
                // any look ahead up to 300 ms); a rider named only if
                // known; and never one held back in plain sight.
                sim::thing::Kind::Vehicle => {
                    let mine = me.riding().map(|(i, _)| i);
                    assert_eq!(
                        s.own_vehicle.is_some(),
                        mine.is_some(),
                        "tick {}: our own vehicle",
                        w.tick
                    );
                    // 16. A driver's stick only to a rider behind it: never
                    // at the wheel, on foot, or of a hull nobody drives.
                    // (Which stick, room/tests/drive.rs.)
                    let behind = me
                        .riding()
                        .filter(|&(_, seat)| seat != sim::vehicle::DRIVER)
                        .map(|(i, _)| &w.vehicles[i]);
                    let driven = behind.is_some_and(|v| v.active && v.driver().is_some_and(|d| w.fighters[d].active()));
                    assert_eq!(s.drive.is_some(), driven, "tick {}: a driver's stick", w.tick);
                    let leads = [
                        0.0,
                        0.1,
                        0.2,
                        0.3,
                        room::fog::full_lead(fog_lead, 2, self.every),
                        room::fog::full_lead(fog_lead, room::fog::FAR_EVERY, self.every),
                    ];
                    for v in s.vehicles() {
                        self.vehicles_seen += 1;
                        let i = v.slot as usize;
                        let t = &w.vehicles[i];
                        // 17. A hull in our bubble only while we live,
                        // never our own.
                        // 18. Its stick the one it is driven by.
                        // 19. Exact, as the server has it.
                        // 20. Its share of our rewind moves a step a
                        // snapshot at most (it slides between our past and
                        // our present); coming in, whole if we drew it in
                        // the past last snapshot (sent, not ridden).
                        if let Some(n) = v.near {
                            self.near_seen += 1;
                            assert!(me.active() && mine != Some(i), "tick {}: a bubble hull {v:?}", w.tick);
                            // A driver we may not know is as nobody at the
                            // wheel: no stick, and in or out as an empty seat
                            // would be (room/tests/bubble.rs).
                            let stick = w.drive_stick(i).filter(|_| t.driver().is_none_or(&known));
                            assert_eq!(n.stick, stick, "tick {}: hull {i}'s stick", w.tick);
                            assert_eq!(
                                (v.pos, v.vel, n.grounded),
                                (t.pos, t.vel, t.grounded),
                                "tick {}: hull {i} not exact",
                                w.tick
                            );
                            // A one-seater's tank and roll's wait, its own.
                            assert_eq!(
                                (n.boost, n.rest, n.trick_cool, n.jump),
                                if t.kind == sim::vehicle::TRUCK {
                                    (0, 0, 0, false)
                                } else {
                                    (t.boost, t.rest, t.trick_cool, t.jump)
                                },
                                "tick {}: hull {i}'s tank",
                                w.tick
                            );
                            // The most a share moves in a snapshot: the
                            // shortest blend's step at this rate, rounded up.
                            let blend = (room::bubble::BLEND_MIN_MS as u32 * TICK_HZ / 1000 / self.every).max(1);
                            let step = SHARE_FULL.div_ceil(blend as u8);
                            match self.near_last[i] {
                                Some(was) => assert!(
                                    n.share.abs_diff(was) <= step,
                                    "tick {}: hull {i}'s share {was} -> {}",
                                    w.tick,
                                    n.share
                                ),
                                None if self.shown_last & (1 << i) != 0 && self.mine_last != Some(i) => assert_eq!(
                                    n.share, SHARE_FULL,
                                    "tick {}: hull {i} came in off the render tick",
                                    w.tick
                                ),
                                None => {}
                            }
                            self.share_seen += (n.share < SHARE_FULL) as usize;
                        } else if let (Some(was), true) = (
                            self.near_last[i],
                            me.active() && mine.is_none() && self.mine_last.is_none(),
                        ) {
                            // Going out while still sent: whole when it went.
                            assert_eq!(was, SHARE_FULL, "tick {}: hull {i} left off the render tick", w.tick);
                        }
                        for &x in &v.seats {
                            assert!(
                                x == 0 || known(x as usize - 1),
                                "tick {}: an unknown rider named: {v:?}",
                                w.tick
                            );
                        }
                        // 21. How it looks is the hull's own (a flier's
                        // nose and roll, a one-seater's boost), and only a
                        // one-seater's.
                        let look = if t.kind == sim::vehicle::TRUCK {
                            (sim::vehicle::TRUCK, 0, 0, false)
                        } else {
                            let flier = t.kind == sim::vehicle::FLIER;
                            (
                                t.kind,
                                if flier { t.pitch } else { 0 },
                                if flier { t.trick } else { 0 },
                                t.boosting,
                            )
                        };
                        assert_eq!(
                            (v.kind, v.pitch, v.trick, v.boosting),
                            look,
                            "tick {}: hull {i}'s look",
                            w.tick
                        );
                        // 21b. A dead engine (a charged bolt's) is the
                        // hull's own, seen by whoever sees it.
                        assert_eq!(v.stalled, t.stall > 0, "tick {}: hull {i}'s stall", w.tick);
                        let ridden = t.seats.iter().any(|&x| x != 0 && known(x as usize - 1));
                        let seen = self.history.iter().zip(&self.vhistory).any(|(h, hv)| {
                            hv[i].active
                                && leads
                                    .iter()
                                    .any(|&l| room::fog::sees_vehicle(&w.map, h[self.me].eye(), &hv[i], l))
                        });
                        assert!(
                            mine == Some(i) || ridden || seen,
                            "tick {}: a hidden vehicle was sent: {v:?}",
                            w.tick
                        );
                    }
                    for (i, t) in w.vehicles.live() {
                        let sent = s.vehicles().iter().any(|v| v.slot as usize == i);
                        assert!(
                            sent || mine == Some(i) || !room::fog::plainly_sees_vehicle(&w.map, me.eye(), t),
                            "tick {}: vehicle {i} in plain sight but not sent",
                            w.tick
                        );
                    }
                    self.near_last = [None; sim::consts::MAX_VEHICLES];
                    self.shown_last = 0;
                    for v in s.vehicles() {
                        self.near_last[v.slot as usize] = v.near.map(|n| n.share);
                        self.shown_last |= 1 << v.slot;
                    }
                    self.mine_last = mine;
                }
            }
        }
        for (q, f) in w.fighters.iter().enumerate() {
            if q == self.me || mate(q) || !f.seated {
                continue;
            }
            if sent.contains(&q) {
                // 1. Never sent while far from visible: a check looser
                // than fog's. Seen from any look-ahead up to 300 ms
                // (fog's own among them, stretched for near and far pairs'
                // full looks: a point further along a path is
                // not a superset of a nearer one) leaning up to 0.7 m, in
                // the last 16 ticks.
                let leads = [
                    fog_lead,
                    room::fog::full_lead(fog_lead, 2, self.every),
                    room::fog::full_lead(fog_lead, room::fog::FAR_EVERY, self.every),
                    0.0,
                    0.05,
                    0.1,
                    0.15,
                    0.2,
                    0.25,
                    0.3,
                ];
                // A rewind took it away: nothing before it counts, for who
                // saw it leave didn't see where it went.
                let since = match w.jumped[q] {
                    0 => self.history.len(),
                    t => (w.tick - t).max(1) as usize,
                };
                let near = self.history.iter().take(since).any(|h| {
                    leads.iter().any(|&l| {
                        [room::fog::PEEK_M, 0.7]
                            .iter()
                            .any(|&p| sees(&w.map, &h[self.me], &h[q], l, p))
                    })
                });
                assert!(
                    near,
                    "{} tick {}: seat {q} sent while hidden from every angle: me {:?} them {:?} alive {} teams {}",
                    w.map.name, w.tick, me.body.pos, f.body.pos, f.alive, w.rules.teams
                );
            } else {
                // 2. Never hidden while plainly visible, unless camouflaged
                // past its range (`room::fog::camouflaged`), which the
                // hold lets fade.
                let cloaked = self.history.iter().any(|h| room::fog::camouflaged(&h[self.me], &h[q]));
                assert!(
                    cloaked || !plainly_sees(&w.map, me, &now[q]),
                    "tick {}: seat {q} in plain sight but not sent",
                    w.tick
                );
                self.hidden_seen += 1;
            }
        }
        // Each event as it was first told (its id new): a resend carries
        // what fog allowed then, so it is checked once, against the fog of
        // the snapshot that first carried it (`room::build`'s filter and
        // its refog before a first send).
        let eyes: Vec<V3> = self.history.iter().map(|h| h[self.me].eye()).collect();
        let rode = |i: usize| {
            self.history
                .iter()
                .any(|h| h[self.me].riding().is_some_and(|(r, _)| r == i))
        };
        let heard_ok = |e: &proto::EventState, range: f32| {
            let slack = HEARD_GRID_M * 0.87;
            e.part == HEARD
                && on_grid(e.pos.x)
                && on_grid(e.pos.y)
                && on_grid(e.pos.z)
                && e.pos == e.end
                && eyes.iter().any(|&eye| (e.pos - eye).len() <= range + slack)
        };
        let seen_at = |p: V3| eyes.iter().any(|&eye| w.map.clear(eye, p));
        for e in s.events() {
            if e.id.wrapping_sub(self.next_event) >= 0x8000 {
                continue;
            }
            self.next_event = e.id.wrapping_add(1);
            self.events_seen += 1;
            let (a, b) = (e.a as usize, e.b as usize);
            let kind = |k: Ev| e.kind == k as u8;
            // 20. A tower's needle at someone hidden: never (its end is
            // where they are); a minion's shot at them: no end.
            if kind(Ev::Tower) && e.part == 0 {
                assert!(known(a), "tick {}: a tower's needle at a hidden fighter: {e:?}", w.tick);
            }
            if kind(Ev::Minion) && e.part == 3 && !known(a) {
                assert_eq!(e.end, e.pos, "tick {}: a minion's shot placed a hidden fighter", w.tick);
            }
            if kind(Ev::Tower) || kind(Ev::Minion) {
                continue;
            }
            // 21. A card played: whole only by someone this client knows,
            // a rewind's two places only where each is in clear line; else
            // heard (rounded, within earshot).
            if kind(Ev::Card) {
                let whole = if e.c == sim::card::REWIND as u16 {
                    a == self.me || seen_at(e.pos + V3::new(0.0, 0.9, 0.0))
                } else {
                    known(a)
                };
                assert!(
                    whole || heard_ok(e, room::HEAR_THROW_M),
                    "tick {}: an unseen card: {e:?}",
                    w.tick
                );
                self.plays_seen += 1;
            }
            // 3. An unseen fighter's shot or throw: heard, rounded, no aim.
            if (kind(Ev::Shot) || kind(Ev::Throw)) && !known(a) {
                assert_eq!(e.part, HEARD, "tick {}: an unseen fighter's shot sent whole", w.tick);
                assert!(on_grid(e.pos.x) && on_grid(e.pos.y) && on_grid(e.pos.z), "{e:?}");
                assert_eq!(e.pos, e.end, "a heard shot names no direction");
            }
            // 6. Where an unseen fighter spawned, picked up, swung, or got
            // in or out of a vehicle: never.
            assert!(
                !(kind(Ev::Spawn) || kind(Ev::Pickup) || kind(Ev::Melee) || kind(Ev::Ride)) || known(a),
                "tick {}: {e:?} about an unseen fighter",
                w.tick
            );
            // 12. A hit only to its two fighters; a hit or a kill names
            // where its victim stood only if this client knows the victim.
            if kind(Ev::Hit) {
                assert!(
                    a == self.me || b == self.me,
                    "tick {}: someone else's hit: {e:?}",
                    w.tick
                );
            }
            if (kind(Ev::Hit) || kind(Ev::Kill)) && !known(b) {
                assert_eq!(e.pos, V3::ZERO, "tick {}: where an unseen victim stood: {e:?}", w.tick);
            }
            // A hit on someone unseen says no more than that: not who, not
            // what it struck, not how hard.
            if kind(Ev::Hit) && !known(b) {
                assert_eq!(
                    (e.b, e.part, e.c),
                    (proto::NOBODY, 0, 0),
                    "tick {}: an unseen victim named by a hit: {e:?}",
                    w.tick
                );
            }
            // 13. A hull hit only to its hitter and the vehicle's riders.
            if kind(Ev::VehicleHit) {
                assert!(
                    a == self.me || rode(e.part as usize),
                    "tick {}: someone else's hull hit: {e:?}",
                    w.tick
                );
            }
            // 14. A blast seen (its maker known, or in clear line) or heard
            // (rounded, within earshot); a wreck only seen.
            if kind(Ev::Blast) && !(known(a) || seen_at(e.pos)) {
                assert!(
                    heard_ok(e, room::HEAR_SHOT_M),
                    "tick {}: an unseen blast: {e:?}",
                    w.tick
                );
            }
            if kind(Ev::Wreck) {
                assert!(
                    known(a) || seen_at(e.pos),
                    "tick {}: a wreck out of sight: {e:?}",
                    w.tick
                );
            }
        }
        self.checked += 1;
    }
}

#[test]
fn nothing_a_client_should_not_know_reaches_it_in_doubles() {
    gate(
        Map::proving_grounds(),
        Rules {
            score_limit: 25,
            time_limit_ms: 120_000,
            ..Rules::doubles()
        },
    );
}

#[test]
fn nothing_a_client_should_not_know_reaches_it_on_any_map() {
    // A Big Team map is not gated at four seats or eight: across it they meet
    // too seldom in two minutes for the gate to mean anything. Big Team's
    // gates below play it with sixteen.
    for rules in [Rules::doubles(), Rules::ffa()] {
        let rules = Rules {
            score_limit: 25,
            time_limit_ms: 120_000,
            ..rules
        };
        gates(|d| !d.big(), rules, room::SNAP_EVERY);
    }
}

#[test]
fn nothing_a_client_should_not_know_reaches_it_in_big_team() {
    gates(|_| true, big_team(), room::SNAP_EVERY);
}

#[test]
fn nothing_a_client_should_not_know_reaches_it_at_a_slower_snapshot_rate() {
    // A mode given its own rate (the server's `--big-snapshot-hz`): fog
    // holds a pair as many snapshots, never longer than it could be seen.
    gates(|d| d.big(), big_team(), 4);
}

#[test]
fn nothing_a_client_should_not_know_reaches_it_in_ctf() {
    let rules = Rules {
        time_limit_ms: 120_000,
        ..Rules::ctf()
    };
    let drops = gates(|d| d.flags.len() == 2, rules, room::SNAP_EVERY);
    // Over them all: eight on a map as big as Icefall may see none lie.
    assert!(drops > 100, "only {drops} drops sent to check");
}

#[test]
fn nothing_a_client_should_not_know_reaches_it_in_siege() {
    let rules = Rules {
        time_limit_ms: 120_000,
        ..Rules::siege()
    };
    gates(|d| d.siege.len() == SIEGE_NODES, rules, room::SNAP_EVERY);
}

#[test]
fn nothing_a_client_should_not_know_reaches_it_in_gun_game() {
    gate(
        Map::proving_grounds(),
        Rules {
            time_limit_ms: 120_000,
            ..Rules::gun_game()
        },
    );
}

/// Two minutes of Big Team, for the gates.
fn big_team() -> Rules {
    Rules {
        score_limit: 60,
        time_limit_ms: 120_000,
        ..Rules::big_team()
    }
}

/// [`gate_at`] on each map that is `of` the kind, as many at a time as there
/// are cores: what they count, between them.
fn gates(of: fn(&Def) -> bool, rules: Rules, every: u32) -> usize {
    let maps: Vec<_> = ALL.into_iter().filter(|d| of(d)).collect();
    let next = AtomicUsize::new(0);
    let some = || {
        let mut n = 0;
        while let Some(d) = maps.get(next.fetch_add(1, Ordering::Relaxed)) {
            n += gate_at(d.build(), rules, every);
        }
        n
    };
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    std::thread::scope(|on| {
        let all: Vec<_> = (0..cores).map(|_| on.spawn(some)).collect();
        all.into_iter().map(|g| g.join().expect("its gate")).sum()
    })
}

/// One match of `rules` on `map`, the person in the first seat, checked
/// from start to end; the drops it was sent.
fn gate(map: Map, rules: Rules) -> usize {
    gate_at(map, rules, room::SNAP_EVERY)
}

/// [`gate`], the room's snapshots `every` ticks apart.
fn gate_at(map: Map, rules: Rules, every: u32) -> usize {
    let mut room = Room::new(map, rules, 77, SALT);
    room.set_snap_every(every);
    // Shares on the wire as they will be: sliding between past and present.
    room.bubble_live = true;
    // What the checks look back over: fog's hold, and two snapshots more.
    let looks = (room::fog::hold_ticks(every) + 2 * every) as usize;
    let (slot, out) = room
        .join(
            Name::new("gate"),
            proto::Look {
                skin: SKIN,
                emblem: EMBLEM,
                headwear: HEADWEAR,
                footwear: FOOTWEAR,
            },
        )
        .unwrap();
    let Some((
        _,
        Msg::Welcome {
            salt_commit: commit, ..
        },
    )) = out.first().copied()
    else {
        panic!("no welcome")
    };
    let me = slot as usize;
    let mut g = Gate {
        room,
        me,
        history: VecDeque::new(),
        vhistory: VecDeque::new(),
        sent: Vec::new(),
        over: false,
        revealed: None,
        commit,
        checked: 0,
        hidden_seen: 0,
        proj_seen: 0,
        vehicles_seen: 0,
        drops_seen: 0,
        held_seen: 0,
        every,
        next_event: 0,
        events_seen: 0,
        stuck_seen: 0,
        near_seen: 0,
        cards_seen: 0,
        plays_seen: 0,
        share_seen: 0,
        foot_seen: 0,
        near_last: [None; sim::consts::MAX_VEHICLES],
        shown_last: 0,
        mine_last: None,
    };
    for (_, m) in &out {
        check_seat(m, slot);
        let mut b = [0u8; 256];
        let n = encode_msg(m, &mut b).unwrap();
        g.sent.push(b[..n].to_vec());
    }

    let mut driver = Bot::new(5, me, 0.6);
    let mut feed: Vec<(u8, u8)> = Vec::new();
    let (mut medals, mut carnage) = (0, 0);
    let mut acked = 0u32;
    let mut buf = [0u8; MAX_DATAGRAM];
    let mut rx = proto::delta::Receiver::default();
    // Past the clock: Capture the Flag's sudden death too, and Siege's.
    let overtime = if rules.ctf {
        sim::consts::SUDDEN_DEATH_MS / 1000
    } else if rules.siege {
        sim::consts::SIEGE_SUDDEN_DEATH_MS / 1000
    } else {
        0
    };
    for t in 0..TICK_HZ * (125 + overtime) {
        let now = t as f64 * 1000.0 / TICK_HZ as f64;
        // The person seat plays through the client's path: a frame a tick,
        // acking the newest snapshot, a 4-tick playout.
        let mut m = InputMsg {
            ack_tick: acked,
            playout: 4,
            first_seq: 1000 + t,
            n: 1,
            ..InputMsg::default()
        };
        m.frames[0] = driver.think(&g.room.world, me);
        g.room.on_input(slot, &m, now);
        // What goes on the wire, deltas and all, made whole as the client
        // does: exactly the snapshot checked.
        let mut snaps: Vec<(u8, Snapshot, Vec<u8>)> = Vec::new();
        let mut out = Vec::new();
        g.room
            .step_into(now, &mut out, |q, s, b| snaps.push((q, *s, b.to_vec())));
        g.history.push_front(g.room.world.fighters);
        g.history.truncate(looks);
        g.vhistory.push_front(*g.room.world.vehicles);
        g.vhistory.truncate(looks);
        for (_, s, wire) in &snaps {
            acked = s.tick;
            g.check_snapshot(s);
            let n = encode_snapshot(s, &mut buf).unwrap();
            let made = rx.take(wire).expect("the client makes every snapshot whole");
            assert_eq!(made, proto::decode_snapshot(&buf[..n]).unwrap(), "tick {}", s.tick);
            if !g.over {
                g.sent.push(wire.clone());
            }
        }
        for (to, m) in &out {
            if to.is_some_and(|t| t != slot) {
                continue;
            }
            if let Msg::Reveal { salt } = m {
                assert!(g.over, "the salt was revealed before the match ended");
                g.revealed = Some(*salt);
                continue;
            }
            check_seat(m, slot);
            check_medal(m, slot, g.over, &mut feed);
            medals += matches!(m, Msg::Medal { .. }) as u32;
            carnage += matches!(m, Msg::Carnage { .. }) as u32;
            if let Msg::Phase { phase, .. } = m {
                g.over |= *phase == Phase::Over as u8;
            }
            let mut b = [0u8; 256];
            let n = encode_msg(m, &mut b).unwrap();
            g.sent.push(b[..n].to_vec());
        }
        if g.revealed.is_some() {
            break;
        }
    }

    assert!(g.over, "the match never ended");
    // 4. Not one bit of the salt before the end.
    for b in &g.sent {
        assert!(
            !contains_bits(b, SALT.0) && !contains_bits(b, SALT.1),
            "the salt crossed the wire"
        );
    }
    // 5. The reveal is the salt, and matches the welcome's commitment.
    assert_eq!(g.revealed, Some([SALT.0, SALT.1]));
    assert_eq!(salt_commit([SALT.0, SALT.1]), g.commit);
    // The gate only means something if fog actually hid someone.
    assert!(g.checked > 1000, "{} snapshots checked", g.checked);
    assert!(g.hidden_seen > 100, "fog hid an enemy only {} times", g.hidden_seen);
    assert!(g.proj_seen > 100, "only {} projectiles sent to check", g.proj_seen);
    assert!(g.events_seen > 100, "only {} events sent to check", g.events_seen);
    if !g.room.world.rules.gun_game && !g.room.world.rules.ctf {
        assert!(g.drops_seen > 100, "only {} drops sent to check", g.drops_seen);
    }
    // A wide map holds far ones between their updates; the gate checks them.
    let wide = |d: &sim::map::Def| d.big() && d.hi.0 - d.lo.0 > room::WIDE_M;
    if sim::maps::ALL.iter().any(|d| d.id == g.room.world.map.id && wide(d)) {
        assert!(g.held_seen > 100, "only {} held to check", g.held_seen);
    }
    if !g.room.world.map.vehicles.is_empty() {
        assert!(g.vehicles_seen > 100, "only {} vehicles sent to check", g.vehicles_seen);
        assert!(g.near_seen > 300, "only {} bubble hulls sent to check", g.near_seen);
        assert!(g.share_seen > 100, "only {} drawn off the render tick", g.share_seen);
    }
    if g.room.world.cards_on() {
        assert!(
            g.cards_seen > 100,
            "only {} snapshots with a card to check",
            g.cards_seen
        );
        assert!(g.plays_seen > 10, "only {} cards played to check", g.plays_seen);
    }
    assert!(medals > 0, "no medal to check");
    assert_eq!(
        carnage as usize,
        g.room.world.fighters.iter().filter(|f| f.seated).count(),
        "carnage rows"
    );
    g.drops_seen
}

/// Check 7: skins, emblems and gear are public by design
/// (docs/DESIGN.md §15) and say nothing of the world. A seat names the
/// look its person was checked to wear, and a bot's is the standard one.
fn check_seat(m: &Msg, me: u8) {
    if let Msg::Seat {
        slot,
        bot,
        skin,
        emblem,
        headwear,
        footwear,
        ..
    } = *m
    {
        let mine = slot == me && !bot;
        assert_eq!(
            skin,
            if mine { SKIN } else { proto::SKIN_STANDARD },
            "seat {slot}'s skin"
        );
        assert_eq!(
            emblem,
            if mine { EMBLEM } else { proto::EMBLEM_NONE },
            "seat {slot}'s emblem"
        );
        assert_eq!(
            (headwear, footwear),
            if mine {
                (HEADWEAR, FOOTWEAR)
            } else {
                (proto::GEAR_NONE, proto::GEAR_NONE)
            },
            "seat {slot}'s gear"
        );
    }
}

/// Check 8: a medal says no more than the kill feed. Someone else's
/// medal is a public one, for a kill the feed already told this client;
/// the carnage report comes once the match is over.
fn check_medal(m: &Msg, me: u8, over: bool, feed: &mut Vec<(u8, u8)>) {
    match *m {
        Msg::Kill { killer, victim, .. } => feed.push((killer, victim)),
        Msg::Medal { slot, medal, victim } => {
            let info = proto::medal::info(medal);
            assert!(
                slot == me || info.public,
                "seat {slot}'s {} was sent to {me}",
                info.name
            );
            if info.public {
                assert!(
                    feed.contains(&(slot, victim)),
                    "{} for {slot} on {victim}, a kill the feed never told",
                    info.name
                );
            }
        }
        Msg::Carnage { slot, .. } => assert!(over, "seat {slot}'s carnage report before the end"),
        _ => {}
    }
}

#[test]
fn the_bit_scan_finds_unaligned_words() {
    let w = 0x0123_4567_89ab_cdefu64;
    for shift in 0..8 {
        let v = (w as u128) << (shift + 8);
        let b = v.to_le_bytes();
        assert!(contains_bits(&b, w), "shift {shift}");
    }
    assert!(!contains_bits(&[0u8; 32], w));
}
