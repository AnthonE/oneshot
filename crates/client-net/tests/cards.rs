//! Siege's cards on our own fighter, as the server has them: an offer, the
//! card taken from it, and a grapple's pull and its cool, with nobody near
//! and with a mate at our shoulder (whose bubble makes our ticks again on
//! every snapshot).

mod common;

use common::Lan;
use sim::card;
use sim::consts::{ticks, GRAPPLE_COOL_MS, GRAPPLE_RANGE, OFFER_MS};
use sim::geom::aim_dir;
use sim::input::{Input, CARD_A, PICK_A};
use sim::world::{Phase, Rules};

/// How far behind the server ours may be told: a snapshot's way here, and
/// the ticks ahead of it we run.
const BEHIND: u16 = ticks(200) as u16;

fn plays_a_grapple(mate: bool) {
    let teams: &[u8] = if mate { &[0, 0] } else { &[0] };
    let mut lan = Lan::dry_fork_by(Rules::siege(), teams, 30.0, 5.0, 0.0, true, true);
    let aim = std::cell::Cell::new((0u16, 0i16));
    let stand =
        |lan: &mut Lan, buttons: u16, ms: f64, most: &mut u16, each: &mut dyn FnMut(&client_net::core::NetCore)| {
            let until = lan.now + ms;
            lan.run(
                until,
                |k, _| Input {
                    buttons: if k == 0 { buttons } else { 0 },
                    yaw: aim.get().0,
                    pitch: aim.get().1,
                    ..Input::default()
                },
                |k, core, _, _| {
                    if k == 0 {
                        *most = (*most).max(core.own().0.hooked);
                        each(core);
                    }
                },
            );
        };
    let (mut hooked, mut none) = (0u16, |_: &client_net::core::NetCore| {});
    while lan.room.world.phase != Phase::Playing {
        stand(&mut lan, 0, 200.0, &mut hooked, &mut none);
    }
    // By our own base, facing something the hook reaches well off.
    let s = lan.cs[0].slot as usize;
    let home = lan.room.world.fighters[s].body.pos;
    if mate {
        lan.place(1, home.x + 1.5, home.z);
    }
    stand(&mut lan, 0, 1500.0, &mut hooked, &mut none);
    let eye = lan.room.world.fighters[s].eye();
    let reach = |yaw: u16, pitch: i16| lan.room.world.map.ray(eye, aim_dir(yaw, pitch), GRAPPLE_RANGE);
    let to = (0..64u16)
        .flat_map(|k| [600i16, 1500, 3000].map(|p| (k * 1024, p)))
        .find(|&(yaw, pitch)| (9.0..GRAPPLE_RANGE - 4.0).contains(&reach(yaw, pitch)));
    aim.set(to.expect("something in reach"));
    stand(&mut lan, 0, 300.0, &mut hooked, &mut none);
    let before = lan.cs[0].core.stats.corrections;

    // Dealt two on the server: seen here within a snapshot's way.
    let f = &mut lan.room.world.fighters[s];
    f.offer = [card::GRAPPLE, card::LEAP];
    f.offer_left = ticks(OFFER_MS) as u16;
    stand(&mut lan, 0, 200.0, &mut hooked, &mut none);
    let own = *lan.cs[0].core.own().0;
    assert_eq!(
        own.offer,
        [card::GRAPPLE, card::LEAP],
        "an offer is not seen (mate: {mate})"
    );
    assert!(own.offer_left > 0);

    // Taken by its key: in the first hand, and the offer shut.
    stand(&mut lan, PICK_A, 100.0, &mut hooked, &mut none);
    stand(&mut lan, 0, 200.0, &mut hooked, &mut none);
    let own = *lan.cs[0].core.own().0;
    assert_eq!(
        (own.cards, own.offer_left),
        ([card::GRAPPLE, card::NONE], 0),
        "mate: {mate}"
    );
    let dealt = lan.cs[0].core.stats.corrections;

    // Played: ours pulls as the server's does, and nothing is taken back.
    let at = lan.room.world.fighters[s].body.pos;
    hooked = 0;
    stand(&mut lan, CARD_A, 100.0, &mut hooked, &mut none);
    let mut cools = Vec::new();
    stand(&mut lan, 0, 1500.0, &mut hooked, &mut |c| {
        cools.push(c.own().0.card_cool[0])
    });
    let theirs = lan.room.world.fighters[s];
    let own = *lan.cs[0].core.own().0;
    assert!(hooked > 0, "the hook never bit (mate: {mate})");
    assert!(
        (theirs.body.pos - at).len() > 5.0,
        "pulled {:?} to {:?}",
        at,
        theirs.body.pos
    );
    assert!(theirs.card_cool[0] > 0 && theirs.card_cool[0] < ticks(GRAPPLE_COOL_MS) as u16);
    assert!(
        own.card_cool[0] <= theirs.card_cool[0] && theirs.card_cool[0] - own.card_cool[0] <= BEHIND,
        "its cool is {} here, {} there (mate: {mate})",
        own.card_cool[0],
        theirs.card_cool[0]
    );
    // It only ever cools: a tick made again never winds it back up.
    assert!(
        cools.windows(2).all(|w| w[1] <= w[0]),
        "wound back (mate: {mate}): {cools:?}"
    );
    let taken = lan.cs[0].core.stats.corrections - dealt;
    assert_eq!(
        taken, 0,
        "{taken} corrections of a pull (mate: {mate}), {before} before the deal"
    );
}

#[test]
fn a_card_is_ours_as_it_is_the_servers_with_nobody_near() {
    plays_a_grapple(false);
}

#[test]
fn a_card_is_ours_as_it_is_the_servers_beside_a_mate() {
    plays_a_grapple(true);
}
