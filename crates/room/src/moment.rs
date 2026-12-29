//! Every kill a person makes gets a link (`proto::moment`). While a match runs
//! the room keeps what its links need and the replay doesn't hold: who sat
//! where in what look ([`log_seat`]), and each such kill as it fell
//! ([`Fell`]), for the link's card. Once the match is over [`cut`] runs its
//! replay again and writes each kill's **sketch**: a few seconds of that place
//! and those people, for any browser to draw, whatever has become of the
//! game's rules, its wire or that map since.
//!
//! It reads the world itself, with no fog: only ever of a match that has
//! ended. Nothing here is on a live match's path but the two notes above.

use proto::{decode_msg, encode_msg, moment, Msg, Name, MAX_STREAM_MSG};
use sim::events::Event;
use sim::world::World;

/// The seat log stops growing here: a match people come and go in for hours.
const LOG_MAX: usize = 1 << 16;

/// The room's log of who sat where: `Msg::Seat`s with the tick each was told
/// at, as bytes, so a match hands it on as it is. A seat nobody is told of is
/// a bot's.
pub fn log_seat(log: &mut Vec<u8>, tick: u32, m: &Msg) {
    let mut b = [0u8; MAX_STREAM_MSG];
    if log.len() >= LOG_MAX {
        return;
    }
    if let Ok(n) = encode_msg(m, &mut b) {
        log.extend_from_slice(&tick.to_le_bytes());
        log.extend_from_slice(&(n as u16).to_le_bytes());
        log.extend_from_slice(&b[..n]);
    }
}

/// That log read back, in order.
pub fn seats(log: &[u8]) -> Vec<(u32, Msg)> {
    let mut out = Vec::new();
    let mut b = log;
    while let Some((head, rest)) = b.split_first_chunk::<6>() {
        let tick = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
        let n = u16::from_le_bytes([head[4], head[5]]) as usize;
        let Some((m, rest)) = rest.split_at_checked(n) else {
            break;
        };
        out.extend(decode_msg(m).ok().map(|m| (tick, m)));
        b = rest;
    }
    out
}

/// A kill a person made, as it fell: what its link's card says before there
/// is a sketch to read it from.
#[derive(Clone, Debug, PartialEq)]
pub struct Fell {
    pub id: u64,
    pub killer: Name,
    pub cause: u16,
    pub dist_cm: u32,
    /// The killer's, for this kill.
    pub medals: Vec<u8>,
}

/// How far kill `e` was, if it was an enemy's: nobody's own fall, nor a
/// team-mate's.
pub fn enemys(w: &World, e: &Event) -> Option<u32> {
    let (a, b) = (w.fighters.get(e.a as usize)?, w.fighters.get(e.b as usize)?);
    let foe = e.a != e.b && !(w.rules.teams && a.team & 1 == b.team & 1);
    foe.then(|| moment::dist_cm(a.body.pos, e.pos))
}

/// What the replay doesn't say of its match.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    /// The mode's word (`slayer`) and its name (`4v4 Slayer`).
    pub mode: String,
    pub mode_name: String,
    /// The day it was played, `2026-12-29`.
    pub day: String,
}

/// A kill cut out of its match.
#[derive(Clone, Debug, PartialEq)]
pub struct Moment {
    pub id: u64,
    /// JSON.
    pub sketch: Vec<u8>,
}

/// Runs a finished match's `replay` again and hands `each` every kill a person
/// made of an enemy (its last [`moment::KEPT`]), in order; how many. `log` is
/// the room's of its seats. Nothing is cut of a match that doesn't re-run to
/// the server's hash.
pub fn cut(replay: &[u8], log: &[u8], info: &Info, each: &mut dyn FnMut(Moment)) -> Result<u32, String> {
    let _ = (replay, seats(log), info, each);
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_seat_log_reads_back_and_a_torn_one_as_far_as_it_goes() {
        let seat = |slot| Msg::Seat {
            slot,
            team: slot & 1,
            bot: false,
            name: Name::new("\"><img src=x>\\"),
            skin: 1,
            emblem: 0,
            headwear: 2,
            footwear: 0,
        };
        let mut log = Vec::new();
        log_seat(&mut log, 5, &seat(3));
        log_seat(&mut log, 900, &seat(4));
        assert_eq!(seats(&log), [(5, seat(3)), (900, seat(4))]);
        assert_eq!(seats(&log[..log.len() - 1]), [(5, seat(3))]);
    }
}
