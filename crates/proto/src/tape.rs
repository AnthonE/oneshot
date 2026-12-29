//! A tape: everything a session was sent, and when, as bytes. An entry is a
//! stream message or a snapshot datagram off the wire (whole, or a delta
//! against one before it on the tape) with the clock it came in at, ms. The
//! client keeps one of a live match and plays one (`client_net::tape`); the
//! room writes one of a kill (`room::moment`).
//!
//! A tape is wire bytes, so it is only good for the build that speaks its
//! wire: the header carries `PROTO_VER` and [`read`] refuses any other.

use crate::{decode_msg, encode_msg, Msg, MAX_STREAM_MSG, PROTO_VER};

pub const MAGIC: &[u8; 8] = b"ONESHOTT";
/// Magic and the wire's version.
pub const HEADER_BYTES: usize = 12;
/// An entry ahead of its bytes: the clock (f64), the lane, the length.
pub const ENTRY_BYTES: usize = 8 + 1 + 4;
/// The most an entry may hold: a datagram's or a stream message's.
pub const MAX_ENTRY: usize = if crate::MAX_DATAGRAM > MAX_STREAM_MSG {
    crate::MAX_DATAGRAM
} else {
    MAX_STREAM_MSG
};

/// Which way an entry came in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lane {
    /// A snapshot datagram.
    Datagram = 0,
    /// A stream message ([`Msg`], encoded).
    Msg = 1,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// The session clock it was taken in at, ms from the tape's start.
    pub t_ms: f64,
    pub lane: Lane,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tape {
    pub entries: Vec<Entry>,
}

impl Tape {
    /// The clock of the last entry: how much match the tape holds.
    pub fn end_ms(&self) -> f64 {
        self.entries.last().map_or(0.0, |e| e.t_ms)
    }

    /// The first welcome on the tape, which names its seat and its map.
    pub fn welcome(&self) -> Option<Msg> {
        self.messages().find(|m| matches!(m, Msg::Welcome { .. }))
    }

    /// The map the tape's welcome names.
    pub fn map(&self) -> Option<u8> {
        match self.welcome()? {
            Msg::Welcome { map, .. } => Some(map),
            _ => None,
        }
    }

    /// Every stream message on the tape, decoded, in order.
    pub fn messages(&self) -> impl Iterator<Item = Msg> + '_ {
        self.entries
            .iter()
            .filter(|e| e.lane == Lane::Msg)
            .filter_map(|e| decode_msg(&e.bytes).ok())
    }
}

pub fn write_header(out: &mut Vec<u8>) {
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&u32::from(PROTO_VER).to_le_bytes());
}

pub fn write_entry(out: &mut Vec<u8>, t_ms: f64, lane: Lane, bytes: &[u8]) {
    out.extend_from_slice(&t_ms.to_le_bytes());
    out.push(lane as u8);
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(bytes);
}

/// A stream message as an entry's bytes.
pub fn msg_bytes(m: &Msg) -> Option<Vec<u8>> {
    let mut buf = [0u8; MAX_STREAM_MSG];
    let n = encode_msg(m, &mut buf).ok()?;
    Some(buf[..n].to_vec())
}

/// A whole tape from its bytes. A torn tail is an error with its offset,
/// never a shorter tape; a tape from another wire says so.
pub fn read(all: &[u8]) -> Result<Tape, String> {
    let mut c = Cursor { all, at: 0 };
    if c.take(8)? != MAGIC {
        return Err("not a oneshot tape".into());
    }
    let ver = c.u32()?;
    if ver != u32::from(PROTO_VER) {
        return Err(format!(
            "taped on wire v{ver}; this build speaks v{PROTO_VER}: tape it again with this build"
        ));
    }
    let mut entries = Vec::new();
    let mut last = 0.0f64;
    while c.at < all.len() {
        let at = c.at;
        let mut t = [0u8; 8];
        t.copy_from_slice(c.take(8)?);
        let t_ms = f64::from_le_bytes(t);
        let lane = match c.take(1)?[0] {
            0 => Lane::Datagram,
            1 => Lane::Msg,
            other => return Err(format!("unknown lane {other} at byte {at}")),
        };
        let len = c.u32()? as usize;
        if len > MAX_ENTRY {
            return Err(format!("an entry of {len} bytes at byte {at}"));
        }
        if !t_ms.is_finite() || t_ms < last {
            return Err(format!("the clock runs back at byte {at}"));
        }
        last = t_ms;
        let bytes = c.take(len)?.to_vec();
        entries.push(Entry { t_ms, lane, bytes });
    }
    Ok(Tape { entries })
}

/// A cursor over the whole tape, so a short read names its offset.
struct Cursor<'a> {
    all: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let s = self
            .all
            .get(self.at..self.at + n)
            .ok_or_else(|| format!("torn at byte {} of {}", self.at, self.all.len()))?;
        self.at += n;
        Ok(s)
    }

    fn u32(&mut self) -> Result<u32, String> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tape_reads_back_what_was_written_and_a_torn_one_is_refused() {
        let mut buf = Vec::new();
        write_header(&mut buf);
        let bye = msg_bytes(&Msg::Bye).unwrap();
        write_entry(&mut buf, 0.0, Lane::Msg, &bye);
        write_entry(&mut buf, 33.5, Lane::Datagram, &[]);
        write_entry(&mut buf, 66.25, Lane::Datagram, &[9; 300]);
        let t = read(&buf).unwrap();
        assert_eq!(t.entries.len(), 3);
        assert_eq!(t.entries[0].lane, Lane::Msg);
        assert_eq!(t.messages().next(), Some(Msg::Bye));
        assert_eq!(t.entries[2].t_ms, 66.25);
        assert_eq!(t.entries[2].bytes.len(), 300);
        assert_eq!(t.end_ms(), 66.25);
        buf.truncate(buf.len() - 1);
        assert!(read(&buf).is_err());
        let mut other = Vec::new();
        other.extend_from_slice(MAGIC);
        other.extend_from_slice(&(u32::from(PROTO_VER) + 1).to_le_bytes());
        assert!(read(&other).unwrap_err().contains("wire"));
        assert!(read(b"GATESREC\0\0\0\0").is_err());
    }
}
