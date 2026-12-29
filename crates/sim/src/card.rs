//! Siege's cards (docs/DESIGN.md §18, phase 1): verbs a fighter picks up in
//! the match, two at most, offered as it plays and never owed. A card that
//! reads only its fighter and the map (the grapple, the leap) is the
//! fighter's own tick (`Fighter::step_local`), predicted like walking; one
//! that touches the world (the rest) is the world's (`World::cards_play`).
//! What an enemy holds is never sent; a card played is an event
//! (`events::Kind::Card`), told to whoever could see or hear it; an offer is
//! told only to its fighter (it rides the fighter's own record).

use crate::consts::*;

pub const NONE: u8 = 0;
pub const GRAPPLE: u8 = 1;
pub const REWIND: u8 = 2;
pub const BIRD: u8 = 3;
pub const LEAP: u8 = 4;
pub const SHOCK: u8 = 5;
pub const CLOAK: u8 = 6;
/// Kinds, none among them.
pub const KINDS: u8 = 7;

/// The deck an offer is dealt from, each card with how often it comes (of
/// their sum): the frost bird, an ultimate, rarer. Four or more, so whoever
/// holds two is still offered two.
pub const DECK: [(u8, u32); 6] = [(GRAPPLE, 4), (REWIND, 4), (LEAP, 4), (SHOCK, 4), (CLOAK, 3), (BIRD, 2)];
const _: () = assert!(DECK.len() >= 4);

/// How long a card waits after it is played.
pub fn cool_ms(card: u8) -> u32 {
    match card {
        GRAPPLE => GRAPPLE_COOL_MS,
        REWIND => REWIND_COOL_MS,
        BIRD => BIRD_COOL_MS,
        LEAP => LEAP_COOL_MS,
        SHOCK => SHOCK_COOL_MS,
        CLOAK => CLOAK_COOL_MS,
        _ => 0,
    }
}

/// Its name, as the HUD and the offer show it.
pub fn name(card: u8) -> &'static str {
    match card {
        GRAPPLE => "GRAPPLE",
        REWIND => "REWIND",
        BIRD => "FROST BIRD",
        LEAP => "LEAP",
        SHOCK => "SHOCK",
        CLOAK => "CLOAK",
        _ => "",
    }
}

/// How many ticks an offer is open to whoever holds `held`.
pub fn offer_ticks(held: [u8; 2]) -> u32 {
    ticks(if held == [NONE; 2] { OFFER_FIRST_MS } else { OFFER_MS })
}

/// The card `roll` (any u32) deals from [`DECK`], leaving out `not`.
pub fn deal(roll: u32, not: [u8; 3]) -> u8 {
    let total: u32 = DECK.iter().filter(|d| !not.contains(&d.0)).map(|d| d.1).sum();
    if total == 0 {
        return NONE;
    }
    let mut r = roll % total;
    for &(c, w) in DECK.iter().filter(|d| !not.contains(&d.0)) {
        if r < w {
            return c;
        }
        r -= w;
    }
    NONE
}
