//! A kill's link: its name, and the file the game's own client plays it
//! from. The server cuts one of every kill a person makes once their match is
//! over (`room::moment`); its address is `<links>/<text(id)>`.
//!
//! **The name** is worked out by whoever has the kill, with nobody asked: the
//! match by its salt's commitment, which only those in it are told, and the
//! kill by its tick and its two ([`crate::Msg::Kill`]). One link gives away
//! no other.
//!
//! **The tape** ([`Reel`]) is two of [`crate::tape`], the killer's seat and
//! the victim's, over the same seconds: only good for a page on the same
//! wire, as any tape, and on the same map. (The other file, the sketch any
//! browser draws whatever its build, is the room's alone: JSON.)

use crate::PROTO_VER;

/// A kill's name in all the world: the head of
/// `sha256(commit ++ tick ++ killer ++ victim)`.
pub fn id(commit: &[u8; 32], tick: u32, killer: u8, victim: u8) -> u64 {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(commit);
    h.update(tick.to_le_bytes());
    h.update([killer, victim]);
    let d = h.finalize();
    let mut head = [0u8; 8];
    head.copy_from_slice(&d[..8]);
    u64::from_be_bytes(head)
}

/// How many letters a name is, and the letters: no i, l, o or u, so it reads
/// aloud and can't spell much.
pub const TEXT: usize = 13;
const LETTERS: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";

/// The name as a link has it.
pub fn text(id: u64) -> String {
    (0..TEXT)
        .rev()
        .map(|k| LETTERS[(id >> (5 * k)) as usize & 31] as char)
        .collect()
}

/// A link's name read back; `None` for anything [`text`] doesn't write.
pub fn parse(s: &str) -> Option<u64> {
    let b = s.as_bytes();
    if b.len() != TEXT {
        return None;
    }
    let mut id = 0u64;
    for (k, c) in b.iter().enumerate() {
        let v = LETTERS.iter().position(|l| l == c)? as u64;
        // Thirteen letters hold a bit more than the name does.
        if k == 0 && v > 15 {
            return None;
        }
        id = id << 5 | v;
    }
    Some(id)
}

const MAGIC: &[u8; 4] = b"OSM1";

/// The `.tape` file of a kill.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reel<'a> {
    /// `sim::STAMP` of the build that cut it, and a hash of its map's shapes
    /// (`room::moment`): what a tape doesn't say of itself.
    pub stamp: u32,
    pub map: u64,
    /// When the kill is on both tapes' clocks, ms.
    pub at_ms: u32,
    pub killer: u8,
    pub victim: u8,
    /// The scope's level it is taken to have been shot at, from 1 (the wire
    /// says only that it was up).
    pub zoom: u8,
    /// A `crate::tape` each: the killer's seat, the victim's.
    pub eyes: [&'a [u8]; 2],
}

impl<'a> Reel<'a> {
    pub fn write(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64 + self.eyes[0].len() + self.eyes[1].len());
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&PROTO_VER.to_le_bytes());
        out.extend_from_slice(&self.stamp.to_le_bytes());
        out.extend_from_slice(&self.map.to_le_bytes());
        out.extend_from_slice(&self.at_ms.to_le_bytes());
        out.extend_from_slice(&[self.killer, self.victim, self.zoom]);
        for t in self.eyes {
            out.extend_from_slice(&(t.len() as u32).to_le_bytes());
            out.extend_from_slice(t);
        }
        out
    }

    pub fn read(b: &'a [u8]) -> Result<Reel<'a>, Bad> {
        let mut at = 0;
        let mut take = |n: usize| {
            let s = b.get(at..at + n).ok_or(Bad::Torn)?;
            at += n;
            Ok::<&'a [u8], Bad>(s)
        };
        fn num<const N: usize>(b: &[u8]) -> [u8; N] {
            let mut n = [0; N];
            n.copy_from_slice(b);
            n
        }
        if take(4)? != MAGIC {
            return Err(Bad::Torn);
        }
        let ver = u16::from_le_bytes(num(take(2)?));
        if ver != PROTO_VER {
            return Err(Bad::Wire(ver));
        }
        let stamp = u32::from_le_bytes(num(take(4)?));
        let map = u64::from_le_bytes(num(take(8)?));
        let at_ms = u32::from_le_bytes(num(take(4)?));
        let [killer, victim, zoom] = num(take(3)?);
        let mut eyes: [&[u8]; 2] = [&[]; 2];
        for e in &mut eyes {
            let n = u32::from_le_bytes(num(take(4)?)) as usize;
            *e = take(n)?;
        }
        Ok(Reel {
            stamp,
            map,
            at_ms,
            killer,
            victim,
            zoom,
            eyes,
        })
    }
}

/// Why a reel doesn't play here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bad {
    /// Cut on another wire (its version): the sketch is what there is.
    Wire(u16),
    /// Not a reel, or cut short.
    Torn,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_reads_back_and_is_its_own() {
        let c = [7u8; 32];
        let a = id(&c, 9_000, 3, 4);
        assert_eq!(parse(&text(a)), Some(a));
        for other in [id(&c, 9_001, 3, 4), id(&c, 9_000, 4, 3), id(&[8; 32], 9_000, 3, 4)] {
            assert_ne!(a, other);
        }
        for id in [0, 1, u64::MAX, 1 << 63] {
            assert_eq!(text(id).len(), TEXT);
            assert_eq!(parse(&text(id)), Some(id));
        }
        for bad in [
            "",
            "abc",
            "0123456789abi",
            "z123456789abc",
            "0123456789abcd",
            "../../../etc/",
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
        // As the page's and the server's own tests have it: the page never
        // works one out, but a link it was given must be one.
        assert_eq!(text(0x0123_4567_89ab_cdef), "028t5cy4tqkff");
    }

    #[test]
    fn a_reel_reads_back_and_another_wires_or_a_torn_one_does_not() {
        let r = Reel {
            stamp: 9,
            map: 77,
            at_ms: 6_000,
            killer: 3,
            victim: 4,
            zoom: 2,
            eyes: [b"killer's", b"victim's"],
        };
        let mut b = r.write();
        assert_eq!(Reel::read(&b), Ok(r));
        assert_eq!(Reel::read(&b[..b.len() - 1]), Err(Bad::Torn));
        b[4] ^= 1;
        assert_eq!(Reel::read(&b), Err(Bad::Wire(PROTO_VER ^ 1)));
        assert_eq!(Reel::read(b"no"), Err(Bad::Torn));
    }
}
