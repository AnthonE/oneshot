//! Match night: the hour this game's people come to play together.
//!
//! It is one small file on the box (`ONESHOT_NIGHT`), written by
//! `ops/night.sh` and read again as it changes, so a date is set, moved or
//! called off with no deploy:
//!
//! `{"at": 1768003200, "mins": 120, "mode": "siege", "clock": 12, "event": "1234567890"}`
//!
//! `at` is when it starts (unix seconds), `mode` one a stranger can walk
//! into ([`mode_word`]); `clock` is how many minutes its matches run, if not
//! the mode's own, and `event` its event in Discord, if it has one.
//!
//! Every title counts down to it (`Msg::Night`, sent by `lobby`),
//! `server.json` says it, and Discord hears of it (`bell`). From
//! [`DOORS_S`] before it until it is over, its mode is open however few are
//! online (`Sim::open_modes`): the first to come wait in that one for the
//! rest, not in the mode they'd be sent to instead.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::Ctx;

/// How long before it its mode opens, seconds.
pub const DOORS_S: u64 = proto::NIGHT_DOORS_S as u64;
/// How long one may run, in minutes, and how long it does unless told.
const MINS: std::ops::RangeInclusive<u64> = 15..=720;
const MINS_UNSAID: u64 = 120;
/// How long its matches may run, minutes.
const CLOCK: std::ops::RangeInclusive<u64> = 3..=60;
/// How far off one may be set: a typo in the year is no date.
const AHEAD_MAX_S: u64 = 400 * 24 * 3600;
/// How often the file is looked at.
const LOOK_EVERY: Duration = Duration::from_secs(5);
/// No file of ours is longer.
const FILE_MAX: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Night {
    /// When it starts, in unix seconds.
    pub at: u64,
    pub mins: u16,
    /// What is played (`proto::MODE_*`).
    pub mode: u8,
    /// Its event in Discord. 0: it has none.
    pub event: u64,
    /// How many minutes its matches run. 0: as long as the mode's do.
    pub clock: u8,
}

/// The word a mode goes by in the file; those a night can be of.
pub fn mode_word(mode: u8) -> Option<&'static str> {
    Some(match mode {
        proto::MODE_FFA => "ffa",
        proto::MODE_GUN_GAME => "gun",
        proto::MODE_BIG_TEAM => "big",
        proto::MODE_CTF => "ctf",
        proto::MODE_SIEGE => "siege",
        proto::MODE_TEAM_SLAYER => "slayer",
        _ => return None,
    })
}

impl Night {
    /// What the file says, `now` being the time.
    pub fn parse(text: &str, now: u64) -> Result<Night, String> {
        let v: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let at = v["at"].as_u64().ok_or("\"at\" is its start in unix seconds")?;
        if at > now + AHEAD_MAX_S {
            return Err("\"at\" is more than a year off".into());
        }
        let mins = match &v["mins"] {
            serde_json::Value::Null => MINS_UNSAID,
            m => m
                .as_u64()
                .filter(|m| MINS.contains(m))
                .ok_or_else(|| format!("\"mins\" is {} to {}", MINS.start(), MINS.end()))?,
        };
        let word = v["mode"].as_str().unwrap_or_default();
        let mode = (0..16u8)
            .find(|&m| mode_word(m) == Some(word))
            .ok_or("\"mode\" is siege, big, slayer, ffa, ctf or gun")?;
        let clock = match &v["clock"] {
            serde_json::Value::Null => 0,
            c => c
                .as_u64()
                .filter(|c| CLOCK.contains(c))
                .ok_or_else(|| format!("\"clock\" is {} to {}", CLOCK.start(), CLOCK.end()))?,
        };
        // A Discord id is a number past what JSON's readers keep whole: text.
        let event = match &v["event"] {
            serde_json::Value::Null => 0,
            e => e
                .as_str()
                .and_then(|e| e.parse().ok())
                .ok_or("\"event\" is its Discord event's id, in quotes")?,
        };
        Ok(Night {
            at,
            mins: mins as u16,
            mode,
            event,
            clock: clock as u8,
        })
    }

    /// Its matches' clock, if it has one of its own.
    pub fn clock_ms(&self) -> Option<u32> {
        (self.clock > 0).then_some(self.clock as u32 * 60_000)
    }

    pub fn ends(&self) -> u64 {
        self.at + self.mins as u64 * 60
    }

    pub fn on(&self, now: u64) -> bool {
        (self.at..self.ends()).contains(&now)
    }

    /// Whether its mode is open to all: from a while before it starts.
    pub fn doors(&self, now: u64) -> bool {
        (self.at.saturating_sub(DOORS_S)..self.ends()).contains(&now)
    }

    /// As a title is told of it.
    pub fn msg(&self, now: u64) -> proto::Night {
        proto::Night {
            in_s: (self.at as i64 - now as i64).clamp(i32::MIN as i64, i32::MAX as i64) as i32,
            mins: self.mins,
            mode: self.mode,
            event: self.event,
        }
    }

    /// As `server.json` says it.
    pub fn json(&self) -> String {
        let event = match self.event {
            0 => "null".to_string(),
            e => format!("\"{e}\""),
        };
        let clock = match self.clock {
            0 => "null".to_string(),
            c => c.to_string(),
        };
        format!(
            "{{\"at\":{},\"mins\":{},\"mode\":\"{}\",\"clock\":{clock},\"event\":{event}}}",
            self.at,
            self.mins,
            mode_word(self.mode).unwrap_or_default()
        )
    }
}

/// Reads the night off its file into `ctx`, again whenever the file changes:
/// `read` is what was last read there ([`look`]).
pub async fn keep(ctx: Arc<Ctx>, file: PathBuf, mut read: Option<String>) {
    let mut every = tokio::time::interval(LOOK_EVERY);
    loop {
        every.tick().await;
        read = look(&ctx, &file, read).await;
    }
}

/// What the file says now, put into `ctx` if it isn't what it said when last
/// `read`. One that can't be read is said in the journal, and is no night.
pub async fn look(ctx: &Ctx, file: &Path, read: Option<String>) -> Option<String> {
    let text = tokio::fs::read(file).await.ok().filter(|b| b.len() <= FILE_MAX);
    let text = text.map(|b| String::from_utf8_lossy(&b).trim().to_string());
    let text = text.filter(|t| !t.is_empty());
    if text == read {
        return read;
    }
    let now = crate::auth::now_unix();
    let night = match text.as_deref().map(|t| Night::parse(t, now)) {
        Some(Ok(n)) if now < n.ends() => {
            eprintln!("oneshot: match night: {}", n.json());
            Some(n)
        }
        Some(Err(e)) => {
            eprintln!("oneshot: {}: {e}: no match night", file.display());
            None
        }
        _ => None,
    };
    ctx.set_night(night);
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_768_000_000;

    #[test]
    fn a_night_is_read_and_a_bad_one_says_why() {
        let text = r#"{"at": 1768003200, "mins": 90, "mode": "siege", "clock": 12, "event": "1234567890123456789"}"#;
        let n = Night::parse(text, NOW).unwrap();
        assert_eq!(
            n,
            Night {
                at: 1_768_003_200,
                mins: 90,
                mode: proto::MODE_SIEGE,
                event: 1_234_567_890_123_456_789,
                clock: 12,
            }
        );
        assert_eq!(n.clock_ms(), Some(720_000));
        // What it says it reads back as.
        assert_eq!(Night::parse(&n.json(), NOW), Ok(n));
        let least = Night::parse(r#"{"at": 1768003200, "mode": "slayer"}"#, NOW).unwrap();
        assert_eq!((least.mins, least.event, least.clock_ms()), (120, 0, None));
        assert_eq!(Night::parse(&least.json(), NOW), Ok(least));
        for bad in [
            "",
            "tomorrow",
            r#"{"mode": "siege"}"#,
            r#"{"at": 1768003200}"#,
            r#"{"at": 1768003200, "mode": "duel"}"#,
            r#"{"at": 1768003200, "mode": "siege", "mins": 5}"#,
            r#"{"at": 1768003200, "mode": "siege", "clock": 0}"#,
            r#"{"at": 1768003200, "mode": "siege", "event": 1234567890123456789}"#,
            r#"{"at": 1768003200000, "mode": "siege"}"#,
        ] {
            assert!(Night::parse(bad, NOW).is_err(), "{bad}");
        }
    }

    #[test]
    fn its_doors_open_before_it_and_shut_as_it_ends() {
        let n = Night {
            at: NOW,
            mins: 60,
            mode: proto::MODE_SIEGE,
            event: 0,
            clock: 0,
        };
        let is = |t: u64| (n.doors(t), n.on(t));
        assert_eq!(is(NOW - DOORS_S - 1), (false, false));
        assert_eq!(is(NOW - DOORS_S), (true, false));
        assert_eq!(is(NOW), (true, true));
        assert_eq!(is(NOW + 3599), (true, true));
        assert_eq!(is(NOW + 3600), (false, false));
        assert_eq!((n.msg(NOW - 90).in_s, n.msg(NOW + 90).in_s), (90, -90));
    }
}
