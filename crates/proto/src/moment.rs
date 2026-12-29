//! A kill's link: its name, and the file the game's own client plays it
//! from. The server cuts one of every kill a person makes once their match is
//! over (`room::moment`); its address is `<links>/<text(id)>`.
//!
//! **The name** is worked out by whoever has the kill, with nobody asked: the
//! match by its salt's commitment, which only those in it are told, and the
//! kill by its tick and its two ([`crate::Msg::Kill`]). One link gives away
//! no other.
//!
//! **What is said of it** is said here too, for the feed, the report, the
//! link's card and the page alike: what made it ([`gun`]), how far it was, the
//! one thing to shout ([`line`]), and which of a match's kills is the best
//! ([`worth`]).
//!
//! **The tape** ([`Reel`]) is two of [`crate::tape`], the killer's seat and
//! the victim's, over the same seconds: only good for a page on the same
//! wire, as any tape, and on the same map. (The other file, the sketch any
//! browser draws whatever its build, is the room's alone: JSON.)

use sim::arms;
use sim::events::Cause;
use sim::geom::V3;

use crate::medal::{self, Family};
use crate::PROTO_VER;

/// How many of a match's kills get links at most: its last ones (a private
/// match has no end but the one its people give it).
pub const KEPT: usize = 200;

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

/// What made a kill, as the feed says it: the gun's name, or the cause's.
pub fn gun(cause: u16) -> &'static str {
    if is_gun(cause) {
        return arms::arm(cause as u8).name;
    }
    let causes = [
        (Cause::Grenade, "GRENADE"),
        (Cause::Melee, "MELEE"),
        (Cause::Behind, "ASSASSINATION"),
        (Cause::Fall, "FALL"),
        (Cause::Splatter, "SPLATTER"),
        (Cause::Wreck, "WRECK"),
        (Cause::Sticky, "STICKY"),
        (Cause::Minigun, "MINIGUN"),
        (Cause::Tower, "GENERATOR"),
        (Cause::Minion, "MINION"),
        (Cause::Bolts, "BOLT GUNS"),
        (Cause::WingBolts, "WING GUNS"),
        (Cause::Bird, "FROST BIRD"),
    ];
    causes.iter().find(|(c, _)| *c as u16 == cause).map_or("", |&(_, n)| n)
}

fn is_gun(cause: u16) -> bool {
    (cause as usize) < arms::COUNT
}

/// The feed's capitals as a sentence has them: "Sniper Rifle", "SMG".
pub fn cased(words: &str) -> String {
    let word = |w: &str| match w.char_indices().nth(1) {
        Some((at, _)) if w.len() > 3 => w[..at].to_string() + &w[at..].to_lowercase(),
        _ => w.to_string(),
    };
    words.split(' ').map(word).collect::<Vec<_>>().join(" ")
}

/// How far a kill was, feet to feet as it fell, cm.
pub fn dist_cm(killer: V3, victim: V3) -> u32 {
    ((killer - victim).len() * 100.0) as u32
}

/// That as it is told, whole metres; not at all when it was at arm's length.
pub fn metres(dist_cm: u32) -> Option<u32> {
    (dist_cm >= 500).then_some((dist_cm + 50) / 100)
}

/// What a medal adds to a kill worth showing. What says how long somebody has
/// lived, or who was near, adds nothing: it isn't seen.
fn points(m: u8) -> u16 {
    use medal::*;
    if let Some(rung) = MULTI.iter().position(|&x| x == m) {
        return 100 * (rung as u16 + 1);
    }
    match m {
        EXTERMINATION => 300,
        NO_SCOPE_360 => 250,
        NO_SCOPE | HAIL_MARY => 150,
        ASSASSINATION | STICK | FROM_THE_GRAVE => 120,
        SPLATTER => 100,
        GAME_WINNER | NADE_SHOT => 80,
        SNIPER_KILL | KILLJOY | PERFECT | REVERSAL | LAST_SHOT => 60,
        HEADSHOT | BEAT_DOWN => 30,
        _ => 0,
    }
}

/// How good a kill is to look at, for the best of a match to come first: its
/// killer's medals for it, a gun's by the metre, and more of a person than of
/// a bot. A tie goes to the later.
pub fn worth(medals: &[u8], cause: u16, dist_cm: u32, person: bool) -> u16 {
    let far = if is_gun(cause) {
        (dist_cm / 100).min(100) as u16
    } else {
        0
    };
    medals.iter().map(|&m| points(m)).sum::<u16>() + far + if person { 75 } else { 0 }
}

/// The medal to tell a kill by: its chain's rung, or the one worth most.
fn best(medals: &[u8]) -> Option<u8> {
    let of = |m: &u8| (medal::info(*m).family == Family::Multi, points(*m));
    medals.iter().copied().filter(|&m| points(m) > 0).max_by_key(of)
}

/// From here on how far it was is worth shouting, cm.
const FAR_CM: u32 = 4_000;

/// The one thing to shout of a kill, in capitals; never nothing.
pub fn line(medals: &[u8], cause: u16, dist_cm: u32) -> String {
    match (best(medals), metres(dist_cm)) {
        (Some(m), _) => medal::info(m).name.to_uppercase(),
        (None, Some(far)) if is_gun(cause) && dist_cm >= FAR_CM => format!("{far} METRES"),
        _ => gun(cause).to_string(),
    }
}

/// A kill in a sentence, for a link's card: "NOVA's Triple Kill, Sniper
/// Rifle, 84 m". Under the 70 bytes a card shows. A stranger's name is in it:
/// whoever prints it escapes it.
pub fn title(name: &str, medals: &[u8], cause: u16, dist_cm: u32) -> String {
    let by = cased(gun(cause));
    let far = metres(dist_cm).filter(|_| is_gun(cause)).map(|m| format!("{m} m"));
    match best(medals) {
        Some(m) => {
            let mut s = format!("{name}'s {}", medal::info(m).name);
            // "Splatter, Splatter": a deed's medal has said how already.
            if is_gun(cause) || medal::info(m).family == Family::Multi {
                s += ", ";
                s += &by;
            }
            if let Some(far) = far {
                s += ", ";
                s += &far;
            }
            s
        }
        None => match far {
            Some(far) => format!("{name}'s {far} {by} kill"),
            None => format!("{name}'s {by} kill"),
        },
    }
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
    fn a_kill_is_told_and_ranked_as_a_player_would() {
        use medal::*;
        let (sniper, shotgun) = (arms::SNIPER as u16, arms::SHOTGUN as u16);
        let triple = [TRIPLE_KILL, HEADSHOT, SNIPER_KILL, KILLING_SPREE];
        assert_eq!(line(&triple, sniper, 8_430), "TRIPLE KILL");
        assert_eq!(
            title("NOVA", &triple, sniper, 8_430),
            "NOVA's Triple Kill, Sniper Rifle, 84 m"
        );
        assert_eq!(line(&[], sniper, 8_430), "84 METRES");
        assert_eq!(title("NOVA", &[], sniper, 8_430), "NOVA's 84 m Sniper Rifle kill");
        assert_eq!(line(&[FIRST_STRIKE], shotgun, 210), "SHOTGUN");
        assert_eq!(title("NOVA", &[FIRST_STRIKE], shotgun, 210), "NOVA's Shotgun kill");
        let run = Cause::Splatter as u16;
        assert_eq!(title("NOVA", &[SPLATTER], run, 900), "NOVA's Splatter");
        let nade = Cause::Grenade as u16;
        assert_eq!(
            title("NOVA", &[DOUBLE_KILL, GRENADE_KILL], nade, 900),
            "NOVA's Double Kill, Grenade"
        );
        assert_eq!(cased("SMG"), "SMG");
        // A spree's rung is no better to watch than what it was made with.
        assert!(worth(&[HEADSHOT], sniper, 7_000, false) > worth(&[KILLING_SPREE], shotgun, 300, false));
        assert!(worth(&triple, sniper, 1_000, false) > worth(&[HEADSHOT, SNIPER_KILL], sniper, 9_900, true));
        let mut longest = 0;
        for cause in (0..arms::COUNT as u16).chain(100..=Cause::Bird as u16) {
            for m in 0..COUNT as u8 {
                assert!(!line(&[m], cause, 0).is_empty() || gun(cause).is_empty());
                longest = longest.max(title("0123456789abcdef", &[m], cause, 99_900).len());
            }
        }
        assert!(longest <= 70, "{longest} bytes");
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
