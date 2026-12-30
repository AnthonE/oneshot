//! Our kills' links, as the player makes them. The server cuts every kill a
//! person makes once its match is over, at `<links>/<proto::moment::text(id)>`;
//! this side works the same name out from what it was told, with nobody asked.
//!
//! - **The match's list** ([`Kills`]): each enemy we kill, with its medals and
//!   how far it was. The best comes first (`proto::moment::worth`), and of a
//!   chain only its last kill, whose sketch has the others in it. It outlives
//!   the match: the title has the last one's.
//! - **The report's line** ([`Report`], [`row`]): our best kill, its link on a
//!   key, the arrows to the rest. Touching any of it holds the report
//!   ([`Report::held`]) till the player goes on.
//! - **The title's list** ([`Screen::Kills`]): the same, with no hurry.
//! - **The page** ([`over`], `web/moment.js`): the player it plays a kill in
//!   lies over the game, which then hears nothing and says nothing. It copies
//!   too: only it can, inside a press. The desktop copies for itself.
//!
//! Nothing is offered where nobody said that links open ([`links`]).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Mutex;

use bevy::input::gamepad::Gamepad;
use bevy::input::keyboard::KeyboardInput;
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseWheel};
use bevy::input::touch::TouchInput;
use bevy::input::InputSystems;
use bevy::prelude::*;
use bevy::text::LineBreak;
use bevy::ui::UiSystems;
use bevy::window::{CursorOptions, PrimaryWindow};
use client_net::core::Drawn;
use client_net::session::Session;
use proto::medal::MULTI;
use proto::{moment, EventState, Msg};
use sim::events::Kind;
use sim::geom::V3;
use sim::world::Phase;

use crate::binds::{Action, Binds, Controls};
use crate::front::{InMatch, LinkGen};
use crate::hud::HudState;
use crate::touch::{Pad, Tap, Touch};
use crate::{ui, words, LinkRes, Screen};

/// A report somebody touched waits this long for them to go on, seconds.
const HOLD_S: f32 = 60.0;
/// The buttons a fight uses (a pad's, a finger, the arrows) do nothing on the
/// report before it has been up this long: the last ones are still going down.
const SETTLE_S: f32 = 2.0;
/// COPIED, and that it wasn't, stay this long.
const SAID_S: f32 = 3.0;
/// The word of where somebody fell and the word that they did come on two
/// lines: this far apart at most, seconds.
const APART_S: f32 = 2.0;

// ---- the match's kills ----

/// An enemy we killed.
#[derive(Clone, Debug, PartialEq)]
pub struct Kill {
    pub id: u64,
    pub cause: u16,
    /// How far off, cm; 0 where nobody told us where they fell.
    pub dist_cm: u32,
    pub medals: Vec<u8>,
    /// Of a person, not a bot.
    pub person: bool,
    /// How many kills people had made in the match, with this one.
    nth: usize,
    /// When it was told, till we hear where they fell.
    unplaced: Option<f32>,
}

impl Kill {
    fn worth(&self) -> u16 {
        moment::worth(&self.medals, self.cause, self.dist_cm, self.person)
    }

    fn chained(&self) -> bool {
        self.medals.iter().any(|m| MULTI.contains(m))
    }

    /// What to shout of it, and the rest: `TRIPLE KILL`, `SNIPER RIFLE · 84 m`.
    pub fn words(&self) -> (String, String) {
        let shout = moment::line(&self.medals, self.cause, self.dist_cm);
        let by = moment::gun(self.cause);
        let is_gun = (self.cause as usize) < sim::arms::COUNT;
        let mut rest = Vec::new();
        // "SPLATTER · SPLATTER": a deed's medal has said how already.
        if (is_gun || self.chained()) && shout != by {
            rest.push(by.to_string());
        }
        let told = shout.ends_with(" METRES");
        if let Some(m) = moment::metres(self.dist_cm).filter(|_| is_gun && !told) {
            rest.push(format!("{m} m"));
        }
        (shout, rest.join(" \u{b7} "))
    }
}

/// Our kills of the match we are in, or were last in.
#[derive(Resource, Default)]
pub struct Kills {
    /// Their match (its salt's commitment), and our name in it.
    of: [u8; 32],
    name: String,
    list: Vec<Kill>,
    /// How many kills people made in it, as far as we heard: only the last
    /// [`moment::KEPT`] are cut.
    made: usize,
    now: Now,
}

/// What is known of the match we are in now, whether we have killed in it yet
/// or not.
#[derive(Default)]
struct Now {
    of: [u8; 32],
    /// On another server (Elo Pros' queue put it there), which has no links
    /// here: its kills aren't kept.
    away: bool,
    bots: u16,
    /// Kills people have made of enemies.
    made: usize,
    /// Who fell last by us, by slot, and which of the list that is.
    ours: BTreeMap<u8, usize>,
    /// How far off somebody fell by us, and when, told before the kill was.
    fell: BTreeMap<u8, (u32, f32)>,
}

impl Kills {
    /// This frame's events and messages, after the HUD's names have them.
    pub fn hear(
        &mut self,
        s: &Session,
        st: &HudState,
        others: &[Drawn],
        (events, msgs): (&[EventState], &[Msg]),
        now: f32,
    ) {
        // The title's own link is ready too, and no match (`link::Still`).
        if !s.ready || s.core.salt_commit == [0; 32] {
            return;
        }
        if self.now.of != s.core.salt_commit {
            self.now = Now {
                of: s.core.salt_commit,
                ..default()
            };
        }
        self.now.away |= msgs.iter().any(|m| matches!(m, Msg::Moved { .. }));
        if s.watch {
            return;
        }
        let (me, at) = (s.core.slot, s.core.own().1);
        for e in events.iter().filter(|e| e.kind == Kind::Kill as u8 && e.a == me) {
            let cm = moment::dist_cm(at, e.pos);
            match self.now.ours.get(&e.b).and_then(|&i| self.list.get_mut(i)) {
                Some(k) if k.unplaced.is_some_and(|at| now - at <= APART_S) => {
                    (k.dist_cm, k.unplaced) = (cm, None);
                }
                _ => {
                    self.now.fell.insert(e.b, (cm, now));
                }
            }
        }
        for m in msgs {
            self.told(m, s, st, others, at, now);
        }
        if self.of == self.now.of {
            self.made = self.now.made;
        }
    }

    fn told(&mut self, m: &Msg, s: &Session, st: &HudState, others: &[Drawn], at: V3, now: f32) {
        let me = s.core.slot;
        match *m {
            Msg::Seat { slot, bot, .. } => {
                let bit = 1u16 << (slot & 15);
                self.now.bots = if bot { self.now.bots | bit } else { self.now.bots & !bit };
            }
            Msg::Kill {
                killer,
                victim,
                cause,
                tick,
                ..
            } => {
                self.now.ours.remove(&victim);
                let side = |q| st.side(q);
                let foe = killer != victim && !(s.core.rules.teams && side(killer) == side(victim));
                let bot = |q: u8| self.now.bots & 1 << (q & 15) != 0;
                // Our seat's bot kills as us till we have it (`awaited`).
                if !foe || bot(killer) {
                    return;
                }
                self.now.made += 1;
                if killer != me || self.now.away {
                    return;
                }
                let told = self.now.fell.remove(&victim).filter(|f| now - f.1 <= APART_S);
                let drawn = || {
                    others
                        .iter()
                        .find(|d| d.slot == victim)
                        .map(|d| moment::dist_cm(at, d.pos))
                };
                if self.of != self.now.of {
                    self.of = self.now.of;
                    self.list.clear();
                }
                self.name = st.name(me);
                self.list.push(Kill {
                    id: moment::id(&self.of, tick, killer, victim),
                    cause,
                    dist_cm: told.map(|f| f.0).or_else(drawn).unwrap_or(0),
                    medals: Vec::new(),
                    person: !bot(victim),
                    nth: self.now.made,
                    unplaced: told.is_none().then_some(now),
                });
                self.now.ours.insert(victim, self.list.len() - 1);
            }
            // A kill's medals come behind it, each with who fell.
            Msg::Medal { slot, medal, victim } if slot == me => {
                if let Some(k) = self.now.ours.get(&victim).and_then(|&i| self.list.get_mut(i)) {
                    k.medals.push(medal);
                }
            }
            _ => {}
        }
    }

    /// Those worth a link, the best first; of two as good, the later.
    pub fn offered(&self) -> Vec<&Kill> {
        let mut v: Vec<&Kill> = self
            .list
            .iter()
            .enumerate()
            // One the next made a chain of is in that one's sketch.
            .filter(|&(i, k)| !self.list.get(i + 1).is_some_and(Kill::chained) && k.nth + moment::KEPT > self.made)
            .map(|(_, k)| k)
            .collect();
        v.sort_by_key(|k| std::cmp::Reverse((k.worth(), k.nth)));
        v
    }

    /// They are the kills of the match with this commitment.
    fn are_of(&self, commit: &[u8; 32]) -> bool {
        self.of == *commit && !self.list.is_empty()
    }

    /// That match's report has a line for them.
    pub fn on_report(&self, commit: &[u8; 32]) -> bool {
        here() && self.are_of(commit)
    }

    /// Whose they are, for the title: the last match's, unless we made none
    /// in that.
    pub fn heading(&self) -> &'static str {
        if self.of == self.now.of {
            "YOUR LAST MATCH"
        } else {
            "YOUR LAST KILLS"
        }
    }

    /// The title's line: whose they are and how many; `None` without one, or
    /// with nowhere for a link to open.
    pub fn title_line(&self) -> Option<(&'static str, String)> {
        if !here() {
            return None;
        }
        let n = match self.offered().len() {
            0 => return None,
            1 => "1 kill".into(),
            n => format!("{n} kills"),
        };
        Some((self.heading(), n))
    }

    /// Its link's card title, said as every page of it says it.
    fn title(&self, k: &Kill) -> String {
        moment::title(&self.name, &k.medals, k.cause, k.dist_cm)
    }
}

// ---- where links open, and what the page tells us ----

static LINKS: Mutex<Option<String>> = Mutex::new(None);

/// Where links open: the page's `links=` (`Opts`), or what `server.json` last
/// said (`door.rs`). An address on the web ending in `/`, or nowhere.
pub fn set_links(to: Option<String>) {
    let ok = |s: &String| {
        (s.starts_with("https://") || s.starts_with("http://"))
            && !s.contains(|c: char| c.is_whitespace() || c.is_control())
    };
    let to = to.filter(ok).map(|s| format!("{}/", s.trim_end_matches('/')));
    *LINKS.lock().unwrap_or_else(|e| e.into_inner()) = to;
}

fn links() -> Option<String> {
    LINKS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// A kill's address, where links open at all.
fn url(id: u64) -> Option<String> {
    links().map(|l| l + &moment::text(id))
}

/// Links may be offered here: they open somewhere, and we can copy one.
fn here() -> bool {
    links().is_some() && page::copies()
}

/// `server.json`'s `links`, made whole with the `server` it came from.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub fn links_of(server: &str, body: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    let to = v.get("links")?.as_str()?;
    if !to.starts_with('/') {
        return Some(to.to_string());
    }
    let (scheme, rest) = server.split_once("://").unwrap_or(("http", server));
    Some(format!("{scheme}://{}{to}", rest.split('/').next().unwrap_or(rest)))
}

#[cfg(not(test))]
static OVER: AtomicBool = AtomicBool::new(false);
static PLAY: AtomicBool = AtomicBool::new(false);
/// What came of the last copy: 0 no word yet, 1 it is on the clipboard, 2 not.
static SHARED: AtomicU8 = AtomicU8::new(0);

/// The page's player lies over the game.
#[cfg(not(test))]
pub fn over() -> bool {
    OVER.load(Ordering::Relaxed)
}

#[cfg(not(test))]
pub fn set_over(open: bool) {
    OVER.store(open, Ordering::Relaxed);
}

/// A test's is its own: the others play beside it.
#[cfg(test)]
mod alone {
    std::thread_local!(static OVER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
    pub fn over() -> bool {
        OVER.get()
    }
    pub fn set_over(open: bool) {
        OVER.set(open);
    }
}
#[cfg(test)]
pub use alone::{over, set_over};

/// The player's gold button: PLAY from the title, Enter on a report.
pub fn ask_play() {
    PLAY.store(true, Ordering::Relaxed);
}

pub fn play_asked() -> bool {
    PLAY.load(Ordering::Relaxed)
}

/// Asked, and taken: whoever calls it answers.
pub fn take_play() -> bool {
    PLAY.swap(false, Ordering::Relaxed)
}

pub fn set_shared(ok: bool) {
    SHARED.store(if ok { 1 } else { 2 }, Ordering::Relaxed);
}

/// Shuts the page's player: what is under it is wanted now.
pub fn shut() {
    if over() {
        page::watch("");
    }
}

/// The page's hooks (`web/moment.js`); any of them may be missing, and what
/// it does is then not offered.
#[cfg(target_arch = "wasm32")]
mod page {
    use js_sys::{Function, Reflect};
    use wasm_bindgen::{JsCast, JsValue};

    fn hook(name: &str) -> Option<Function> {
        let f = Reflect::get(&js_sys::global(), &JsValue::from_str(name)).ok()?;
        f.dyn_into().ok()
    }

    pub fn copies() -> bool {
        hook("__oneshotShare").is_some()
    }

    pub fn watches() -> bool {
        hook("__oneshotWatch").is_some()
    }

    /// The page copies it inside the press, or the next one, and says how that
    /// went (`moment_shared`).
    pub fn copy(url: String, title: String) {
        let done = hook("__oneshotShare").map(|f| f.call2(&JsValue::NULL, &url.into(), &title.into()));
        if !matches!(done, Some(Ok(_))) {
            super::set_shared(false);
        }
    }

    pub fn watch(id: &str) -> bool {
        let got = hook("__oneshotWatch").and_then(|f| f.call1(&JsValue::NULL, &JsValue::from_str(id)).ok());
        got.is_some_and(|v| v.as_bool() != Some(false))
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod page {
    pub fn copies() -> bool {
        true
    }

    /// The desktop has no page to play one in.
    pub fn watches() -> bool {
        false
    }

    /// On a thread of its own: another program's clipboard may take a while.
    pub fn copy(url: String, _title: String) {
        use std::sync::Mutex;
        // Kept: on Linux a clipboard is only what its owner still answers for.
        static OURS: Mutex<Option<arboard::Clipboard>> = Mutex::new(None);
        std::thread::spawn(move || {
            let mut ours = OURS.lock().unwrap_or_else(|e| e.into_inner());
            if ours.is_none() {
                *ours = arboard::Clipboard::new().ok();
            }
            let ok = ours.as_mut().is_some_and(|c| c.set_text(url).is_ok());
            if !ok {
                *ours = None;
            }
            super::set_shared(ok);
        });
    }

    pub fn watch(_: &str) -> bool {
        false
    }
}

/// What came of a copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum How {
    /// Nobody has said yet.
    Asked,
    Yes,
    No,
}

/// The last link asked for.
#[derive(Resource, Default)]
pub struct Copied(Option<(u64, How, f32)>);

impl Copied {
    fn ask(&mut self, kills: &Kills, k: &Kill, now: f32) {
        let Some(url) = url(k.id) else {
            return;
        };
        SHARED.store(0, Ordering::Relaxed);
        self.0 = Some((k.id, How::Asked, now));
        page::copy(url, kills.title(k));
    }

    /// Hears what came of it; whether that is just now, and a no.
    fn step(&mut self, shared: u8, now: f32) -> bool {
        if let Some((_, how @ How::Asked, at)) = &mut self.0 {
            if shared != 0 {
                (*how, *at) = (if shared == 1 { How::Yes } else { How::No }, now);
                return *how == How::No;
            }
        }
        false
    }

    /// What the button for `id` says, in what ink. COPIED only once it is.
    /// Under a thumb (`thumbs`) it is the phone's own sheet that opens, and
    /// where it went from there nobody tells us.
    fn says(&self, id: u64, now: f32, thumbs: bool) -> (&'static str, Color) {
        let [ask, yes, no] = if thumbs {
            [Pad::Share.label(), "DONE", "NOT SHARED"]
        } else {
            ["COPY LINK", "COPIED", "NOT COPIED"]
        };
        match self.0 {
            Some((of, How::Yes, at)) if of == id && now - at < SAID_S => (yes, ui::GOOD),
            Some((of, How::No, at)) if of == id && now - at < SAID_S => (no, ui::BAD),
            _ => (ask, ui::TEXT_COLOR),
        }
    }

    /// It couldn't be copied: the address itself, to be written down.
    fn address(&self, id: u64) -> Option<String> {
        match self.0 {
            Some((of, How::No, _)) if of == id => url(id),
            _ => None,
        }
    }
}

/// Watch `k` in the page's player.
fn watch(k: &Kill, line: &crate::look::shot::Line) {
    if !page::watch(&moment::text(k.id)) {
        line.say("CAN'T PLAY IT HERE", "copy its link and open that", true);
    }
}

// ---- the report ----

/// The report's line, while a decided match's report is up.
#[derive(Resource, Default)]
pub struct Report {
    /// Since when it is up with something to offer, real seconds.
    since: Option<f32>,
    /// Which of [`Kills::offered`] it shows.
    pick: usize,
    /// When it was last touched.
    touched: Option<f32>,
}

/// What a press on it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Press {
    Copy,
    Watch,
    Step(i32),
}

/// The presses of a frame: those of keys that do nothing else, and those a
/// fight uses too.
#[derive(Clone, Copy, Default)]
struct Pressed {
    copy: [bool; 2],
    watch: [bool; 2],
    left: bool,
    right: bool,
}

impl Pressed {
    /// The one that counts, the report up for `up_s`.
    fn does(&self, up_s: f32, watches: bool) -> Option<Press> {
        let settled = up_s >= SETTLE_S;
        let on = |k: [bool; 2]| k[0] || (k[1] && settled);
        if on(self.copy) {
            Some(Press::Copy)
        } else if on(self.watch) && watches {
            Some(Press::Watch)
        } else if settled && self.left != self.right {
            Some(Press::Step(if self.left { -1 } else { 1 }))
        } else {
            None
        }
    }
}

impl Report {
    /// Whoever plays is busy with it, `now`: the next match waits.
    pub fn held(&self, now: f32) -> bool {
        self.touched.is_some_and(|t| now - t < HOLD_S)
    }

    /// They have gone on.
    pub fn let_go(&mut self) {
        self.touched = None;
    }

    /// The match's report comes or goes.
    fn up(&mut self, on: bool, now: f32) {
        match (on, self.since) {
            (true, None) => {
                *self = Report {
                    since: Some(now),
                    ..default()
                }
            }
            (false, Some(_)) => *self = Report::default(),
            _ => {}
        }
    }

    fn step(&mut self, by: i32, of: usize) {
        self.pick = (self.pick as i32 + by).rem_euclid(of.max(1) as i32) as usize;
    }
}

/// The kill the report shows, for the page's checks (`expose`).
#[derive(bevy::ecs::system::SystemParam)]
pub struct Shown<'w> {
    report: Res<'w, Report>,
    kills: Res<'w, Kills>,
}

impl Shown<'_> {
    /// Its link, which it is of how many, and whether the report is held.
    pub fn now(&self, now: f32) -> Option<(String, usize, usize, bool)> {
        self.report.since?;
        let offered = self.kills.offered();
        let k = offered.get(self.report.pick)?;
        Some((url(k.id)?, self.report.pick + 1, offered.len(), self.report.held(now)))
    }
}

/// The report's keys, its pad's buttons and its boxes under a finger.
#[allow(clippy::too_many_arguments)]
pub fn keys(
    link: NonSend<LinkRes>,
    (st, kills): (Res<HudState>, Res<Kills>),
    (mut report, mut copied): (ResMut<Report>, ResMut<Copied>),
    (binds, touch): (Res<Binds>, Res<Touch>),
    (keys, mouse): (Res<ButtonInput<KeyCode>>, Res<ButtonInput<MouseButton>>),
    (screen, in_match): (Res<State<Screen>>, Option<Res<InMatch>>),
    time: Res<Time<Real>>,
    shots: Res<crate::look::shot::Shots>,
    mut cursor: Query<&mut CursorOptions, With<PrimaryWindow>>,
) {
    let now = time.elapsed_secs();
    if copied.step(SHARED.load(Ordering::Relaxed), now) && page::watches() {
        // The page has the address up to be copied by hand.
        crate::pause::free(&mut cursor);
    }
    let s = link.0.session();
    let decided = in_match.is_some_and(|m| m.0) && s.ready && s.core.phase() == Phase::Over && !st.carnage.is_empty();
    report.up(decided && kills.on_report(&s.core.salt_commit), now);
    let Some(since) = report.since else {
        return;
    };
    // Watching one is being busy with it.
    if over() {
        report.touched = Some(now);
        return;
    }
    if *screen.get() != Screen::Playing {
        return;
    }
    let c = Controls::new(&keys, &mouse, 0.0);
    let thumbs = touch.just();
    let hit = |a: Action| thumbs & crate::touch::bit(a) != 0;
    let pressed = Pressed {
        copy: [binds.just_pressed(Action::CopyLink, &c), hit(Action::CopyLink)],
        watch: [binds.just_pressed(Action::WatchKill, &c), hit(Action::WatchKill)],
        left: keys.just_pressed(KeyCode::ArrowLeft) || hit(Action::PickA),
        right: keys.just_pressed(KeyCode::ArrowRight) || hit(Action::PickB),
    };
    let Some(press) = pressed.does(now - since, page::watches()) else {
        return;
    };
    let offered = kills.offered();
    let Some(&k) = offered.get(report.pick) else {
        return;
    };
    report.touched = Some(now);
    match press {
        Press::Copy => copied.ask(&kills, k, now),
        Press::Watch => watch(k, &shots.line()),
        Press::Step(by) => report.step(by, offered.len()),
    }
}

/// The line's place in the report (`medals::carnage`), filled by [`row`].
#[derive(Component)]
pub struct Row;

/// All the line says, to be built again only when that moves.
#[derive(Clone, PartialEq, Debug)]
struct Line {
    head: &'static str,
    shout: String,
    rest: String,
    address: Option<String>,
    /// Which, of how many.
    at: (usize, usize),
    copy: (&'static str, Color),
    watch: bool,
    /// What the caps say: the copy key's, the watch key's, the two that step.
    caps: (&'static str, &'static str, &'static [&'static str]),
    thumbs: bool,
    /// The UI's scale, thousandths.
    scale: u32,
}

/// The line's type, and its boxes under a finger, logical px high.
const LINE_PX: f32 = 13.0;
const SHOUT_PX: f32 = 20.0;
const THUMB: f32 = 46.0;
/// Its places at full size, px: each as wide as the longest it ever says, so
/// nothing moves as it is stepped through.
const HEAD_W: f32 = 118.0;
const COPY_W: f32 = 82.0;
const WATCH_W: f32 = 46.0;
const STEP_W: f32 = 126.0;
/// Between a cap and what it does.
const GAP: f32 = 7.0;
/// A box under a finger, logical px wide.
const THUMB_W: f32 = 84.0;
/// Type grown by more than this (a small window's, to be read at all) leaves
/// the line no room: the kill over its keys.
const STACK: f32 = 1.15;

/// An empty line for `width` px of report.
pub fn line(width: f32) -> impl Bundle {
    (
        Row,
        Node {
            width: Val::Px(width),
            display: Display::None,
            align_items: AlignItems::Center,
            column_gap: Val::Px(14.0),
            row_gap: Val::Px(6.0),
            padding: UiRect::vertical(Val::Px(7.0)),
            margin: UiRect::bottom(Val::Px(10.0)),
            border: UiRect::vertical(Val::Px(1.0)),
            ..default()
        },
        BorderColor::all(ui::RULE),
    )
}

/// The line as the report stands now; `None` when it isn't there.
fn said(report: &Report, kills: &Kills, copied: &Copied, hands: (&Binds, &Touch), ui: f32, now: f32) -> Option<Line> {
    report.since?;
    let offered = kills.offered();
    let k = offered.get(report.pick)?;
    let (binds, touch) = hands;
    let key = |a: Action| crate::touch::key(binds, touch, a);
    let (shout, rest) = k.words();
    Some(Line {
        head: if report.pick == 0 {
            "YOUR BEST KILL"
        } else {
            "YOUR KILL"
        },
        shout,
        rest,
        address: copied.address(k.id),
        at: (report.pick + 1, offered.len()),
        copy: copied.says(k.id, now, touch.on),
        watch: page::watches(),
        caps: (
            key(Action::CopyLink),
            key(Action::WatchKill),
            if touch.pad.on {
                &["D-PAD"]
            } else {
                &["\u{2039}", "\u{203a}"]
            },
        ),
        thumbs: touch.on,
        scale: (ui * 1000.0) as u32,
    })
}

/// The report's line, built again when what it says moves.
#[allow(clippy::too_many_arguments)]
fn row(
    mut commands: Commands,
    (report, kills, copied): (Res<Report>, Res<Kills>, Res<Copied>),
    (binds, touch): (Res<Binds>, Res<Touch>),
    (scale, time): (Res<UiScale>, Res<Time<Real>>),
    mut rows: Query<(Entity, &mut Node), With<Row>>,
    mut was: Local<Option<(Entity, Option<Line>)>>,
) {
    let Ok((e, mut node)) = rows.single_mut() else {
        *was = None;
        return;
    };
    let line = said(&report, &kills, &copied, (&binds, &touch), scale.0, time.elapsed_secs());
    if was.as_ref().is_some_and(|w| w.0 == e && w.1 == line) {
        return;
    }
    commands.entity(e).despawn_related::<Children>();
    node.display = if line.is_some() { Display::Flex } else { Display::None };
    if let Some(l) = &line {
        let k = words::legible(LINE_PX, scale.0) / LINE_PX;
        node.border = UiRect::vertical(Val::Px((1.0 / scale.0).max(1.0)));
        node.flex_direction = if k > STACK && !l.thumbs {
            FlexDirection::Column
        } else {
            FlexDirection::Row
        };
        commands.entity(e).with_children(|p| {
            if l.thumbs {
                boxes(p, l, scale.0);
            } else {
                caps(p, l, scale.0);
            }
        });
    }
    *was = Some((e, line));
}

fn slot(w: f32) -> Node {
    Node {
        width: Val::Px(w),
        flex_shrink: 0.0,
        align_items: AlignItems::Center,
        column_gap: Val::Px(GAP),
        ..default()
    }
}

/// About how wide a key's cap comes out at [`LINE_PX`], px (`words::cap`): a
/// pad's `TRIANGLE` takes more than an `L`.
fn cap_w(word: &str) -> f32 {
    LINE_PX * (word.chars().count() as f32 * 0.7 + 1.0).max(1.9) + GAP
}

/// The kill in words: what to shout in the medals' gold, then the rest; or
/// its address, where nothing would copy it.
fn told(p: &mut ChildSpawnerCommands, l: &Line, px: f32, shout: f32) {
    let one = TextLayout::new_with_no_wrap();
    if let Some(a) = &l.address {
        p.spawn((
            ui::strong(a.clone(), px, ui::TITLE),
            TextLayout::new_with_linebreak(LineBreak::AnyCharacter),
        ));
        return;
    }
    p.spawn((Text::new(l.shout.clone()), ui::display(shout), TextColor(ui::GOLD), one));
    if !l.rest.is_empty() {
        p.spawn((ui::strong(l.rest.clone(), px, ui::TEXT_COLOR), one));
    }
}

/// With keys: one line, each thing in a place of its own width.
fn caps(p: &mut ChildSpawnerCommands, l: &Line, ui: f32) {
    let px = words::legible(LINE_PX, ui);
    let k = px / LINE_PX;
    let inks = (ui::ROW_IDLE, ui::RULE_HI, ui::TITLE);
    let one = TextLayout::new_with_no_wrap();
    let stacked = k > STACK;
    let grown = |stacked: bool| Node {
        flex_grow: 1.0,
        flex_basis: if stacked { Val::Auto } else { Val::Px(0.0) },
        // An address is a smaller type than a shout: the table stays put.
        min_height: Val::Px(SHOUT_PX * k * 1.25),
        align_items: AlignItems::Center,
        column_gap: Val::Px(10.0),
        overflow: Overflow::clip(),
        ..default()
    };
    let head = |p: &mut ChildSpawnerCommands| {
        p.spawn(slot(HEAD_W * k))
            .with_child((ui::strong(l.head, px, ui::DIM), one));
        p.spawn(grown(stacked)).with_children(|p| told(p, l, px, SHOUT_PX * k));
    };
    let keys = |p: &mut ChildSpawnerCommands| {
        let mut key = |cap: &str, what: &str, ink: Color, w: f32| {
            // Their own bind has taken this one's key.
            if cap == "UNBOUND" {
                return;
            }
            p.spawn(slot((cap_w(cap) + w) * k)).with_children(|p| {
                p.spawn(words::cap(cap, px, ui, inks));
                p.spawn((ui::strong(what, px, ink), one));
            });
        };
        key(l.caps.0, l.copy.0, l.copy.1, COPY_W);
        if l.watch {
            key(l.caps.1, "WATCH", ui::TEXT_COLOR, WATCH_W);
        }
        if l.at.1 > 1 {
            let n = (ui::strong(format!("{} of {}", l.at.0, l.at.1), px, ui::DIM), one);
            p.spawn(Node {
                justify_content: JustifyContent::FlexEnd,
                ..slot(STEP_W * k)
            })
            .with_children(|p| {
                let (first, last) = (l.caps.2.first(), l.caps.2.get(1));
                if let Some(c) = first {
                    p.spawn(words::cap(c, px, ui, inks));
                }
                p.spawn(n);
                if let Some(c) = last {
                    p.spawn(words::cap(c, px, ui, inks));
                }
            });
        }
    };
    if !stacked {
        head(p);
        keys(p);
        return;
    }
    let half = Node {
        width: Val::Percent(100.0),
        align_items: AlignItems::Center,
        column_gap: Val::Px(14.0),
        ..default()
    };
    p.spawn(half.clone()).with_children(head);
    p.spawn(half).with_children(keys);
}

/// Under a finger: the kill, and a box each to share it, watch it and step to
/// the next, as high as a thumb wants (`touch.rs` presses them).
fn boxes(p: &mut ChildSpawnerCommands, l: &Line, ui: f32) {
    let px = words::legible(LINE_PX, ui);
    let one = TextLayout::new_with_no_wrap();
    p.spawn(Node {
        flex_direction: FlexDirection::Column,
        flex_grow: 1.0,
        flex_basis: Val::Px(0.0),
        overflow: Overflow::clip(),
        ..default()
    })
    .with_children(|p| {
        let head = match l.at.1 {
            1 => l.head.to_string(),
            n => format!("{} \u{b7} {} of {n}", l.head, l.at.0),
        };
        p.spawn((ui::strong(head, px, ui::DIM), one));
        told(p, l, px, px * 1.25);
    });
    let mut put = |pad: Pad, what: &str, ink: Color| {
        p.spawn((
            Tap(pad),
            Node {
                width: Val::Px(THUMB_W / ui),
                height: Val::Px(THUMB / ui),
                flex_shrink: 0.0,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                border: UiRect::all(Val::Px((1.0 / ui).max(1.0))),
                border_radius: BorderRadius::all(Val::Px(6.0 / ui)),
                ..default()
            },
            BackgroundColor(ui::ROW_IDLE),
            BorderColor::all(ui::RULE_HI),
        ))
        .with_child((ui::strong(what, px, ink), one));
    };
    put(Pad::Share, l.copy.0, l.copy.1);
    if l.watch {
        put(Pad::Watch, Pad::Watch.label(), ui::TEXT_COLOR);
    }
    if l.at.1 > 1 {
        put(Pad::NextKill, Pad::NextKill.label(), ui::TEXT_COLOR);
    }
}

/// The report's last line while it is held: what goes on.
pub fn held_line(touch: &Touch, what: &str) -> String {
    let key = if touch.pad.on {
        touch.pad.name(Action::Jump)
    } else if touch.on {
        "TAP HERE"
    } else {
        "ENTER"
    };
    format!("{key}  {what}")
}

// ---- the title's list ----

/// How the links of the last match stand, asked once as the list opens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Stand {
    /// Not heard, or cut: they open.
    #[default]
    Open,
    /// Their match is still on.
    Waits,
    /// The server has none of them.
    Gone,
}

/// What `<id>.json` answered: 202 while it waits, for its match (`match`) or
/// for the cutter, whose few seconds the page waits out itself.
fn stand(status: u16, body: &str) -> Stand {
    match status {
        202 if body.contains("\"match\"") => Stand::Waits,
        404 => Stand::Gone,
        _ => Stand::Open,
    }
}

type Answer = std::sync::Arc<Mutex<Option<(u16, String)>>>;

#[cfg(not(target_arch = "wasm32"))]
fn ask(url: String, to: Answer) {
    std::thread::spawn(move || {
        let got = crate::door::http_status(&url).ok();
        *to.lock().unwrap_or_else(|e| e.into_inner()) = got;
    });
}

#[cfg(target_arch = "wasm32")]
fn ask(url: String, to: Answer) {
    use wasm_bindgen::JsCast;
    use wasm_bindgen_futures::JsFuture;
    wasm_bindgen_futures::spawn_local(async move {
        let got = async {
            let resp = JsFuture::from(web_sys::window()?.fetch_with_str(&url)).await.ok()?;
            let resp: web_sys::Response = resp.dyn_into().ok()?;
            // The kill itself is left unread: only how it stands is asked.
            let body = if resp.status() == 202 {
                JsFuture::from(resp.text().ok()?).await.ok()?.as_string()?
            } else {
                String::new()
            };
            Some((resp.status(), body))
        };
        let got = got.await;
        *to.lock().unwrap_or_else(|e| e.into_inner()) = got;
    });
}

#[derive(Component)]
struct ListRoot;

/// The rows, scrolled.
#[derive(Component)]
struct ListPane;

#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
enum Hit {
    Back,
    Watch(u64),
    Copy(u64),
}

/// The list's own state.
#[derive(Resource, Default)]
struct List {
    answer: Answer,
    stand: Stand,
    scroll: f32,
    /// What its rows said when it was built.
    drawn: Option<Vec<(u64, &'static str, bool)>>,
}

/// The list opens: how its links stand is asked.
fn open(mut commands: Commands, kills: Res<Kills>) {
    let list = List::default();
    if let Some(url) = kills.offered().first().and_then(|k| url(k.id)) {
        ask(format!("{url}.json"), list.answer.clone());
    }
    commands.insert_resource(list);
}

/// The list drawn, again whenever a row says something else.
#[allow(clippy::too_many_arguments)]
fn list(
    mut commands: Commands,
    (kills, copied): (Res<Kills>, Res<Copied>),
    mut list: ResMut<List>,
    (touch, scale, time): (Res<Touch>, Res<UiScale>, Res<Time<Real>>),
    roots: Query<Entity, With<ListRoot>>,
    mut panes: Query<&mut ScrollPosition, With<ListPane>>,
    mut wheel: MessageReader<MouseWheel>,
) {
    use bevy::input::mouse::MouseScrollUnit;
    if let Some((status, body)) = list.answer.lock().ok().and_then(|mut a| a.take()) {
        list.stand = stand(status, &body);
        list.drawn = None;
    }
    let dy: f32 = wheel
        .read()
        .map(|w| match w.unit {
            MouseScrollUnit::Line => w.y * 32.0,
            MouseScrollUnit::Pixel => w.y,
        })
        .sum();
    for mut p in &mut panes {
        if dy != 0.0 {
            p.y = (p.y - dy).max(0.0);
        }
        list.scroll = p.y;
    }
    let now = time.elapsed_secs();
    let offered = kills.offered();
    let says = offered
        .iter()
        .map(|k| (k.id, copied.says(k.id, now, touch.on).0, copied.address(k.id).is_some()))
        .collect();
    if list.drawn.as_ref() == Some(&says) {
        return;
    }
    list.drawn = Some(says);
    for e in &roots {
        commands.entity(e).despawn();
    }
    // Under a finger the buttons are a thumb's size.
    let tall = if touch.on { THUMB / scale.0 } else { ui::BUTTON_H };
    let px = words::legible(LINE_PX, scale.0);
    commands
        .spawn((ListRoot, ui::shell(), GlobalZIndex(10)))
        .with_children(|root| {
            root.spawn(ui::scrim());
            root.spawn((
                ui::strong(kills.heading(), 30.0, ui::TITLE),
                ui::TEXT_SHADOW,
                Node {
                    margin: UiRect::new(Val::Px(34.0), Val::Px(0.0), Val::Px(26.0), Val::Px(4.0)),
                    ..default()
                },
            ));
            let line = match list.stand {
                Stand::Gone => "The links of this match are gone.",
                _ => "Each kill has a link. Whoever opens it sees it in their browser.",
            };
            root.spawn((
                ui::label(line, px, ui::DIM),
                Node {
                    margin: UiRect::new(Val::Px(34.0), Val::Px(34.0), Val::Px(0.0), Val::Px(14.0)),
                    ..default()
                },
            ));
            root.spawn((
                ListPane,
                Node {
                    flex_direction: FlexDirection::Column,
                    flex_grow: 1.0,
                    min_height: Val::Px(0.0),
                    max_width: Val::Px(900.0),
                    row_gap: Val::Px(4.0),
                    margin: UiRect::horizontal(Val::Px(34.0)),
                    overflow: Overflow::scroll_y(),
                    ..default()
                },
                ScrollPosition(Vec2::new(0.0, list.scroll)),
            ))
            .with_children(|pane| {
                for k in &offered {
                    entry(pane, k, &copied, (now, touch.on), list.stand, (tall, px));
                }
            });
            root.spawn(Node {
                align_items: AlignItems::Center,
                column_gap: Val::Px(18.0),
                margin: UiRect::new(Val::Px(34.0), Val::Px(34.0), Val::Px(12.0), Val::Px(16.0)),
                ..default()
            })
            .with_children(|foot| {
                foot.spawn((ui::button(120.0, true), Hit::Back, crate::front::Tag("kills-back")))
                    .insert(tall_button(120.0, tall))
                    .with_child(ui::strong("BACK", 14.0_f32.max(px), ui::TITLE));
                if !touch.on {
                    foot.spawn(ui::label("Esc returns to the title", 12.0_f32.max(px), ui::FAINT));
                }
            });
        });
}

/// `ui::button`'s node, `h` high.
fn tall_button(w: f32, h: f32) -> Node {
    Node {
        width: Val::Px(w),
        height: Val::Px(h),
        justify_content: JustifyContent::Center,
        align_items: AlignItems::Center,
        flex_shrink: 0.0,
        border: UiRect::all(Val::Px(1.0)),
        border_radius: BorderRadius::all(Val::Px(2.0)),
        ..default()
    }
}

/// One kill of the list: what it was, WATCH and COPY LINK.
fn entry(
    pane: &mut ChildSpawnerCommands,
    k: &Kill,
    copied: &Copied,
    (now, thumbs): (f32, bool),
    stand: Stand,
    (tall, px): (f32, f32),
) {
    let grow = px / LINE_PX;
    pane.spawn((
        Node {
            align_items: AlignItems::Center,
            column_gap: Val::Px(10.0),
            padding: UiRect::axes(Val::Px(14.0), Val::Px(5.0)),
            border: UiRect::all(Val::Px(1.0)),
            flex_shrink: 0.0,
            ..default()
        },
        BackgroundColor(ui::PANEL_BG),
        BorderColor::all(ui::RULE),
    ))
    .with_children(|r| {
        r.spawn(Node {
            flex_direction: FlexDirection::Column,
            flex_grow: 1.0,
            flex_basis: Val::Px(0.0),
            overflow: Overflow::clip(),
            ..default()
        })
        .with_children(|c| {
            let (shout, rest) = k.words();
            c.spawn(Node {
                align_items: AlignItems::Center,
                column_gap: Val::Px(12.0),
                ..default()
            })
            .with_children(|c| {
                let one = TextLayout::new_with_no_wrap();
                c.spawn((
                    Text::new(shout),
                    ui::display(SHOUT_PX * grow.min(1.3)),
                    TextColor(ui::GOLD),
                    one,
                ));
                c.spawn((ui::strong(rest, px, ui::TEXT_COLOR), one));
            });
            if let Some(a) = copied.address(k.id) {
                c.spawn(ui::strong(a, px, ui::TITLE));
            }
        });
        if stand == Stand::Gone {
            return;
        }
        if stand == Stand::Waits {
            r.spawn((
                ui::label("when that match ends", px, ui::DIM),
                TextLayout::new_with_no_wrap(),
            ));
        } else if page::watches() {
            r.spawn((
                ui::button(0.0, false),
                Hit::Watch(k.id),
                crate::front::Tag("kill-watch"),
            ))
            .insert(tall_button(92.0 * grow, tall))
            .with_child(ui::strong("WATCH", px, ui::TITLE));
        }
        let (what, ink) = copied.says(k.id, now, thumbs);
        r.spawn((ui::button(0.0, false), Hit::Copy(k.id), crate::front::Tag("kill-copy")))
            .insert(tall_button(124.0 * grow, tall))
            .with_child(ui::strong(what, px, ink));
    });
}

fn list_click(
    hits: Query<(&Interaction, &Hit), Changed<Interaction>>,
    keys: Res<ButtonInput<KeyCode>>,
    kills: Res<Kills>,
    mut copied: ResMut<Copied>,
    mut next: ResMut<NextState<Screen>>,
    time: Res<Time<Real>>,
    (shots, in_match): (Res<crate::look::shot::Shots>, Res<InMatch>),
) {
    // A match came in this frame (`front::poll`): it has the screen.
    if in_match.0 {
        return;
    }
    let hit = hits.iter().find(|(i, _)| **i == Interaction::Pressed).map(|(_, h)| *h);
    let hit = hit.or(keys.just_pressed(KeyCode::Escape).then_some(Hit::Back));
    let of = |id: u64| kills.list.iter().find(|k| k.id == id);
    match hit {
        Some(Hit::Back) => next.set(Screen::Title),
        Some(Hit::Copy(id)) => {
            if let Some(k) = of(id) {
                copied.ask(&kills, k, time.elapsed_secs());
            }
        }
        Some(Hit::Watch(id)) => {
            if let Some(k) = of(id) {
                watch(k, &shots.line());
            }
        }
        None => {}
    }
}

// ---- under the page's player ----

/// While the page's player is up, and the frame it goes: no key, mouse, finger
/// or pad reaches the game, and the mouse is let go. What was held is let go
/// too, and comes back only from a fresh press.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn hush(
    mut was: Local<bool>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut mouse: ResMut<ButtonInput<MouseButton>>,
    (mut motion, mut scroll): (ResMut<AccumulatedMouseMotion>, ResMut<AccumulatedMouseScroll>),
    mut touches: ResMut<Touches>,
    (mut typed, mut wheel, mut fingers): (
        ResMut<Messages<KeyboardInput>>,
        ResMut<Messages<MouseWheel>>,
        ResMut<Messages<TouchInput>>,
    ),
    mut pads: Query<&mut Gamepad>,
    mut cursor: Query<&mut CursorOptions, With<PrimaryWindow>>,
) {
    let now = over();
    let quiet = now || *was;
    if now && !*was {
        crate::pause::free(&mut cursor);
    }
    *was = now;
    if !quiet {
        return;
    }
    keys.reset_all();
    mouse.reset_all();
    *motion = default();
    *scroll = default();
    touches.reset_all();
    typed.clear();
    wheel.clear();
    fingers.clear();
    for mut p in &mut pads {
        p.digital_mut().reset_all();
    }
}

/// A match is on screen: the player that lay over the wait for it goes. Its
/// loading screen stays under it till then.
fn begun(
    link: NonSend<LinkRes>,
    in_match: Option<Res<InMatch>>,
    gen: Option<Res<LinkGen>>,
    cover: Res<crate::loading::Cover>,
    settle: Res<crate::loading::Settle>,
    mut seen: Local<Option<(u32, u32)>>,
) {
    let s = link.0.session();
    let Some(gen) = gen.filter(|_| in_match.is_some_and(|m| m.0) && s.ready && !cover.up) else {
        return;
    };
    let is = Some((gen.0, s.welcomes));
    if *seen != is && settle.gen() == Some(gen.0) {
        *seen = is;
        page::watch("");
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<Kills>()
        .init_resource::<Report>()
        .init_resource::<Copied>()
        .init_resource::<List>()
        .add_systems(PreUpdate, hush.after(InputSystems).before(UiSystems::Focus))
        .add_systems(
            Update,
            (keys.after(crate::pump), row.after(keys).after(crate::medals::carnage)),
        )
        .add_systems(OnEnter(Screen::Kills), (crate::pause::free_cursor, open).chain())
        .add_systems(OnExit(Screen::Kills), ui::despawn_all::<ListRoot>)
        .add_systems(Update, (list_click, list).chain().run_if(in_state(Screen::Kills)))
        .add_systems(PostUpdate, begun);
}

#[cfg(test)]
mod tests {
    use proto::medal::*;
    use proto::Name;
    use sim::arms::{SHOTGUN, SNIPER};
    use sim::events::Cause;
    use sim::world::Rules;

    use super::*;

    const ME: u8 = 2;
    const COMMIT: [u8; 32] = [7; 32];

    /// A 4v4: the even seats are our side, and only seat 3 is a person's.
    struct Match {
        s: Session,
        st: HudState,
        kills: Kills,
        now: f32,
    }

    fn seat(slot: u8, bot: bool) -> Msg {
        Msg::Seat {
            slot,
            team: slot & 1,
            bot,
            name: Name::new("NOVA"),
            skin: 0,
            emblem: 0,
            headwear: 0,
            footwear: 0,
        }
    }

    impl Match {
        fn new() -> Match {
            let mut m = Match {
                s: Session::new(),
                st: HudState::default(),
                kills: Kills::default(),
                now: 0.0,
            };
            m.welcome(COMMIT);
            m
        }

        fn welcome(&mut self, salt_commit: [u8; 32]) {
            self.s.on_msg(Msg::Welcome {
                slot: ME,
                team: 0,
                tick: 0,
                tick_hz: 128,
                map: 0,
                rules: Rules {
                    seats: 8,
                    ..Rules::big_team()
                },
                salt_commit,
            });
            let seats: Vec<Msg> = (0..8).map(|q| seat(q, q != ME && q != 3)).collect();
            self.hear(&[], &seats);
        }

        fn hear(&mut self, events: &[EventState], msgs: &[Msg]) {
            crate::hud::on_events(&mut self.st, &self.s, &[], events, msgs, self.now, 0.0);
            self.kills.hear(&self.s, &self.st, &[], (events, msgs), self.now);
        }

        fn kill(&mut self, tick: u32, victim: u8, cause: u16, medals: &[u8]) {
            self.kill_by(ME, tick, victim, cause, medals);
        }

        fn kill_by(&mut self, killer: u8, tick: u32, victim: u8, cause: u16, medals: &[u8]) {
            self.now = tick as f32 / 128.0;
            let mut msgs = vec![Msg::Kill {
                killer,
                victim,
                cause,
                head: false,
                tick,
            }];
            msgs.extend(medals.iter().map(|&medal| Msg::Medal {
                slot: ME,
                medal,
                victim,
            }));
            self.hear(&[], &msgs);
        }

        fn offered(&self) -> Vec<u64> {
            self.kills.offered().iter().map(|k| k.id).collect()
        }
    }

    fn id(tick: u32, victim: u8) -> u64 {
        moment::id(&COMMIT, tick, ME, victim)
    }

    /// The best first and of a chain its last; no betrayal, no kill of the bot
    /// whose seat we took, and no medal of a kill that was somebody else's.
    #[test]
    fn a_match_keeps_its_best_kills_first() {
        let mut m = Match::new();
        m.hear(&[], &[seat(ME, true)]);
        m.kill(100, 5, SNIPER as u16, &[]);
        m.hear(&[], &[seat(ME, false)]);
        assert!(m.offered().is_empty(), "our seat's bot's");
        m.kill(1_000, 5, SHOTGUN as u16, &[FIRST_STRIKE]);
        m.kill(1_100, 7, SHOTGUN as u16, &[DOUBLE_KILL]);
        m.kill(1_200, 1, Cause::Grenade as u16, &[TRIPLE_KILL, GRENADE_KILL]);
        m.kill(5_000, 3, SHOTGUN as u16, &[]);
        m.kill(9_000, 4, SHOTGUN as u16, &[]);
        m.kill(9_500, 5, SHOTGUN as u16, &[]);
        // A team-mate's kill of the one we last killed, and our help in it.
        m.kill_by(4, 9_900, 5, SNIPER as u16, &[NO_SCOPE]);
        assert_eq!(m.offered(), [id(1_200, 1), id(5_000, 3), id(9_500, 5)]);
        let best = m.kills.offered()[0].clone();
        assert_eq!(best.words(), ("TRIPLE KILL".into(), "GRENADE".into()));
        assert_eq!(m.kills.title(&best), "NOVA's Triple Kill, Grenade");
        // Two chains running into each other are two kills to show.
        m.kill(20_000, 5, SHOTGUN as u16, &[]);
        m.kill(20_100, 7, SHOTGUN as u16, &[DOUBLE_KILL]);
        assert_eq!(m.offered()[..2], [id(1_200, 1), id(20_100, 7)]);
    }

    /// The word of where they fell may come before the kill's or after it, and
    /// is never put on another kill of theirs.
    #[test]
    fn how_far_it_was_is_told_either_way_round() {
        let mut m = Match::new();
        let at = m.s.core.own().1;
        let fell = |far: f32| EventState {
            kind: Kind::Kill as u8,
            a: ME,
            b: 5,
            pos: V3::new(at.x + far, at.y, at.z),
            ..EventState::default()
        };
        m.now = 10.0;
        m.hear(&[fell(84.0)], &[]);
        m.kill(1_285, 5, SNIPER as u16, &[]);
        m.kill(2_000, 5, SNIPER as u16, &[]);
        assert_eq!(m.kills.list[1].dist_cm, 0, "nobody has said yet");
        m.hear(&[fell(30.0)], &[]);
        let far: Vec<u32> = m.kills.list.iter().map(|k| (k.dist_cm + 5) / 10).collect();
        assert_eq!(far, [840, 300]);
        let words: Vec<_> = m.kills.list.iter().map(Kill::words).collect();
        assert_eq!(words[0], ("84 METRES".into(), "SNIPER RIFLE".into()));
        assert_eq!(words[1], ("SNIPER RIFLE".into(), "30 m".into()));
    }

    /// A next match's first kill takes the last one's place, not its welcome;
    /// one on another server has no links here; and of a long one only the
    /// kills the server cuts.
    #[test]
    fn the_last_match_stays_till_there_is_another() {
        let mut m = Match::new();
        m.kill(1_000, 5, SHOTGUN as u16, &[]);
        let was = m.offered();
        m.welcome([8; 32]);
        assert_eq!(m.offered(), was);
        assert!(!m.kills.are_of(&[8; 32]) && m.kills.are_of(&COMMIT));
        let moved = Msg::Moved {
            addr: proto::ServerAddr::new("eu.example.com:4433").unwrap(),
            queued: proto::QueueMatch::new("m1").unwrap(),
        };
        m.hear(&[], &[moved]);
        m.kill(900, 7, SNIPER as u16, &[]);
        assert_eq!(m.offered(), was, "played elsewhere");
        m.welcome([9; 32]);
        m.kill(900, 7, SNIPER as u16, &[NO_SCOPE]);
        assert_eq!(m.offered().len(), 1);
        for i in 0..moment::KEPT as u32 {
            assert_eq!(m.offered().len(), 1, "{i}");
            m.kill_by(3, 2_000 + i, 4, SHOTGUN as u16, &[]);
        }
        assert!(m.offered().is_empty(), "too long ago to be cut");
    }

    /// Said once: a deed's medal names what did it, and a distance shouted
    /// isn't told again.
    #[test]
    fn a_kill_is_told_in_a_few_words() {
        let say = |cause: u16, dist_cm: u32, medals: &[u8]| {
            let k = Kill {
                id: 0,
                cause,
                dist_cm,
                medals: medals.to_vec(),
                person: false,
                nth: 1,
                unplaced: None,
            };
            let (a, b) = k.words();
            format!("{a} | {b}")
        };
        let sniper = SNIPER as u16;
        assert_eq!(
            say(sniper, 8_430, &[TRIPLE_KILL, HEADSHOT]),
            "TRIPLE KILL | SNIPER RIFLE \u{b7} 84 m"
        );
        assert_eq!(say(sniper, 8_430, &[FIRST_STRIKE]), "84 METRES | SNIPER RIFLE");
        assert_eq!(say(sniper, 300, &[]), "SNIPER RIFLE | ");
        assert_eq!(say(Cause::Splatter as u16, 900, &[SPLATTER]), "SPLATTER | ");
        assert_eq!(say(Cause::Behind as u16, 90, &[ASSASSINATION]), "ASSASSINATION | ");
        assert_eq!(
            say(Cause::Splatter as u16, 900, &[DOUBLE_KILL, SPLATTER]),
            "DOUBLE KILL | SPLATTER"
        );
    }

    /// `server.json`'s `links`, whole or from the server's own root; and
    /// nothing but an address on the web is one. COPIED is said only when it
    /// is, and an address that wasn't is shown.
    #[test]
    fn a_link_is_offered_only_where_it_opens() {
        let of = |links: &str, server: &str| links_of(server, &format!("{{\"addr\":\"a:1\",\"links\":{links}}}"));
        let public = "https://game.elopros.com/oneshot";
        let whole = "https://game.elopros.com/oneshot/k/";
        assert_eq!(of(&format!("\"{whole}\""), public).as_deref(), Some(whole));
        assert_eq!(
            of("\"/k/\"", "127.0.0.1:8080").as_deref(),
            Some("http://127.0.0.1:8080/k/")
        );
        assert_eq!(of("\"/k/\"", public).as_deref(), Some("https://game.elopros.com/k/"));
        assert_eq!(links_of(public, "{\"addr\":\"a:1\"}"), None);
        assert_eq!(of("null", public), None);

        let mut m = Match::new();
        m.kill(1_000, 5, SHOTGUN as u16, &[]);
        assert_eq!(m.kills.title_line(), None, "nowhere to open");
        for bad in ["javascript:alert(1)", "https://a b/", "/k/"] {
            set_links(Some(bad.into()));
            assert_eq!(links(), None, "{bad}");
        }
        set_links(Some(whole.trim_end_matches('/').into()));
        assert_eq!(m.kills.title_line(), Some(("YOUR LAST MATCH", "1 kill".into())));
        m.kill(9_000, 7, SHOTGUN as u16, &[]);
        assert_eq!(m.kills.title_line(), Some(("YOUR LAST MATCH", "2 kills".into())));
        // Two hundred more by others: the first of ours is past the last kept.
        for i in 1..moment::KEPT as u32 {
            m.kill_by(3, 9_000 + i * 128, 4, SHOTGUN as u16, &[]);
        }
        // The title's backdrop is no match, a next one we kill nobody in is.
        let last = Some(("YOUR LAST MATCH", "1 kill".into()));
        assert_eq!(m.kills.title_line(), last);
        m.s = Session::new();
        m.s.ready = true;
        m.hear(&[], &[]);
        assert_eq!(m.kills.title_line(), last);
        m.welcome([8; 32]);
        assert_eq!(m.kills.title_line(), Some(("YOUR LAST KILLS", "1 kill".into())));
        let k = id(1_000, 5);
        let mut c = Copied(Some((k, How::Asked, 1.0)));
        c.step(0, 2.0);
        assert_eq!(
            (c.says(k, 2.0, false).0, c.address(k)),
            ("COPY LINK", None),
            "no word yet"
        );
        c.step(1, 5.0);
        assert_eq!(c.says(k, 5.0, false).0, "COPIED");
        assert_eq!(c.says(k, 5.0, true).0, "DONE");
        assert_eq!(c.says(id(9_000, 7), 5.0, false).0, "COPY LINK", "not that one");
        assert_eq!(c.says(k, 5.0 + SAID_S, false).0, "COPY LINK");
        c.0 = Some((k, How::Asked, 9.0));
        c.step(2, 10.0);
        assert_eq!(c.says(k, 10.0, false).0, "NOT COPIED");
        assert_eq!(c.address(k), Some(format!("{whole}{}", moment::text(k))));
        set_links(None);
    }

    /// L and K count at once; what a fight uses waits till it is over in the
    /// hands too. A touch holds the report for a while, and going on lets go.
    #[test]
    fn the_report_waits_for_whoever_is_busy_with_it() {
        let copy = Pressed {
            copy: [true, false],
            ..default()
        };
        let x = Pressed {
            copy: [false, true],
            ..default()
        };
        let watch = Pressed {
            watch: [true, false],
            ..default()
        };
        let left = Pressed {
            left: true,
            ..default()
        };
        let (early, late) = (SETTLE_S - 0.1, SETTLE_S);
        assert_eq!(copy.does(early, false), Some(Press::Copy));
        assert_eq!((x.does(early, true), x.does(late, true)), (None, Some(Press::Copy)));
        assert_eq!(
            (watch.does(0.0, true), watch.does(9.0, false)),
            (Some(Press::Watch), None)
        );
        assert_eq!(
            (left.does(early, true), left.does(late, true)),
            (None, Some(Press::Step(-1)))
        );
        assert_eq!(Pressed::default().does(late, true), None);

        let mut r = Report::default();
        r.up(true, 10.0);
        assert!(!r.held(10.0));
        r.touched = Some(12.0);
        r.step(-1, 5);
        assert_eq!(r.pick, 4);
        r.step(1, 5);
        assert_eq!(r.pick, 0);
        r.up(true, 13.0);
        assert!(r.held(12.0 + HOLD_S - 0.1) && !r.held(12.0 + HOLD_S));
        r.let_go();
        assert!(!r.held(13.0));
        r.touched = Some(13.0);
        r.up(false, 14.0);
        assert!(!r.held(14.0) && r.since.is_none(), "the next match's is its own");
    }

    #[test]
    fn a_match_still_on_says_its_links_wait() {
        assert_eq!(stand(202, "{\"wait\":\"match\"}"), Stand::Waits);
        assert_eq!(stand(202, "{\"wait\":\"cut\"}"), Stand::Open);
        assert_eq!(stand(200, ""), Stand::Open);
        assert_eq!(stand(404, ""), Stand::Gone);
        assert_eq!(stand(503, ""), Stand::Open, "nobody knows: the page finds out");
    }

    /// Under the page's player, and the frame it goes, the game hears nothing;
    /// a key held through it isn't pressed again.
    #[test]
    fn nothing_reaches_the_game_under_the_player() {
        let mut w = World::new();
        w.init_resource::<ButtonInput<KeyCode>>();
        w.init_resource::<ButtonInput<MouseButton>>();
        w.init_resource::<AccumulatedMouseMotion>();
        w.init_resource::<AccumulatedMouseScroll>();
        w.init_resource::<Touches>();
        w.init_resource::<Messages<KeyboardInput>>();
        w.init_resource::<Messages<MouseWheel>>();
        w.init_resource::<Messages<TouchInput>>();
        let locked = CursorOptions {
            grab_mode: bevy::window::CursorGrabMode::Locked,
            visible: false,
            ..default()
        };
        let window = w.spawn((Window::default(), PrimaryWindow, locked)).id();
        let hush = w.register_system(hush);
        let frame = |w: &mut World, open: bool| {
            set_over(open);
            w.resource_mut::<ButtonInput<KeyCode>>().press(KeyCode::Escape);
            w.run_system(hush).unwrap();
            let heard = w.resource::<ButtonInput<KeyCode>>().just_pressed(KeyCode::Escape);
            w.resource_mut::<ButtonInput<KeyCode>>().reset_all();
            heard
        };
        assert!(frame(&mut w, false));
        assert!(!frame(&mut w, true));
        assert!(w.get::<CursorOptions>(window).unwrap().visible, "the mouse is let go");
        assert!(!frame(&mut w, false), "the Esc that shut it");
        assert!(frame(&mut w, false));
    }
}
