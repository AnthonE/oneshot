//! Match night on the title: the hour this game's people come to play
//! together (`server::night`), as the party's line tells it (`Msg::Night`).
//!
//! The title's corner counts down to it in the player's own time, with the
//! way to the game's Discord and a reminder for their calendar; with none
//! set, the way to the Discord is all of it. From its doors to its end its
//! mode is what PLAY asks for, and what the next match of those playing
//! another will be (`front.rs`), so that whoever comes meets the rest. A mode
//! picked since the doors opened stays picked.

use bevy::prelude::*;
use proto::party::shared;

use crate::challenges::unix_now;
use crate::ui;

/// The game's Discord. A night's event there opens from the same link.
const DISCORD: &str = "https://discord.gg/UYg2D3Yudm";
/// Where the game is played, for the reminder.
const PLAY: &str = "https://elopros.com/games/oneshot/play/";
const DOORS_S: u64 = proto::NIGHT_DOORS_S as u64;
/// How long before it a calendar's reminder rings, minutes.
const RING_MIN: u32 = 15;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Night {
    /// When it starts, in unix seconds by this machine's clock.
    at: u64,
    mins: u16,
    pub mode: u8,
    /// Its event in Discord (0: none).
    event: u64,
}

/// How far along it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Ahead,
    /// About to start, its mode open to all.
    Doors,
    On,
    Over,
}

impl Night {
    /// The night the server told of at `now`, unless it told there is none.
    pub fn told(n: proto::Night, now: u64) -> Option<Night> {
        let at = now.checked_add_signed(n.in_s as i64)?;
        (n.mins > 0 && shared(n.mode)).then_some(Night {
            at,
            mins: n.mins,
            mode: n.mode,
            event: n.event,
        })
    }

    fn ends(&self) -> u64 {
        self.at + self.mins as u64 * 60
    }

    fn doors(&self) -> u64 {
        self.at.saturating_sub(DOORS_S)
    }

    pub fn phase(&self, now: u64) -> Phase {
        match now {
            t if t >= self.ends() => Phase::Over,
            t if t >= self.at => Phase::On,
            t if t >= self.doors() => Phase::Doors,
            _ => Phase::Ahead,
        }
    }

    /// The mode it has a player in who last picked one at `picked`: its own
    /// from its doors to its end, unless they have picked since.
    pub fn picks(&self, picked: u64, now: u64) -> Option<u8> {
        let open = matches!(self.phase(now), Phase::Doors | Phase::On);
        (open && picked < self.doors()).then_some(self.mode)
    }

    /// The line that moves: how long till it starts, else how many have come.
    pub fn count(&self, online: u16, now: u64) -> String {
        match (self.phase(now), online) {
            (Phase::On | Phase::Over, 0 | 1) => "Be the first in".into(),
            (Phase::On | Phase::Over, n) => format!("{n} online now"),
            _ => format!("Starts in {}", span(self.at.saturating_sub(now))),
        }
    }

    /// Its start and its end as they are said: to the minute, which a clock
    /// a little off the server's doesn't move.
    fn said(&self) -> (u64, u64) {
        let minute = |t: u64| (t + 30) / 60 * 60;
        (minute(self.at), minute(self.ends()))
    }

    /// When it is, by this machine's own clock.
    fn when(&self, now: u64) -> String {
        let at = |t: u64| local(t).unwrap_or_else(|| utc_words(t));
        let (start, end) = self.said();
        if self.phase(now) == Phase::On {
            return format!("Till {} your time", at(end).hour());
        }
        let (c, today) = (at(start), at(now));
        // From today's noon: a day is an hour short or long as the clocks
        // change.
        let noon = now + 12 * 3600 - (today.hour * 3600 + today.minute * 60) as u64;
        let tomorrow = at(noon + 86_400);
        let day = if c.same_day(&today) {
            "Today".into()
        } else if c.same_day(&tomorrow) {
            "Tomorrow".into()
        } else {
            c.day_words()
        };
        format!("{day}, {} your time", c.hour())
    }

    fn event_link(&self) -> String {
        match self.event {
            0 => DISCORD.into(),
            e => format!("{DISCORD}?event={e}"),
        }
    }

    /// It as a calendar's file (iCalendar, RFC 5545), made at `now`.
    fn ics(&self, now: u64) -> String {
        let name = crate::front::mode_name(self.mode);
        let link = format!("{PLAY}?mode={}", self.mode);
        let (start, end) = self.said();
        [
            "BEGIN:VCALENDAR".into(),
            "VERSION:2.0".into(),
            "PRODID:-//oneshot//match night//EN".into(),
            "BEGIN:VEVENT".into(),
            format!("UID:night-{start}@oneshot"),
            format!("DTSTAMP:{}", stamp(now)),
            format!("DTSTART:{}", stamp(start)),
            format!("DTEND:{}", stamp(end)),
            format!("SUMMARY:oneshot match night: {name}"),
            format!("DESCRIPTION:Play: {link}"),
            format!("URL:{link}"),
            "BEGIN:VALARM".into(),
            format!("TRIGGER:-PT{RING_MIN}M"),
            "ACTION:DISPLAY".into(),
            format!("DESCRIPTION:oneshot match night in {RING_MIN} minutes"),
            "END:VALARM".into(),
            "END:VEVENT".into(),
            "END:VCALENDAR".into(),
            String::new(),
        ]
        .join("\r\n")
    }
}

/// So many seconds, in words: coarse from afar, by the second in the last
/// hour.
fn span(s: u64) -> String {
    match (s / 86_400, s % 86_400 / 3600, s % 3600 / 60) {
        (0, 0, m) => format!("{m}:{:02}", s % 60),
        (0, h, m) => format!("{h} h {m} min"),
        (1, 0, _) => "1 day".into(),
        (1, h, _) => format!("1 day {h} h"),
        (d, ..) => format!("{d} days"),
    }
}

/// A moment on a clock on a wall.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Clock {
    /// From Sunday.
    weekday: u32,
    /// From 1.
    day: u32,
    /// From January, 0.
    month: u32,
    hour: u32,
    minute: u32,
}

impl Clock {
    fn same_day(&self, o: &Clock) -> bool {
        (self.day, self.month) == (o.day, o.month)
    }

    /// "Sat 9 Jan".
    fn day_words(&self) -> String {
        const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
        const MONTHS: [&str; 12] = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ];
        let name = |of: &[&'static str], i: u32| of.get(i as usize).copied().unwrap_or_default();
        format!(
            "{} {} {}",
            name(&DAYS, self.weekday),
            self.day,
            name(&MONTHS, self.month)
        )
    }

    /// "3 PM", "7:30 PM".
    fn hour(&self) -> String {
        let h = match self.hour % 12 {
            0 => 12,
            h => h,
        };
        let half = if self.hour < 12 { "AM" } else { "PM" };
        match self.minute {
            0 => format!("{h} {half}"),
            m => format!("{h}:{m:02} {half}"),
        }
    }
}

/// `t` (unix seconds) where the player is, if the machine will say.
fn local(t: u64) -> Option<Clock> {
    #[cfg(target_arch = "wasm32")]
    {
        let d = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(t as f64 * 1000.0));
        Some(Clock {
            weekday: d.get_day(),
            day: d.get_date(),
            month: d.get_month(),
            hour: d.get_hours(),
            minute: d.get_minutes(),
        })
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        use chrono::{Datelike, TimeZone, Timelike};
        let d = chrono::Local.timestamp_opt(t as i64, 0).single()?;
        Some(Clock {
            weekday: d.weekday().num_days_from_sunday(),
            day: d.day(),
            month: d.month0(),
            hour: d.hour(),
            minute: d.minute(),
        })
    }
}

/// The day of the month where the player is.
pub(crate) fn day(t: u64) -> u32 {
    local(t).unwrap_or_else(|| utc_words(t)).day
}

/// `t` in UTC: the year, the month (from 1), the day.
fn utc_day(t: u64) -> (u64, u64, u64) {
    // Days from the first of March of year 0, whose leap day comes last
    // (Howard Hinnant's `civil_from_days`, for days after 1970).
    let z = t / 86_400 + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + u64::from(m <= 2), m, doy - (153 * mp + 2) / 5 + 1)
}

/// `t` as a clock in UTC reads it, for a machine that won't say its own.
fn utc_words(t: u64) -> Clock {
    let (_, m, d) = utc_day(t);
    Clock {
        // 1970 began on a Thursday.
        weekday: ((t / 86_400 + 4) % 7) as u32,
        day: d as u32,
        month: m as u32 - 1,
        hour: (t % 86_400 / 3600) as u32,
        minute: (t % 3600 / 60) as u32,
    }
}

/// `t` as a calendar's file writes it: `20270109T200000Z`.
fn stamp(t: u64) -> String {
    let (y, m, d) = utc_day(t);
    let s = t % 86_400;
    format!("{y:04}{m:02}{d:02}T{:02}{:02}{:02}Z", s / 3600, s % 3600 / 60, s % 60)
}

/// The corner's line that moves ([`Night::count`]).
#[derive(Component)]
pub(crate) struct Count;

/// What is in the title's corner: the `night`, with `online` here now, or
/// with none set the way to the Discord alone. `discord` and `remind` are
/// what its two buttons are to the title.
pub(crate) fn corner(
    p: &mut ChildSpawnerCommands,
    night: Option<Night>,
    online: u16,
    discord: impl Bundle,
    remind: impl Bundle,
) {
    let now = unix_now();
    let Some(n) = night.filter(|n| n.phase(now) != Phase::Over) else {
        p.spawn((ui::button(120.0, false), discord))
            .with_child(ui::button_label("DISCORD"));
        return;
    };
    let phase = n.phase(now);
    p.spawn((
        Node {
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(6.0),
            padding: UiRect::new(Val::Px(14.0), Val::Px(18.0), Val::Px(12.0), Val::Px(14.0)),
            border: UiRect::left(Val::Px(3.0)),
            ..default()
        },
        BackgroundColor(ui::PANEL_BG),
        BorderColor::all(ui::MARK),
    ))
    .with_children(|c| {
        let head = match phase {
            Phase::Ahead => "MATCH NIGHT",
            Phase::Doors => "MATCH NIGHT \u{b7} DOORS OPEN",
            _ => "MATCH NIGHT \u{b7} ON NOW",
        };
        c.spawn(ui::strong(head, 12.0, ui::MARK));
        c.spawn((
            Text::new(crate::front::mode_name(n.mode)),
            ui::display(34.0),
            TextColor(ui::TITLE),
        ));
        c.spawn(ui::label(n.when(now), 14.0, ui::TEXT_COLOR));
        c.spawn((Count, ui::strong(n.count(online, now), 16.0, ui::TITLE)));
        c.spawn(Node {
            flex_direction: FlexDirection::Row,
            column_gap: Val::Px(8.0),
            margin: UiRect::top(Val::Px(6.0)),
            ..default()
        })
        .with_children(|r| {
            r.spawn((ui::button(110.0, false), discord))
                .with_child(ui::button_label("DISCORD"));
            if phase == Phase::Ahead {
                r.spawn((ui::button(110.0, false), remind))
                    .with_child(ui::button_label("REMIND ME"));
            }
        });
    });
}

/// Opens the Discord, on the `night`'s event if it has one: what to say if
/// nothing here opens it.
pub(crate) fn discord(night: Option<Night>) -> Option<String> {
    let link = night.map_or_else(|| DISCORD.into(), |n| n.event_link());
    let words = link.trim_start_matches("https://").to_string();
    (!open(&link)).then(|| format!("The Discord is at {words}"))
}

/// The night into the player's calendar: a file for it, and what to say.
pub(crate) fn remind(n: Night) -> (String, bool) {
    match save(&n.ics(unix_now())) {
        Ok(line) => (line, true),
        Err(e) => (format!("No reminder could be saved: {e}"), false),
    }
}

const FILE: &str = "oneshot-match-night.ics";

/// The page's own way (`web/boot.js`, `__oneshotOpen`): in a tab of its own
/// as the press is let go, which is when a browser allows it, or as a link
/// over the game.
#[cfg(target_arch = "wasm32")]
fn open(link: &str) -> bool {
    use wasm_bindgen::{JsCast, JsValue};
    let f = js_sys::Reflect::get(&js_sys::global(), &JsValue::from_str("__oneshotOpen"));
    let f = f.ok().and_then(|f| f.dyn_into::<js_sys::Function>().ok());
    f.is_some_and(|f| f.call1(&JsValue::NULL, &JsValue::from_str(link)).is_ok())
}

#[cfg(target_arch = "wasm32")]
fn save(ics: &str) -> Result<String, String> {
    crate::look::shot::download_text(FILE, "text/calendar;charset=utf-8", ics)?;
    Ok("Open the file to put it in your calendar".into())
}

/// With whatever the system opens such a thing with.
#[cfg(not(target_arch = "wasm32"))]
fn open(what: &str) -> bool {
    use std::process::{Command, Stdio};
    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("rundll32");
        c.arg("url.dll,FileProtocolHandler");
        c
    } else if cfg!(target_os = "macos") {
        Command::new("open")
    } else {
        Command::new("xdg-open")
    };
    let run = cmd
        .arg(what)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    match run {
        Ok(mut c) => {
            std::thread::spawn(move || c.wait());
            true
        }
        Err(_) => false,
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn save(ics: &str) -> Result<String, String> {
    let at = std::env::temp_dir().join(FILE);
    std::fs::write(&at, ics).map_err(|e| e.to_string())?;
    let at = at.to_string_lossy();
    Ok(if open(&at) {
        format!("Opened with your calendar: {at}")
    } else {
        format!("Open it with your calendar: {at}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Saturday the 9th of January 2027, 20:00 UTC.
    const AT: u64 = 1_799_524_800;

    fn siege(in_s: i32, now: u64) -> Night {
        let n = proto::Night {
            in_s,
            mins: 120,
            mode: proto::MODE_SIEGE,
            event: 0,
        };
        Night::told(n, now).unwrap()
    }

    #[test]
    fn it_is_counted_down_to_then_counts_who_came() {
        let n = siege(3600 * 30, AT - 3600 * 30);
        let words = |before: i64| n.count(1, (AT as i64 - before) as u64);
        assert_eq!(words(86_400 * 13 + 5), "Starts in 13 days");
        assert_eq!(words(3600 * 30), "Starts in 1 day 6 h");
        assert_eq!(words(86_400 + 60), "Starts in 1 day");
        assert_eq!(words(3600 * 5 + 720), "Starts in 5 h 12 min");
        assert_eq!(words(3599), "Starts in 59:59");
        assert_eq!(words(9), "Starts in 0:09");
        assert_eq!(words(0), "Be the first in");
        assert_eq!(n.count(9, AT + 60), "9 online now");
        let phases = [-1801, -1800, -1, 0, 7199, 7200].map(|s| n.phase((AT as i64 + s) as u64));
        use Phase::*;
        assert_eq!(phases, [Ahead, Doors, Doors, On, On, Over]);
        // Called off, and a mode this game doesn't know.
        assert_eq!(Night::told(proto::Night::default(), AT), None);
        let odd = proto::Night {
            mins: 60,
            mode: 200,
            ..default()
        };
        assert_eq!(Night::told(odd, AT), None);
    }

    #[test]
    fn it_picks_its_mode_for_whoever_has_not_picked_since_its_doors_opened() {
        let n = siege(0, AT);
        let doors = AT - DOORS_S;
        assert_eq!(n.picks(0, doors - 1), None, "not before them");
        assert_eq!(n.picks(0, doors), Some(proto::MODE_SIEGE));
        assert_eq!(n.picks(doors - 5, AT), Some(proto::MODE_SIEGE), "picked before it");
        assert_eq!(n.picks(doors + 5, AT), None, "picked since");
        assert_eq!(n.picks(0, AT + 7200), None, "over");
    }

    #[test]
    fn a_clock_and_a_calendar_read_it_right() {
        let c = utc_words(AT);
        assert_eq!((c.day_words(), c.hour()), ("Sat 9 Jan".into(), "8 PM".into()));
        let at = |hour, minute| Clock { hour, minute, ..c }.hour();
        assert_eq!(
            [at(0, 0), at(12, 0), at(19, 30), at(9, 5)],
            ["12 AM", "12 PM", "7:30 PM", "9:05 AM"]
        );
        assert_eq!(stamp(AT), "20270109T200000Z");
        // A leap day, the day after it, and a year's last second.
        assert_eq!(
            [1_709_164_800, 1_709_251_200, 1_735_689_599].map(stamp),
            ["20240229T000000Z", "20240301T000000Z", "20241231T235959Z"]
        );
        // By a clock a second or two behind the server's, the same.
        assert_eq!(
            siege(0, AT - 2).when(AT - 86_400 * 5),
            siege(0, AT).when(AT - 86_400 * 5)
        );
        assert_eq!(siege(0, AT - 2).ics(AT - 86_400), siege(0, AT).ics(AT - 86_400));
        let ics = siege(0, AT).ics(AT - 86_400);
        for line in [
            "DTSTART:20270109T200000Z",
            "DTEND:20270109T220000Z",
            "SUMMARY:oneshot match night: SIEGE",
            "TRIGGER:-PT15M",
        ] {
            assert!(ics.lines().any(|l| l == line), "{line} in {ics}");
        }
        assert!(ics.split("\r\n").all(|l| !l.contains('\n') && l.len() <= 75), "{ics}");
    }

    #[test]
    fn the_discord_opens_on_the_nights_event() {
        let mut n = siege(0, AT);
        assert_eq!(n.event_link(), DISCORD);
        n.event = 1_234_567_890_123_456_789;
        assert_eq!(n.event_link(), format!("{DISCORD}?event=1234567890123456789"));
    }
}
