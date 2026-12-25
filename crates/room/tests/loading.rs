//! The countdown waits for whoever is seated in it to load its level, at
//! most `LOAD_WAIT_MS` once somebody has (`LOAD_ALONE_MS` till then), and
//! the replay holds it the same.

use proto::{Msg, Name};
use room::{replay, Room, LOAD_ALONE_MS, LOAD_WAIT_MS};
use sim::consts::{ticks, COUNTDOWN_MS};
use sim::map::Map;
use sim::world::{Phase, Rules};

fn room() -> (Room, u8) {
    let mut r = Room::new(Map::proving_grounds(), Rules::duel(), 9, (1, 2));
    r.wait_loads = true;
    let (slot, _) = r.join(Name::new("slow"), proto::Look::default()).unwrap();
    (r, slot)
}

fn run(r: &mut Room, n: u32) {
    for _ in 0..n {
        r.step(0.0);
    }
}

#[test]
fn the_countdown_waits_until_its_people_are_loaded() {
    let (mut r, slot) = room();
    let wait = ticks(COUNTDOWN_MS) * 3;
    run(&mut r, wait);
    assert_eq!(r.world.phase, Phase::Countdown, "held while loading");
    r.loaded(slot);
    run(&mut r, ticks(COUNTDOWN_MS) - 1);
    assert_eq!(r.world.phase, Phase::Countdown, "the whole countdown after");
    run(&mut r, 1);
    assert_eq!(r.world.phase, Phase::Playing);
    assert_eq!(r.began, Some(wait + ticks(COUNTDOWN_MS)));
    run(&mut r, 200);
    replay::verify(&r.replay()).expect("the hold replays");
}

#[test]
fn a_page_that_never_loads_holds_it_only_so_long() {
    // Alone, a slow line's whole load; nobody else is there to mind.
    let (mut r, _) = room();
    run(&mut r, ticks(LOAD_ALONE_MS) - 1);
    assert_eq!(r.world.phase, Phase::Countdown);
    run(&mut r, ticks(COUNTDOWN_MS) + 2);
    assert_eq!(r.world.phase, Phase::Playing);
    // With somebody loaded and waiting, less.
    let (mut r, slow) = room();
    let (other, _) = r.join(Name::new("quick"), proto::Look::default()).unwrap();
    assert_ne!(other, slow);
    r.loaded(other);
    run(&mut r, ticks(LOAD_WAIT_MS) + ticks(COUNTDOWN_MS) + 1);
    assert_eq!(r.world.phase, Phase::Playing);
}

/// A free for all being played, its first player there, and one who has just
/// taken a seat in it, and what was said of that.
fn joined_late() -> (Room, u8, Vec<(Option<u8>, Msg)>) {
    let mut r = Room::new(Map::proving_grounds(), Rules::ffa(), 9, (1, 2));
    r.wait_loads = true;
    let (first, _) = r.join(Name::new("first"), proto::Look::default()).unwrap();
    r.loaded(first);
    run(&mut r, ticks(COUNTDOWN_MS) + ticks(20_000));
    assert_eq!(r.world.phase, Phase::Playing);
    let (slot, out) = r.join(Name::new("late"), proto::Look::default()).unwrap();
    (r, slot, out)
}

/// What everyone is told of seat `slot`: its name, and whether a bot has it.
fn told(out: &[(Option<u8>, Msg)], slot: u8) -> Option<(String, bool)> {
    out.iter().find_map(|(to, m)| match m {
        Msg::Seat { slot: s, name, bot, .. } if to.is_none() && *s == slot => Some((name.as_str().to_string(), *bot)),
        _ => None,
    })
}

/// In a match being played nobody stands behind a loading screen to be shot:
/// the bot whose seat they took plays on till their level is there, and then
/// they start afresh, at a spawn, with nothing to their name.
#[test]
fn a_bot_plays_on_till_the_newcomer_is_there() {
    let (mut r, slot, out) = joined_late();
    let s = slot as usize;
    assert!(out
        .iter()
        .any(|(to, m)| *to == Some(slot) && matches!(m, Msg::Welcome { .. })));
    assert_eq!(told(&out, slot), None, "nobody is told yet");
    let mut walked = 0.0;
    for _ in 0..ticks(8_000) {
        let was = r.world.fighters[s].body.pos;
        let (_, out) = r.step(0.0);
        assert_eq!(told(&out, slot), None);
        assert!(!r.there(s));
        walked += (r.world.fighters[s].body.pos - was).len().min(1.0);
    }
    assert!(walked > 5.0, "its bot walked {walked} m");
    r.loaded(slot);
    let (_, out) = r.step(0.0);
    assert_eq!(told(&out, slot), Some(("late".into(), false)));
    assert!(r.there(s));
    let (f, t) = (&r.world.fighters[s], r.medals().tally(s));
    assert_eq!((f.kills, f.deaths, t.kills, t.deaths, t.shots), (0, 0, 0, 0, 0));
    // Nothing pressed: theirs now, and it stands.
    let was = r.world.fighters[s].body.pos;
    run(&mut r, ticks(500));
    let f = &r.world.fighters[s];
    assert!(!f.alive || (f.body.pos - was).flat().len() < 0.5);
    replay::verify(&r.replay()).expect("the bot's play and the change of hands replay");
}

#[test]
fn a_page_that_never_says_takes_its_place_after_a_while() {
    let (mut r, slot, _) = joined_late();
    run(&mut r, ticks(LOAD_WAIT_MS) - 1);
    assert!(!r.there(slot as usize));
    run(&mut r, 2);
    assert!(r.there(slot as usize));
}

/// Gone before they were there: the bot just plays on, where it was.
#[test]
fn whoever_leaves_while_loading_was_never_there() {
    let (mut r, slot, _) = joined_late();
    run(&mut r, ticks(2_000));
    let was = r.world.fighters[slot as usize];
    assert!(r.leave(slot).is_empty());
    let is = r.world.fighters[slot as usize];
    assert_eq!(
        (was.body.pos, was.kills, was.deaths),
        (is.body.pos, is.kills, is.deaths)
    );
    run(&mut r, ticks(1_000));
    let (again, _) = r.join(Name::new("next"), proto::Look::default()).unwrap();
    assert_eq!(again, slot, "the seat is open");
    replay::verify(&r.replay()).expect("replays");
}
