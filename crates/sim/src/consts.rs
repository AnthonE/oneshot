//! Every number the rules run on. Durations are milliseconds and speeds are
//! per second; [`ticks`] turns a duration into ticks from [`TICK_HZ`], so
//! the tick rate is one constant (docs/DESIGN.md §3).

/// Sim ticks a second, on the server and in the browser's prediction.
pub const TICK_HZ: u32 = 128;
/// One tick in seconds. 1/128 is a power of two, so it is exact.
pub const DT: f32 = 1.0 / TICK_HZ as f32;

/// A duration in ms as whole ticks, rounded to nearest (in 64 bits: a
/// duration past 9.3 h would overflow 32).
pub const fn ticks(ms: u32) -> u32 {
    ((ms as u64 * TICK_HZ as u64 + 500) / 1000) as u32
}

/// Seats in a room: Duel 2, Doubles 4, a free for all or a cup heat 8,
/// Big Team 16.
pub const MAX_FIGHTERS: usize = 16;
/// Projectiles in flight at once: rockets, lobs, cannon balls, grenades
/// (flying or stuck), bolts and shards. A full pool gives the oldest shard
/// or bolt's slot to a new round (`World::launch`); with none to give, the
/// new one is never made.
pub const MAX_PROJ: usize = 64;
/// Weapon and power-up pads on a map (the Range has one of every gun
/// and power-up).
pub const MAX_PADS: usize = 24;
/// Launchers on a map, the pads that throw a body (`tools/maps/compile.mjs`
/// holds maps to it).
pub const MAX_LAUNCHERS: usize = 8;
/// Events one tick may raise; past it they are dropped and counted.
pub const MAX_EVENTS: usize = 128;
/// Of [`MAX_EVENTS`], the room kept for the events that must arrive
/// (`events::Kind::must`: kills, flags, wrecks, spawns, rides): a crowded
/// tick drops shots and hits first.
pub const EVENTS_KEPT: usize = 32;
/// Boxes and solids in a map, together (`tools/maps/compile.mjs` holds
/// maps to it).
pub const MAX_MAP_BOXES: usize = 512;
/// The most knots a profile solid has (crate::profile).
pub const MAX_KNOTS: usize = 32;
/// Ticks of pose history for lag compensation (250 ms at 128 Hz).
pub const REWIND_TICKS: usize = 32;

// Movement: Quake's model on the ground (Fireplace's `PHYS`), restated
// per second, at Halo 2's speeds and jump. Its world unit is 10 ft (3.048
// m), the scale the guns are in: 2.25 wu/s ahead, 2.0 backing up and to
// the side (the Editing Kit's player metrics); between, on the ellipse
// (`movement::step`).
pub const RUN: f32 = 6.86;
pub const RUN_BACK: f32 = 6.10;
pub const RUN_SIDE: f32 = 6.10;
pub const CROUCH_RUN: f32 = 3.5;
/// Below this speed friction acts as if moving at it, so a body stops.
pub const STOP: f32 = 2.5;
pub const FRICTION: f32 = 6.0;
pub const ACCEL: f32 = 10.0;
/// Halo's air, not Quake's: the stick steers a body toward its run at this
/// many m/s², and nothing in the air makes it faster than it took off or
/// than that run (no strafe jumping, no bunny hops). A jump is a
/// commitment: from a standstill it drifts to a run in most of a jump, and
/// a running jump pulled back stops in under one.
pub const AIR_ACCEL: f32 = 8.0;
/// Halo 2's jump in proportion to our body (it jumps half again its own
/// height and is 1.4 s in the air: Halo 3's measured, the same jump
/// velocity): an apex of v²/2g = 2.76 m, 2v/g = 1.40 s up and down.
/// Grenades fall at it whole (Halo's "100% gravity").
pub const GRAVITY: f32 = 11.3;
pub const JUMP_SPEED: f32 = 7.9;
pub const VMAX: f32 = 60.0;

// The body: a box for walking, a cylinder and a sphere for being shot.
pub const BODY_R: f32 = 0.35;
pub const BODY_H: f32 = 1.8;
pub const CROUCH_H: f32 = 1.3;
pub const EYE: f32 = 1.6;
pub const CROUCH_EYE: f32 = 1.1;
/// A crouch on the ground takes this long to go down, and as long to come
/// back up: the eye and the hit volume go over it, so a crouch can't snap a
/// head out of a sight in a tick (Halo 2 lowers it over a moment). The box
/// a body walks in, and its speed, are the crouch's at once.
pub const CROUCH_TICKS: u8 = ticks(125) as u8;
/// Crouching in the air tucks the legs up this far (Halo's crouch jump:
/// the head stays, the feet rise, a higher ledge is reached), and letting
/// go puts them back down where there is room.
pub const CROUCH_LIFT: f32 = BODY_H - CROUCH_H;
/// A grounded body walks up onto anything this much higher than its feet.
pub const STEP: f32 = 0.5;
/// A grounded body walking off a ledge this low stays on the ground.
pub const SNAP: f32 = 0.25;
/// Ground steeper than 46° can't be stood on or walked up: the normal's
/// height below this (cos 46°) slides the body, and a rise steeper than
/// this per metre (tan 46°) stops a step up it.
pub const WALK_NY: f32 = 0.694_658_4;
pub const MAX_CLIMB: f32 = 1.035_530_4;
/// The rise (over run) at which one may still go along a face too steep to
/// stand on: a tenth, so nobody lies stuck in a notch, nor gets up a cliff.
pub const ALONG_FACE: f32 = 0.1;
/// How hard a too-steep slope pushes a body down it, in m/s².
pub const SLIDE_ACCEL: f32 = 14.0;
pub const HIT_R: f32 = 0.35;
pub const HIT_TOP: f32 = 1.45;
pub const HIT_TOP_CROUCH: f32 = 0.95;
pub const HEAD_R: f32 = 0.22;
pub const HEAD_Y: f32 = 1.62;
pub const HEAD_Y_CROUCH: f32 = 1.12;
/// Bullet magnetism, every gun's at once (`World::magnet`, each gun's
/// `Arm::magnet`) and the red reticle's widening with it. On, as Halo's
/// is for a mouse too: its counts and its strafe without it ask more of
/// an aim than any Halo did. Off, a round goes where the cone sends it,
/// and the reticle is red only on a body. Flipping it moves the goldens
/// (`tests/determinism.rs`).
pub const MAGNETISM: bool = true;
/// Where on a body a near miss is bent to (bullet magnetism,
/// `World::magnet`): the height it passed at, no higher than the chest
/// (never the head) and no lower than the hips.
pub const CHEST_Y: f32 = 1.0;
pub const CHEST_Y_CROUCH: f32 = 0.65;
pub const HIP_Y: f32 = 0.45;
pub const HIP_Y_CROUCH: f32 = 0.3;
/// Pitch limit in 1/65536 turn: 89°.
pub const PITCH_MAX: i16 = 16_202;

/// Positions and velocities are kept on a grid of 1/1024 m (m/s), every
/// tick, on both sides, so a prediction and the server agree to the bit
/// and the wire can carry the client's own body exactly.
pub const QUANT: f32 = 1024.0;

// Shields and health in 1/256 point, so regen per tick is whole.
pub const PT: i32 = 256;
pub const SHIELD_MAX: i32 = 100 * PT;
pub const HEALTH_MAX: i32 = 100 * PT;
pub const SHIELD_DELAY_MS: u32 = 5000;
/// Points a second once recharging (full in 1.67 s).
pub const SHIELD_RATE: i32 = 60;
/// Health comes back once shields are full.
pub const HEALTH_RATE: i32 = 30;
pub const RESPAWN_MS: u32 = 3000;
/// Capture the Flag's, longer (Halo's CTF respawns are: a run with the
/// flag has the time to get home), and longer again on a Big Team map,
/// where home is farther (`Rules::respawn_ms`).
pub const CTF_RESPAWN_MS: u32 = 8000;
pub const BIG_CTF_RESPAWN_MS: u32 = 10_000;
/// On a map with a void (`Map::void`): a fall is the kill of whoever last
/// hurt the faller, if it was within this long on the faller's feet. The
/// clock stops in the air, so a blast that throws a body off an edge is
/// the thrower's however long the fall.
pub const FALL_CREDIT_MS: u32 = 3000;

// Power-ups (arms::OVERSHIELD, arms::CAMO), on pads, taken by walking on.
/// The overshield: shields climb to three times full (Halo 2's), at
/// `OVERSHIELD_RATE` points a second from wherever they were (health whole
/// at once), then drain at `OVERSHIELD_DRAIN` back to full: 40 s from the
/// top. Above full, shields never recharge; below it they do as ever.
pub const OVERSHIELD_MAX: i32 = 3 * SHIELD_MAX;
pub const OVERSHIELD_RATE: i32 = 100;
pub const OVERSHIELD_DRAIN: i32 = 5;
/// Active camouflage lasts this long. Moving faster than `CAMO_WALK` shows
/// a body, fully at `CAMO_RUN` and over; firing, a throw, a blow or taking
/// a hit shows it whole for `CAMO_FLARE_MS`, fading.
pub const CAMO_MS: u32 = 45_000;
pub const CAMO_WALK: f32 = 2.0;
pub const CAMO_RUN: f32 = 9.0;
pub const CAMO_FLARE_MS: u32 = 1200;
/// How hidden a camouflaged body still standing is: never all the way.
pub const CAMO_BEST: f32 = 0.92;
/// A bot doesn't make out a camouflaged enemy hidden past
/// `CAMO_BOT_HIDDEN` farther than `CAMO_BOT_M`.
pub const CAMO_BOT_HIDDEN: f32 = 0.6;
pub const CAMO_BOT_M: f32 = 12.0;
/// Where someone comes back (`World::respawn`): of the spawns their side
/// may use, the one whose nearest living enemy is farthest, counted only
/// to `SPAWN_FAR_M` (`SPAWN_FAR_BIG_M` on a Big Team map; past it, far is
/// far); one a living enemy can see counts `SPAWN_SEEN_M` less, one with a
/// living teammate within `SPAWN_MATE_R` counts `SPAWN_MATE_M` more
/// (Halo's: back beside your side), but each teammate within
/// `SPAWN_CROWD_R` counts `SPAWN_CROWD_M` less and anyone standing on it
/// (`SPAWN_TAKEN_R`) `SPAWN_TAKEN_M` less, so a side spreads over its
/// spawns rather than piling onto one; and each draws up to
/// `SPAWN_JITTER_M` more, so the same spawn isn't a certainty to be camped.
pub const SPAWN_FAR_M: f32 = 30.0;
pub const SPAWN_FAR_BIG_M: f32 = 70.0;
pub const SPAWN_CROWD_R: f32 = 8.0;
pub const SPAWN_CROWD_M: f32 = 7.0;
pub const SPAWN_TAKEN_R: f32 = 2.0;
pub const SPAWN_TAKEN_M: f32 = 100.0;
pub const SPAWN_SEEN_M: f32 = 25.0;
pub const SPAWN_MATE_R: f32 = 15.0;
pub const SPAWN_MATE_M: f32 = 10.0;
pub const SPAWN_JITTER_M: f32 = 3.0;
/// In Siege no spawn this near a node's foot is used: its machine would be
/// all that whoever stands there sees.
pub const SPAWN_NODE_M: f32 = 3.5;

/// A blow, in Halo's proportion to our body (Halo 3's 70 is its whole
/// shield, Halo 2's 75 at a run more than it): the shields and a little
/// more, so two kill, one finishes whoever has none, and three bursts of
/// the rifle and a blow kill, as there.
pub const MELEE_DMG: i32 = 110;
pub const MELEE_RANGE: f32 = 2.0;
pub const MELEE_COOL_MS: u32 = 800;
/// Halo 2's melee lunge: a melee with the aim (the body grown by
/// `MELEE_LUNGE_PAD`) on someone past `MELEE_RANGE` but within
/// `MELEE_LUNGE_RANGE` drives the body at them at `MELEE_LUNGE_SPEED`, for
/// up to `MELEE_LUNGE_MS`, and lands the blow on reaching `STRIKE_R`.
pub const MELEE_LUNGE_RANGE: f32 = 3.0;
pub const MELEE_LUNGE_PAD: f32 = 0.4;
pub const MELEE_LUNGE_SPEED: f32 = 12.0;
pub const MELEE_LUNGE_MS: u32 = 250;
/// A hit within this cosine of straight behind the victim kills.
pub const BEHIND_COS: f32 = 0.5;

// The sword (arms::SWORD). A pull with the aim on someone (its body grown
// by `LUNGE_PAD`: the red reticle) kills them in `SWORD_REACH`, or past it
// to `LUNGE_RANGE` lunges: the world drives the body at them, steering, for
// up to `LUNGE_MS`, and kills on reaching `STRIKE_R` of them. Two lunging
// at each other clash: both thrown back, nobody hurt.
pub const SWORD_REACH: f32 = 2.0;
pub const LUNGE_RANGE: f32 = 6.0;
pub const LUNGE_PAD: f32 = 0.5;
pub const LUNGE_SPEED: f32 = 18.0;
pub const LUNGE_MS: u32 = 400;
/// Feet to feet, across the ground, and up or down within a body's height.
pub const STRIKE_R: f32 = 1.2;
/// How hard a clash throws each back.
pub const CLASH_PUSH: f32 = 8.0;

/// A homing round (a shard, a charged bolt) locks on an enemy within its
/// gun's `aim_range` whose body its aim passes within this angle of
/// (radians, as magnetism's), at the shot: Halo's red reticle, not a
/// dead-on aim.
pub const HOMING_CONE: f32 = 0.10;
/// Past `aim_range`, on whoever its aim passes this near.
pub const HOMING_PAD: f32 = 1.0;
/// Shards fall out of a fighter this long after the last went in.
pub const NEEDLE_KEEP_MS: u32 = 1500;
/// Shards going off together (Halo 2's needler supercombine, Halopedia's H2
/// weapon data at 3.048 m a world unit): 400 to the one they are in, half
/// that on shields (an overshield outlasts it, as Halo 2's did), and a
/// splash of 50 out to 0.2 wu, down to 30 at 0.5 wu, half that on shields.
pub const SUPER_DMG: i32 = 400;
pub const SUPER_SHIELD_K: f32 = 0.5;
pub const SUPER_SPLASH: i32 = 50;
pub const SUPER_FULL: f32 = 0.61;
pub const SUPER_RADIUS: f32 = 1.52;
pub const SUPER_EDGE: i32 = 30;
/// How hard its splash throws who stands by, m/s at its middle: a stagger,
/// not a grenade's [`BLAST_PUSH`]. Ours.
pub const SUPER_PUSH: f32 = 3.0;
/// What a charged bolt does to a hull.
pub const CHARGE_VEH_DMG: i32 = 60;
/// A charged bolt on a hull kills its engine this long (Halo 2's
/// overcharge): no throttle, steering or boost, as if nobody drove it; a
/// flier falls as an unpiloted one does. Its guns still fire.
pub const VEH_STALL_MS: u32 = 2500;
/// A rocket fired with the aim on a hull an enemy rides locks on it (Halo
/// 2's launcher locks on vehicles alone; a charged bolt with no body in its
/// cone locks on one too): the aim passing within this of its middle, as a
/// tangent, widened by its half length at its distance, inside the gun's
/// `aim_range`, in clear line. The nearest in angle.
pub const VEH_LOCK_CONE: f32 = 0.06;
/// How fast a rocket locked on a hull turns toward it, radians a second:
/// a strafe is caught, a boost across its path or a flier's roll slips it.
pub const ROCKET_VEH_HOMING: f32 = 1.0;

/// A frag, as Halo 2's multiplayer throws it (Halopedia's H2 weapon data,
/// at 3.048 m a world unit): 160 out to 0.5 wu, down to 50 at 1.75 wu, less
/// on shields (`GREN_SHIELD_K`); thrown at 10 wu/s; off `GREN_FUSE_MS` after it first comes
/// down on a floor (not a wall), never sooner than `GREN_ARM_MS` from the
/// throw, and at `GREN_LIFE_MS` if it never does.
pub const GREN_DMG: i32 = 160;
pub const GREN_RADIUS: f32 = 5.3;
pub const GREN_FULL: f32 = 1.5;
pub const GREN_EDGE: i32 = 50;
pub const GREN_FUSE_MS: u32 = 500;
pub const GREN_ARM_MS: u32 = 1300;
pub const GREN_LIFE_MS: u32 = 5000;
pub const GREN_SPEED: f32 = 30.5;
/// What shields take of a frag's blast. Halo 2's and Halo 3's take half,
/// of a shield of 70: a frag in full reach breaks it, and the head shot
/// after kills. Ours is 100, so three quarters: the same frag breaks it,
/// from about as far (2.4 m), and never kills someone whole.
pub const GREN_SHIELD_K: f32 = 0.75;
/// How long after the press a grenade leaves the hand, as the arm flings it
/// (`viewmodel::throw_lay`, `hands::off_hand`). Ours: the sources give no number.
pub const GREN_RELEASE_MS: u32 = 170;
/// How long after a blast a grenade in its reach goes off, for a chain to be
/// seen as one. Ours. Halo: Combat Evolved's frags chain (Halopedia).
pub const GREN_CHAIN_MS: u32 = 70;
pub const GREN_START: u8 = 2;
/// Sticky grenades at a spawn, beside the frags; more come from pads
/// (`arms::STICKIES`) and from the dead.
pub const STICKY_START: u8 = 2;
/// What a grenade pad gives (at most `GREN_MAX` carried).
pub const GREN_PAD_GIVES: u8 = 2;
/// A sticky (Halo 2's plasma grenade in multiplayer): thrown as a frag is. It
/// sticks to the first thing it touches, a body, a hull or the map (Halo 2's
/// bounces off the map; here it never does), and goes off `STICKY_FUSE_MS`
/// after it sticks, never before `STICKY_ARM_MS` from the throw. Its blast
/// kills to `STICKY_FULL` (plasma: shields take it whole, as Halo 2's 200
/// went through its 70 and 45); the one it is stuck to dies whatever.
pub const STICKY_FUSE_MS: u32 = 900;
pub const STICKY_ARM_MS: u32 = 1300;
pub const STICKY_DMG: i32 = 200;
pub const STICKY_RADIUS: f32 = 5.3;
pub const STICKY_FULL: f32 = 1.5;
/// What the sticky's blast still does at its rim (Halo 2's, as the frag's).
pub const STICKY_EDGE: i32 = 50;
/// How far off the map it sits, stuck, so its blast isn't inside the wall.
pub const STICKY_OFF_M: f32 = 0.06;
/// Dual wielding: both hands reload together, this much slower.
pub const DUAL_RELOAD_K: f32 = 1.5;
pub const GREN_MAX: u8 = 4;
pub const GREN_COOL_MS: u32 = 600;
/// Speed kept along the normal and the surface in a bounce.
pub const GREN_BOUNCE: f32 = 0.45;
pub const GREN_SLIDE: f32 = 0.7;
/// Velocity a blast gives at full strength, away from its centre.
pub const BLAST_PUSH: f32 = 9.0;
/// A vehicle going up: its blast.
pub const WRECK_DMG: i32 = 150;
pub const WRECK_RADIUS: f32 = 5.0;
pub const WRECK_FULL: f32 = 1.0;

pub const COUNTDOWN_MS: u32 = 3000;
/// Range of a pad: within this in x and z, and 1.5 m in height.
pub const PAD_REACH: f32 = 1.0;

// What the dead (and a swap) leave on the floor: the gun in hand, the left
// hand's, and the grenades carried (`World::spill`).
/// Drops on the floor at once; a new one past this takes the oldest's slot.
pub const MAX_DROPS: usize = 24;
/// How long a drop lies before it goes.
pub const DROP_MS: u32 = 30_000;
/// A drop is in reach as a pad is: within this in x and z, 1.5 m in height.
pub const DROP_REACH: f32 = 1.0;
/// The left gun and the grenades fall this far aside of the gun in hand,
/// inside the body's own footprint (so never in a wall).
pub const DROP_APART: f32 = 0.3;
/// A blast throws a drop as it throws a body, by this share of the push,
/// and lifts it this fast at full strength, m/s, so one lying beside a
/// frag pops up rather than skating (a rocket at a metre: about 8 m).
pub const DROP_PUSH_K: f32 = 0.7;
pub const DROP_LIFT: f32 = 4.5;
/// Where a blast meets a drop: this far over the floor it lies on.
pub const DROP_MID: f32 = 0.15;
/// A drop's bounce: the speed into a surface it keeps, and the speed along
/// a floor it keeps each tick it skids (a skid of a tenth of a second).
/// Below this speed on a floor it lies still.
pub const DROP_BOUNCE: f32 = 0.25;
pub const DROP_SLIDE: f32 = 0.92;
pub const DROP_SETTLE: f32 = 0.4;
/// A drop's grip on a floor, m/s²: its speed along it falls by this much
/// each second besides the skid, so it stops on any slope gentler than
/// about 37° (g sin θ < this) rather than sliding down it for good.
pub const DROP_GRIP: f32 = 6.0;
/// What the dead's guns leave their hands with: this share of the body's
/// velocity, and this fast up.
pub const DROP_CARRY: f32 = 0.6;
pub const DROP_TOSS: f32 = 1.5;
/// A drop below this height has fallen out of the world.
pub const DROP_LOST_Y: f32 = -50.0;

// Vehicles (sim/src/vehicle.rs): one kind so far, a truck for a driver in
// its cab and a passenger who shoots from its bed. Its box is the model the
// client draws (`models/truck.glb`, `look/truck.rs`).
/// Vehicles on a map at once.
pub const MAX_VEHICLES: usize = 8;
/// Everything a shot can be rewound to meet, by index: each fighter at its
/// seat, then each hull at `MAX_FIGHTERS` + its slot.
pub const TARGETS: usize = MAX_FIGHTERS + MAX_VEHICLES;
/// A target's share of a shooter's rewind, in 255ths (`world::Seen`): all
/// of it for what the shooter draws on the render tick (the past), none for
/// what it draws on its own present (predicted, in its bubble). Fine enough
/// that a share sliding a step at a time moves what is drawn smoothly.
pub const SHARE_FULL: u8 = 255;
/// Half the hull's length and width, and its height above the ground.
pub const VEH_HALF_L: f32 = 2.86;
pub const VEH_HALF_W: f32 = 1.1;
/// Hulls are solid to fighters on foot: put out the nearest way, never
/// through (`contact::Scene::push_out`). A hull never gives way to a body.
pub const SOLID_HULLS: bool = true;
pub const VEH_H: f32 = 1.84;
/// What of it stops a shot (`Vehicle::ray`): its steel, never its glass.
/// The body to the windows' sill, its whole length; and behind the cab
/// (from this far aft of its middle), the bed's sides to their rail. A
/// driver's head and shoulders are over the one, behind glass; a
/// passenger's chest and head over the other.
pub const VEH_SILL: f32 = 1.25;
pub const VEH_BED_X: f32 = -0.84;
pub const VEH_BED_H: f32 = 1.45;
/// The hull meets boxes as three circles: one at its middle, and one this
/// far fore and aft of it (to its nose and its tail).
pub const VEH_HULL_OFF: f32 = 1.76;
pub const VEH_HULL_R: f32 = 1.1;
/// Driving, per second: throttle, braking against the way it rolls, top
/// speed forward and back, rolling drag (a fraction of speed), sideways
/// grip (likewise), and turning: radians at full steer once past
/// `VEH_TURN_FULL` m/s.
pub const VEH_ACCEL: f32 = 13.0;
pub const VEH_BRAKE: f32 = 24.0;
pub const VEH_TOP: f32 = 21.0;
pub const VEH_REVERSE: f32 = 8.0;
pub const VEH_ROLL: f32 = 0.35;
pub const VEH_GRIP: f32 = 7.0;
pub const VEH_TURN: f32 = 1.9;
pub const VEH_TURN_FULL: f32 = 6.0;
/// Slower than this, an empty vehicle on the ground stands still.
pub const VEH_PARK: f32 = 0.5;
/// The share of a slope's pull across the heading the tyres let through.
pub const VEH_SIDE_SLIP: f32 = 0.15;
/// It drives onto a ledge this high and stays on the ground over a drop
/// this deep.
pub const VEH_STEP: f32 = 0.6;
pub const VEH_SNAP: f32 = 0.4;
/// Its nose and tail ride the floor under them where it rises (a ramp, a
/// slope), up to this rise per metre over its middle's height: the hull's
/// end circles stand `VEH_HULL_OFF` from the middle.
pub const VEH_CLIMB: f32 = 0.5;
/// The footprint the floor under its nose and tail is read over.
pub const VEH_WHEEL_R: f32 = 0.3;
/// Turning, a hull may swing an end this far into a wall (less than its
/// corners stick out past its circles), so it turns where it only just
/// fits; and a wall holds an end no deeper in it than `HULL_HELD`. One
/// deeper got there another way (dropped past a ledge's lip), and drives
/// out.
pub const HULL_SWING: f32 = 0.1;
pub const HULL_HELD: f32 = 0.12;
/// Driven against something, a truck turns as it would at this speed (m/s),
/// however slowly it goes: turning bites with speed, and with none it could
/// never be steered off a wall, or out of a ditch its nose and tail are up
/// the sides of.
pub const HULL_STRAIN: f32 = 0.5;
/// Hit points (in `PT`s, like a fighter's).
pub const VEH_HEALTH: i32 = 900 * PT;
/// How near its middle a fighter must stand to get in: at its nose or its
/// tail it still can.
pub const ENTER_R: f32 = 3.6;
/// Getting out, a fighter stands this far off the hull's side (or its
/// ends), where the floor is no more than this over or under its wheels: a
/// step higher is no way out, and one lower is a fall.
pub const EXIT_GAP: f32 = 0.9;
pub const EXIT_STEP: f32 = 1.5;
/// Closing faster than this, it runs a fighter down; from `SPLAT_KILL` on
/// (barely past a run) the hit is lethal, below it scaled. A fighter it
/// meets is carried off at its speed and `SPLAT_SHOVE` more, so one hit is
/// one hit.
pub const SPLAT_SPEED: f32 = 2.5;
pub const SPLAT_KILL: f32 = 5.0;
pub const SPLAT_SHOVE: f32 = 4.0;
/// Two hulls that meet push apart, equal in weight, keeping this much of
/// their closing speed as a bounce; closing faster than `VEH_CRASH_SPEED`
/// each takes `VEH_CRASH_DMG` per m/s past it (whole points): head on at
/// full speed both go up, a ram into a parked one takes nearly half.
pub const VEH_BOUNCE: f32 = 0.3;
pub const VEH_CRASH_SPEED: f32 = 6.0;
pub const VEH_CRASH_DMG: f32 = 26.0;
/// How much of a blast's push a vehicle takes along the ground, and the
/// speed up off its wheels it is thrown at (m/s), each at full strength
/// from a charge of `VEH_LIFT_DMG` or more (a rocket's: a hit beside it
/// throws it about 3 m up and 9 m off, a second and a half in the air); a
/// smaller one's less. Never faster up than `VEH_LIFT_MAX`.
pub const VEH_PUSH_K: f32 = 0.7;
pub const VEH_BLAST_LIFT: f32 = 8.5;
pub const VEH_LIFT_DMG: i32 = 230;
pub const VEH_LIFT_MAX: f32 = 12.0;
/// A turret on the bed (`vehicle::turret`), on a ring its gunner stands in,
/// this far aft of the middle: the gun's pivot rides the ring this far out
/// from the gunner the way it aims, this high off the ground, so its grips
/// are in the gunner's hands whichever way it turns; its muzzle this far
/// out along the aim from the pivot.
pub const TURRET_GUNNER_X: f32 = -2.2;
pub const TURRET_RING: f32 = 0.75;
pub const TURRET_Y: f32 = 2.05;
/// USE from behind this (metres ahead of the hull's middle: the bed's
/// front) takes a turret's gun, not the wheel.
pub const TURRET_BOARD_X: f32 = -0.9;
pub const TURRET_REACH: f32 = 1.05;

// The skimmer (`vehicle::SKIMMER`): a one-seat hover bike, Halo 2's light
// attack craft in how it plays. It turns toward where its rider looks,
// throttles along its heading and strafes across it, slides more than a
// truck grips, and boosts with its guns cold.
/// Half its length and width, its height (to the cowl; the rider sits up
/// out of it, open to shots from the sides and above), what of it stops a
/// shot (the body to its cowl), and its hull circles: one at its middle,
/// one this far fore and aft.
pub const SKIM_HALF_L: f32 = 1.5;
pub const SKIM_HALF_W: f32 = 0.85;
pub const SKIM_H: f32 = 1.1;
pub const SKIM_SILL: f32 = 0.85;
pub const SKIM_HULL_OFF: f32 = 0.65;
pub const SKIM_HULL_R: f32 = 0.85;
/// Per second: thrust along its heading, braking against the way it goes,
/// top speed forward (boosted, and back), strafe's top speed and how fast
/// it gets there, the drag that stops it with no hand on the stick, and
/// sideways slip (a fraction of the speed across its heading a second).
pub const SKIM_ACCEL: f32 = 15.0;
pub const SKIM_BRAKE: f32 = 22.0;
pub const SKIM_TOP: f32 = 17.0;
pub const SKIM_BOOST_TOP: f32 = 27.0;
pub const SKIM_BOOST_ACCEL: f32 = 24.0;
pub const SKIM_REVERSE: f32 = 7.0;
pub const SKIM_STRAFE: f32 = 8.0;
pub const SKIM_STRAFE_ACCEL: f32 = 18.0;
pub const SKIM_DRAG: f32 = 6.0;
pub const SKIM_SLIP: f32 = 3.0;
/// How fast it turns toward the rider's aim, radians a second; boosting,
/// this share of it (a boost trades turning for speed, as Halo 2's).
pub const SKIM_TURN: f32 = 3.2;
pub const SKIM_BOOST_TURN_K: f32 = 0.45;
pub const SKIM_HEALTH: i32 = 450 * PT;

// The flier (`vehicle::FLIER`): a one-seat attack craft, Halo 2's and 3's
// in how it flies. Its nose follows the pilot's aim, yaw and pitch, at a
// rate; the stick throttles along the nose and strafes flat across it; let
// go, it hangs where it is. Unpiloted, it falls and rests on the ground.
/// Half its length, half its span (the wings), its height, what of it
/// stops a shot (fuselage and wings: the pilot sits inside), and its hull
/// circle (one, at its middle).
pub const FLY_HALF_L: f32 = 2.3;
pub const FLY_HALF_W: f32 = 2.6;
pub const FLY_H: f32 = 1.5;
pub const FLY_BODY_HALF_W: f32 = 0.9;
pub const FLY_WING_Y: f32 = 0.55;
pub const FLY_WING_T: f32 = 0.35;
/// What of it stops a shot, as it is drawn (`Vehicle::hull`; the craft is
/// `tools/models/flier.py`'s, which reads these for its sheet). Its
/// fuselage, from its tail's end. Each wing's blade: level, in the slab
/// above, out to this span and this far behind and ahead of its middle;
/// from there out to `FLY_HALF_W` its tip hangs lower, between these along
/// the craft and these over the ground. Its guns' prongs ahead of the
/// blades, to the muzzle `gun_at` fires from: how high, and from what span
/// to what. And the fin on its back: a foot from `FLY_H` up and a tip over
/// it (each from where to where along the craft, and the height it ends
/// at), this thick to each side.
pub const FLY_TAIL_X: f32 = -1.75;
pub const FLY_WING_SPAN: f32 = 1.95;
pub const FLY_WING_X0: f32 = -0.95;
pub const FLY_WING_X1: f32 = 0.55;
pub const FLY_TIP_X0: f32 = -1.22;
pub const FLY_TIP_X1: f32 = -0.2;
pub const FLY_TIP_Y0: f32 = 0.2;
pub const FLY_TIP_Y1: f32 = 0.6;
pub const FLY_GUN_X: f32 = 1.1;
pub const FLY_GUN_Y0: f32 = 0.6;
pub const FLY_GUN_Y1: f32 = 0.78;
pub const FLY_GUN_Z0: f32 = 1.8;
pub const FLY_GUN_Z1: f32 = 2.0;
pub const FLY_FIN_X0: f32 = -1.75;
pub const FLY_FIN_X1: f32 = -0.85;
pub const FLY_FIN_Y: f32 = 1.95;
pub const FLY_FIN_TIP_X0: f32 = -2.02;
pub const FLY_FIN_TIP_X1: f32 = -1.25;
pub const FLY_FIN_TOP: f32 = 2.4;
pub const FLY_FIN_HALF_T: f32 = 0.08;
pub const FLY_HULL_R: f32 = 1.4;
/// Per second: thrust along the nose and braking against it, top speed
/// (boosted, and back), strafe's top speed and rate, and the damping of
/// what goes neither along the nose nor across it (it holds its height).
pub const FLY_ACCEL: f32 = 14.0;
pub const FLY_BRAKE: f32 = 18.0;
pub const FLY_TOP: f32 = 19.0;
pub const FLY_BOOST_TOP: f32 = 32.0;
pub const FLY_BOOST_ACCEL: f32 = 22.0;
pub const FLY_REVERSE: f32 = 5.0;
pub const FLY_STRAFE: f32 = 7.0;
pub const FLY_STRAFE_ACCEL: f32 = 12.0;
pub const FLY_DAMP: f32 = 3.0;
/// Its nose turns toward the aim this fast (radians a second: yaw, then
/// pitch), boosting at `FLY_BOOST_TURN_K` of it, and pitches no further
/// than `FLY_PITCH_MAX` (1/65536 turn: 60°).
pub const FLY_TURN: f32 = 2.4;
pub const FLY_PITCH_RATE: f32 = 2.2;
pub const FLY_BOOST_TURN_K: f32 = 0.5;
pub const FLY_PITCH_MAX: i16 = 10_923;
/// It climbs no higher than this over where it spawns; past it, it is
/// pushed back down at this many m/s.
pub const FLY_CEIL: f32 = 60.0;
pub const FLY_CEIL_PUSH: f32 = 4.0;
/// A hillside or a box edge this much higher than its belly is a wall to
/// it; less, it slides up over it.
pub const FLY_STEP: f32 = 0.3;
/// The roll (JUMP with a strafe, in the air): thrown this fast across its
/// heading, for `FLY_ROLL_MS` (the renderer turns it over), then
/// `FLY_ROLL_COOL_MS` before the next. Halo 3's tricks, rationed.
pub const FLY_ROLL_KICK: f32 = 11.0;
pub const FLY_ROLL_MS: u32 = 650;
pub const FLY_ROLL_COOL_MS: u32 = 2500;
pub const FLY_HEALTH: i32 = 500 * PT;

/// A one-seater's boost (CROUCH held, the stick forward): this long on a
/// full tank, refilling at `BOOST_REFILL` ticks a tick after `BOOST_REST_MS`
/// let go of it. Its guns are cold while the button is held.
pub const BOOST_MS: u32 = 3000;
pub const BOOST_REST_MS: u32 = 1000;
pub const BOOST_REFILL: u16 = 1;
/// The flier's bomb (FIRE_LEFT): an ion cannon's round dropped from under
/// its nose, at most once in this long.
pub const BOMB_MS: u32 = 2600;

// Capture the Flag.
/// How near (flat) a fighter must come to a flag to take or score it, and
/// how far above or below.
pub const FLAG_REACH: f32 = 1.2;
pub const FLAG_RISE: f32 = 2.0;
/// A flag on the floor goes home on its own after this, and only so: no
/// touch return, its defenders can only stand over it (competitive Halo
/// 2's, 15 s; Reach's Big Team reset, 30 s, on a Big Team map:
/// `Rules::flag_reset_ms`). Taken up and dropped again, its clock starts
/// again.
pub const FLAG_RESET_MS: u32 = 15_000;
pub const BIG_FLAG_RESET_MS: u32 = 30_000;
/// A carrier's pace: Halo 2's "slow with flag". Why a carrier juggles it
/// (drops it ahead and runs on at full speed to take it up again).
pub const FLAG_PACE: f32 = 0.85;
/// A dropped flag is tossed ahead of the carrier, m/s (forward along the
/// aim, flat, and up), on top of how they were moving. Nobody takes it
/// until it lands.
pub const FLAG_TOSS: f32 = 3.5;
pub const FLAG_TOSS_UP: f32 = 3.0;
/// Overtime: the clock run out with a flag away from home, the match
/// goes on until it is home or captured, or for this long at most.
pub const SUDDEN_DEATH_MS: u32 = 90_000;

// Siege (docs/DESIGN.md §18).
/// Generators a side has; each powers its base's shield. A side's nodes
/// are its generators, then its core: [`SIEGE_NODES`] in all, red's first.
pub const SIEGE_GENS: usize = 3;
pub const SIEGE_NODES: usize = 2 * (SIEGE_GENS + 1);
/// How near (flat) a fighter on foot must stand to a node to overload or
/// hold it, and how far above or below.
pub const NODE_REACH: f32 = 4.0;
pub const NODE_RISE: f32 = 2.5;
/// One enemy alone in a generator's ring breaks it in this long; each more
/// of them, up to `NODE_PUSHERS`, adds their own pace. A defender in the
/// ring holds it; defenders alone wind it back at the same pace. Nobody
/// there, it stays where it was.
pub const GEN_OVERLOAD_MS: u32 = 15_000;
/// The core, once its shield is down: every generator of its side broken,
/// or sudden death.
pub const CORE_OVERLOAD_MS: u32 = 30_000;
pub const NODE_PUSHERS: u32 = 3;
/// Siege's clock run out: every core's shield falls and the match goes on
/// this long at most, then the side that broke more wins.
pub const SIEGE_SUDDEN_DEATH_MS: u32 = 120_000;
/// A tower: each generator still standing, and each core, fires a needle
/// this often at the nearest enemy in clear line and in reach, minions
/// first (they tank for the push), from this high over its node. Needles
/// hit as they leave (no flight), `TOWER_DMG` each.
pub const TOWER_EVERY_MS: u32 = 300;
pub const TOWER_RANGE: f32 = 30.0;
pub const TOWER_EYE: f32 = 3.2;
pub const TOWER_DMG: i32 = 4;
/// A needle on a minion: less, so a wave holds a tower's fire a while
/// (about 7 s each) and a push escorted by its wave works.
pub const TOWER_MINION_DMG: i32 = 2;
/// Minions: each side's wave comes out of its base this often (the first
/// after `MINION_FIRST_MS`), `MINION_WAVE` of them, while it has fewer
/// than `MINION_SIDE` alive. They walk to the generator their side pushes
/// (`bot::push_target`; the core once it is open) and stand in its ring,
/// which counts as one attacker more however many there are; on the way
/// they shoot whatever enemy they see near: a weak gun that hits half the
/// time. No shields; a burst or two of the rifle kills one.
pub const MAX_MINIONS: usize = 16;
pub const MINION_SIDE: usize = MAX_MINIONS / 2;
pub const MINION_WAVE: usize = 3;
pub const MINION_FIRST_MS: u32 = 10_000;
pub const MINION_WAVE_MS: u32 = 30_000;
pub const MINION_HP: i32 = 45 * PT;
/// How fast one walks, of a fighter's run (127 is the stick's full tilt).
pub const MINION_WALK: i8 = 80;
/// How long one walks along what has stopped it before it goes on.
pub const MINION_ALONG_MS: u32 = 1000;
pub const MINION_RANGE: f32 = 22.0;
pub const MINION_FIRE_MS: u32 = 700;
pub const MINION_DMG: i32 = 6;
pub const MINION_HIT_PCT: u32 = 50;
/// Where a minion's eye and chest are, over its feet.
pub const MINION_EYE: f32 = 1.4;
/// How well a bot filling an empty seat aims (0..1): beatable, so a
/// person new to the game wins some fights against them.
pub const BOT_SKILL: f32 = 0.35;
/// How well a bot holding a Siege seat aims (0..1; the other modes'
/// [`BOT_SKILL`]): weaker, so the people in a match are the ones who
/// decide it.
pub const SIEGE_BOT_SKILL: f32 = 0.25;
/// What a bot notices: an enemy in front of it (the cosine of half its
/// view, flat), one this near (it hears them), or anyone in sight for a
/// while after it was hurt (it turns to find who). No eyes in the back of
/// its head.
pub const BOT_VIEW_COS: f32 = 0.5;
pub const BOT_HEAR_M: f32 = 4.0;
pub const BOT_HURT_MS: u32 = 2000;

// Siege's cards (docs/DESIGN.md §18, phase 1; `card.rs`). Verbs, not
// percentages: none changes a gun, a shield or health's numbers.
/// The grapple: a hook along the aim that bites the map this near, then
/// pulls the body's middle to it at this speed for this long at most, let
/// go this near it (its speed eased to `GRAPPLE_EXIT`, a vault over a lip)
/// or on JUMP (all of its speed kept). Played again after its cool; a miss
/// waits a moment only.
pub const GRAPPLE_RANGE: f32 = 32.0;
pub const GRAPPLE_SPEED: f32 = 20.0;
pub const GRAPPLE_MS: u32 = 1600;
pub const GRAPPLE_DONE: f32 = 1.6;
pub const GRAPPLE_EXIT: f32 = 7.0;
pub const GRAPPLE_COOL_MS: u32 = 7000;
pub const GRAPPLE_MISS_COOL_MS: u32 = 600;
/// Where the pull ends, over the feet: the body's middle.
pub const GRAPPLE_MID: f32 = 0.9;
/// The rewind: back to where the fighter stood this long ago in this life
/// (its oldest place kept, if it has lived less), with the shields and
/// health it had then if more than now. Where it stood is kept every
/// `REWIND_EVERY_MS`.
pub const REWIND_MS: u32 = 5000;
pub const REWIND_EVERY_MS: u32 = 250;
pub const REWIND_KEPT: usize = (REWIND_MS / REWIND_EVERY_MS) as usize + 1;
pub const REWIND_COOL_MS: u32 = 30_000;
/// The frost bird: a slow round its holder steers by its aim (toward what
/// the aim meets), this fast, turning this fast (radians a second), for
/// this long; it bursts on what it meets, a blast that strips shields and
/// bites but never kills from full alone. Seen coming, and slow: dodged,
/// or its holder shot while steering.
pub const BIRD_SPEED: f32 = 14.0;
pub const BIRD_TURN: f32 = 2.4;
pub const BIRD_MS: u32 = 6000;
pub const BIRD_DMG: i32 = 150;
pub const BIRD_RADIUS: f32 = 7.0;
pub const BIRD_FULL: f32 = 2.5;
pub const BIRD_STEER_RANGE: f32 = 150.0;
pub const BIRD_LEAD: f32 = 6.0;
pub const BIRD_COOL_MS: u32 = 60_000;
/// The leap: thrown this fast along the stick (ahead, let go) and this fast
/// up, as off a launcher, from the ground or the air.
pub const LEAP_FLAT: f32 = 13.0;
pub const LEAP_UP: f32 = 8.5;
pub const LEAP_COOL_MS: u32 = 12_000;
/// The shock: every enemy on foot this near, in clear line, thrown away from
/// its holder this fast and this fast up, their hook let go; minions too.
/// Nobody is hurt: it empties a ring, it doesn't win a fight.
pub const SHOCK_RADIUS: f32 = 8.0;
pub const SHOCK_PUSH: f32 = 13.0;
pub const SHOCK_UP: f32 = 5.0;
pub const SHOCK_COOL_MS: u32 = 25_000;
/// The cloak: the camouflage power-up's own rules (`CAMO_WALK` and the
/// rest) for this long.
pub const CLOAK_MS: u32 = 15_000;
pub const CLOAK_COOL_MS: u32 = 45_000;
/// Offers: what play earns toward one (a kill; each fighter of the side in
/// a generator's ring when it breaks; each `MERIT_RING_MS` overloading an
/// enemy ring, or standing in either side's while both are in it), and at
/// this much one is dealt: two cards from the deck, open this long, or the
/// longer while whoever it is for holds none yet, and has to read what they
/// are (`card::offer_ticks`). Everyone starts with one's worth.
pub const MERIT_KILL: u16 = 2;
pub const MERIT_BREAK: u16 = 3;
pub const MERIT_RING_MS: u32 = 5000;
pub const OFFER_MERIT: u16 = 4;
pub const OFFER_MS: u32 = 20_000;
pub const OFFER_FIRST_MS: u32 = 30_000;
/// Siege's respawn grows as the match goes on: a second more each this
/// long played, to this at most (and this in sudden death), from the
/// mode's own (`Rules::respawn_ms`).
pub const SIEGE_RESPAWN_STEP_MS: u32 = 240_000;
pub const SIEGE_RESPAWN_MAX_MS: u32 = 9_000;
/// A bot's cards: it takes an offer this long after it comes, throws the
/// frost bird at whom it fights past this far, grapples toward where it
/// walks when that is past this far (and in the hook's reach), shocks whom
/// it fights nearer than this, leaps on when its way is clear this far, and
/// cloaks this near the ring it is off to push, with nobody to fight.
pub const BOT_PICK_MS: u32 = 1200;
pub const BOT_BIRD_M: f32 = 14.0;
pub const BOT_GRAPPLE_M: f32 = 14.0;
pub const BOT_SHOCK_M: f32 = 6.0;
pub const BOT_LEAP_M: f32 = 20.0;
pub const BOT_CLOAK_M: f32 = 45.0;
/// Skiing (docs/DESIGN.md §16, milestone 9's experiment): on a terrain map,
/// a body crouched on the ground at this speed or more slides: this much of
/// its speed lost a second instead of a run's friction, and the slope's
/// pull along the ground (its normal's flat part, of gravity), going down
/// a slope steeper than this (its normal's y; about 6°). `SKI` off takes it
/// out whole. Within this of the terrain is on it (not a box).
pub const SKI: bool = true;
pub const SKI_NY: f32 = 0.994;
pub const SKI_MIN: f32 = 5.0;
pub const SKI_FRICTION: f32 = 0.35;
pub const SKI_ON_GROUND: f32 = 0.05;
