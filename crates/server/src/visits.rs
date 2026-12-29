//! How far visitors get, counted by the day (`--visits`, or
//! `ONESHOT_VISITS` in the environment).
//!
//! The page sends a note as a visit reaches each step ([`STEPS`]), once
//! each (`POST /visit`, `web/boot.js`): the step, the seconds since it
//! opened, which module draws and whether a finger plays. A day's counts
//! read down the steps as a funnel, so the one that loses people shows.
//! Nothing about who is sent or kept: no name, no id, no address (one is
//! held in memory for [`bugs::WINDOW`], to hold it to its share).
//!
//! A slot keeps its day in `visits-YYYY-MM-DD-<slot>.json`, written at each
//! note and read back when it starts, so a restart or a deploy loses
//! nothing. `oneshot-review visits` prints the days, the slots together.
//! Anyone can post: a note is small, its step is one of ours, and
//! [`PER_ADDR`] and [`ALL`] bound a flood to wrong counts, never the disk.

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

use serde_json::{json, Value};

use crate::bugs::{self, No};

/// A visit's steps, in order: the page ran; the game's module started (it
/// is down and compiled); the title takes clicks; and the server answered
/// (their network lets the game through); in a match; a kill; a match seen
/// to its end; another begun. One in a match has had those before it.
/// `watched` is a kill seen by its link (`moments.rs`), and stands apart.
/// `left` is the way out, its seconds how long they stayed.
pub const STEPS: [&str; 10] = [
    "open", "game", "title", "server", "match", "kill", "end", "again", "watched", "left",
];
/// What else a note may say of a visit, counted beside each step; `link` is
/// one that came to see a kill.
pub const KINDS: [&str; 5] = ["webgpu", "webgl2", "touch", "no_webtransport", "link"];
/// The upper edges of the buckets a step's seconds are counted in; past the
/// last, one more.
pub const EDGES: [u64; 24] = [
    1, 2, 3, 5, 8, 12, 16, 20, 25, 30, 40, 50, 60, 90, 120, 180, 240, 300, 420, 600, 900, 1200, 1800, 3600,
];
/// The largest note taken, and how many a sender and everyone may send per
/// [`bugs::WINDOW`]: a visit is ten at most, and a school or an office is
/// one address (cut short, its later steps would read as people leaving).
pub const BODY_MAX: usize = 256;
pub const PER_ADDR: u32 = 400;
pub const ALL: u32 = 9000;

/// One step's visits, and how many of them were of each kind.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Step {
    pub n: u64,
    pub of: [u64; KINDS.len()],
    pub secs: [u64; EDGES.len() + 1],
}

impl Step {
    /// The seconds half of them had reached it by: the bucket's upper edge
    /// (its lower past the last); None with none.
    pub fn half_by(&self) -> Option<u64> {
        let want = self.secs.iter().sum::<u64>().div_ceil(2);
        let mut seen = 0;
        let at = self.secs.iter().position(|n| {
            seen += n;
            seen >= want && want > 0
        })?;
        Some(EDGES[at.min(EDGES.len() - 1)])
    }
}

/// A day's counts, by [`STEPS`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Day(pub [Step; STEPS.len()]);

impl Day {
    /// Counts the note `body`.
    pub fn count(&mut self, body: &[u8]) -> Result<(), No> {
        if body.len() > BODY_MAX {
            return Err(No::Bad);
        }
        let v: Value = serde_json::from_slice(body).map_err(|_| No::Bad)?;
        let step = v["step"].as_str().ok_or(No::Bad)?;
        let i = STEPS.iter().position(|s| *s == step).ok_or(No::Bad)?;
        let secs = v["s"].as_u64().ok_or(No::Bad)?;
        let s = &mut self.0[i];
        s.n += 1;
        s.secs[EDGES.iter().position(|&e| secs <= e).unwrap_or(EDGES.len())] += 1;
        let gfx = v["gfx"].as_str().unwrap_or("");
        let kinds = [
            gfx == KINDS[0],
            gfx == KINDS[1],
            v["touch"] == true,
            v["wt"] == false,
            v["link"] == true,
        ];
        for (n, is) in s.of.iter_mut().zip(kinds) {
            *n += is as u64;
        }
        Ok(())
    }

    /// Another slot's part of the same day.
    pub fn add(&mut self, o: &Day) {
        for (a, b) in self.0.iter_mut().zip(&o.0) {
            a.n += b.n;
            a.of.iter_mut().zip(b.of).for_each(|(x, y)| *x += y);
            a.secs.iter_mut().zip(b.secs).for_each(|(x, y)| *x += y);
        }
    }

    fn doc(&self) -> Value {
        let step = |s: &Step| {
            let of: BTreeMap<&str, u64> = KINDS.iter().copied().zip(s.of).collect();
            json!({ "n": s.n, "of": of, "secs": s.secs })
        };
        STEPS
            .iter()
            .zip(&self.0)
            .map(|(name, s)| (name.to_string(), step(s)))
            .collect()
    }

    /// A step the file hasn't (a build that counts more reads it) is none.
    fn from_doc(v: &Value) -> Option<Day> {
        let all = v.as_object()?;
        let mut d = Day::default();
        for (name, s) in STEPS.iter().zip(d.0.iter_mut()) {
            let Some(of) = all.get(*name) else { continue };
            s.n = of["n"].as_u64().unwrap_or(0);
            for (k, n) in KINDS.iter().zip(s.of.iter_mut()) {
                *n = of["of"][*k].as_u64().unwrap_or(0);
            }
            for (i, n) in s.secs.iter_mut().enumerate() {
                *n = of["secs"][i].as_u64().unwrap_or(0);
            }
        }
        Some(d)
    }
}

pub struct Visits {
    dir: PathBuf,
    /// This slot's name in its files (its HTTP port).
    tag: String,
    window: Mutex<bugs::Window>,
    /// The day being counted (since 1970-01-01), and its counts.
    today: Mutex<(u64, Day)>,
}

impl Visits {
    /// Counts into `dir`, going on from what this slot has of today there.
    pub fn new(dir: PathBuf, tag: &str, unix_s: u64) -> Visits {
        let tag: String = tag.chars().filter(char::is_ascii_alphanumeric).collect();
        let day = unix_s / 86_400;
        let have = read(&dir.join(name(day, &tag))).unwrap_or_default();
        Visits {
            dir,
            tag,
            window: Mutex::default(),
            today: Mutex::new((day, have)),
        }
    }

    /// Counts `from`'s note `body`, and writes the day.
    pub fn note(&self, from: IpAddr, body: &[u8], unix_s: u64, now: Instant) -> Result<(), No> {
        // Checked first, on a day of its own: a bad one isn't a sender's share.
        Day::default().count(body)?;
        if !self.window.lock().is_ok_and(|mut w| w.admit(from, now, PER_ADDR, ALL)) {
            return Err(No::Busy);
        }
        let mut t = self.today.lock().map_err(|_| No::Full)?;
        let day = unix_s / 86_400;
        if t.0 != day {
            // Back a day too (two notes at midnight, a clock set back): on
            // from what the file has.
            *t = (day, read(&self.dir.join(name(day, &self.tag))).unwrap_or_default());
        }
        t.1.count(body)?;
        write(&self.dir, &name(day, &self.tag), &t.1).map_err(|_| No::Full)
    }
}

fn name(day: u64, tag: &str) -> String {
    format!("visits-{}-{tag}.json", bugs::date(day))
}

fn read(p: &Path) -> Option<Day> {
    Day::from_doc(&serde_json::from_slice(&std::fs::read(p).ok()?).ok()?)
}

/// Whole or not at all: a reader never meets half a day.
fn write(dir: &Path, name: &str, d: &Day) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!("{name}.tmp"));
    std::fs::write(&tmp, d.doc().to_string())?;
    std::fs::rename(&tmp, dir.join(name))
}

/// The days kept in `dir`, oldest first, the slots' parts together.
pub fn days(dir: &Path) -> BTreeMap<String, Day> {
    let mut out: BTreeMap<String, Day> = BTreeMap::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let file = e.file_name();
        let Some(date) = file
            .to_str()
            .and_then(|f| f.strip_prefix("visits-")?.strip_suffix(".json")?.get(..10))
        else {
            continue;
        };
        if let Some(d) = read(&e.path()) {
            out.entry(date.to_string()).or_default().add(&d);
        }
    }
    out
}

/// The last `n` days as a table: how many reached each step; when half of
/// those who got the title had it; how long half of those seen leaving had
/// stayed; what they came with; and of those who came by a kill's link, how
/// many there were and how many went on into a match.
pub fn table(days: &BTreeMap<String, Day>, n: usize) -> String {
    let at = |s: &str| STEPS.iter().position(|x| *x == s).unwrap_or(0);
    let mut out = format!("{:<12}", "day");
    for s in &STEPS[..at("left")] {
        out += &format!("{s:>8}");
    }
    out += "   title by   stayed   touch   no webtransport   by link   and played\n";
    let secs = |s: &Step| s.half_by().map_or("-".to_string(), |s| format!("{s} s"));
    for (date, d) in days.iter().skip(days.len().saturating_sub(n)) {
        out += &format!("{date:<12}");
        for s in &d.0[..at("left")] {
            out += &format!("{:>8}", s.n);
        }
        let open = &d.0[at("open")];
        out += &format!(
            "{:>11}{:>9}{:>8}{:>18}{:>10}{:>13}\n",
            secs(&d.0[at("title")]),
            secs(&d.0[at("left")]),
            open.of[2],
            open.of[3],
            open.of[4],
            d.0[at("match")].of[4]
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const NOON: u64 = 20_000 * 86_400 + 43_200;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("oneshot-visits-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn note(step: &str, s: u64) -> Vec<u8> {
        json!({ "step": step, "s": s, "gfx": "webgl2", "touch": true, "wt": true })
            .to_string()
            .into_bytes()
    }

    #[test]
    fn a_day_adds_up_over_a_restart_and_both_slots() {
        let d = dir("adds");
        let (a, now) = ([203, 0, 113, 9].into(), Instant::now());
        let v = Visits::new(d.clone(), "8450", NOON);
        for (step, s) in [("open", 0), ("game", 9), ("title", 14), ("open", 0), ("left", 700)] {
            assert_eq!(v.note(a, &note(step, s), NOON, now), Ok(()));
        }
        // The slot starts again and goes on, its file from a build that
        // counted one step less; the other has its own file.
        let file = d.join("visits-2024-10-04-8450.json");
        let mut was: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        was.as_object_mut().unwrap().remove("again");
        std::fs::write(&file, was.to_string()).unwrap();
        let v = Visits::new(d.clone(), "8450", NOON);
        v.note(a, &note("title", 40), NOON, now).unwrap();
        v.note(a, &note("title", 15), NOON, now).unwrap();
        let other = Visits::new(d.clone(), "8451", NOON);
        other
            .note(a, br#"{"step":"open","s":0,"wt":false}"#, NOON, now)
            .unwrap();
        // Past midnight, a new day; one late for the day before adds to it.
        v.note(a, &note("open", 0), NOON + 86_400, now).unwrap();
        v.note(a, &note("open", 0), NOON, now).unwrap();
        let days = days(&d);
        assert_eq!(days.keys().collect::<Vec<_>>(), ["2024-10-04", "2024-10-05"]);
        let day = &days["2024-10-04"];
        assert_eq!((day.0[0].n, day.0[1].n, day.0[2].n), (4, 1, 3));
        assert_eq!(day.0[0].of, [0, 3, 3, 1, 0], "webgl2, touch, one with no WebTransport");
        assert_eq!(day.0[2].half_by(), Some(16), "14, 15 and 40 s");
        assert_eq!(day.0[9].half_by(), Some(900));
        let t = table(&days, 1);
        assert!(!t.contains("2024-10-04") && t.contains("2024-10-05"), "{t}");
        // Two came by a kill's link; one saw it, and one went on to play.
        for step in ["open", "open", "watched", "match"] {
            let by = json!({ "step": step, "s": 1, "link": true }).to_string();
            other.note(a, by.as_bytes(), NOON + 2 * 86_400, now).unwrap();
        }
        let t = table(&super::days(&d), 1);
        let row: Vec<_> = t.lines().nth(1).unwrap().split_whitespace().collect();
        assert_eq!(row[..2], ["2024-10-06", "2"], "{t}");
        assert_eq!((row[9], &row[row.len() - 2..]), ("1", &["2", "1"][..]), "{t}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_note_that_isnt_one_or_a_flood_counts_nothing() {
        let d = dir("bad");
        let v = Visits::new(d.clone(), "8450", NOON);
        let (a, b) = ([203, 0, 113, 9].into(), [203, 0, 113, 10].into());
        let now = Instant::now();
        let long = note(&"x".repeat(300), 0);
        for bad in [
            &b"{"[..],
            b"[]",
            br#"{"step":"open"}"#,
            br#"{"step":"drop","s":1}"#,
            &long,
        ] {
            assert_eq!(v.note(a, bad, NOON, now), Err(No::Bad));
        }
        for _ in 0..PER_ADDR {
            v.note(a, &note("open", 0), NOON, now).unwrap();
        }
        assert_eq!(v.note(a, &note("open", 0), NOON, now), Err(No::Busy));
        assert_eq!(
            v.note(b, &note("open", 0), NOON, now),
            Ok(()),
            "another's share is its own"
        );
        let later = now + bugs::WINDOW + Duration::from_secs(1);
        assert_eq!(v.note(a, &note("open", 0), NOON, later), Ok(()));
        assert_eq!(days(&d)["2024-10-04"].0[0].n, PER_ADDR as u64 + 2);
        let _ = std::fs::remove_dir_all(&d);
    }
}
