//! A tape: everything a session was sent, and when, so the same client can
//! draw it again (the clip key, `crate::clip`; film mode, the client's
//! `film.rs`). After Gates' `client/src/film.rs` (MIT).
//!
//! An entry is a stream message or a snapshot datagram, as bytes off the
//! wire (whole, or a delta against one before it on the tape), with the
//! session clock it was taken in at (ms). A [`Replay`] hands them back to
//! an ordinary [`Session`] at the same clock, through the same `on_msg` and
//! `on_datagram` the transports call, so everything downstream (the deltas
//! made whole, the netcode's clock, its interpolation, the kill cam) runs
//! exactly as it did live. Nothing on a tape is more than this client was sent: fog
//! shaped every snapshot on the server (`room/src/fog.rs`), and a replay
//! can only draw what it holds.
//!
//! The session that plays a tape **watches** (`Session::replay`): there is
//! no input to predict its own fighter from, so that fighter is drawn off
//! the snapshots between two of them like everyone else
//! (`NetCore::watch`), and nothing it makes is sent anywhere.
//!
//! A tape is wire bytes, so it is only good for the build that speaks its
//! wire: the header carries `PROTO_VER` and [`read`] refuses any other.

use proto::decode_msg;
pub use proto::tape::*;

use crate::session::{Session, Wire};

/// Where a replayed session's datagrams go: nowhere.
pub struct Nowhere;

impl Wire for Nowhere {
    fn send_datagram(&mut self, _: &[u8]) -> bool {
        true
    }
}

/// A tape's end of a replayed session: each frame the clock moves on and
/// whatever the tape holds up to it goes in.
#[derive(Clone, Debug)]
pub struct Replay {
    tape: Tape,
    next: usize,
    /// The session clock the replay has reached, ms.
    pub clock_ms: f64,
}

impl Replay {
    pub fn new(tape: Tape) -> Replay {
        Replay {
            tape,
            next: 0,
            clock_ms: 0.0,
        }
    }

    pub fn tape(&self) -> &Tape {
        &self.tape
    }

    pub fn end_ms(&self) -> f64 {
        self.tape.end_ms()
    }

    /// Every entry has gone in.
    pub fn done(&self) -> bool {
        self.next >= self.tape.entries.len()
    }

    /// Hands `s` every entry at or before the clock, as a transport does:
    /// messages to `on_msg`, datagrams to `on_datagram` at the clock they
    /// came in at. Returns how many went in.
    pub fn feed(&mut self, s: &mut Session) -> usize {
        let mut fed = 0;
        while let Some(e) = self.tape.entries.get(self.next) {
            if e.t_ms > self.clock_ms {
                break;
            }
            match e.lane {
                Lane::Msg => {
                    if let Ok(m) = decode_msg(&e.bytes) {
                        s.on_msg(m);
                    }
                }
                Lane::Datagram => s.on_datagram(e.t_ms, &e.bytes),
            }
            self.next += 1;
            fed += 1;
        }
        fed
    }

    /// One frame of a replayed session: what the tape holds to the clock,
    /// then the session's frame at it (its interpolation; nothing is sent).
    pub fn frame(&mut self, s: &mut Session) {
        self.feed(s);
        s.update(self.clock_ms, sim::input::Input::default(), &mut Nowhere);
    }

    /// Runs the tape on to `to_ms` without drawing it, in steps of `step_ms`
    /// (a snapshot's interval is plenty: the netcode's clock is estimated
    /// from arrivals, so each one must go in at its own time). What the
    /// steps made for effects is dropped: it happened off screen. The
    /// stream's messages are kept for whoever reads them (who sits where).
    pub fn seek(&mut self, s: &mut Session, to_ms: f64, step_ms: f64) {
        let step = step_ms.max(1.0);
        while self.clock_ms + step <= to_ms {
            self.clock_ms += step;
            self.frame(s);
            s.core.drain_events(self.clock_ms);
        }
        if self.clock_ms < to_ms {
            self.clock_ms = to_ms;
            self.frame(s);
            s.core.drain_events(self.clock_ms);
        }
    }
}
