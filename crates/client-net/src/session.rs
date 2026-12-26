//! A connection's game side, whatever carries it (docs/DESIGN.md §2): the
//! hello, the welcome that starts the netcode (and refuses a map this build
//! doesn't know), the salt checked at the reveal, snapshots in and inputs
//! out. The browser's WebTransport (`web.rs`) and the native wtransport
//! (`native.rs`) only move bytes for it; neither decides anything here.

use proto::{encode_input, Msg, Name, Pass, MAX_DATAGRAM, PROTO_VER};
use sim::input::Input;
use sim::map::Map;

use crate::clip::Clipper;
use crate::core::NetCore;

/// Where a session's datagrams go. Sending never waits: a full queue drops
/// the datagram (the next carries every unacked input again).
pub trait Wire {
    /// Whether it went (false: dropped).
    fn send_datagram(&mut self, payload: &[u8]) -> bool;
}

/// The QUIC close code the server cuts a session with when it fell behind
/// on the stream (`server/src/outlet.rs` `CLOSE_BEHIND`).
pub const CLOSE_BEHIND: u32 = 1;

/// Why the connection ended, as a player reads it, from the close's code
/// and reason. Only the desktop gets them: wtransport closes with a plain
/// QUIC close, and a browser reads a code only from WebTransport's own
/// close (code 0 and no reason here, so the page says what it can).
pub fn close_why(code: u32, reason: &str) -> String {
    match (code, reason) {
        (CLOSE_BEHIND, _) => "the game fell too far behind (a slow connection, or the game was asleep)".into(),
        (_, r) if !r.is_empty() && r != "bye" => r.to_string(),
        _ => "the connection was lost".into(),
    }
}

/// Why the server said no, as a player reads it (`Msg::Refuse`).
pub fn refuse_why(reason: u8) -> &'static str {
    match reason {
        #[cfg(target_arch = "wasm32")]
        proto::REFUSE_VERSION => "this page is out of date: reload it",
        // The launcher updates it; a download, the release page.
        #[cfg(not(target_arch = "wasm32"))]
        proto::REFUSE_VERSION => "this build of oneshot is out of date: update it",
        proto::REFUSE_PASS => "Elo Pros' sign-in didn't check out: sign in again",
        proto::REFUSE_NEEDS_WALLET => "ranked needs a wallet linked to your Elo Pros account",
        proto::REFUSE_BUSY => "that wallet is already queued or playing",
        proto::REFUSE_BANNED => "that wallet is banned from ranked after a review: casual is open",
        proto::REFUSE_FULL => "the server is full or restarting: try again in a minute",
        proto::REFUSE_NO_PARTY => "that party has broken up",
        proto::REFUSE_PARTY_FULL => "that party is full",
        proto::REFUSE_FRIENDS_ONLY => "that party is for the leader's friends",
        proto::REFUSE_INVITE_ONLY => "that party is invite only: ask its leader to invite you",
        proto::REFUSE_KICKED => "the party's leader removed you",
        proto::REFUSE_NOT_LEADER => "only the party's leader can do that",
        proto::REFUSE_PARTY_MODE => "the party doesn't fit that game: too many, or ranked without everyone's wallet",
        proto::REFUSE_NOT_FRIEND => "you can invite your Elo Pros friends once you're signed in",
        proto::REFUSE_NOTHING_TO_WATCH => "no match to watch right now",
        proto::REFUSE_MATCH => "that match couldn't start (not everyone came, or it isn't here): queue again",
        _ => "the server is full",
    }
}

pub struct Session {
    pub core: NetCore,
    /// The welcome has come: a room, a seat, a clock.
    pub ready: bool,
    /// The map the welcome named.
    pub map_id: u8,
    /// Welcomes so far: a cup's entrant gets one a heat.
    pub welcomes: u32,
    /// The seat we took in a match being played is still its bot's, which
    /// plays on in it till our level is there (`room::Room::take_over`): the
    /// fighter in our snapshots isn't us yet, nor is what it does.
    pub awaited: bool,
    /// Datagrams the wire dropped.
    pub dropped: u32,
    /// Stream messages for the app, until it takes them.
    out: Vec<Msg>,
    /// A tape's session (`Session::replay`): its own fighter is drawn off
    /// the snapshots like everyone else's (`NetCore::watch`) and nothing
    /// it makes is sent.
    pub watch: bool,
    /// The last minute it was sent, for the clip key (`crate::clip`). On
    /// for every live session; a replay keeps none.
    clip: Option<Box<Clipper>>,
    /// Stream messages for the server, until the transport takes them.
    outgoing: Vec<Msg>,
    /// The welcome we last said `Msg::Loaded` for.
    loaded_for: u32,
    /// The snapshots taken in, cut into records: deltas are made whole
    /// against them (`proto::delta`).
    rx: proto::delta::Receiver,
}

impl Default for Session {
    fn default() -> Self {
        Session::new()
    }
}

impl Session {
    pub fn new() -> Session {
        Session {
            // A stand-in until the welcome names the seat.
            core: NetCore::new(0, 0, 0, sim::world::Rules::duel(), Map::proving_grounds()),
            ready: false,
            map_id: 0,
            welcomes: 0,
            awaited: false,
            dropped: 0,
            out: Vec::new(),
            watch: false,
            clip: Some(Box::default()),
            outgoing: Vec::new(),
            loaded_for: 0,
            rx: Default::default(),
        }
    }

    /// A live session that watches a match (`proto::MODE_WATCH`): it draws
    /// the followed player off the snapshots and sends no inputs.
    pub fn watching() -> Session {
        Session {
            watch: true,
            ..Session::new()
        }
    }

    /// The session a hello opens: a watcher's for `MODE_WATCH`.
    pub fn for_hello(hello: &Msg) -> Session {
        match hello {
            Msg::Hello { mode, .. } if *mode == proto::MODE_WATCH => Session::watching(),
            _ => Session::new(),
        }
    }

    /// A watcher asks to follow the next player.
    pub fn follow_next(&mut self) {
        if self.watch && self.ready {
            self.outgoing.push(Msg::Follow { slot: 0, team: 0 });
        }
    }

    /// The level for this welcome is all there: the server's countdown
    /// stops waiting for us (`Msg::Loaded`). Once a welcome.
    pub fn loaded(&mut self) {
        if self.ready && !self.watch && self.loaded_for != self.welcomes {
            self.loaded_for = self.welcomes;
            self.outgoing.push(Msg::Loaded);
        }
    }

    /// Stream messages for the server since the last call.
    pub fn take_outgoing(&mut self) -> Vec<Msg> {
        core::mem::take(&mut self.outgoing)
    }

    /// A session with no server behind it, for a tape (`tape::Replay`
    /// feeds it): it watches, and keeps no clip of its own.
    pub fn replay() -> Session {
        Session {
            watch: true,
            clip: None,
            ..Session::new()
        }
    }

    /// Keep at least `secs` seconds for the tape, not the clip key's minute
    /// (a recorder's session).
    pub fn clip_keep_s(&mut self, secs: f64) {
        if let Some(c) = self.clip.as_mut() {
            c.keep_s(secs);
        }
    }

    /// No clip key's memory (a test's or a tool's session).
    pub fn no_clips(&mut self) {
        self.clip = None;
    }

    /// A tape of at least the last `want_s` seconds (and the lead a film
    /// needs), or as much as is held; `None` with clips off or before the
    /// first snapshot (`clip::Clipper::tape`).
    pub fn clip_tape(&self, want_s: f64) -> Option<Vec<u8>> {
        self.clip.as_ref()?.tape(want_s)
    }

    /// Seconds a clip can reach back over now; 0 with clips off.
    pub fn clip_held_s(&self) -> f64 {
        self.clip.as_ref().map_or(0.0, |c| c.held_s())
    }

    /// The first message on the stream: who, what to play, and the party
    /// it comes with (its code; 0 for none).
    pub fn hello(name: &str, pass: Pass, mode: u8, look: proto::Look, party: u32) -> Msg {
        Msg::Hello {
            proto: PROTO_VER,
            name: Name::new(name),
            pass,
            mode,
            skin: look.skin,
            emblem: look.emblem,
            party,
            stamp: sim::STAMP,
            headwear: look.headwear,
            footwear: look.footwear,
            queued: proto::QueueMatch::NONE,
        }
    }

    /// [`Session::hello`] for a ranked match Elo Pros' queue sent us to.
    pub fn hello_queued(name: &str, pass: Pass, mode: u8, look: proto::Look, queued: proto::QueueMatch) -> Msg {
        let mut m = Session::hello(name, pass, mode, look, 0);
        if let Msg::Hello { queued: q, .. } = &mut m {
            *q = queued;
        }
        m
    }

    /// A stream message: a welcome starts the netcode, a reveal is checked
    /// against the welcome's commitment, the rest wait for the app.
    pub fn on_msg(&mut self, m: Msg) {
        if let Some(c) = self.clip.as_mut() {
            if !matches!(m, Msg::Welcome { .. }) {
                c.on_msg(&m);
            }
        }
        match m {
            welcome @ Msg::Welcome {
                slot,
                team,
                tick,
                rules,
                salt_commit,
                map,
                ..
            } => {
                // A map this build doesn't know: it is out of date, and
                // plays nothing more (not the last room's match either).
                let Some(m) = sim::map::by_id(map) else {
                    self.ready = false;
                    self.out.push(Msg::Refuse {
                        reason: proto::REFUSE_VERSION,
                    });
                    return;
                };
                // A room of its own: the clip starts again, once it's a
                // room this build can draw.
                if let Some(c) = self.clip.as_mut() {
                    c.on_welcome(welcome);
                }
                self.map_id = map;
                self.welcomes += 1;
                self.core = NetCore::new(slot, team, tick, rules, m);
                // Another room's snapshots are no base for this one's.
                self.rx.clear();
                self.core.watch = self.watch;
                self.core.salt_commit = salt_commit;
                self.ready = true;
                self.awaited = false;
            }
            // Told after the welcome, and again as it is handed over.
            Msg::Seat { slot, bot, .. } if slot == self.core.slot && !self.watch => {
                self.awaited = bot;
                self.out.push(m);
            }
            Msg::Reveal { salt } => {
                self.core.on_reveal(salt);
                self.out.push(m);
            }
            // A watcher follows another seat: its snapshots' own fighter is
            // that seat's from here.
            Msg::Follow { slot, team } if self.watch => {
                self.core.follow(slot, team);
                self.out.push(m);
            }
            m => self.out.push(m),
        }
    }

    /// A datagram that arrived at `at_ms` (the app's clock).
    pub fn on_datagram(&mut self, at_ms: f64, d: &[u8]) {
        let kind = proto::datagram_kind(d);
        if !self.ready || (kind != Some(proto::DG_SNAPSHOT) && kind != Some(proto::DG_DELTA)) {
            return;
        }
        // A delta whose base we never had is dropped, and so never acked:
        // the server's next is against one we have, or whole.
        if let Ok(s) = self.rx.take(d) {
            let had = self.core.stats.snapshots;
            self.core.on_snapshot(at_ms, &s);
            // Only what was drawn goes on the clip: an old one (late, or a
            // last heat's) is nothing a replay would show either. As it
            // came; the clip encodes it whole only where a tape needs it.
            if self.core.stats.snapshots != had {
                if let Some(c) = self.clip.as_mut() {
                    c.on_snapshot(at_ms, &s, d);
                }
            }
        }
    }

    /// Once a frame: advances the clock with the controls as they are and
    /// sends what is due.
    pub fn update(&mut self, now_ms: f64, input: Input, wire: &mut impl Wire) {
        if let Some(c) = self.clip.as_mut() {
            c.tick(now_ms);
        }
        if !self.ready {
            return;
        }
        let mut buf = [0u8; MAX_DATAGRAM];
        let dropped = &mut self.dropped;
        self.core.update_each(now_ms, input, |m| {
            let Ok(n) = encode_input(m, &mut buf) else { return };
            if !wire.send_datagram(&buf[..n]) {
                *dropped += 1;
            }
        });
    }

    /// Stream messages since the last call.
    pub fn take_messages(&mut self) -> Vec<Msg> {
        core::mem::take(&mut self.out)
    }
}
