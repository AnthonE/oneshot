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
//! role: as its doors open, so that the link works at once, and as it
//! starts. Counts, modes and maps are all it says, never a player's name:
//! that is a stranger's text, and theirs to give.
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
/// A match night is told of as its doors open, but not in the last minutes
/// before it (set that late, its start says it); and as it starts, or a
/// while after (a server that was down then), seconds.
const AHEAD_LEAST_S: u64 = 10 * 60;
const BEGUN_LATE_S: u64 = 20 * 60;
/// How many matches a message names.
const NAMED: usize = 4;

const LOOK_EVERY: Duration = Duration::from_secs(2);
/// No line to Discord in this long: nothing was sent. No answer in this
/// long: nobody knows.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const SEND_TIMEOUT: Duration = Duration::from_secs(30);
/// How long it leaves Discord alone after no answer, and the longest it
/// waits: because Discord asked, or because something else answered for it.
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

/// The message that told of a match night to come.
#[derive(Clone, Debug, Default, PartialEq)]
struct Notice {
    id: String,
    at: u64,
    mode: u8,
}

/// What it has said so far, kept in a file.
#[derive(Clone, Debug, Default, PartialEq)]
struct Said {
    /// Where (`To::hook`): another webhook has been told nothing yet.
    hook: String,
    card: Option<Card>,
    notice: Option<Notice>,
    /// Messages to be written once more and let go: their ids, and what
    /// each says from then on.
    last: Vec<(String, String)>,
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
        let notice = self
            .notice
            .as_ref()
            .map(|n| json!({ "id": n.id, "at": n.at, "mode": n.mode }));
        json!({
            "hook": self.hook, "card": card, "notice": notice, "last": self.last,
            "rang": self.rang, "ahead": self.ahead, "begun": self.begun,
        })
    }

    fn read(v: &Value) -> Said {
        let n = |v: &Value| v.as_u64().unwrap_or(0);
        let s = |v: &Value| v.as_str().unwrap_or_default().to_string();
        let (c, o) = (&v["card"], &v["notice"]);
        let last = v["last"]
            .as_array()
            .map(|l| l.iter().map(|m| (s(&m[0]), s(&m[1]))).collect());
        Said {
            hook: s(&v["hook"]),
            notice: o.is_object().then(|| Notice {
                id: s(&o["id"]),
                at: n(&o["at"]),
                mode: n(&o["mode"]) as u8,
            }),
            last: last.unwrap_or_default(),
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
    /// A match night's doors open, or it starts: the role is pinged.
    Ahead(String, Night),
    Begun(String, Night),
    /// The message kept up to date, as it reads now, and whether they have
    /// all left.
    Edit(String, bool),
    /// The first of those written once more ([`Said::last`]).
    Last(String),
}

impl Act {
    fn edits(&self) -> bool {
        matches!(self, Act::Edit(..) | Act::Last(_))
    }
}

/// Whether Discord is to be left alone for now, posts and edits apart: a
/// message it won't have edited doesn't hold up a match night's start.
#[derive(Clone, Copy)]
struct May {
    post: bool,
    edit: bool,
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
        self.keep_notice(now);
    }

    /// The night told of was called off, moved, or is of another mode now:
    /// what told of it is to say so.
    fn keep_notice(&mut self, now: &Now) {
        let Some(o) = &mut self.said.notice else {
            return;
        };
        // It started: its message is right as it stands.
        if now.t >= o.at {
            self.said.notice = None;
            return;
        }
        let name = mode_name(o.mode);
        let text = match now.night {
            Some(n) if (n.at, n.mode) == (o.at, o.mode) => return,
            Some(n) if n.at == o.at => {
                o.mode = n.mode;
                let text = ahead_text(&n, now);
                self.said.last.push((o.id.clone(), text));
                return;
            }
            Some(n) => format!("**{name} night has moved:** it is <t:{}:F> now.", n.at),
            None => format!("**{name} night is called off.**"),
        };
        self.said.last.push((std::mem::take(&mut o.id), text));
        self.said.notice = None;
        // Set again for the same hour, it is told of again.
        self.said.ahead = 0;
    }

    /// What to say now, if anything. The same again until it is [`done`].
    ///
    /// [`done`]: Bell::done
    fn next(&self, now: &Now, may: May) -> Option<Act> {
        let t = now.t;
        if may.post {
            if let Some(n) = now.on().filter(|n| self.said.begun != n.at && t < n.at + BEGUN_LATE_S) {
                return Some(Act::Begun(self.live_text(now, Some((n.at, n.mode))), n));
            }
            let near = |n: &Night| n.doors(t) && t + AHEAD_LEAST_S < n.at;
            if let Some(n) = now.night.filter(|n| near(n) && self.said.ahead != n.at) {
                return Some(Act::Ahead(ahead_text(&n, now), n));
            }
        }
        if let Some((_, text)) = self.said.last.first() {
            return may.edit.then(|| Act::Last(text.clone()));
        }
        let people = now.people();
        if let Some(c) = self.said.card.as_ref().filter(|c| !c.over) {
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
            let due = may.edit && t.saturating_sub(c.wrote) >= gap;
            return (due && text != c.text).then_some(Act::Edit(text, left));
        }
        if people == 0 || !self.since.is_some_and(|s| t.saturating_sub(s) >= STAY_S) {
            return None;
        }
        if t.saturating_sub(self.said.rang) >= QUIET_S {
            return may.post.then(|| Act::Play(self.live_text(now, None)));
        }
        // Back within a while: the last one says so.
        let last = self.said.card.as_ref().filter(|c| c.night == 0);
        last.filter(|c| may.edit && t.saturating_sub(c.wrote) >= EDIT_S)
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
        // To the night's mode from its doors on, else to where the most are.
        let doors = now.night.filter(|n| n.doors(now.t)).map(|n| n.mode);
        let most = now.playing.iter().max_by_key(|p| p.people).map(|p| p.mode);
        let link = match mode.or(doors).or(most) {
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
                let new = card(text, Some(n));
                // It takes over from the message of those already playing.
                if let Some(c) = self.said.card.replace(new).filter(|c| !c.over) {
                    self.said.last.push((c.id.clone(), c.over_text(now.play)));
                }
                self.said.rang = t;
                self.said.begun = n.at;
            }
            Act::Ahead(_, n) => {
                self.said.ahead = n.at;
                self.said.notice = Some(Notice {
                    id: String::new(),
                    at: n.at,
                    mode: n.mode,
                });
            }
            Act::Edit(text, over) => {
                if let Some(c) = &mut self.said.card {
                    c.text = text.clone();
                    c.wrote = t;
                    c.over = *over;
                }
            }
            Act::Last(_) => {
                self.said.last.remove(0);
            }
        }
    }

    /// The message `act` posted is `id` on Discord.
    fn landed(&mut self, act: &Act, id: String) {
        let said = &mut self.said;
        match act {
            Act::Play(_) | Act::Begun(..) => said.card.as_mut().map(|c| c.id = id),
            Act::Ahead(..) => said.notice.as_mut().map(|n| n.id = id),
            Act::Edit(..) | Act::Last(_) => None,
        };
    }

    /// The message `act` edits. Empty: Discord never said which it was.
    fn edited(&self, act: &Act) -> String {
        match act {
            Act::Last(_) => self.said.last.first().map(|l| l.0.clone()),
            _ => self.said.card.as_ref().map(|c| c.id.clone()),
        }
        .unwrap_or_default()
    }
}

/// The night `n` as its doors open. When it starts is each reader's own
/// time, and stays right as the message ages.
fn ahead_text(n: &Night, now: &Now) -> String {
    format!(
        "**{} night starts at <t:{at}:t>**, <t:{at}:R>. The doors are open: bots fill the seats till the rest come.\nCome in: {}",
        mode_name(n.mode),
        now.link(n.mode),
        at = n.at,
    )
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

    /// Which webhook it is: its number, none of its secret.
    fn hook(&self) -> &str {
        let of = self.webhook.split_once("/webhooks/").map_or("", |(_, r)| r);
        of.split('/').next().unwrap_or_default()
    }

    /// The body of `act`. Who it may mention is said every time: an edit that
    /// leaves it out may mention anyone.
    fn body(&self, act: &Act) -> Value {
        let (text, ping, plain) = match act {
            Act::Play(t) => (t, false, true),
            Act::Edit(t, _) | Act::Last(t) => (t, false, false),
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
    /// Not this message, now or later: it is gone (someone deleted it), or
    /// Discord won't have what it says.
    Never,
    /// The webhook is no good, by Discord's code: not again till the file
    /// is written again.
    Refused(u16, u64),
}

/// Says `act`: a new message's id, or why not. No error of the client's is
/// passed on: its words hold the address.
async fn send(http: &reqwest::Client, to: &To, act: &Act, id: &str) -> Result<String, No> {
    let req = match act {
        a if a.edits() => http.patch(format!("{}/messages/{id}", to.webhook)),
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
        // Too many edits to a message over an hour old.
        (_, 30046) => No::Later(Duration::from_secs_f64(RETRY_MAX_S)),
        // An unknown message; one it won't take.
        (_, 10008) | (400, _) => No::Never,
        // An unknown webhook, a wrong token.
        (_, 10015 | 50027) | (401, _) => No::Refused(status, code),
        (429, _) | (500.., _) => {
            let s = after.filter(|s| s.is_finite()).unwrap_or(RETRY.as_secs_f64());
            No::Later(Duration::from_secs_f64(s.clamp(1.0, RETRY_MAX_S)))
        }
        // Not Discord's own word: something in front of it.
        _ => No::Later(Duration::from_secs_f64(RETRY_MAX_S)),
    }
}

/// Rings Discord's bell for as long as the server runs, by the file at
/// `file` (read again as it is written).
pub async fn ring(ctx: Arc<Ctx>, file: PathBuf) {
    let http = reqwest::Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(SEND_TIMEOUT)
        .user_agent(AGENT);
    let Ok(http) = http.build() else {
        eprintln!("oneshot: discord: no client to ring it with");
        return;
    };
    let kept = file.with_extension("said.json");
    let mut every = tokio::time::interval(LOOK_EVERY);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut read = None;
    let mut to: Option<To> = None;
    let mut bell: Option<Bell> = None;
    let mut held = [Instant::now(); 2];
    loop {
        every.tick().await;
        if !ctx.is_live().await {
            // The other slot's to ring, and to write down.
            bell = None;
            continue;
        }
        let written = tokio::fs::metadata(&file).await.and_then(|m| m.modified()).ok();
        let is = (written, tokio::fs::read_to_string(&file).await.ok());
        if read.as_ref() != Some(&is) {
            to = match is.1.as_deref().map(To::parse) {
                Some(Ok(t)) => Some(t),
                Some(Err(e)) => {
                    eprintln!("oneshot: {}: {e}: Discord isn't told who plays", file.display());
                    None
                }
                None => None,
            };
            read = Some(is);
        }
        let Some(there) = &to else { continue };
        let t = crate::auth::now_unix();
        if bell.is_none() {
            bell = Some(Bell::from(load(&kept).await, t));
        }
        let Some(bell) = &mut bell else { continue };
        if bell.said.hook != there.hook() {
            // Another channel: nothing has been said there.
            *bell = Bell::default();
            bell.said.hook = there.hook().into();
        }
        let playing = ctx.playing();
        let now = Now {
            t,
            playing: &playing,
            night: ctx.night(),
            play: &there.play,
        };
        bell.see(&now);
        let [post, edit] = held.map(|h| Instant::now() >= h);
        let Some(act) = bell.next(&now, May { post, edit }) else {
            continue;
        };
        let id = bell.edited(&act);
        let before = bell.said.clone();
        // Down as said before it is: a post that isn't answered may have been
        // taken, and nobody is to be pinged twice.
        bell.done(&act, &now);
        save(&kept, &bell.said).await;
        if act.edits() && id.is_empty() {
            // Discord never told us which message that was: let it be.
            if matches!(act, Act::Edit(..)) {
                bell.said.card = None;
            }
            continue;
        }
        let hold = &mut held[usize::from(act.edits())];
        match send(&http, there, &act, &id).await {
            Ok(id) => bell.landed(&act, id),
            Err(No::Later(d)) => {
                bell.said = before;
                *hold = Instant::now() + d;
            }
            Err(No::Unknown) => {
                eprintln!("oneshot: discord: no answer");
                // An edit can be said twice.
                if act.edits() {
                    bell.said = before;
                }
                *hold = Instant::now() + RETRY;
            }
            Err(No::Never) => {
                if !matches!(act, Act::Last(_) | Act::Ahead(..)) {
                    bell.said.card = None;
                }
            }
            Err(No::Refused(status, code)) => {
                eprintln!(
                    "oneshot: discord: the webhook is refused ({status}, code {code}): nobody is told till {} is written again",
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
    const ANY: May = May { post: true, edit: true };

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
                if let Some(a) = bell.next(&now, ANY) {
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
            Act::Play(t) | Act::Ahead(t, _) | Act::Begun(t, _) | Act::Edit(t, _) | Act::Last(t) => t,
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

    fn siege(at: u64) -> Option<Night> {
        Some(Night {
            at: T0 + at,
            mins: 60,
            mode: MODE_SIEGE,
            event: 0,
            clock: 0,
        })
    }

    #[test]
    fn a_match_night_pings_as_its_doors_open_and_as_it_starts_and_no_more() {
        let night = siege(7200);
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
        let at = T0 + 7200;
        assert_eq!(
            pings,
            [
                (
                    5400,
                    format!("**Siege night starts at <t:{at}:t>**, <t:{at}:R>. The doors are open: bots fill the seats till the rest come.")
                ),
                (7200, "**Siege night is on.** 3 people are in: Siege on Dry Fork.".to_string()),
            ]
        );
        // The message of those there early ended as the night's began.
        let i = said.iter().position(|(s, _)| *s == 7200).unwrap();
        assert!(matches!(&said[i + 1], (7202, Act::Last(t)) if t.starts_with("Up to 3 people")));
        let last = said.last().unwrap();
        assert_eq!(
            text(&last.1),
            "**Siege night is over.** Up to 11 people played at once. Thanks for coming."
        );
        assert_eq!(said.iter().filter(|(_, a)| matches!(a, Act::Play(_))).count(), 1);
    }

    #[test]
    fn a_night_called_off_or_moved_says_so_where_it_was_told_of() {
        let mut b = Bell::default();
        let said = play(&mut b, siege(1800), 0, &[(100, &[])]);
        assert!(matches!(said[..], [(0, Act::Ahead(..))]));
        // Another mode, the same hour: the message is put right, nobody rung.
        let big = siege(1800).map(|n| Night {
            mode: MODE_BIG_TEAM,
            ..n
        });
        let said = play(&mut b, big, 100, &[(200, &[])]);
        assert!(matches!(&said[..], [(100, Act::Last(t))] if t.starts_with("**Big Team night starts")));
        // An hour later: said there, and told of again as its doors open.
        let said = play(&mut b, siege(5400), 200, &[(3700, &[])]);
        assert!(matches!(&said[..], [(200, Act::Last(t)), (3600, Act::Ahead(..))] if t.contains("has moved")));
        // Off, and on again for the same hour.
        let said = play(&mut b, None, 3700, &[(3800, &[])]);
        assert!(matches!(&said[..], [(3700, Act::Last(t))] if t == "**Siege night is called off.**"));
        let said = play(&mut b, siege(5400), 3800, &[(3900, &[])]);
        assert!(matches!(said[..], [(3800, Act::Ahead(..))]));
        // Started: what told of it is let be.
        let said = play(&mut b, siege(5400), 3900, &[(5500, &[])]);
        assert!(matches!(said[..], [(5400, Act::Begun(..))]));
        assert_eq!((&b.said.notice, b.said.last.len()), (&None, 0));
    }

    #[test]
    fn a_message_discord_wont_have_edited_holds_up_no_start() {
        let mut b = Bell::default();
        play(&mut b, None, 0, &[(100, &[on(MODE_FFA, 2)])]);
        let night = siege(100);
        let now = Now {
            t: T0 + 100,
            playing: &[on(MODE_FFA, 2)],
            night,
            play: "https://play/",
        };
        let may = May {
            post: true,
            edit: false,
        };
        assert!(matches!(b.next(&now, may), Some(Act::Begun(..))));
    }

    #[test]
    fn a_night_nobody_has_come_to_yet_stays_open() {
        let night = siege(0);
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
        assert_eq!(to.hook(), "1");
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
        assert_eq!(why(404, 10008, None), No::Never);
        // A page of somebody else's in between: not the webhook's end.
        assert_eq!(why(403, 0, None), s(RETRY_MAX_S));
        assert_eq!(why(404, 10015, None), No::Refused(404, 10015));
        assert_eq!(why(401, 50027, None), No::Refused(401, 50027));
    }
}
