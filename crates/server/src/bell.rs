//! The bell: Discord is told while somebody is playing, so others can join
//! them, and of a match night (`night`): when it is near, and as it starts.
//!
//! It posts to a channel's incoming webhook, which a file on the box names
//! (`ONESHOT_DISCORD`, made by `ops/night.sh --webhook`; the address is a
//! secret: whoever has it can post there, so it is never logged and never in
//! the repository):
//!
//! `{"webhook": "https://discord.com/api/webhooks/…", "role": "1234567890"}`
//!
//! One message stands for a stretch of play. It is edited as people come and
//! go (an edit rings nobody) and says so once they have all left; another
//! comes [`QUIET_S`] after it at the soonest. Only a match night pings the
//! role, twice at most. Counts, modes and maps are all it says, never a
//! player's name: that is a stranger's text, and theirs to give.
//!
//! What it has said is kept beside that file, so a restart, or the other
//! slot after a deploy, goes on with the same message and rings nothing
//! twice; only the slot new players are sent to rings at all
//! (`Ctx::is_live`).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::night::Night;
use crate::{mode_name, Ctx};

/// Somebody has to have been in a match this long before anyone is told, and
/// everybody out of one this long before they are said to have left (from one
/// match to the next, nobody is in either), seconds.
const STAY_S: u64 = 20;
const GONE_S: u64 = 120;
/// The least between two messages of somebody playing, seconds: come back
/// sooner, they are written into the last one.
const QUIET_S: u64 = 30 * 60;
/// The least between two edits, and once the message is an hour old, when
/// Discord takes far fewer, seconds.
const EDIT_S: u64 = 30;
const EDIT_OLD_S: u64 = 300;
const OLD_S: u64 = 3600;
/// A match night is told of this long before it, or as soon as it is set,
/// but not in its last minutes; and as it starts, or a while after (a server
/// that was down then), seconds.
const AHEAD_S: u64 = 3600;
const AHEAD_LEAST_S: u64 = 15 * 60;
const BEGUN_LATE_S: u64 = 20 * 60;
/// How many matches a message names.
const NAMED: usize = 4;

const LOOK_EVERY: Duration = Duration::from_secs(2);
const SEND_TIMEOUT: Duration = Duration::from_secs(10);
/// How long it leaves Discord alone after no answer, and the longest it
/// waits because Discord asked.
const RETRY: Duration = Duration::from_secs(30);
const RETRY_MAX_S: f64 = 900.0;
/// Discord turns away clients that don't say what they are, in this form.
const AGENT: &str = concat!(
    "DiscordBot (https://github.com/AnthonE/oneshot, ",
    env!("CARGO_PKG_VERSION"),
    ")"
);
/// Where people play, for its links (`play` in the file, for another).
const PLAY: &str = "https://elopros.com/games/oneshot/play/";

/// A match a stranger can walk into, with people in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Playing {
    pub mode: u8,
    pub map: &'static str,
    pub people: usize,
}

/// What the bell reads.
#[derive(Clone, Copy)]
struct Now<'a> {
    /// The time, in unix seconds.
    t: u64,
    playing: &'a [Playing],
    night: Option<Night>,
    play: &'a str,
}

impl Now<'_> {
    fn people(&self) -> usize {
        self.playing.iter().map(|p| p.people).sum()
    }

    fn on(&self) -> Option<Night> {
        self.night.filter(|n| n.on(self.t))
    }

    /// The matches by name, the fullest first, with how many are in each
    /// when there is more than one.
    fn matches(&self) -> String {
        let mut p = self.playing.to_vec();
        p.sort_by_key(|p| std::cmp::Reverse(p.people));
        let one = p.len() == 1;
        let names = p.iter().take(NAMED).map(|p| match one {
            true => format!("{} on {}", mode_name(p.mode), p.map),
            false => format!("{} on {} ({})", mode_name(p.mode), p.map, p.people),
        });
        names.collect::<Vec<_>>().join(", ")
    }

    /// The page, with `mode` picked.
    fn link(&self, mode: u8) -> String {
        format!("{}?mode={mode}", self.play)
    }
}

/// The message kept up to date.
#[derive(Clone, Debug, Default, PartialEq)]
struct Card {
    /// Its id on Discord. Empty: it never answered with one.
    id: String,
    text: String,
    posted: u64,
    wrote: u64,
    /// When they came, when they were last there, the most there at once.
    from: u64,
    last: u64,
    most: usize,
    /// The match night it is of: its start (0: none) and its mode.
    night: u64,
    mode: u8,
    /// They have all left, and it says so.
    over: bool,
}

impl Card {
    /// What it says once they have all left.
    fn over_text(&self, play: &str) -> String {
        let most = self.most;
        if self.night != 0 {
            let name = mode_name(self.mode);
            return match most {
                0 => format!("**{name} night is over.**"),
                1 => format!("**{name} night is over.** Thanks for coming."),
                _ => format!("**{name} night is over.** Up to {most} people played at once. Thanks for coming."),
            };
        }
        let when = format!("<t:{}:t> to <t:{}:t>", self.from, self.last);
        match most {
            0 | 1 => format!("Someone played oneshot, {when}.\nPlay: {play}"),
            _ => format!("Up to {most} people at once played oneshot, {when}.\nPlay: {play}"),
        }
    }
}

/// What it has said so far, kept in a file.
#[derive(Clone, Debug, Default, PartialEq)]
struct Said {
    card: Option<Card>,
    /// When a message was last posted that is kept up to date.
    rang: u64,
    /// The nights (by their start) told of ahead, and as they started.
    ahead: u64,
    begun: u64,
}

impl Said {
    fn json(&self) -> Value {
        let card = self.card.as_ref().map(|c| {
            json!({
                "id": c.id, "text": c.text, "posted": c.posted, "wrote": c.wrote,
                "from": c.from, "last": c.last, "most": c.most,
                "night": c.night, "mode": c.mode, "over": c.over,
            })
        });
        json!({ "card": card, "rang": self.rang, "ahead": self.ahead, "begun": self.begun })
    }

    fn read(v: &Value) -> Said {
        let n = |v: &Value| v.as_u64().unwrap_or(0);
        let s = |v: &Value| v.as_str().unwrap_or_default().to_string();
        let c = &v["card"];
        Said {
            card: c.is_object().then(|| Card {
                id: s(&c["id"]),
                text: s(&c["text"]),
                posted: n(&c["posted"]),
                wrote: n(&c["wrote"]),
                from: n(&c["from"]),
                last: n(&c["last"]),
                most: n(&c["most"]) as usize,
                night: n(&c["night"]),
                mode: n(&c["mode"]) as u8,
                over: c["over"].as_bool().unwrap_or(false),
            }),
            rang: n(&v["rang"]),
            ahead: n(&v["ahead"]),
            begun: n(&v["begun"]),
        }
    }
}

/// One call to Discord.
#[derive(Clone, Debug, PartialEq)]
enum Act {
    /// Somebody is playing.
    Play(String),
    /// A match night is near, or has started: the role is pinged.
    Ahead(String, Night),
    Begun(String, Night),
    /// The message, as it reads now, and whether they have all left.
    Edit(String, bool),
}

/// What is to be said, and when.
#[derive(Default)]
struct Bell {
    said: Said,
    /// Since when there have been people, and when there last were.
    since: Option<u64>,
    seen: u64,
}

impl Bell {
    /// Goes on from what was `said` at `t`: those it speaks of may only be
    /// on their way back (a restart).
    fn from(said: Said, t: u64) -> Bell {
        let open = said.card.as_ref().is_some_and(|c| !c.over);
        Bell {
            said,
            since: open.then_some(t),
            seen: t,
        }
    }

    /// Who is there now.
    fn see(&mut self, now: &Now) {
        let people = now.people();
        if people > 0 {
            self.since.get_or_insert(now.t);
            self.seen = now.t;
        } else if now.t.saturating_sub(self.seen) >= GONE_S {
            self.since = None;
        }
        if let Some(c) = self.said.card.as_mut().filter(|c| !c.over && people > 0) {
            c.last = now.t;
            c.most = c.most.max(people);
        }
    }

    /// What to say now, if anything. The same again until it is [`done`].
    ///
    /// [`done`]: Bell::done
    fn next(&self, now: &Now) -> Option<Act> {
        let t = now.t;
        let open = self.said.card.as_ref().filter(|c| !c.over);
        if let Some(n) = now.on().filter(|n| self.said.begun != n.at && t < n.at + BEGUN_LATE_S) {
            // The night's message takes over from the one of those already
            // playing.
            return Some(match open {
                Some(c) => Act::Edit(c.over_text(now.play), true),
                None => Act::Begun(self.live_text(now, Some((n.at, n.mode))), n),
            });
        }
        let near = |n: &Night| n.at.saturating_sub(AHEAD_S) <= t && t + AHEAD_LEAST_S < n.at;
        if let Some(n) = now.night.filter(|n| near(n) && self.said.ahead != n.at) {
            let mins = (n.at - t).div_ceil(60);
            let text = format!(
                "**{} night starts in {mins} minutes**, at <t:{}:t>. Bots fill the seats till you come.\n{}",
                mode_name(n.mode),
                n.at,
                now.link(n.mode)
            );
            return Some(Act::Ahead(text, n));
        }
        let people = now.people();
        if let Some(c) = open {
            // A night's message stays open till the night is over.
            let left = self.since.is_none() && now.on().is_none_or(|n| n.at != c.night);
            let text = match (left, people) {
                (true, _) => c.over_text(now.play),
                // Between two matches: as it was.
                (_, 0) if self.since.is_some() => return None,
                _ => self.live_text(now, (c.night != 0).then_some((c.night, c.mode))),
            };
            let gap = if t.saturating_sub(c.posted) < OLD_S {
                EDIT_S
            } else {
                EDIT_OLD_S
            };
            return (text != c.text && t.saturating_sub(c.wrote) >= gap).then_some(Act::Edit(text, left));
        }
        if people == 0 || !self.since.is_some_and(|s| t.saturating_sub(s) >= STAY_S) {
            return None;
        }
        if t.saturating_sub(self.said.rang) >= QUIET_S {
            return Some(Act::Play(self.live_text(now, None)));
        }
        // Back within a while: the last one says so.
        let last = self.said.card.as_ref().filter(|c| c.night == 0);
        last.filter(|c| t.saturating_sub(c.wrote) >= EDIT_S)
            .map(|_| Act::Edit(self.live_text(now, None), false))
    }

    /// Who is playing what now; of `night` (its start and mode), that it is
    /// on, or over with some still playing.
    fn live_text(&self, now: &Now, night: Option<(u64, u8)>) -> String {
        let n = now.people();
        let (head, mode) = match night {
            Some((at, mode)) => {
                let name = mode_name(mode);
                let on = now.on().is_some_and(|n| n.at == at);
                let head = match (on, n) {
                    (true, 0) => format!("**{name} night is on.** Be the first in."),
                    (true, 1) => format!("**{name} night is on.** One person is in:"),
                    (true, _) => format!("**{name} night is on.** {n} people are in:"),
                    (false, 1) => format!("**{name} night is over.** One person is still playing:"),
                    (false, _) => format!("**{name} night is over.** {n} people are still playing:"),
                };
                (head, on.then_some(mode))
            }
            None if n == 1 => ("**Someone is playing oneshot:**".into(), None),
            None => (format!("**{n} people are playing oneshot:**"), None),
        };
        // To the night's mode, else to where the most are.
        let most = now.playing.iter().max_by_key(|p| p.people).map(|p| p.mode);
        let link = match mode.or(most) {
            Some(m) => now.link(m),
            None => now.play.to_string(),
        };
        if n == 0 {
            return format!("{head}\nPlay: {link}");
        }
        format!("{head} {}.\nJoin in: {link}", now.matches())
    }

    /// `act` was said, `now` being how things were; a new message's id comes
    /// with [`Bell::landed`].
    fn done(&mut self, act: &Act, now: &Now) {
        let t = now.t;
        let from = self.since.unwrap_or(t);
        let card = |text: &str, night: Option<&Night>| Card {
            text: text.into(),
            posted: t,
            wrote: t,
            from,
            last: t,
            most: now.people(),
            night: night.map_or(0, |n| n.at),
            mode: night.map_or(0, |n| n.mode),
            ..Card::default()
        };
        match act {
            Act::Play(text) => {
                self.said.card = Some(card(text, None));
                self.said.rang = t;
            }
            Act::Begun(text, n) => {
                self.said.card = Some(card(text, Some(n)));
                self.said.rang = t;
                self.said.begun = n.at;
                // Told of late, it isn't told of as near after that.
                self.said.ahead = n.at;
            }
            Act::Ahead(_, n) => self.said.ahead = n.at,
            Act::Edit(text, over) => {
                if let Some(c) = &mut self.said.card {
                    c.text = text.clone();
                    c.wrote = t;
                    c.over = *over;
                }
            }
        }
    }

    /// The message just posted is `id` on Discord.
    fn landed(&mut self, act: &Act, id: String) {
        if matches!(act, Act::Play(_) | Act::Begun(..)) {
            if let Some(c) = &mut self.said.card {
                c.id = id;
            }
        }
    }
}

/// Where it rings: what the file says.
#[derive(Clone, PartialEq)]
struct To {
    webhook: String,
    role: Option<String>,
    play: String,
}

impl To {
    fn parse(text: &str) -> Result<To, String> {
        // Never the parser's own words: they may quote what they read.
        let v: Value = serde_json::from_str(text).map_err(|_| "not JSON")?;
        let hook = v["webhook"].as_str().unwrap_or_default().trim();
        let hook = hook.split(['?', '#']).next().unwrap_or_default().trim_end_matches('/');
        // Over TLS, but for a stand-in on this box (a rehearsal).
        let ok = hook.starts_with("https://") || hook.starts_with("http://127.0.0.1:");
        if !ok || !hook.contains("/webhooks/") {
            return Err("\"webhook\" is a Discord webhook's address".into());
        }
        let role = v["role"].as_str().map(str::trim).filter(|r| !r.is_empty());
        if role.is_some_and(|r| !r.bytes().all(|b| b.is_ascii_digit())) {
            return Err("\"role\" is a role's id, digits".into());
        }
        Ok(To {
            webhook: hook.into(),
            role: role.map(str::to_string),
            play: v["play"].as_str().unwrap_or(PLAY).to_string(),
        })
    }

    /// The body of `act`. Who it may mention is said every time: an edit that
    /// leaves it out may mention anyone.
    fn body(&self, act: &Act) -> Value {
        let (text, ping, plain) = match act {
            Act::Play(t) => (t, false, true),
            Act::Edit(t, _) => (t, false, false),
            Act::Ahead(t, _) | Act::Begun(t, _) => (t, true, false),
        };
        let role = self.role.as_ref().filter(|_| ping);
        let content = role.map_or_else(|| text.clone(), |r| format!("<@&{r}> {text}"));
        let mut b = json!({
            "content": content,
            "allowed_mentions": { "parse": [], "roles": role.into_iter().collect::<Vec<_>>() },
        });
        if plain {
            // No preview of the link under it (SUPPRESS_EMBEDS).
            b["flags"] = json!(4);
        }
        b
    }
}

/// Why a call came to nothing.
#[derive(Debug, PartialEq)]
enum No {
    /// Not taken: again in a while.
    Later(Duration),
    /// No answer: it may have been taken, or not.
    Unknown,
    /// The message is gone (someone deleted it).
    Deleted,
    /// The webhook is no good, by Discord's code: not again till it changes.
    Refused(u16, u64),
}

/// Says `act`: a new message's id, or why not. No error of the client's is
/// passed on: its words hold the address.
async fn send(http: &reqwest::Client, to: &To, act: &Act, id: &str) -> Result<String, No> {
    let req = match act {
        Act::Edit(..) => http.patch(format!("{}/messages/{id}", to.webhook)),
        _ => http.post(format!("{}?wait=true", to.webhook)),
    };
    let res = req
        .header("content-type", "application/json")
        .body(to.body(act).to_string())
        .send()
        .await
        .map_err(|e| if e.is_connect() { No::Later(RETRY) } else { No::Unknown })?;
    let status = res.status().as_u16();
    let after = res
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok()?.parse().ok());
    let said: Value = match res.text().await {
        Ok(t) => serde_json::from_str(&t).unwrap_or_default(),
        Err(_) => Value::Null,
    };
    if (200..300).contains(&status) {
        return Ok(said["id"].as_str().unwrap_or_default().to_string());
    }
    Err(why(
        status,
        said["code"].as_u64().unwrap_or(0),
        said["retry_after"].as_f64().or(after),
    ))
}

/// What a refusal means: Discord's status, its own code and the wait it asks
/// for, in seconds.
fn why(status: u16, code: u64, after: Option<f64>) -> No {
    match (status, code) {
        // Unknown message.
        (_, 10008) => No::Deleted,
        // Too many edits to a message over an hour old.
        (_, 30046) => No::Later(Duration::from_secs_f64(RETRY_MAX_S)),
        (429, _) | (500.., _) => {
            let s = after.filter(|s| s.is_finite()).unwrap_or(RETRY.as_secs_f64());
            No::Later(Duration::from_secs_f64(s.clamp(1.0, RETRY_MAX_S)))
        }
        _ => No::Refused(status, code),
    }
}

/// Rings Discord's bell for as long as the server runs, by the file at
/// `file` (read again as it changes).
pub async fn ring(ctx: Arc<Ctx>, file: PathBuf) {
    let built = reqwest::Client::builder()
        .timeout(SEND_TIMEOUT)
        .user_agent(AGENT)
        .build();
    let Ok(http) = built else {
        eprintln!("oneshot: discord: no client to ring it with");
        return;
    };
    let kept = file.with_extension("said.json");
    let mut every = tokio::time::interval(LOOK_EVERY);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut read: Option<String> = None;
    let mut to: Option<To> = None;
    let mut bell: Option<Bell> = None;
    let mut hold = Instant::now();
    loop {
        every.tick().await;
        if !ctx.is_live().await {
            // The other slot's to ring, and to write down.
            bell = None;
            continue;
        }
        let text = tokio::fs::read_to_string(&file).await.ok();
        if text != read {
            to = match text.as_deref().map(To::parse) {
                Some(Ok(t)) => Some(t),
                Some(Err(e)) => {
                    eprintln!("oneshot: {}: {e}: Discord isn't told who plays", file.display());
                    None
                }
                None => None,
            };
            read = text;
        }
        let Some(there) = &to else { continue };
        let t = crate::auth::now_unix();
        if bell.is_none() {
            bell = Some(Bell::from(load(&kept).await, t));
        }
        let Some(bell) = &mut bell else { continue };
        let playing = ctx.playing();
        let now = Now {
            t,
            playing: &playing,
            night: ctx.night(),
            play: &there.play,
        };
        bell.see(&now);
        if Instant::now() < hold {
            continue;
        }
        let Some(act) = bell.next(&now) else { continue };
        let id = bell.said.card.as_ref().map(|c| c.id.clone()).unwrap_or_default();
        let before = bell.said.clone();
        // Down as said before it is: a post that isn't answered may have been
        // taken, and nobody is to be pinged twice.
        bell.done(&act, &now);
        save(&kept, &bell.said).await;
        if matches!(act, Act::Edit(..)) && id.is_empty() {
            // It never told us which message that was: let it be.
            bell.said.card = None;
            save(&kept, &bell.said).await;
            continue;
        }
        match send(&http, there, &act, &id).await {
            Ok(id) => bell.landed(&act, id),
            Err(No::Later(d)) => {
                bell.said = before;
                hold = Instant::now() + d;
            }
            // An edit can be said twice.
            Err(No::Unknown) => {
                if matches!(act, Act::Edit(..)) {
                    bell.said = before;
                }
                hold = Instant::now() + RETRY;
            }
            Err(No::Deleted) => bell.said.card = None,
            Err(No::Refused(status, code)) => {
                eprintln!(
                    "oneshot: discord: the webhook is refused ({status}, code {code}): nobody is told till {} changes",
                    file.display()
                );
                bell.said = before;
                to = None;
            }
        }
        save(&kept, &bell.said).await;
    }
}

async fn load(kept: &Path) -> Said {
    let b = tokio::fs::read(kept).await.unwrap_or_default();
    Said::read(&serde_json::from_slice(&b).unwrap_or_default())
}

async fn save(kept: &Path, said: &Said) {
    crate::write_whole(kept, said.json().to_string().into_bytes()).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use proto::{MODE_BIG_TEAM, MODE_FFA, MODE_SIEGE};

    const T0: u64 = 1_768_000_000;

    fn on(mode: u8, people: usize) -> Playing {
        Playing {
            mode,
            map: "Dry Fork",
            people,
        }
    }

    /// Plays the bell from `T0`: each entry is until when (s) and who is
    /// there; what it said, and when.
    fn play(bell: &mut Bell, night: Option<Night>, from: u64, spans: &[(u64, &[Playing])]) -> Vec<(u64, Act)> {
        let mut out = Vec::new();
        let mut s = from;
        for (to, playing) in spans {
            while s < *to {
                let now = Now {
                    t: T0 + s,
                    playing,
                    night: night.filter(|n| T0 + s < n.ends()),
                    play: "https://play/",
                };
                bell.see(&now);
                if let Some(a) = bell.next(&now) {
                    bell.done(&a, &now);
                    bell.landed(&a, format!("m{s}"));
                    out.push((s, a));
                }
                s += 2;
            }
        }
        out
    }

    fn text(a: &Act) -> &str {
        match a {
            Act::Play(t) | Act::Ahead(t, _) | Act::Begun(t, _) | Act::Edit(t, _) => t,
        }
    }

    #[test]
    fn one_message_follows_a_stretch_of_play() {
        let mut b = Bell::default();
        let said = play(
            &mut b,
            None,
            0,
            &[
                (100, &[]),
                (200, &[on(MODE_BIG_TEAM, 1)]),
                (300, &[on(MODE_BIG_TEAM, 1), on(MODE_FFA, 2)]),
                // From one match to the next.
                (360, &[]),
                (400, &[on(MODE_FFA, 2)]),
                (700, &[]),
            ],
        );
        let texts: Vec<&str> = said.iter().map(|(_, a)| text(a)).collect();
        assert_eq!(
            texts,
            [
                "**Someone is playing oneshot:** Big Team on Dry Fork.\nJoin in: https://play/?mode=6",
                "**3 people are playing oneshot:** Free for all on Dry Fork (2), Big Team on Dry Fork (1).\nJoin in: https://play/?mode=3",
                "**2 people are playing oneshot:** Free for all on Dry Fork.\nJoin in: https://play/?mode=3",
                &format!(
                    "Up to 3 people at once played oneshot, <t:{}:t> to <t:{}:t>.\nPlay: https://play/",
                    T0 + 100,
                    T0 + 398
                ),
            ]
        );
        assert!(matches!(said[0].1, Act::Play(_)) && said[1..].iter().all(|(_, a)| matches!(a, Act::Edit(..))));
        assert_eq!(said[0].0, 100 + STAY_S);
    }

    #[test]
    fn a_look_in_rings_nothing_and_nobody_is_rung_twice_in_a_while() {
        let one: &[Playing] = &[on(MODE_FFA, 1)];
        let mut b = Bell::default();
        assert!(play(&mut b, None, 0, &[(10, one), (400, &[])]).is_empty());
        // Played, left, and back ten minutes on: the same message.
        let said = play(&mut b, None, 400, &[(500, one), (1100, &[]), (1200, one), (1500, &[])]);
        assert_eq!(said.iter().filter(|(_, a)| matches!(a, Act::Play(_))).count(), 1);
        assert_eq!(said.len(), 4, "{said:?}");
        assert!(text(&said[2].1).starts_with("**Someone is playing"));
        // Back again an hour on: another.
        let said = play(&mut b, None, 1500, &[(5000, &[]), (5100, one)]);
        assert!(matches!(said[..], [(_, Act::Play(_))]), "{said:?}");
    }

    #[test]
    fn a_match_night_pings_an_hour_ahead_and_as_it_starts_and_no_more() {
        let night = Some(Night {
            at: T0 + 7200,
            mins: 60,
            mode: MODE_SIEGE,
            event: 0,
            clock: 0,
        });
        let few: &[Playing] = &[on(MODE_SIEGE, 3)];
        let many: &[Playing] = &[on(MODE_SIEGE, 11)];
        let mut b = Bell::default();
        let mut said = play(&mut b, night, 0, &[(6600, &[]), (7100, few)]);
        // A restart, or the other slot: it goes on from the file.
        let mut b = Bell::from(Said::read(&b.said.json()), T0 + 7100);
        said.extend(play(
            &mut b,
            night,
            7100,
            &[(7300, few), (10_700, many), (10_800, &[]), (11_400, &[])],
        ));
        let pings: Vec<_> = said
            .iter()
            .filter(|(_, a)| matches!(a, Act::Ahead(..) | Act::Begun(..)))
            .map(|(s, a)| (*s, text(a).lines().next().unwrap().to_string()))
            .collect();
        assert_eq!(
            pings,
            [
                (
                    3600,
                    format!(
                        "**Siege night starts in 60 minutes**, at <t:{}:t>. Bots fill the seats till you come.",
                        T0 + 7200
                    )
                ),
                (
                    7202,
                    "**Siege night is on.** 3 people are in: Siege on Dry Fork.".to_string()
                ),
            ]
        );
        // The message of those there early ended as the night's began.
        let at = said.iter().position(|(s, _)| *s == 7202).unwrap();
        assert!(matches!(&said[at - 1], (7200, Act::Edit(_, true))));
        let last = said.last().unwrap();
        assert_eq!(
            text(&last.1),
            "**Siege night is over.** Up to 11 people played at once. Thanks for coming."
        );
        assert_eq!(said.iter().filter(|(_, a)| matches!(a, Act::Play(_))).count(), 1);
    }

    #[test]
    fn a_night_nobody_has_come_to_yet_stays_open() {
        let night = Some(Night {
            at: T0,
            mins: 60,
            mode: MODE_SIEGE,
            event: 0,
            clock: 0,
        });
        let mut b = Bell::default();
        let said = play(
            &mut b,
            night,
            0,
            &[(1200, &[]), (1300, &[on(MODE_SIEGE, 1)]), (4000, &[])],
        );
        let texts: Vec<&str> = said.iter().map(|(_, a)| text(a)).collect();
        assert_eq!(
            texts,
            [
                "**Siege night is on.** Be the first in.\nPlay: https://play/?mode=10",
                "**Siege night is on.** One person is in: Siege on Dry Fork.\nJoin in: https://play/?mode=10",
                "**Siege night is on.** Be the first in.\nPlay: https://play/?mode=10",
                "**Siege night is over.** Thanks for coming.",
            ]
        );
    }

    #[test]
    fn only_the_role_is_ever_mentioned_and_the_address_never_said() {
        let to = To::parse(r#"{"webhook": "https://discord.com/api/webhooks/1/s3cret/?wait=true", "role": "42"}"#);
        let to = to.ok().unwrap();
        assert_eq!(to.webhook, "https://discord.com/api/webhooks/1/s3cret");
        let n = Night {
            at: T0,
            mins: 60,
            mode: MODE_SIEGE,
            event: 0,
            clock: 0,
        };
        let begun = to.body(&Act::Begun("On.".into(), n));
        assert_eq!(begun["content"], "<@&42> On.");
        assert_eq!(begun["allowed_mentions"], json!({"parse": [], "roles": ["42"]}));
        for a in [Act::Play("One.".into()), Act::Edit("Two.".into(), false)] {
            assert_eq!(to.body(&a)["allowed_mentions"], json!({"parse": [], "roles": []}));
        }
        for bad in [
            "s3cret",
            r#"{"webhook": "s3cret"}"#,
            r#"{"webhook": "http://discord.com/api/webhooks/1/s3cret"}"#,
            r#"{"webhook": "https://discord.com/api/webhooks/1/s3cret", "role": "@everyone"}"#,
        ] {
            let e = To::parse(bad).err().unwrap();
            assert!(!e.contains("s3cret"), "{e}");
        }
    }

    #[test]
    fn what_discord_answers_is_waited_for_let_go_or_given_up_on() {
        let s = |s: f64| No::Later(Duration::from_secs_f64(s));
        assert_eq!(why(429, 0, Some(1.5)), s(1.5));
        assert_eq!(why(429, 0, None), No::Later(RETRY));
        assert_eq!(why(429, 0, Some(1e9)), s(RETRY_MAX_S));
        assert_eq!(why(502, 0, None), No::Later(RETRY));
        assert_eq!(why(400, 30046, None), s(RETRY_MAX_S));
        assert_eq!(why(404, 10008, None), No::Deleted);
        assert_eq!(why(404, 10015, None), No::Refused(404, 10015));
        assert_eq!(why(401, 50027, None), No::Refused(401, 50027));
    }
}
