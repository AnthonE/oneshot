//! The maps, from `maps/*/map.json` by `tools/maps/compile.mjs`. Generated:
//! run the compiler, never edit by hand.

pub mod bellglass;
pub mod bulkhead;
pub mod caldera;
pub mod canyon;
pub mod chrysalis;
pub mod cistern;
pub mod cloudbreak;
pub mod footlights;
pub mod hairpin;
pub mod icefall;
pub mod kilnrun;
pub mod kitewake;
pub mod mooring;
pub mod nightmail;
pub mod opaline;
pub mod overpass;
pub mod pithead;
pub mod proving_grounds;
pub mod rainshadow;
pub mod range;
pub mod spindle;
pub mod sunmill;
pub mod tidegate;

pub use crate::map::Def;

/// Every map, in id order.
pub const ALL: [&Def; 22] = [
    &proving_grounds::DEF,
    &overpass::DEF,
    &cistern::DEF,
    &canyon::DEF,
    &range::DEF,
    &bulkhead::DEF,
    &chrysalis::DEF,
    &cloudbreak::DEF,
    &pithead::DEF,
    &icefall::DEF,
    &tidegate::DEF,
    &sunmill::DEF,
    &bellglass::DEF,
    &kilnrun::DEF,
    &kitewake::DEF,
    &rainshadow::DEF,
    &spindle::DEF,
    &hairpin::DEF,
    &nightmail::DEF,
    &caldera::DEF,
    &opaline::DEF,
    &mooring::DEF,
    &footlights::DEF,
];
