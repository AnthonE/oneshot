//! Every kill a person makes gets a link (`proto::moment`, `room::moment`):
//! kept in a folder (`--moments`, or `ONESHOT_MOMENTS`) and served at `/k/`.
//!
//! **Cutting.** When a match ends, or its last person leaves it, its replay
//! waits for one thread that cuts one match at a time, each in a child of its
//! own ([`Cutter::Child`]: this binary, `--cut`): the build aborts on a
//! panic, and a cutter's must not take the matches with it. The child
//! writes the files whole.
//!
//! **Serving.** `/k/<id>` is a small page: what a kill was, for the chats
//! that show a link's card, then on to the game's page, which draws it from
//! `/k/<id>.json`. An id is *running* (its match plays), *cutting*, *ready*
//! (a file), or unknown; the card says the same in the first three, as chats
//! keep the first they see. The first two are the [`Board`]'s, told by the
//! sim over a channel it never waits on.
//!
//! **Keeping.** A file is cut into `new/` and goes to `kept/` once somebody
//! comes by its link. Each has its cap, oldest out first ([`Caps`]). Both
//! slots share the folder, so nothing of it is remembered here.
//!
//! **Offering.** `server.json` names the links' address only once it is
//! seen to answer from outside ([`Moments::ask`]), and not while there is a
//! file `off` in the folder.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{mpsc, Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use proto::moment;
use room::moment::{Fell, Info, Moment};
use serde_json::{json, Value};

/// How much is kept, and how much of the disk is left alone.
#[derive(Clone, Copy, Debug)]
pub struct Caps {
    pub new_bytes: u64,
    pub new_age: Duration,
    pub kept_bytes: u64,
    /// Under this much free nothing is cut.
    pub free_bytes: u64,
}

impl Default for Caps {
    fn default() -> Self {
        Caps {
            new_bytes: 2_000_000_000,
            new_age: Duration::from_secs(14 * 86_400),
            kept_bytes: 4_000_000_000,
            free_bytes: 5_000_000_000,
        }
    }
}

/// Matches waiting to be cut, and their replays' bytes, at most: past either
/// one gets no links.
pub const QUEUE_MATCHES: u64 = 64;
pub const QUEUE_BYTES: u64 = 256 << 20;
/// A child that takes longer hangs, and is stopped. (The longest Siege is
/// some 20 s of work, and at [`CUT_NICE`] may wait a good while for a core.)
pub const CUT_MAX: Duration = Duration::from_secs(600);
/// Below everything else the box does.
const CUT_NICE: i32 = 15;
/// Cards kept in memory.
const CARDS: usize = 64;
/// An id waits for its cut this long at most.
const WAIT_MAX: Duration = Duration::from_secs(2 * 3600);
/// A file half written this long ago is nobody's any more.
const PART_MAX: Duration = Duration::from_secs(3600);
/// How often the links' address is asked for, until it answers and after.
const ASK_EVERY: Duration = Duration::from_secs(60);
const ASKS_ONCE_UP: u32 = 10;
/// What `/k/ok` says.
pub const OK: &str = "moments";

/// [`room::moment::cut`], or a test's.
pub type Cut = fn(&[u8], &[u8], &Info, &mut dyn FnMut(Moment)) -> Result<u32, String>;

/// Where a match is cut.
#[derive(Clone, Debug)]
pub enum Cutter {
    /// On the thread itself.
    Here(Cut),
    /// By `exe --cut <folder>`, stopped after `max`.
    Child { exe: PathBuf, max: Duration },
}

impl Cutter {
    /// This binary. Through `/proc` it is the very file this process runs,
    /// whatever a deploy has since put in its place.
    pub fn this_binary() -> Cutter {
        let exe = if cfg!(target_os = "linux") {
            "/proc/self/exe".into()
        } else {
            std::env::current_exe().unwrap_or_default()
        };
        Cutter::Child { exe, max: CUT_MAX }
    }

    /// Cuts `job` into `dir`: how many kills, and their bytes.
    fn run(&self, job: &Job, dir: &Path) -> Result<(u64, u64), String> {
        match self {
            Cutter::Here(cut) => cut_into(*cut, job, dir),
            Cutter::Child { exe, max } => in_child(exe, *max, job, dir),
        }
    }
}

/// A match to cut.
#[derive(Debug, Default)]
pub struct Job {
    /// The match, as the board has it. It is told to nobody.
    pub of: String,
    pub replay: Vec<u8>,
    /// The room's log of its seats (`room::Room::told`).
    pub log: Vec<u8>,
    pub info: Info,
}

/// Cuts `job` with `cut`, each kill a file of its own in `dir`, whole or not
/// there.
fn cut_into(cut: Cut, job: &Job, dir: &Path) -> Result<(u64, u64), String> {
    let (mut n, mut bytes, mut bad) = (0, 0, None);
    cut(&job.replay, &job.log, &job.info, &mut |m| {
        let to = dir.join(format!("{}.json", moment::text(m.id)));
        let part = to.with_extension("json.part");
        match std::fs::write(&part, &m.sketch).and_then(|()| std::fs::rename(&part, &to)) {
            Ok(()) => (n, bytes) = (n + 1, bytes + m.sketch.len() as u64),
            Err(e) => bad = Some(e.to_string()),
        }
    })?;
    bad.map_or(Ok((n, bytes)), Err)
}

fn in_child(exe: &Path, max: Duration, job: &Job, dir: &Path) -> Result<(u64, u64), String> {
    let mut child = Command::new(exe)
        .arg("--cut")
        .arg(dir)
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("no child: {e}"))?;
    let mut into = child.stdin.take();
    let write = move || {
        let head = json!({
            "replay": job.replay.len(), "log": job.log.len(),
            "mode": job.info.mode, "mode_name": job.info.mode_name, "day": job.info.day,
        });
        if let Some(mut w) = into.take() {
            // One that has gone says why itself.
            let _ = writeln!(w, "{head}")
                .and_then(|()| w.write_all(&job.replay))
                .and_then(|()| w.write_all(&job.log));
        }
    };
    let until = Instant::now() + max;
    let ended = std::thread::scope(|s| {
        let writing = std::thread::Builder::new().spawn_scoped(s, write);
        loop {
            let late = match (&writing, &child.try_wait()) {
                (Err(e), _) | (_, Err(e)) => e.to_string(),
                (_, Ok(Some(status))) => break Ok(*status),
                (_, Ok(None)) if Instant::now() < until => {
                    std::thread::sleep(Duration::from_millis(20));
                    continue;
                }
                _ => format!("not done in {max:?}: stopped"),
            };
            let _ = child.kill();
            let _ = child.wait();
            break Err(late);
        }
    })?;
    let said = |from: Option<&mut dyn Read>| {
        let mut b = Vec::new();
        if let Some(r) = from {
            let _ = r.take(4096).read_to_end(&mut b);
        }
        String::from_utf8_lossy(&b).trim().to_string()
    };
    if !ended.success() {
        let why = said(child.stderr.as_mut().map(|r| r as &mut dyn Read));
        return Err(format!("{ended}: {}", why.lines().next().unwrap_or("")));
    }
    let out = said(child.stdout.as_mut().map(|r| r as &mut dyn Read));
    let mut words = out.split(' ').map(|w| w.parse().ok());
    match (words.next().flatten(), words.next().flatten()) {
        (Some(n), Some(bytes)) => Ok((n, bytes)),
        _ => Err("a child that didn't say what it cut".into()),
    }
}

/// `oneshot-server --cut <dir>`: a match on stdin as [`in_child`] writes it,
/// its kills cut into `dir`. The process' exit code.
pub fn child(dir: &Path) -> i32 {
    crate::lower_this_thread(CUT_NICE);
    let job = || -> Result<Job, String> {
        let mut from = std::io::stdin().lock();
        let mut head = String::new();
        from.read_line(&mut head).map_err(|e| e.to_string())?;
        let v: Value = serde_json::from_str(&head).map_err(|e| e.to_string())?;
        let mut take = |k: &str| {
            let n = v[k].as_u64().ok_or(format!("no {k}"))?;
            let mut b = Vec::new();
            let got = (&mut from).take(n).read_to_end(&mut b).map_err(|e| e.to_string())?;
            if got as u64 == n {
                Ok(b)
            } else {
                Err(format!("{k} cut short"))
            }
        };
        let (replay, log) = (take("replay")?, take("log")?);
        let word = |k: &str| v[k].as_str().unwrap_or("").to_string();
        Ok(Job {
            of: String::new(),
            replay,
            log,
            info: Info {
                mode: word("mode"),
                mode_name: word("mode_name"),
                day: word("day"),
            },
        })
    };
    match job().and_then(|j| cut_into(room::moment::cut, &j, dir)) {
        Ok((n, bytes)) => {
            println!("{n} {bytes}");
            0
        }
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

/// A mode's word and its name, as a link says them.
pub fn mode(mode: u8) -> (&'static str, &'static str) {
    use proto::*;
    match mode {
        MODE_DUEL => ("duel", "Ranked Duel"),
        MODE_DOUBLES => ("doubles", "Ranked Doubles"),
        MODE_FFA => ("ffa", "Free for all"),
        MODE_GUN_GAME => ("gun", "Gun Game"),
        MODE_CUP => ("cup", "A cup"),
        MODE_BIG_TEAM => ("big", "Big Team"),
        MODE_CTF => ("ctf", "Capture the Flag"),
        MODE_SIEGE => ("siege", "Siege"),
        MODE_TEAM_SLAYER => ("slayer", "4v4 Slayer"),
        _ => ("casual", "1v1 Slayer"),
    }
}

/// What the sim says of its matches' kills.
#[derive(Debug)]
pub enum Note {
    /// A kill of match `of` as it fell, played as `mode` on `map`.
    Fell { of: String, fell: Fell, mode: u8, map: u8 },
    /// Match `of` is over: its cut comes.
    Over(String),
}

/// What a link's card says. Of a kill that waits it is made from its
/// [`Fell`], of a ready one from its file: the same words.
#[derive(Clone, Debug, PartialEq)]
struct Card {
    title: String,
    mode: String,
    map: String,
    /// Its map's picture has this number; None for one that has none.
    pic: Option<u8>,
}

impl Card {
    fn of(f: &Fell, mode_id: u8, map: u8) -> Card {
        Card {
            title: moment::title(f.killer.as_str(), &f.medals, f.cause, f.dist_cm),
            mode: mode(mode_id).1.into(),
            map: sim::maps::ALL
                .iter()
                .find(|d| d.id == map)
                .map_or("", |d| d.name)
                .into(),
            pic: pic(map),
        }
    }

    fn read(sketch: &[u8]) -> Option<Card> {
        let v: Value = serde_json::from_slice(sketch).ok()?;
        let k = &v["kill"];
        let mut who = v["who"].as_array()?.iter();
        let name = who.find(|w| w["s"] == k["killer"])?["name"].as_str()?;
        let id_of = |m: &Value| (0..proto::medal::COUNT as u8).find(|&i| *m == proto::medal::info(i).name);
        let medals: Vec<u8> = k["medals"].as_array()?.iter().filter_map(id_of).collect();
        let (cause, dist) = (k["cause"].as_u64()?, k["dist"].as_u64()?);
        Some(Card {
            title: moment::title(name, &medals, cause as u16, dist as u32),
            mode: v["mode_name"].as_str()?.into(),
            map: v["map"]["name"].as_str()?.into(),
            pic: v["map"]["id"].as_u64().and_then(|id| pic(id as u8)),
        })
    }
}

fn pic(map: u8) -> Option<u8> {
    let mut all = sim::maps::ALL.iter();
    all.any(|d| d.id == map && !d.practice).then_some(map)
}

struct Wait {
    of: String,
    card: Card,
    /// What it says till the match is over: no more than the kill feed did.
    /// How far off the killer was, or a medal only they were told of, would
    /// tell somebody still in it where they are.
    told: Card,
    since: Instant,
    /// Somebody came by its link already.
    asked: bool,
}

#[derive(Default)]
struct Match {
    /// Its kills', the last [`moment::KEPT`]: those that get cut.
    ids: VecDeque<u64>,
    over: bool,
}

/// The kills with no file yet.
struct Board {
    notes: mpsc::Receiver<Note>,
    waits: HashMap<u64, Wait>,
    matches: HashMap<String, Match>,
}

impl Board {
    fn read(&mut self, now: Instant) {
        while let Ok(n) = self.notes.try_recv() {
            match n {
                Note::Fell { of, fell, mode, map } => {
                    let m = self.matches.entry(of.clone()).or_default();
                    m.ids.push_back(fell.id);
                    if m.ids.len() > moment::KEPT {
                        m.ids.pop_front().map(|old| self.waits.remove(&old));
                    }
                    let card = Card::of(&fell, mode, map);
                    let public = |m: &u8| proto::medal::info(*m).public;
                    let medals = fell.medals.iter().copied().filter(public).collect();
                    let feed = Fell {
                        medals,
                        dist_cm: 0,
                        ..fell
                    };
                    let told = Card::of(&feed, mode, map);
                    let (since, asked) = (now, false);
                    self.waits.insert(
                        feed.id,
                        Wait {
                            of,
                            card,
                            told,
                            since,
                            asked,
                        },
                    );
                }
                Note::Over(of) => {
                    if let Some(m) = self.matches.get_mut(&of) {
                        m.over = true;
                    }
                }
            }
        }
    }

    /// Those that have waited too long go: their match never ended here.
    fn tidy(&mut self, now: Instant) {
        self.read(now);
        self.waits.retain(|_, w| now.duration_since(w.since) < WAIT_MAX);
        let waits = &self.waits;
        self.matches.retain(|_, m| {
            m.ids.retain(|id| waits.contains_key(id));
            !m.ids.is_empty()
        });
    }

    /// A match is done with: its ids leave, and those somebody has come for
    /// are told. None if no person killed anybody in it.
    fn forget(&mut self, of: &str) -> Option<Vec<u64>> {
        self.read(Instant::now());
        let ids = self.matches.remove(of)?.ids;
        let mut asked = |id: &u64| self.waits.remove(id).is_some_and(|w| w.asked);
        Some(ids.into_iter().filter(|id| asked(id)).collect())
    }
}

/// `/health.json`'s, since the slot started (the folder's bytes as last
/// swept, both slots').
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Counts {
    /// Matches cut, and their kills; those that failed; those not cut for
    /// want of room, in the queue or on the disk.
    pub matches: u64,
    pub kills: u64,
    pub failed: u64,
    pub refused: u64,
    pub bytes_new: u64,
    pub bytes_kept: u64,
    /// Whether players are offered links now.
    pub offered: bool,
}

impl Counts {
    pub fn json(&self) -> String {
        format!(
            "{{\"matches\":{},\"kills\":{},\"failed\":{},\"refused\":{},\"bytes_new\":{},\"bytes_kept\":{},\"offered\":{}}}",
            self.matches, self.kills, self.failed, self.refused, self.bytes_new, self.bytes_kept, self.offered
        )
    }
}

pub struct Moments {
    dir: PathBuf,
    /// The game's page, and the links' public address if they have one; each
    /// ends in a slash.
    page: String,
    links: Option<String>,
    caps: Caps,
    board: Mutex<Board>,
    /// The links' address has answered.
    up: AtomicBool,
    matches: AtomicU64,
    kills: AtomicU64,
    failed: AtomicU64,
    refused: AtomicU64,
    bytes_new: AtomicU64,
    bytes_kept: AtomicU64,
    queued: AtomicU64,
    queued_bytes: AtomicU64,
    /// Cards read lately, by name: a file is long, and a page asked for often.
    cards: Mutex<VecDeque<(String, Option<Card>)>>,
}

enum Work {
    Cut(Job),
    Flush(tokio::sync::oneshot::Sender<()>),
}

/// The way in to the thread that cuts; it ends with it.
pub struct Queue {
    m: Arc<Moments>,
    tx: mpsc::Sender<Work>,
}

impl Queue {
    /// Hands a match over, or lets it go if there are too many.
    pub fn push(&self, job: Job) {
        let m = &self.m;
        let bytes = job.replay.len() as u64;
        let why = if job.replay.is_empty() {
            "a match too long to keep a replay of".to_string()
        } else if m.queued.load(Relaxed) >= QUEUE_MATCHES || m.queued_bytes.load(Relaxed) + bytes > QUEUE_BYTES {
            format!("{} matches wait already", m.queued.load(Relaxed))
        } else {
            m.queued.fetch_add(1, Relaxed);
            m.queued_bytes.fetch_add(bytes, Relaxed);
            let _ = self.tx.send(Work::Cut(job));
            return;
        };
        if m.board().forget(&job.of).is_some() {
            m.refused.fetch_add(1, Relaxed);
            eprintln!("oneshot: moments: no links for a match: {why}");
        }
    }

    /// Returns once every match handed over before is cut.
    pub async fn flush(&self) {
        let (tx, rx) = tokio::sync::oneshot::channel();
        if self.tx.send(Work::Flush(tx)).is_ok() {
            let _ = rx.await;
        }
    }
}

/// A page's or a folder's whole address, a slash at its end; None for one
/// that isn't, or that a page's markup or script would read as more.
fn address(s: &str) -> Option<String> {
    let web = s.starts_with("https://") || s.starts_with("http://") || s == "/";
    let plain = |b: u8| b.is_ascii_alphanumeric() || b":/.-_~[]".contains(&b);
    (web && s.bytes().all(plain)).then(|| format!("{}/", s.trim_end_matches('/')))
}

/// Starts keeping kills in `dir`: the state the page's requests ask, the
/// queue of matches, and where the sim says what falls.
#[allow(clippy::type_complexity)]
pub fn start(
    dir: PathBuf,
    page: Option<&str>,
    links: Option<&str>,
    cutter: Cutter,
    caps: Caps,
) -> Result<(Arc<Moments>, Queue, mpsc::Sender<Note>), String> {
    let (m, queue, notes, work) = made(dir, page, links, caps)?;
    for d in [m.new_dir(), m.kept_dir()] {
        if let Err(e) = std::fs::create_dir_all(&d) {
            eprintln!("oneshot: moments: {}: {e}: no links", d.display());
        }
    }
    let on = m.clone();
    std::thread::Builder::new()
        .name("moments".into())
        .spawn(move || {
            crate::lower_this_thread(CUT_NICE);
            on.sweep();
            for w in work {
                match w {
                    Work::Cut(job) => {
                        on.cut(&cutter, &job);
                        on.queued.fetch_sub(1, Relaxed);
                        on.queued_bytes.fetch_sub(job.replay.len() as u64, Relaxed);
                    }
                    Work::Flush(done) => {
                        let _ = done.send(());
                    }
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok((m, queue, notes))
}

#[allow(clippy::type_complexity)]
fn made(
    dir: PathBuf,
    page: Option<&str>,
    links: Option<&str>,
    caps: Caps,
) -> Result<(Arc<Moments>, Queue, mpsc::Sender<Note>, mpsc::Receiver<Work>), String> {
    let at = |s: &str| address(s).ok_or(format!("{s} is not a page's address"));
    let (note, notes) = mpsc::channel();
    let (tx, work) = mpsc::channel();
    let m = Arc::new(Moments {
        dir,
        page: at(page.unwrap_or("/"))?,
        links: links.map(at).transpose()?,
        caps,
        board: Mutex::new(Board {
            notes,
            waits: HashMap::new(),
            matches: HashMap::new(),
        }),
        up: AtomicBool::new(false),
        matches: AtomicU64::new(0),
        kills: AtomicU64::new(0),
        failed: AtomicU64::new(0),
        refused: AtomicU64::new(0),
        bytes_new: AtomicU64::new(0),
        bytes_kept: AtomicU64::new(0),
        queued: AtomicU64::new(0),
        queued_bytes: AtomicU64::new(0),
        cards: Mutex::new(VecDeque::new()),
    });
    Ok((m.clone(), Queue { m, tx }, note, work))
}

/// What a request under `/k/` is answered.
pub struct Answer {
    pub code: u16,
    pub kind: &'static str,
    pub body: Vec<u8>,
    /// Never changes: a browser may keep it.
    pub keep: bool,
}

impl Answer {
    fn json(code: u16, body: impl Into<Vec<u8>>) -> Answer {
        Answer {
            code,
            kind: "application/json",
            body: body.into(),
            keep: code == 200,
        }
    }

    fn html(code: u16, body: String) -> Answer {
        Answer {
            code,
            kind: "text/html; charset=utf-8",
            body: body.into_bytes(),
            keep: false,
        }
    }

    pub fn text(code: u16, body: &str) -> Answer {
        Answer {
            code,
            kind: "text/plain",
            body: body.into(),
            keep: false,
        }
    }
}

impl Moments {
    fn board(&self) -> MutexGuard<'_, Board> {
        self.board.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn new_dir(&self) -> PathBuf {
        self.dir.join("new")
    }

    fn kept_dir(&self) -> PathBuf {
        self.dir.join("kept")
    }

    /// The links' address for `server.json`, while they are offered: a page
    /// this server serves itself finds them beside it. Not while nothing
    /// could be cut: a link that won't open is worse than none.
    pub fn offer(&self) -> Option<&str> {
        let at = match &self.links {
            Some(l) => self.up.load(Relaxed).then_some(l.as_str()),
            None => Some("/k/"),
        };
        at.filter(|_| self.room() && !self.dir.join("off").exists())
    }

    /// The folder is there, and its disk has room.
    fn room(&self) -> bool {
        self.new_dir().is_dir() && free_bytes(&self.dir).is_none_or(|b| b >= self.caps.free_bytes)
    }

    pub fn counts(&self) -> Counts {
        Counts {
            matches: self.matches.load(Relaxed),
            kills: self.kills.load(Relaxed),
            failed: self.failed.load(Relaxed),
            refused: self.refused.load(Relaxed),
            bytes_new: self.bytes_new.load(Relaxed),
            bytes_kept: self.bytes_kept.load(Relaxed),
            offered: self.offer().is_some(),
        }
    }

    /// Asks the links' public address whether it is us, as a stranger's
    /// browser would: until nginx passes `/k/` on, no link opens.
    pub async fn ask(&self, http: &reqwest::Client) -> bool {
        let Some(links) = &self.links else { return true };
        let said = async {
            let r = http.get(format!("{links}ok")).send().await?;
            r.error_for_status()?.text().await
        };
        let up = said.await.is_ok_and(|t| t.trim() == OK);
        if self.up.swap(up, Relaxed) != up {
            let now = if up {
                "answers: links are offered"
            } else {
                "doesn't answer: no links are offered"
            };
            eprintln!("oneshot: moments: {links} {now}");
        }
        up
    }

    /// Keeps asking, and lets go of what has waited too long.
    pub async fn keep(self: Arc<Self>) {
        let http = reqwest::Client::builder().timeout(Duration::from_secs(5)).build();
        let mut rest = 0;
        loop {
            self.board().tidy(Instant::now());
            if let (Ok(http), 0) = (&http, rest) {
                rest = if self.ask(http).await { ASKS_ONCE_UP } else { 1 };
            }
            rest = rest.saturating_sub(1);
            tokio::time::sleep(ASK_EVERY).await;
        }
    }

    /// One match, on the thread that cuts.
    fn cut(&self, cutter: &Cutter, job: &Job) {
        let nobodys = {
            let mut b = self.board();
            b.read(Instant::now());
            !b.matches.contains_key(&job.of)
        };
        if nobodys {
            return;
        }
        self.sweep();
        if !self.room() {
            self.board().forget(&job.of);
            self.refused.fetch_add(1, Relaxed);
            let gb = self.caps.free_bytes as f64 / 1e9;
            eprintln!(
                "oneshot: moments: no links for a match: {} can't be written, or has under {gb:.0} GB free",
                self.dir.display()
            );
            return;
        }
        let t = Instant::now();
        let cut = cutter.run(job, &self.new_dir());
        // Its files are there before its ids stop waiting for them.
        let asked = self.board().forget(&job.of);
        for id in asked.into_iter().flatten() {
            self.shared(&format!("{}.json", moment::text(id)));
        }
        match cut {
            Ok((kills, bytes)) => {
                self.matches.fetch_add(1, Relaxed);
                self.kills.fetch_add(kills, Relaxed);
                let (mb, s) = (bytes as f64 / 1e6, t.elapsed().as_secs_f64());
                eprintln!("oneshot: moments: {kills} kills, {mb:.1} MB, {s:.1} s");
            }
            Err(e) => {
                self.failed.fetch_add(1, Relaxed);
                eprintln!("oneshot: moments: a match wasn't cut: {e}");
            }
        }
        self.sweep();
    }

    /// Somebody came by its link: it is kept. (Not there, or there already:
    /// so be it.)
    fn shared(&self, file: &str) {
        let _ = std::fs::rename(self.new_dir().join(file), self.kept_dir().join(file));
    }

    fn sweep(&self) {
        let now = SystemTime::now();
        let new = sweep(&self.new_dir(), self.caps.new_bytes, Some(self.caps.new_age), now);
        let kept = sweep(&self.kept_dir(), self.caps.kept_bytes, None, now);
        self.bytes_new.store(new, Relaxed);
        self.bytes_kept.store(kept, Relaxed);
    }

    /// A kill's file, wherever it is now; `link`: asked for by its link.
    fn file(&self, id: &str, link: bool) -> Option<Vec<u8>> {
        let file = format!("{id}.json");
        // The other slot, or another request, may move it between two looks.
        let dirs = [self.new_dir(), self.kept_dir(), self.new_dir()];
        let bytes = dirs.iter().find_map(|d| std::fs::read(d.join(&file)).ok())?;
        if link {
            self.shared(&file);
        }
        Some(bytes)
    }

    /// The card of a kill with a file, which is kept from now on.
    fn card(&self, id: &str) -> Option<Option<Card>> {
        let file = format!("{id}.json");
        let there = [self.new_dir(), self.kept_dir(), self.new_dir()]
            .iter()
            .any(|d| d.join(&file).exists());
        let lately = |c: &VecDeque<(String, Option<Card>)>| c.iter().find(|(i, _)| i == id).map(|(_, c)| c.clone());
        if let Some(card) = self.cards.lock().ok().and_then(|c| lately(&c)).filter(|_| there) {
            self.shared(&file);
            return Some(card);
        }
        let card = Card::read(&self.file(id, true)?);
        if let Ok(mut c) = self.cards.lock() {
            c.truncate(CARDS - 1);
            c.push_front((id.into(), card.clone()));
        }
        Some(card)
    }

    /// The card of a kill that waits, and whether its match is over.
    fn waiting(&self, id: u64, link: bool) -> Option<(Card, bool)> {
        let mut b = self.board();
        b.read(Instant::now());
        let w = b.waits.get_mut(&id)?;
        w.asked |= link;
        let (card, told, of) = (w.card.clone(), w.told.clone(), w.of.clone());
        let over = b.matches.get(&of).is_some_and(|m| m.over);
        Some((if over { card } else { told }, over))
    }

    /// `GET /k/<rest>?<query>`.
    pub async fn answer(self: &Arc<Self>, rest: &str, query: &str) -> Answer {
        if rest == "ok" {
            return Answer::text(200, OK);
        }
        let (name, is_json) = match rest.strip_suffix(".json") {
            Some(n) => (n, true),
            None => (rest, false),
        };
        let link = !is_json || query.split('&').any(|q| q == "from=link");
        if let Some(id) = moment::parse(name) {
            // The board first: a file is there before it stops waiting.
            if let Some((card, over)) = self.waiting(id, link) {
                return match (is_json, over) {
                    (true, false) => Answer::json(202, r#"{"wait":"match"}"#),
                    (true, true) => Answer::json(202, r#"{"wait":"cut"}"#),
                    _ => Answer::html(200, self.page_of(name, Some(&card))),
                };
            }
            let (m, id) = (self.clone(), name.to_string());
            let found = tokio::task::spawn_blocking(move || {
                Some(if is_json {
                    Answer::json(200, m.file(&id, link)?)
                } else {
                    Answer::html(200, m.page_of(&id, m.card(&id)?.as_ref()))
                })
            });
            if let Ok(Some(a)) = found.await {
                return a;
            }
        }
        if is_json {
            return Answer::json(404, r#"{"gone":true}"#);
        }
        let body = format!(
            "<h1>This kill is gone.</h1>\n<p><a href=\"{}\">PLAY</a></p>\n",
            esc(&self.page)
        );
        Answer::html(404, html("This kill is gone.", "", &body))
    }

    /// The page of a kill: what a chat shows of its link, and on to the game.
    fn page_of(&self, id: &str, card: Option<&Card>) -> String {
        let page = &self.page;
        let title = card.map_or("A kill in oneshot", |c| &c.title);
        let on = card.map_or(String::new(), |c| format!("{} on {}. ", c.mode, c.map));
        let about = format!("{on}Watch it from any side, then play. Free, in your browser, nothing to install.");
        let pic = match card.and_then(|c| c.pic) {
            Some(map) => format!("{page}k/{map}.jpg"),
            None => format!("{page}share.jpg"),
        };
        let mut tags = String::new();
        for (k, v) in [
            ("og:type", "website"),
            ("og:site_name", "oneshot, free in your browser"),
            ("og:title", title),
            ("og:description", &about),
            ("og:image", &pic),
            ("og:image:width", "1200"),
            ("og:image:height", "630"),
        ] {
            tags += &format!("<meta property=\"{k}\" content=\"{}\">\n", esc(v));
        }
        for (k, v) in [
            ("description", about.as_str()),
            ("twitter:card", "summary_large_image"),
            ("theme-color", "#e8b931"),
        ] {
            tags += &format!("<meta name=\"{k}\" content=\"{}\">\n", esc(v));
        }
        let to = format!("{page}?k={id}");
        let body = format!(
            "<h1>{}</h1>\n<p><a href=\"{}\">Watch it</a></p>\n<script>location.replace({})</script>\n",
            esc(title),
            esc(&to),
            json!(to)
        );
        html(title, &tags, &body)
    }
}

fn html(title: &str, tags: &str, body: &str) -> String {
    format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <meta name=\"robots\" content=\"noindex\">\n<title>{}</title>\n{tags}\
         <style>body{{background:#1b1916;color:#ece6da;font:16px sans-serif;text-align:center;padding:30vh 1em 0}}\
         a{{color:#e8b931}}</style>\n</head>\n<body>\n{body}</body>\n</html>\n",
        esc(title)
    )
}

/// Text as markup shows it, in an attribute too.
fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out += "&amp;",
            '<' => out += "&lt;",
            '>' => out += "&gt;",
            '"' => out += "&quot;",
            '\'' => out += "&#39;",
            c => out.push(c),
        }
    }
    out
}

/// Clears `dir` down to `max` bytes, the oldest out first, and of what is
/// over `age`; what is left. Only of ours: a kill's file, or half of one.
fn sweep(dir: &Path, max: u64, age: Option<Duration>, now: SystemTime) -> u64 {
    let mut files = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let part = name.ends_with(".json.part");
        let id = name.trim_end_matches(".part").strip_suffix(".json");
        let (Some(_), Ok(m)) = (id.and_then(moment::parse), e.metadata()) else {
            continue;
        };
        let at = m.modified().unwrap_or(now);
        let old = now.duration_since(at).unwrap_or_default();
        let most = if part { Some(PART_MAX) } else { age };
        if most.is_some_and(|a| old > a) {
            let _ = std::fs::remove_file(e.path());
        } else if !part {
            files.push((at, m.len(), e.path()));
        }
    }
    files.sort();
    let mut left: u64 = files.iter().map(|f| f.1).sum();
    for (_, n, path) in files {
        if left <= max {
            break;
        }
        // The other slot may have been first.
        let _ = std::fs::remove_file(path);
        left -= n;
    }
    left
}

/// What is free on `dir`'s disk to us; None where it can't be told.
fn free_bytes(dir: &Path) -> Option<u64> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let p = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
        // SAFETY: an all-zero statvfs is one, `p` ends in a zero, and the
        // call writes only to `s`.
        let s = unsafe {
            let mut s: libc::statvfs = std::mem::zeroed();
            (libc::statvfs(p.as_ptr(), &mut s) == 0).then_some(s)?
        };
        #[allow(clippy::unnecessary_cast)]
        Some(s.f_bavail as u64 * s.f_frsize as u64)
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proto::{medal, Name};

    /// The name every side of the links is tried with.
    const ODD: &str = "\"><img src=x>\\";

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("oneshot-moments-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn fell(id: u64) -> Fell {
        Fell {
            id,
            killer: Name::new(ODD),
            cause: sim::arms::SNIPER as u16,
            dist_cm: 8_430,
            medals: vec![medal::HEADSHOT, medal::TRIPLE_KILL],
        }
    }

    fn note(of: &str, id: u64) -> Note {
        Note::Fell {
            of: of.into(),
            fell: fell(id),
            mode: proto::MODE_TEAM_SLAYER,
            map: 7,
        }
    }

    fn job(of: &str, bytes: usize) -> Job {
        Job {
            of: of.into(),
            replay: vec![0; bytes],
            ..Job::default()
        }
    }

    /// Every map a kill can happen on has the picture its link shows, of the
    /// size its page says it is.
    #[test]
    fn every_map_has_its_picture() {
        let web = Path::new(env!("CARGO_MANIFEST_DIR")).join("../client/web/k");
        for id in sim::maps::ALL.iter().filter_map(|d| pic(d.id)) {
            let jpg = std::fs::read(web.join(format!("{id}.jpg"))).unwrap_or_else(|e| panic!("k/{id}.jpg: {e}"));
            // The frame's own header, progressive or not: its height, then its width.
            let frame = |w: &[u8]| w[0] == 0xff && matches!(w[1], 0xc0 | 0xc2);
            let at = jpg.windows(2).position(frame).expect("a JPEG");
            let size = [5, 7].map(|k| u16::from_be_bytes([jpg[at + k], jpg[at + k + 1]]));
            assert_eq!(size, [630, 1200], "k/{id}.jpg");
        }
    }

    #[test]
    fn a_card_says_the_same_from_the_kill_and_from_its_file() {
        let f = fell(1);
        let card = Card::of(&f, proto::MODE_TEAM_SLAYER, 7);
        let sketch = json!({
            "v": 1, "mode": "slayer", "mode_name": "4v4 Slayer",
            "kill": { "killer": 3, "victim": 4, "cause": f.cause, "dist": f.dist_cm, "medals": ["Headshot", "Triple Kill"] },
            "who": [{ "s": 4, "name": "BOT" }, { "s": 3, "name": ODD }],
            "map": { "id": 7, "name": "Cloudbreak" },
        });
        assert_eq!(Card::read(sketch.to_string().as_bytes()), Some(card.clone()));
        assert_eq!(Card::read(b"{}"), None);
        let (m, ..) = made(PathBuf::new(), Some("https://game.example/play"), None, Caps::default()).unwrap();
        let page = m.page_of("028t5cy4tqkff", Some(&card));
        assert!(!page.contains("<img"), "{page}");
        for said in [
            "\"og:title\" content=\"&quot;&gt;&lt;img src=x&gt;\\&#39;s Triple Kill, Sniper Rifle, 84 m\"",
            "\"4v4 Slayer on Cloudbreak. Watch it",
            "\"https://game.example/play/k/7.jpg\"",
            "location.replace(\"https://game.example/play/?k=028t5cy4tqkff\")",
        ] {
            assert!(page.contains(said), "{said}: {page}");
        }
        // The Range has no picture of its own.
        assert_eq!((pic(4), pic(0), pic(99)), (None, Some(0), None));
    }

    #[test]
    fn an_address_is_one_or_the_server_says_so() {
        assert_eq!(address("/").as_deref(), Some("/"));
        assert_eq!(address("https://a.example/k").as_deref(), Some("https://a.example/k/"));
        assert_eq!(
            address("http://127.0.0.1:80/k/").as_deref(),
            Some("http://127.0.0.1:80/k/")
        );
        for bad in [
            "",
            "a.example",
            "javascript:x",
            "https://a/\"><b>",
            "https://a/?x=1",
            "/k/",
        ] {
            assert_eq!(address(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_board_keeps_what_will_be_cut_and_lets_a_match_go_whole() {
        let (m, _queue, notes, _work) = made(PathBuf::new(), None, None, Caps::default()).unwrap();
        let most = moment::KEPT as u64;
        for id in 0..most + 1 {
            notes.send(note("a", id)).unwrap();
        }
        notes.send(note("b", 9_000)).unwrap();
        assert!(m.waiting(0, true).is_none(), "past the last {most}: never cut");
        assert!(matches!(m.waiting(1, false), Some((_, false))));
        assert!(matches!(m.waiting(2, true), Some((_, false))));
        // While it plays: what the feed told everybody, no metres, and none of
        // the killer's own medals.
        let title = |id| m.waiting(id, false).unwrap().0.title;
        assert_eq!(title(1), format!("{ODD}'s Triple Kill, Sniper Rifle"));
        notes.send(Note::Over("a".into())).unwrap();
        assert!(matches!(m.waiting(1, false), Some((_, true))));
        assert_eq!(title(1), format!("{ODD}'s Triple Kill, Sniper Rifle, 84 m"));
        assert!(matches!(m.waiting(9_000, false), Some((_, false))));
        assert_eq!(m.board().forget("a"), Some(vec![2]), "whose link was opened");
        assert!(m.waiting(2, false).is_none());
        assert_eq!(m.board().forget("a"), None);
        // A match nobody ever saw the end of.
        m.board().tidy(Instant::now() + WAIT_MAX);
        assert!(m.waiting(9_000, false).is_none());
        assert!(m.board().matches.is_empty());
    }

    #[test]
    fn past_the_queues_caps_a_match_gets_no_links_and_its_ids_go() {
        let (m, queue, notes, work) = made(PathBuf::new(), None, None, Caps::default()).unwrap();
        for i in 0..QUEUE_MATCHES + 1 {
            notes.send(note(&i.to_string(), i)).unwrap();
            queue.push(job(&i.to_string(), 10));
        }
        assert_eq!((work.try_iter().count() as u64, m.counts().refused), (QUEUE_MATCHES, 1));
        assert!(m.waiting(0, false).is_some() && m.waiting(QUEUE_MATCHES, false).is_none());

        let (m, queue, notes, work) = made(PathBuf::new(), None, None, Caps::default()).unwrap();
        for (i, bytes) in [QUEUE_BYTES as usize - 5, 10, 5, 0].into_iter().enumerate() {
            notes.send(note(&i.to_string(), i as u64)).unwrap();
            queue.push(job(&i.to_string(), bytes));
        }
        assert_eq!((work.try_iter().count(), m.counts().refused), (2, 2));
        // One nobody killed anybody in is no loss.
        queue.push(job("nobody's", 0));
        assert_eq!(m.counts().refused, 2);
    }

    #[test]
    fn a_sweep_keeps_the_newest_under_the_cap() {
        let d = dir("sweep");
        let now = SystemTime::now();
        let put = |name: String, bytes: usize, old: u64| {
            let p = d.join(name);
            std::fs::write(&p, vec![b' '; bytes]).unwrap();
            let f = std::fs::File::options().write(true).open(&p).unwrap();
            f.set_modified(now - Duration::from_secs(old)).unwrap();
        };
        let name = |id| format!("{}.json", moment::text(id));
        for id in 1..=5 {
            put(name(id), 100, id * 1000);
        }
        put(format!("{}.part", name(6)), 100, 10);
        put(format!("{}.part", name(7)), 100, 4000);
        put("off".into(), 100, 9_000_000);
        let left = || {
            let ids = (1..=7).filter(|&id| d.join(name(id)).exists() || d.join(format!("{}.part", name(id))).exists());
            ids.collect::<Vec<u64>>()
        };
        let age = Some(Duration::from_secs(4500));
        assert_eq!(sweep(&d, 1000, age, now), 400);
        assert_eq!(left(), [1, 2, 3, 4, 6], "the fifth too old, the seventh half written");
        assert_eq!(sweep(&d, 250, None, now), 200);
        assert_eq!(left(), [1, 2, 6]);
        assert!(d.join("off").exists(), "not ours to clear");
        assert_eq!(sweep(&d.join("nowhere"), 1, None, now), 0);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_disk_nearly_full_is_left_alone() {
        fn never(_: &[u8], _: &[u8], _: &Info, _: &mut dyn FnMut(Moment)) -> Result<u32, String> {
            panic!("cut")
        }
        let caps = Caps {
            free_bytes: u64::MAX,
            ..Caps::default()
        };
        let d = dir("full");
        assert!(free_bytes(&d).unwrap() > 0);
        let (m, _queue, notes, _work) = made(d.clone(), None, None, caps).unwrap();
        std::fs::create_dir_all(m.new_dir()).unwrap();
        notes.send(note("a", 1)).unwrap();
        m.cut(&Cutter::Here(never), &job("a", 1));
        assert_eq!((m.counts().refused, m.counts().failed), (1, 0));
        assert!(m.waiting(1, false).is_none());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn a_child_that_hangs_or_dies_is_a_match_not_cut() {
        use std::os::unix::fs::PermissionsExt;
        let d = dir("child");
        let script = |name: &str, says: &str| {
            let p = d.join(name);
            std::fs::write(&p, format!("#!/bin/sh\n{says}\n")).unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
            p
        };
        let run = |exe: PathBuf| {
            let max = Duration::from_millis(500);
            Cutter::Child { exe, max }.run(&job("a", 1 << 20), &d)
        };
        // It reads nothing: the replay stuck in the pipe holds nobody up.
        let t = Instant::now();
        let hung = run(script("hangs", "exec sleep 30")).unwrap_err();
        assert!(
            hung.contains("stopped") && t.elapsed() < Duration::from_secs(5),
            "{hung}"
        );
        let died = run(script("dies", "echo why >&2; kill -ABRT $$")).unwrap_err();
        assert!(died.contains("why"), "{died}");
        assert!(run(script("mute", "cat >/dev/null")).is_err());
        assert!(run(d.join("nowhere")).is_err());
        assert_eq!(run(script("cuts", "cat >/dev/null; echo 3 4000")), Ok((3, 4000)));
        let _ = std::fs::remove_dir_all(&d);
    }
}
