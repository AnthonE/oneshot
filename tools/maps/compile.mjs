#!/usr/bin/env node
// The map compiler: maps/<name>/map.json in, crates/sim/src/maps/<name>.rs
// out, the tables the sim builds a `Map` from, and crates/sim/src/maps/mod.rs
// listing them by id. The JSON is what a person edits; the Rust is checked in
// so the sim needs no parser, and `--check` (run by CI) fails when it isn't
// what the JSON compiles to. After Fireplace's tools/map-compile.mjs (CC0):
// its boxes, prefabs and quarter turns, on a flat floor or a terrain. The
// terrain's noise, its canyon and its boulder planner follow Gates'
// sim-core (MIT: crates/sim-core/src/terrain.rs, face.rs, boulder.rs),
// copied and trimmed, never depended on.
//
//   node tools/maps/compile.mjs           write the Rust
//   node tools/maps/compile.mjs --check   fail if it is stale
//
// map.json:
//   id        u8, what the wire and replays name it by (0..254)
//   name      shown on the page
//   about     a sentence
//   by        whose map it is, as they'd have it written (a contributor's):
//             under its name on the loading screen. None: ours
//   bounds    [x0, x1, z0, z1]: where fighters can be (the walls stand
//             outside it, as boxes like any other, or as the terrain)
//   void      y: below it there is nothing to stand on (sim::map::Map::void):
//             a fighter whose feet pass it has fallen to its death. Needs a
//             terrain, dug well under it where the edge is (an island's
//             `base` far down and an `outline` raising the island)
//   modes     ["doubles", "ffa", ...]: the rotations it is played in (casual,
//             duel, doubles, ffa, gun_game, cup, big_team, ctf, siege,
//             team_slayer); none: by its size (Big Team on a big map, the
//             rest on an arena)
//   community true or false, always said: true, it is in none of the
//             rotations, a private match picks it (the party tab, with `by`)
//             or a server's --map; false, it is in those `modes` names
//   practice  true: in none either, and everyone has all the grenades they
//             can carry (the Range)
//   mirror    "x": everything marked "mirror" is placed again at -x, red
//             swapped for blue; "xz": also at -z, and at -x -z; "turn":
//             again at -x -z only, a half turn about the middle (a pinwheel)
//   prefabs   { name: [box, ...] } about their own origin
//   structures [{ name, boxes | prefab, at: [x, y, z], turn: 0|90|180|270,
//             tint: { look: look }, mirror: bool, dress: bool }]: with
//             `dress`, its boxes are drawn and never collided (a vault's
//             curve, trim on a wall); a `vault` box is always dressing
//   spawns    [{ at: [x, z, y?], team: "red"|"blue"|"any", yaw: degrees,
//             mirror: bool }]
//   pads      [{ weapon, at: [x, z, y?], respawn: seconds, mirror: bool }]: a gun,
//             or what is taken by walking on (overshield, camo, frags, stickies)
//   roam      [[x, z, y?], ...]: where a bot with nobody in sight walks
//   terrain   { cell: 0.5|1|2|4, base: m, margin: m | [-x, +x, -z, +z],
//             gen: "canyon", canyon: {...}, shapes: [...] }: ground that
//             isn't flat, over the bounds and `margin` past them (one
//             number, or one a side). A shape adds to the base, falling off
//             as 1 − fade(d / r) (the quintic fade):
//               { hill: [x, z], r, h }         a round rise (h < 0: a dip)
//               { ridge: [[x, z], [x, z]], w, h }  along a line, w to either side
//               { plateau: [x0, z0, x1, z1], h, edge }  flat inside, falling over `edge`
//               { outline: [[x, z], ...], h, edge }  a coast: flat inside the
//                                              polygon, falling over `edge`
//                                              outside it (a cliff when
//                                              `edge` is a cell or two)
//               { pad: [x, z], r, h, blend }   flat at h out to r, then back
//                                              to the ground over `blend`: a
//                                              post-pass that replaces,
//                                              never adds (a base's floor)
//               { level: [x0, z0, x1, z1], h, blend }  the same over a
//                                              rectangle: a notch cut into a
//                                              mountainside for what is built
//                                              in it (a cliff round it when
//                                              `blend` is a cell); `blend`
//                                              may be one a side, [-x, +x,
//                                              -z, +z] (an apron: sharp at
//                                              the wall, long down the bank)
//             each with mirror: bool. With gen "canyon" the `canyon` block
//             (see `canyon()` below) raises scree, cliffs and mesas around
//             the shapes, with pockets, gullies, strata and a sea end; with
//             gen "alpine" the `alpine` block (see `alpine()`) rings a
//             valley with mountains, stands massifs in it and freezes a
//             lake, the shapes laid over those. The
//             heights are written as integers (1/128 m), so the sim never
//             reads a float made here.
//   rocks     { seed, ... }: boulder formations planned from the seed and
//             seated on the terrain, as rock boxes (see `planRocks()`)
//   launchers [{ at: [x, z, y?], to: [x, z, y?], time: s, size: [w, d],
//             mirror: bool }]: a pad that throws a fighter from `at` to land
//             on `to` after `time` seconds
//   vehicles  [{ at: [x, z, y?], yaw: degrees, respawn: seconds, kind?: "truck" | "skimmer" | "flier",
//               turret?: "minigun", mirror: bool }]:
//             where a vehicle starts and comes back, what it is, and what a truck's bed carries
//             (none: its passenger shoots its own guns)
//   flag      { at: [x, z, y?] }: red's flag base for Capture the Flag,
//             placed again at its mirror image for blue (needs "mirror")
//   siege     { gens: [[x, z, y?] × SIEGE_GENS], core: [x, z, y?] }: red's
//             generators and core for Siege, placed again at their mirror
//             images for blue (needs "mirror")
//   callouts  [{ name, at: [x, z, y?] }]: places tools/flow names; not compiled
//   light     { ev100, sun, fill, lamps: [{ at: [x, z, y], color: [r, g, b],
//             lm, mirror: bool }], floor: look, sea: y, sky: name }: drawing
//             only (sim::map::LightDef). ev100 0 is the client's noon; sun and
//             fill scale its sun and sky fill; `sea` is the water's surface
//             (the client draws it there; the sim never reads it), or the
//             cloud's under a map with a `void`; `sky` is
//             the hour and the weather, one that is over a map of ours:
//               noon      a clear day: The Range (and a new map naming none)
//               desert    a dusty afternoon: Dry Fork
//               overcast  heavy grey cloud: Cloudbreak
//               storm     a storm's deck, the sun high: Rainshadow
//               shower    a bright wet morning: Tidegate
//               rain      a rainy dusk: Overpass
//               snow      a snowy dusk: Proving Grounds
//               frost     a cold clear morning after snow: Icefall
//             Snow and frost whiten a terrain and every open top; a flat floor
//             wants `floor`: snow too. Shower, rain and snow have a low sun
//             along z, for sides that face each other along x
// A box is [x0, y0, z0, x1, y1, z1, look]; a look (drawing only) is one of
// LOOKS. A `vault` box is drawn as a curved ceiling hung from its bottom edges
// (the sim still collides with the box: put `hidden` boxes under it that step
// with the curve); a `rib` box is drawn as a rounded bar. A structure's list may also hold solids that aren't boxes
// (crates/sim/src/solid.rs), placed, turned and mirrored as boxes are:
//   { round: [x, z], r, y: [y0, y1], look }          an upright cylinder
//   { round: [x, z], r, ground: true, h, look }      one standing on the
//                                                    terrain: y0 is the ground
//                                                    there (as the sim samples
//                                                    it), y1 = y0 + h (a tree)
//   { turned: [x, z], size: [w, d], angle: deg, y: [y0, y1], look }
//                                                    a box turned about y
//                                                    (+x toward +z)
//   { ramp: [x0, z0, x1, z1], up: "+x"|"-x"|"+z"|"-z", from: y, to: y,
//     base: y (default 0), look }                     a slope, `from` at its
//                                                    low side, `to` at its high
// and solids round in height too (tools/maps/curves.mjs, sim::profile): a
// cross-section spun round an upright axis or carried along a level one,
// each curve within 2 cm. `from`/`to` (degrees, +x toward +z) make a spun
// one a sector; an axis [[x0, z0], [x1, z1]] may also be [x, z] with
// `angle` and `length`:
//   { lathe: [x, z], y, profile: [[s, bottom, top], ...], from?, to? }
//   { sweep: axis, y, profile }                     s across the axis
//   { dome: [x, z], r, h, y }                       a cap
//   { pod: [x, z], r, h, y, belly?, foot? }         a bulb on a foot
//   { column: [x, z], r, y: [y0, y1], flare?: [r, h], cap?: [r, h] }
//   { deck: [x, z], r, hole?, y, thick, rim?, belly? }  a round slab or ring
//                                                    (its top at y), rolled
//   { ring: [x, z], r, tube, y }                    a torus
//   { fin: [x, z], r, thick, y: [y0, ridge] }       a low wall with a pointed
//                                                    top, never stood on
//   { arc: [x, z], r, from, to, thick, y: [y0, y1], inner?, outer? }
//                                                    a curved wall; a face's
//                                                    bulge { depth, y: [a, b] }
//   { wall: axis, thick, y: [y0, y1], plus?, minus? }  a straight one
//   { vault: [x0, z0, x1, z1], along?, spring, crown, roof | band }  a barrel ceiling
//   { cupola: [x, z], r, spring, crown, roof | band, s?, from?, to? }   a dome's
//   { arch: axis, width, spring, crown, top, jamb }    an arched opening
//   { arch: axis, width, spring, crown, frame, off? }  a band round one
//   { pipe: axis, r, y }  { walk: axis, width, y, thick, rim? }
//   { spiral: [x, z], r, width, from, to, y: [ya, yb], base?, joint? }  a curved ramp
// A walkway is written as its path and becomes turned boxes and sweeps:
//   { walkway: [[x, z, y], ...], width, thick, out: 1|-1, kerb?: [w, h],
//     wall?: [w, y], look }                            a slab along the path, a
//                                                    level run or a slope on each
//                                                    leg, mitred at its bends; a
//                                                    kerb on its outer side (out 1:
//                                                    along (-dz, dx) of its way),
//                                                    a wall on its inner side up
//                                                    to y (a revetment, walked on)
// Metres, y up, the floor at y = 0. On a terrain a box stands at the
// y0 it says (below 0 to sink it into a dip), and a spawn, a pad or a
// roam point at height 0 is put on the ground by the sim.

import { readFileSync, writeFileSync, readdirSync, existsSync, mkdirSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { readCurve, profileRow, placeCurve, mirrorCurve } from './curves.mjs';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const MAPS = join(ROOT, 'maps');
const OUT = join(ROOT, 'crates', 'sim', 'src', 'maps');

/** How a box is drawn, as the client's level.rs numbers them. */
export const LOOKS = ['wall', 'block', 'trim', 'red', 'blue', 'dark', 'rock', 'hull', 'glow', 'red_glow', 'blue_glow', 'plate', 'alien', 'alien_dark', 'alien_red', 'alien_blue',
  // The ship's: its deck, its gold honeycomb windows, a box drawn as a curved ceiling (`vault`) or a rounded bar (`rib`),
  // a box that collides but isn't drawn (`hidden`: the steps under a vault), and its light strips.
  'deck', 'gold', 'vault', 'hidden', 'magenta_glow', 'cyan_glow', 'rib',
  // Trees: a round solid on the ground drawn as a palm or a dead tree (the client's look/trees.rs).
  'palm', 'dead_tree',
  // A turned box drawn as a buttress pylon inside it (the client's look/boulders.rs).
  'pylon',
  // A base's metal: gunmetal plate, the same painted in a side's colour, and tread plate for a deck or a ramp.
  'steel', 'steel_red', 'steel_blue', 'tread',
  // Stone: dressed grey stone in the concrete set, and the same darker (Cloudbreak's spire, struts and gates).
  'stone', 'stone_dark',
  // The ship's props: a round solid drawn as a model inside it (the client's look/boulders.rs): a seed husk, in its hull's colour or a side's, and a font with a flame in its cup.
  'husk', 'husk_red', 'husk_blue', 'font',
  // The arenas' built things and their floors (the client's look/built.rs): old brick, cut marble, asphalt, cast concrete and its dark, snow, flaking steel.
  'brick', 'marble', 'road', 'blast', 'blast_dark', 'snow', 'rust',
  // A turned box drawn as a wreck inside it (the client's look/boulders.rs): a car, a van.
  'wreck_car', 'wreck_van',
  // A dock's other metals (the client's look/built.rs): deck plating a floor is laid in, a wall's smooth panels in a
  // hull's grey or a side's paint, and ribbed sheet (cargo).
  'plating', 'panel', 'panel_red', 'panel_blue', 'ribbed',
  // A shed's inner sheet (Pithead's shaft houses): ribbed, painted, its tone the kit's.
  'lining',
  // Plain white paint, as `trim` is plain yellow (Tidegate's tide gauges).
  'white'];
/** The skies a map may name (`light.sky`), as the client's look/mood.rs has them (`named`). */
export const SKIES = ['noon', 'desert', 'overcast', 'storm', 'shower', 'rain', 'snow', 'frost'];
/** sim::arms, by the names map.json uses. */
export const WEAPONS = { ar: 'AR', br: 'BR', magnum: 'MAGNUM', sniper: 'SNIPER', shotgun: 'SHOTGUN', rocket: 'ROCKET', smg: 'SMG', sword: 'SWORD',
  carbine: 'CARBINE', beam_rifle: 'BEAM_RIFLE', ion_rifle: 'ION_RIFLE', ion_pistol: 'ION_PISTOL', shards: 'SHARDS',
  launcher: 'LAUNCHER', cannon: 'CANNON',
  // Power-ups: taken by walking onto the pad.
  overshield: 'OVERSHIELD', camo: 'CAMO', frags: 'FRAGS', stickies: 'STICKIES' };
const TEAMS = { red: 0, blue: 1, any: 255 };
/** sim::map::ROT_*: the rotations a map may name in `modes`. */
export const ROTATIONS = { casual: 1, duel: 2, doubles: 4, ffa: 8, gun_game: 16, cup: 32, big_team: 64, ctf: 128, siege: 256, team_slayer: 512 };
/** sim::consts::SIEGE_GENS: a side's generators. */
const SIEGE_GENS = 3;
// Caps the sim holds (crates/sim/src/consts.rs MAX_PADS) and sanity.
const MAX_PADS = 24;
/** sim::consts::MAX_MAP_BOXES: boxes and solids together. */
const MAX_BOXES = 512;
const DIRS = ['+x', '-x', '+z', '-z'];
const MAX_LAUNCHERS = 8;
/** sim::consts::MAX_VEHICLES. */
const MAX_VEHICLES = 8;
/** sim::consts::GRAVITY, for a launcher's throw. */
const GRAVITY = 11.3;
/** sim::terrain::HEIGHT_Q. */
const HEIGHT_Q = 128;
/** A terrain's most vertices (sanity: a 1 m raster of a Big Team map is ~90k). */
const MAX_VERTICES = 1 << 18;

/** A box turned by `turn` degrees about y (+x toward +z at 90), then moved to `at`. */
export function place(box, at, turn) {
  const [x0, y0, z0, x1, y1, z1] = box;
  if (turn % 90) throw new Error(`turn ${turn}: quarter turns only`);
  const q = ((Math.round(turn / 90) % 4) + 4) % 4;
  const rot = ([x, z]) => [[x, z], [-z, x], [-x, -z], [z, -x]][q];
  const a = rot([x0, z0]), b = rot([x1, z1]);
  return [Math.min(a[0], b[0]) + at[0], y0 + at[1], Math.min(a[1], b[1]) + at[2], Math.max(a[0], b[0]) + at[0], y1 + at[1], Math.max(a[1], b[1]) + at[2]];
}

/** A solid turned by `turn` degrees about y (as `place`), then moved to `at`. */
export function placeSolid(sol, at, turn) {
  const q = ((Math.round(turn / 90) % 4) + 4) % 4;
  const rot = ([x, z]) => [[x, z], [-z, x], [-x, -z], [z, -x]][q];
  if (isCurve(sol)) return placeCurve(sol, at, q, rot);
  const o = { ...sol };
  if (sol.kind === 'ramp') {
    const [x0, z0, x1, z1] = sol.rect;
    const a = rot([x0, z0]), b = rot([x1, z1]);
    o.rect = [Math.min(a[0], b[0]) + at[0], Math.min(a[1], b[1]) + at[2], Math.max(a[0], b[0]) + at[0], Math.max(a[1], b[1]) + at[2]];
    const v = rot([[1, 0], [-1, 0], [0, 1], [0, -1]][sol.dir]);
    o.dir = v[0] > 0.5 ? 0 : v[0] < -0.5 ? 1 : v[1] > 0.5 ? 2 : 3;
    o.base = sol.base + at[1]; o.low = sol.low + at[1]; o.high = sol.high + at[1];
  } else {
    const c = rot([sol.x, sol.z]);
    o.x = c[0] + at[0]; o.z = c[1] + at[2];
    o.y0 = sol.y0 + at[1]; o.y1 = sol.y1 + at[1];
    if (sol.kind === 'turned') o.angle = sol.angle + 90 * q;
  }
  return o;
}

/** A solid's mirror image across x (sx = −1) and/or z (sz = −1). */
function mirrorSolid(sol, sx, sz) {
  if (isCurve(sol)) return mirrorCurve(sol, sx, sz);
  const o = { ...sol };
  if (sol.kind === 'ramp') {
    const [x0, z0, x1, z1] = sol.rect;
    const xs = [x0 * sx, x1 * sx].sort((a, b) => a - b), zs = [z0 * sz, z1 * sz].sort((a, b) => a - b);
    o.rect = [xs[0], zs[0], xs[1], zs[1]];
    let d = sol.dir;
    if (sx < 0 && d < 2) d = 1 - d;
    if (sz < 0 && d >= 2) d = 5 - d;
    o.dir = d;
  } else {
    o.x = sol.x * sx; o.z = sol.z * sz;
    if (sol.kind === 'turned') {
      const r = (sol.angle * Math.PI) / 180;
      o.angle = (Math.atan2(Math.sin(r) * sz, Math.cos(r) * sx) * 180) / Math.PI;
    }
  }
  return o;
}

/** A profile solid (sim::profile), not one of the flat-topped kinds. */
const isCurve = (s) => s.kind === 'lathe' || s.kind === 'sweep';

/** A walkway's pieces (see the header), as items of map.json. */
function walkwayItems(it, name, fail) {
  const pts = it.walkway, w = it.width, thick = it.thick ?? 0.5, out = it.out ?? 1, look = it.look;
  if (!Array.isArray(pts) || pts.length < 2 || pts.some((p) => !Array.isArray(p) || p.length !== 3)) fail(`${name}: a walkway is two or more [x, z, y]`);
  if (!(w > 0) || !(thick > 0) || (out !== 1 && out !== -1)) fail(`${name}: a walkway needs a width, a thick and an out of 1 or -1`);
  const legs = pts.slice(1).map((b, i) => {
    const a = pts[i], len = Math.hypot(b[0] - a[0], b[1] - a[1]);
    if (!(len > 0.05)) fail(`${name}: a walkway's leg runs from one point to another`);
    return { a, b, len, dx: (b[0] - a[0]) / len, dz: (b[1] - a[1]) / len };
  });
  // How far past a bend each side's edge runs to meet the next leg's.
  const past = (p, q) => (w / 2) * Math.abs(Math.tan(Math.atan2(p.dx * q.dz - p.dz * q.dx, p.dx * q.dx + p.dz * q.dz) / 2));
  const items = [];
  legs.forEach((l, i) => {
    const before = i > 0 ? past(legs[i - 1], l) : 0, after = i + 1 < legs.length ? past(l, legs[i + 1]) : 0;
    const sloped = l.a[2] !== l.b[2];
    if (sloped && (before > 0.03 || after > 0.03)) fail(`${name}: a walkway bends only between level legs`);
    const [nx, nz] = [-l.dz * out, l.dx * out];
    const mid = (l.len + after - before) / 2, long = l.len + before + after;
    const at = (off) => [l.a[0] + l.dx * mid + nx * off, l.a[1] + l.dz * mid + nz * off];
    const angle = (Math.atan2(l.dz, l.dx) * 180) / Math.PI;
    const lo = Math.min(l.a[2], l.b[2]), ya = l.a[2], yb = l.b[2];
    if (sloped) {
      // The sweep's axis is across the way, so its s runs along it from `a`.
      const sweep = (off, half, profile) => ({
        sweep: [[l.a[0] + nx * off - l.dz * half, l.a[1] + nz * off + l.dx * half], [l.a[0] + nx * off + l.dz * half, l.a[1] + nz * off - l.dx * half]],
        y: 0, profile, look,
      });
      items.push(sweep(0, w / 2, [[0, ya - thick, ya], [l.len, yb - thick, yb]]));
      if (it.kerb) items.push(sweep(w / 2 - it.kerb[0] / 2, it.kerb[0] / 2, [[0, ya, ya + it.kerb[1]], [l.len, yb, yb + it.kerb[1]]]));
    } else {
      items.push({ turned: at(0), size: [long, w], angle, y: [ya - thick, ya], look });
      if (it.kerb) items.push({ turned: at(w / 2 - it.kerb[0] / 2), size: [long, it.kerb[0]], angle, y: [ya, ya + it.kerb[1]], look });
    }
    if (it.wall) items.push({ turned: at(-w / 2 - it.wall[0] / 2), size: [long, it.wall[0]], angle, y: [lo - thick, it.wall[1]], look });
  });
  return items;
}

/** A solid item of map.json as the compiler holds it (some become several). */
function readSolid(it, name, fail, terrain) {
  if (it.walkway) return walkwayItems(it, name, fail).flatMap((x) => readSolid(x, name, fail, terrain));
  const look = it.look || 'block';
  const curve = readCurve(it, name, look, fail);
  if (curve) return curve;
  const ys = (what) => {
    const y = it.y;
    if (!Array.isArray(y) || y.length !== 2 || !(y[0] < y[1])) fail(`${name}: ${what} needs y: [y0, y1], y0 < y1`);
    if (y[0] < 0 && !terrain) fail(`${name}: ${what} goes under the floor`);
    return y;
  };
  if (it.round) {
    if (!(it.r >= 0.1)) fail(`${name}: a round needs r of 0.1 m or more`);
    if (it.ground) {
      // Seated on the terrain once it is placed (`seatSolid`).
      if (!terrain) fail(`${name}: a round on the ground needs a terrain`);
      if (!(it.h > 0)) fail(`${name}: a round on the ground needs h, its height`);
      return [{ kind: 'round', x: it.round[0], z: it.round[1], r: it.r, ground: true, h: it.h, y0: 0, y1: it.h, look }];
    }
    const [y0, y1] = ys('a round');
    return [{ kind: 'round', x: it.round[0], z: it.round[1], r: it.r, y0, y1, look }];
  }
  if (it.turned) {
    const [y0, y1] = ys('a turned box');
    const [w, d] = it.size || fail(`${name}: a turned box needs size: [w, d]`);
    if (!(w >= 0.2 && d >= 0.2)) fail(`${name}: a turned box is 0.2 m or more each way`);
    return [{ kind: 'turned', x: it.turned[0], z: it.turned[1], hx: w / 2, hz: d / 2, angle: it.angle || 0, y0, y1, look }];
  }
  if (it.ramp) {
    const [x0, z0, x1, z1] = it.ramp;
    if (!(x0 < x1 && z0 < z1)) fail(`${name}: a ramp is [x0, z0, x1, z1], low to high`);
    const dir = DIRS.indexOf(it.up);
    if (dir < 0) fail(`${name}: a ramp's "up" is one of ${DIRS.join(', ')}`);
    const base = it.base ?? 0, low = it.from, high = it.to;
    if (typeof low !== 'number' || typeof high !== 'number' || !(high > low) || !(low >= base)) fail(`${name}: a ramp rises "from" (≥ base) "to" (higher)`);
    const run = dir < 2 ? x1 - x0 : z1 - z0;
    if ((high - low) / run > 1) fail(`${name}: a ramp steeper than 45°`);
    return [{ kind: 'ramp', rect: [x0, z0, x1, z1], dir, base, low, high, look }];
  }
  fail(`${name}: an item is a box [..], or a solid (see the header)`);
}

const f32 = (v) => Math.fround(v);

/** The mirror images a "mirror" item gets: [sx, sz, swap teams]. */
function images(mode) {
  if (!mode) return [];
  if (mode === 'x') return [[-1, 1, true]];
  if (mode === 'xz') return [[-1, 1, true], [1, -1, false], [-1, -1, true]];
  if (mode === 'turn') return [[-1, -1, true]];
  throw new Error(`mirror "${mode}": "x", "xz" or "turn"`);
}

/** What a map.json may say, and its `light`. */
const SAYS = ['id', 'name', 'by', 'community', 'practice', 'about', 'bounds', 'void', 'modes', 'mirror', 'prefabs', 'structures', 'spawns', 'pads', 'roam',
  'terrain', 'rocks', 'launchers', 'vehicles', 'flag', 'siege', 'callouts', 'light'];
const LIGHT_SAYS = ['ev100', 'sun', 'fill', 'lamps', 'floor', 'sea', 'sky'];

export function compile(spec, where = 'map.json') {
  const fail = (s) => { throw new Error(`${where}: ${s}`); };
  for (const [o, says, at] of [[spec, SAYS, ''], [spec.light || {}, LIGHT_SAYS, 'light.']]) {
    for (const k of Object.keys(o)) if (!says.includes(k)) fail(`${at}${k}: no such word here (${says.join(', ')})`);
  }
  if (!Number.isInteger(spec.id) || spec.id < 0 || spec.id > 254) fail('id: 0 to 254');
  if (typeof spec.name !== 'string' || !spec.name) fail('no name');
  // What the loading screen's font can draw, and short enough to stand on one line of a phone's.
  if (spec.by !== undefined && !(typeof spec.by === 'string' && /^[!-~]([ -~]{0,37}[!-~])?$/.test(spec.by))) fail('by: a name of 1 to 39 plain characters');
  // Said, never left to a default: a map that is not finished would go into public matches without a word.
  if (typeof spec.community !== 'boolean') fail('community: true (a private match picks it, no public one does) or false (public matches are played on it)');
  if (spec.community && !spec.by) fail('community: needs "by", whose map it is');
  for (const k of ['name', 'about']) if (/[\r\n\u2028\u2029]/.test(spec[k] ?? '')) fail(`${k}: one line`);
  const [bx0, bx1, bz0, bz1] = spec.bounds || fail('no bounds: [x0, x1, z0, z1]');
  if (!(bx0 < bx1 && bz0 < bz1)) fail('bounds: [x0, x1, z0, z1]');
  const inside = (x, z, what) => { if (!(x >= bx0 && x <= bx1 && z >= bz0 && z <= bz1)) fail(`${what} at ${x}, ${z} is out of bounds`); };
  if (spec.void !== undefined) {
    if (typeof spec.void !== 'number' || !Number.isFinite(spec.void)) fail('void: a height, m');
    if (!spec.terrain) fail('void: needs a terrain, dug under it where the edge is');
  }
  const mirrors = images(spec.mirror);
  // A look in a side's colour has its twin in the other's, by name.
  const swapLook = (l) => l.replace(/(?<![a-z])(red|blue)(?![a-z])/, (c) => (c === 'red' ? 'blue' : 'red'));

  const L0 = spec.light || {};
  const light = { ev100: L0.ev100 ?? 0, sun: L0.sun ?? 1, fill: L0.fill ?? 1, lamps: [], floor: 255, sea: null, sky: L0.sky ?? '' };
  if (L0.floor !== undefined) {
    if (!LOOKS.includes(L0.floor)) fail(`light.floor: no look "${L0.floor}"`);
    light.floor = LOOKS.indexOf(L0.floor);
  }
  if (L0.sea !== undefined) {
    if (typeof L0.sea !== 'number' || !Number.isFinite(L0.sea)) fail('light.sea: the water\'s height, m');
    light.sea = L0.sea;
  }
  if (L0.sky !== undefined && !SKIES.includes(L0.sky)) fail(`light.sky: no sky "${L0.sky}" (${SKIES.join(', ')})`);
  for (const [k, l] of (L0.lamps || []).entries()) {
    const what = `lamp ${k}`;
    if (!Array.isArray(l.at) || l.at.length !== 3) fail(`${what}: at is [x, z, y]`);
    const c = l.color || [1, 1, 1];
    if (!Array.isArray(c) || c.length !== 3 || c.some((v) => !(v >= 0 && v <= 1))) fail(`${what}: color is [r, g, b], 0 to 1`);
    if (!(l.lm > 0)) fail(`${what}: lm, its lumens, over 0`);
    const p = [l.at[0], l.at[2], l.at[1]];
    light.lamps.push({ p, c, lm: l.lm });
    if (l.mirror) for (const [sx, sz] of mirrors) light.lamps.push({ p: [p[0] * sx, p[1], p[2] * sz], c, lm: l.lm });
  }

  // The ground first: solids may stand on it and the rocks are seated on it.
  const terrain = spec.terrain ? heightfield(spec.terrain, [bx0, bx1, bz0, bz1], mirrors, light.sea, fail) : null;
  const groundAt = (x, z, what) => {
    const g = terrain ? terrain.ground(x, z) : null;
    if (g === null) fail(`${what} at ${x}, ${z} is off the terrain`);
    return g;
  };
  /** A placed solid marked `ground` stands on the terrain where it is. */
  const seatSolid = (s, name) => {
    if (!s.ground) return s;
    const y0 = groundAt(s.x, s.z, name);
    return { ...s, y0, y1: y0 + s.h };
  };

  const boxes = [];
  const solids = [];
  // Drawing only: boxes and solids the sim never sees (sim::map::Def::dress,
  // dress_solids).
  const dress = [];
  const dressSolids = [];
  for (const [k, s] of (spec.structures || []).entries()) {
    const name = s.name || `structure ${k}`;
    const list = s.prefab ? ((spec.prefabs || {})[s.prefab] || fail(`${name}: no prefab "${s.prefab}"`)) : (s.boxes || fail(`${name}: no boxes`));
    const at = s.at || [0, 0, 0], turn = s.turn || 0;
    const placed = [];
    const placedSolids = [];
    for (const b of list) {
      if (!Array.isArray(b)) {
        for (const sol of readSolid(b, name, fail, spec.terrain)) {
          const look = (s.tint && s.tint[sol.look]) || sol.look;
          if (!LOOKS.includes(look)) fail(`${name}: no look "${look}" (${LOOKS.join(', ')})`);
          placedSolids.push(placeSolid({ ...sol, look }, at, turn));
        }
        continue;
      }
      if (b.length < 6 || b.slice(0, 6).some((v) => typeof v !== 'number')) fail(`${name}: a box is [x0, y0, z0, x1, y1, z1, look]`);
      if (!(b[0] < b[3] && b[1] < b[4] && b[2] < b[5])) fail(`${name}: box ${JSON.stringify(b)} is empty or inside out`);
      if (b[1] < 0 && !spec.terrain) fail(`${name}: box ${JSON.stringify(b)} goes under the floor`);
      const look = (s.tint && s.tint[b[6]]) || b[6] || 'block';
      if (!LOOKS.includes(look)) fail(`${name}: no look "${look}" (${LOOKS.join(', ')})`);
      placed.push({ box: place(b, at, turn), look, dress: !!s.dress || look === 'vault' });
    }
    const into = (p) => (p.dress ? dress : boxes);
    for (const p of placed) into(p).push(p);
    const solidsOf = s.dress ? dressSolids : solids;
    solidsOf.push(...placedSolids.map((p) => seatSolid(p, name)));
    if (s.mirror) {
      if (!mirrors.length) fail(`${name}: "mirror" needs the map's "mirror"`);
      for (const [sx, sz, swap] of mirrors) {
        for (const p of placedSolids) solidsOf.push(seatSolid({ ...mirrorSolid(p, sx, sz), look: swap ? swapLook(p.look) : p.look }, name));
      }
      for (const [sx, sz, swap] of mirrors) {
        for (const p of placed) {
          const [x0, y0, z0, x1, y1, z1] = p.box;
          const xs = [x0 * sx, x1 * sx].sort((a, b) => a - b), zs = [z0 * sz, z1 * sz].sort((a, b) => a - b);
          into(p).push({ box: [xs[0], y0, zs[0], xs[1], y1, zs[1]], look: swap ? swapLook(p.look) : p.look, dress: p.dress });
        }
      }
    }
  }
  if (dress.length + dressSolids.length > MAX_BOXES) fail(`${dress.length + dressSolids.length} dressing pieces, at most ${MAX_BOXES}`);

  const point = (at, what) => {
    if (!Array.isArray(at) || at.length < 2 || at.some((v) => typeof v !== 'number')) fail(`${what}: "at" is [x, z] or [x, z, y]`);
    inside(at[0], at[1], what);
    return [at[0], at[2] ?? 0, at[1]];
  };
  const spawns = [];
  for (const [k, s] of (spec.spawns || []).entries()) {
    const what = `spawn ${k}`;
    const p = point(s.at, what);
    if (!(s.team in TEAMS)) fail(`${what}: team "red", "blue" or "any"`);
    const yaw = s.yaw ?? 0;
    spawns.push({ pos: p, yaw, team: s.team });
    if (s.mirror) {
      for (const [sx, sz, swap] of mirrors) {
        // Mirroring x turns a heading θ into 180 − θ; mirroring z into −θ.
        let y = yaw;
        if (sx < 0) y = 180 - y;
        if (sz < 0) y = -y;
        const team = swap && s.team !== 'any' ? (s.team === 'red' ? 'blue' : 'red') : s.team;
        spawns.push({ pos: [p[0] * sx, p[1], p[2] * sz], yaw: y, team });
      }
    }
  }
  if (!spawns.length) fail('no spawns');
  const pads = [];
  for (const [k, p] of (spec.pads || []).entries()) {
    const what = `pad ${k}`;
    const w = WEAPONS[p.weapon] || fail(`${what}: no weapon "${p.weapon}" (${Object.keys(WEAPONS).join(', ')})`);
    const at = point(p.at, what);
    const respawn = Math.round((p.respawn ?? 30) * 1000);
    if (!(respawn > 0)) fail(`${what}: respawn in seconds, over 0`);
    pads.push({ pos: at, arm: w, respawn });
    if (p.mirror) for (const [sx, sz] of mirrors) pads.push({ pos: [at[0] * sx, at[1], at[2] * sz], arm: w, respawn });
  }
  if (pads.length > MAX_PADS) fail(`${pads.length} pads, at most ${MAX_PADS}`);
  const roam = (spec.roam || []).map((r, k) => {
    if (!Array.isArray(r) || (r.length !== 2 && r.length !== 3) || r.some((v) => typeof v !== 'number')) fail(`roam ${k}: [x, z] or [x, z, y]`);
    inside(r[0], r[1], `roam ${k}`);
    return [r[0], r[1], r[2] ?? 0];
  });
  const launchers = [];
  // Both ends of every throw, for the rocks to keep clear of.
  const throwEnds = [];
  for (const [k, l] of (spec.launchers || []).entries()) {
    const what = `launcher ${k}`;
    const a = point(l.at, what), b = point(l.to, `${what}'s landing`);
    const T = l.time;
    if (!(T > 0)) fail(`${what}: "time" in seconds, over 0`);
    const [w, d] = l.size || [2, 2];
    // A landing given as [x, z] on a terrain map is seated on the ground there, each mirror image on its own.
    const seated = l.to.length === 2 && terrain;
    const one = (a, b) => {
      if (seated) {
        const g = terrain.ground(b[0], b[2]);
        if (g == null) fail(`${what}'s landing is off the terrain`);
        b = [b[0], g + LAUNCH_LAND_M, b[2]];
      }
      throwEnds.push([a[0], a[2]], [b[0], b[2]]);
      return {
        area: [a[0] - w / 2, a[1], a[2] - d / 2, a[0] + w / 2, a[1] + 0.5, a[2] + d / 2],
        // Lands on b after T: x and z at speed, y against gravity.
        vel: [(b[0] - a[0]) / T, (b[1] - a[1] + 0.5 * GRAVITY * T * T) / T, (b[2] - a[2]) / T],
      };
    };
    launchers.push(one(a, b));
    if (l.mirror) for (const [sx, sz] of mirrors) launchers.push(one([a[0] * sx, a[1], a[2] * sz], [b[0] * sx, b[1], b[2] * sz]));
  }
  if (launchers.length > MAX_LAUNCHERS) fail(`${launchers.length} launchers, at most ${MAX_LAUNCHERS}`);
  const vehicles = [];
  for (const [k, v] of (spec.vehicles || []).entries()) {
    const what = `vehicle ${k}`;
    const p = point(v.at, what);
    const yaw = v.yaw ?? 0;
    const respawn = Math.round((v.respawn ?? 30) * 1000);
    if (!(respawn > 0)) fail(`${what}: respawn in seconds, over 0`);
    // sim::vehicle's turret kinds.
    const turret = { undefined: 0, none: 0, minigun: 1 }[v.turret];
    if (turret === undefined) fail(`${what}: turret "${v.turret}" (none or minigun)`);
    // sim::vehicle's kinds.
    const kind = { undefined: 0, truck: 0, skimmer: 1, flier: 2 }[v.kind];
    if (kind === undefined) fail(`${what}: kind "${v.kind}" (truck, skimmer or flier)`);
    if (kind !== 0 && turret !== 0) fail(`${what}: only a truck carries a turret`);
    vehicles.push({ pos: p, yaw, respawn, turret, kind });
    if (v.mirror) {
      for (const [sx, sz] of mirrors) {
        let y = yaw;
        if (sx < 0) y = 180 - y;
        if (sz < 0) y = -y;
        vehicles.push({ pos: [p[0] * sx, p[1], p[2] * sz], yaw: y, respawn, turret, kind });
      }
    }
  }
  if (vehicles.length > MAX_VEHICLES) fail(`${vehicles.length} vehicles, at most ${MAX_VEHICLES}`);
  let flags = [];
  if (spec.flag !== undefined) {
    const p = point(spec.flag.at, 'flag');
    const im = mirrors.find(([, , swap]) => swap);
    if (!im) fail('flag: needs a "mirror" that swaps sides');
    flags = [p, [p[0] * im[0], p[1], p[2] * im[1]]];
  }
  let siege = [];
  if (spec.siege !== undefined) {
    const g = spec.siege.gens;
    if (!Array.isArray(g) || g.length !== SIEGE_GENS) fail(`siege: "gens" is ${SIEGE_GENS} points`);
    const im = mirrors.find(([, , swap]) => swap);
    if (!im) fail('siege: needs a "mirror" that swaps sides');
    const red = [...g.map((at, k) => point(at, `siege gen ${k}`)), point(spec.siege.core, 'siege core')];
    siege = [...red, ...red.map((p) => [p[0] * im[0], p[1], p[2] * im[1]])];
  }
  let modes = 0;
  if (spec.modes !== undefined) {
    if (!Array.isArray(spec.modes) || !spec.modes.length) fail(`modes: a list of ${Object.keys(ROTATIONS).join(', ')}`);
    for (const m of spec.modes) modes |= ROTATIONS[m] ?? fail(`modes: no rotation "${m}" (${Object.keys(ROTATIONS).join(', ')})`);
    if (modes & ROTATIONS.ctf && spec.flag === undefined) fail('modes: ctf needs a "flag"');
    if (modes & ROTATIONS.siege && spec.siege === undefined) fail('modes: siege needs a "siege"');
  }

  // The boulders, last: they keep clear of everything above.
  let rocks = 0;
  if (spec.rocks) {
    if (!terrain) fail('rocks need a terrain to stand on');
    const keep = { spawns, pads, roam, throwEnds, vehicles, boxes, solids };
    const planned = planRocks(spec.rocks, keep, terrain, light.sea, mirrors, [bx0, bx1, bz0, bz1], fail);
    for (const box of planned) boxes.push({ box, look: 'rock', dress: false });
    rocks = planned.length;
  }
  if (boxes.length + solids.length > MAX_BOXES) fail(`${boxes.length} boxes and ${solids.length} solids, at most ${MAX_BOXES} together`);
  // Profile solids are a table of their own, after the others in the sim.
  const profiles = solids.filter(isCurve), dressProfiles = dressSolids.filter(isCurve);
  return {
    id: spec.id, name: spec.name, by: spec.by ?? '', about: spec.about || '', community: spec.community, practice: !!spec.practice, modes, light, lo: [bx0, bz0], hi: [bx1, bz1],
    void: spec.void ?? null, boxes,
    solids: solids.filter((s) => !isCurve(s)), profiles, spawns, pads, roam, terrain, launchers, vehicles, flags, siege, dress,
    dressSolids: dressSolids.filter((s) => !isCurve(s)), dressProfiles, rocks,
  };
}

// ----------------------------------------------------------- terrain maths
// What the raster is made of. Only + − × ÷, Math.sqrt, floor, round, min,
// max, abs and 32-bit integer mixing: each is exact by the spec, so the
// heights are the same on every machine and `--check` holds. No Math.cos,
// sin, exp, pow or hypot (an engine's own, to the last bit). Every curve is
// C1: a gate is `fade`d, never a bare clamp, because the client shades the
// raster and a slope step in a 1-D curve draws a contour line across the
// whole map at that height (Gates' tests/contour.rs lesson).

/** Quintic fade t³(10 − 15t + 6t²): C² at 0 and 1. */
const fade = (t) => t * t * t * (t * (t * 6 - 15) + 10);
const clamp01 = (t) => (t < 0 ? 0 : t > 1 ? 1 : t);
/** 1 at t = 0, 0 from |t| = 1, flat at both. */
const bump = (t) => 1 - fade(Math.min(Math.abs(t), 1));
/** max(a, b), rounded off within k/2 where they meet. */
const smoothmax = (a, b, k) => 0.5 * (a + b + Math.sqrt((a - b) * (a - b) + k * k));
/** How softly the wading shelf meets the beach and the seabed (m): a C1 join, a hand's width either side. */
const SHELF_BLEND_M = 0.6;
/** A launcher's landing authored as [x, z] on a terrain map aims this far over the ground there, so the body lands a step before its mark rather than clipping into a rise. */
const LAUNCH_LAND_M = 0.5;
const dist = (dx, dz) => Math.sqrt(dx * dx + dz * dz);
/** 1 in the middle, 0 from r: a shape's falloff. */
const fall = (d, r) => (d >= r ? 0 : 1 - fade(d / r));
/** Whether (x, z) is inside the polygon (even-odd; an edge's own points
 * count as inside, so a vertex on the coast is the island's). */
function inPolygon(poly, x, z) {
  let inside = false;
  for (let i = 0, j = poly.length - 1; i < poly.length; j = i++) {
    const [ax, az] = poly[i], [bx, bz] = poly[j];
    if (segDist(ax, az, bx, bz, x, z) === 0) return true;
    if ((az > z) !== (bz > z) && x < ax + ((z - az) * (bx - ax)) / (bz - az)) inside = !inside;
  }
  return inside;
}
/** How far (x, z) is from the polygon's nearest edge. */
function polyDist(poly, x, z) {
  let d = Infinity;
  for (let i = 0, j = poly.length - 1; i < poly.length; j = i++) d = Math.min(d, segDist(poly[j][0], poly[j][1], poly[i][0], poly[i][1], x, z));
  return d;
}
/** How far (x, z) is from the segment a–b. */
function segDist(ax, az, bx, bz, x, z) {
  const vx = bx - ax, vz = bz - az, L = vx * vx + vz * vz;
  const u = L ? clamp01(((x - ax) * vx + (z - az) * vz) / L) : 0;
  return dist(x - (ax + u * vx), z - (az + u * vz));
}

/** A 32-bit hash of (ix, iz, key) to [0, 1): Gates' face.rs relief_hash. */
function hash01(ix, iz, key) {
  let h = (Math.imul(ix, 0x8da6b343) ^ Math.imul(iz, 0xd8163841) ^ Math.imul(key, 0xcb1ab31f)) >>> 0;
  h ^= h >>> 15;
  h = Math.imul(h, 0x2c1b3c6d) >>> 0;
  h ^= h >>> 12;
  h = Math.imul(h, 0x297a2d39) >>> 0;
  h ^= h >>> 15;
  return (h >>> 8) / 16777216;
}

/** Quintic-faded value noise in [0, 1) on a unit lattice (Gates' relief_noise). */
function vnoise(x, z, key) {
  const x0 = Math.floor(x), z0 = Math.floor(z);
  const u = fade(x - x0), v = fade(z - z0);
  const c00 = hash01(x0, z0, key), c10 = hash01(x0 + 1, z0, key);
  const c01 = hash01(x0, z0 + 1, key), c11 = hash01(x0 + 1, z0 + 1, key);
  const a = c00 + (c10 - c00) * u, b = c01 + (c11 - c01) * u;
  return a + (b - a) * v;
}

/** fBm of `vnoise`: lacunarity 2, gain ½, each octave its own channel; zero-mean, within −1..1. */
function fbm(x, z, key, freq, octaves) {
  let sum = 0, amp = 1, norm = 0, f = freq;
  for (let o = 0; o < octaves; o++) {
    sum += (vnoise(x * f, z * f, key + o) * 2 - 1) * amp;
    norm += amp;
    amp *= 0.5;
    f *= 2;
  }
  return sum / norm;
}

/** A field in [0, 1] that is 1 along the noise's crests, which meander as lines (Gates' face.rs ridged). */
function ridged(x, z, key) {
  const r = 1 - Math.abs(vnoise(x, z, key) * 2 - 1);
  return r * r;
}

/** A monotone cubic through `knots` [[x, y], ...]: Fritsch–Carlson tangents
 * inside (the secants' weighted harmonic mean, capped at 3× the smaller, which
 * keeps it monotone), zero at both ends so it meets a flat curve C1 on either
 * side (Gates' terrain.rs remap). Returns `at(x)`. */
function pchip(knots, fail, what) {
  const n = Array.isArray(knots) ? knots.length : 0;
  if (n < 2 || knots.some((k) => !Array.isArray(k) || k.length !== 2 || k.some((v) => typeof v !== 'number'))) fail(`${what}: two or more [x, y] knots`);
  const xs = knots.map((k) => k[0]), ys = knots.map((k) => k[1]);
  const h = [], d = [];
  for (let i = 0; i < n - 1; i++) {
    if (!(xs[i + 1] > xs[i])) fail(`${what}: knots in rising x`);
    h.push(xs[i + 1] - xs[i]);
    d.push((ys[i + 1] - ys[i]) / h[i]);
  }
  const m = new Array(n).fill(0);
  for (let i = 1; i < n - 1; i++) {
    if (d[i - 1] * d[i] > 0) {
      const w1 = 2 * h[i] + h[i - 1], w2 = h[i] + 2 * h[i - 1];
      let t = (w1 + w2) / (w1 / d[i - 1] + w2 / d[i]);
      const cap = 3 * Math.min(Math.abs(d[i - 1]), Math.abs(d[i]));
      if (Math.abs(t) > cap) t = cap * Math.sign(t);
      m[i] = t;
    }
  }
  return (x) => {
    if (x <= xs[0]) return ys[0];
    if (x >= xs[n - 1]) return ys[n - 1];
    let i = 0;
    while (i < n - 2 && x >= xs[i + 1]) i++;
    const u = (x - xs[i]) / h[i], u2 = u * u, u3 = u2 * u;
    // The Hermite basis written out.
    const h00 = 2 * u3 - 3 * u2 + 1, h10 = u3 - 2 * u2 + u, h01 = -2 * u3 + 3 * u2, h11 = u3 - u2;
    return h00 * ys[i] + h01 * ys[i + 1] + h[i] * (h10 * m[i] + h11 * m[i + 1]);
  };
}

/** A canyon around the shapes, from the terrain's `canyon` block: the
 * walls' scree, cliff and mesa by distance outside a floor whose width
 * wobbles, pockets and flares, warped so nothing runs straight; gullies
 * shifting the cliff line, crags on the mesa, strata benches on the cliff;
 * the +x end dropping under the sea with a beach terrace. After Gates'
 * terrain.rs (the fade'd gates, the PCHIP profile, `shore_terrace`) and
 * face.rs (the f³ − f beds, `ridged`). All of it in metres:
 *   seed      the noise's
 *   detail    { h, wave, octaves }: fBm over the whole floor, ±h at `wave` m
 *   warp      { m, wave, octaves }: the walls' coordinates moved by ±m
 *   floor     { half, wobble, wave, octaves }: the floor's half-width across
 *             z, ±wobble along x at `wave` m
 *   pockets   { w, half, at: [[x, side], ...] }: bays w deeper over ±half m
 *             around x on side −1 (−z) or +1 (+z)
 *   flare     { w, from, over }: the floor opening by w from x `from` over
 *             `over` m (the sea end)
 *   end       { x, blend }: the closed end's wall at x (the −x bound), its
 *             corner rounded over `blend`
 *   gullies   { m, wave, at, half }: the cliff line pushed back up to m along
 *             a ridged field at `wave` m, over the band ±half around `at`
 *   scree     { h, w }: the bank rising h over w m to the cliff's foot
 *   cliff     [[e, h], ...]: the cliff's profile, height by distance past the
 *             scree, a monotone cubic; starts at [0, scree.h]
 *   mesa      { rise, over }: over the cliff's top, rising `rise` more over
 *             `over` m
 *   crags     { h, wave, from, over }: a ridged relief on the mesa, h at
 *             `wave` m, fading in from `from` over `over` m past the cliff's
 *             foot
 *   strata    { h, bed, at, half }: benches every `bed` m up the cliff, ±h,
 *             over the band ±half around `at`
 *   sea       { drops: [[m, from, over], ...], walls: [from, over],
 *             terrace: [h, k, from, over] }: the +x end dropping by each m
 *             from x `from` over `over` m, the walls sinking from `walls[0]`
 *             over `walls[1]`, and the beach terrace: within h above the
 *             water (light.sea) the slope eases to k of itself, from x
 *             `from` over `over` m (the floor behind sits in the same band
 *             and keeps its authored shape) */
function canyon(c, sea, fail) {
  if (!c || typeof c !== 'object') fail('terrain: gen "canyon" needs a "canyon" block');
  if (typeof sea !== 'number') fail('canyon: needs light.sea, the water it ends in');
  const num = (o, k, what) => {
    const v = o?.[k];
    if (typeof v !== 'number' || !Number.isFinite(v)) fail(`canyon.${what}: a number`);
    return v;
  };
  const seed = num(c, 'seed', 'seed') | 0;
  const K = (n) => (Math.imul(seed, 0x9e3779b1) + n * 16) | 0;
  const [dH, dWave, dOct] = [num(c.detail, 'h', 'detail.h'), num(c.detail, 'wave', 'detail.wave'), c.detail.octaves ?? 2];
  const [wM, wWave, wOct] = [num(c.warp, 'm', 'warp.m'), num(c.warp, 'wave', 'warp.wave'), c.warp.octaves ?? 2];
  const [fHalf, fWobble, fWave, fOct] = [num(c.floor, 'half', 'floor.half'), num(c.floor, 'wobble', 'floor.wobble'), num(c.floor, 'wave', 'floor.wave'), c.floor.octaves ?? 2];
  const pockets = c.pockets?.at ?? [];
  if (!Array.isArray(pockets) || pockets.some((p) => !Array.isArray(p) || p.length !== 2 || typeof p[0] !== 'number' || ![-1, 1].includes(p[1]))) fail('canyon.pockets.at: [[x, -1 | 1], ...]');
  const [pW, pHalf] = pockets.length ? [num(c.pockets, 'w', 'pockets.w'), num(c.pockets, 'half', 'pockets.half')] : [0, 1];
  const [flW, flFrom, flOver] = [num(c.flare, 'w', 'flare.w'), num(c.flare, 'from', 'flare.from'), num(c.flare, 'over', 'flare.over')];
  const [endX, endBlend] = [num(c.end, 'x', 'end.x'), num(c.end, 'blend', 'end.blend')];
  const [gM, gWave, gAt, gHalf] = [num(c.gullies, 'm', 'gullies.m'), num(c.gullies, 'wave', 'gullies.wave'), num(c.gullies, 'at', 'gullies.at'), num(c.gullies, 'half', 'gullies.half')];
  const [screeH, screeW] = [num(c.scree, 'h', 'scree.h'), num(c.scree, 'w', 'scree.w')];
  const cliff = pchip(c.cliff, fail, 'canyon.cliff');
  const [cliffFoot, footH] = c.cliff[0], [cliffTop, topH] = c.cliff[c.cliff.length - 1];
  // The scree's flat top is the cliff's foot: continuous, and C1 with both
  // end tangents zero.
  if (cliffFoot !== 0 || footH !== screeH) fail('canyon.cliff: starts at [0, scree.h], where the scree ends');
  const [mRise, mOver] = [num(c.mesa, 'rise', 'mesa.rise'), num(c.mesa, 'over', 'mesa.over')];
  const [crH, crWave, crFrom, crOver] = [num(c.crags, 'h', 'crags.h'), num(c.crags, 'wave', 'crags.wave'), num(c.crags, 'from', 'crags.from'), num(c.crags, 'over', 'crags.over')];
  const [stH, bed, stAt, stHalf] = [num(c.strata, 'h', 'strata.h'), num(c.strata, 'bed', 'strata.bed'), num(c.strata, 'at', 'strata.at'), num(c.strata, 'half', 'strata.half')];
  const drops = c.sea?.drops;
  if (!Array.isArray(drops) || drops.some((d) => !Array.isArray(d) || d.length !== 3 || d.some((v) => typeof v !== 'number'))) fail('canyon.sea.drops: [[m, from, over], ...]');
  const walls = c.sea?.walls;
  if (!Array.isArray(walls) || walls.length !== 2 || walls.some((v) => typeof v !== 'number')) fail('canyon.sea.walls: [from, over]');
  const terr = c.sea?.terrace;
  if (!Array.isArray(terr) || terr.length !== 4 || !(terr[0] > 0) || !(terr[1] >= 0 && terr[1] <= 1) || typeof terr[2] !== 'number' || !(terr[3] > 0)) fail('canyon.sea.terrace: [h, k, from, over], k 0..1');
  const [tH, tK, tFrom, tOver] = terr;
  const shelf = c.sea?.shelf;
  if (!Array.isArray(shelf) || shelf.length !== 4 || !(shelf[0] > 0) || typeof shelf[1] !== 'number' || !(shelf[2] >= 0) || !(shelf[3] > 0)) fail('canyon.sea.shelf: [depth, to, drop, over]');
  const [shDepth, shTo, shDrop, shOver] = shelf;
  // Gates' shore_terrace: f(h) = h − C·H·u²(1−u)² over the band, identity
  // outside it, f(0) = 0, f'(0) = 1, slope k of itself at the berm, C =
  // (1 − k)·3√3.
  const tC = (1 - tK) * 3 * Math.sqrt(3);

  const detail = (x, z) => dH * fbm(x, z, K(1), 1 / dWave, dOct);
  const warp = (x, z) => [x + wM * fbm(x, z, K(2), 1 / wWave, wOct), z + wM * fbm(x, z, K(3), 1 / wWave, wOct)];
  /** The floor's half-width at xw on `side`. */
  const half = (xw, side) => {
    let W = fHalf + fWobble * fbm(xw / fWave, 0, K(4), 1, fOct);
    for (const [xp, s] of pockets) if (s === side) W += pW * bump((xw - xp) / pHalf);
    return W + flW * fade(clamp01((xw - flFrom) / flOver));
  };
  /** How far outside the floor (xw, zw) is: negative inside. */
  const outside = (xw, zw) => smoothmax(Math.abs(zw) - half(xw, zw < 0 ? -1 : 1), endX - xw, endBlend);
  /** The cliff line pushed back along the gullies. */
  const shifted = (xw, e) => e + gM * ridged(xw / gWave, 0, K(5)) * bump((e - gAt) / gHalf);
  /** The wall's height by distance past the scree's foot. */
  const profile = (e) => {
    if (e < -screeW) return 0;
    if (e < 0) return screeH * fade((e + screeW) / screeW);
    if (e < cliffTop) return cliff(e);
    return topH + mRise * fade(clamp01((e - cliffTop) / mOver));
  };
  const wall = (xw, zw, e) => {
    let h = profile(e) + crH * ridged(xw / crWave, zw / crWave, K(6)) * fade(clamp01((e - crFrom) / crOver));
    // Beds f³ − f: flat at each one's foot, sheer at its top, C1 across.
    const b = h / bed, p = 2 * (b - Math.floor(b)) - 1;
    return h + stH * (p * p * p - p) * bump((e - stAt) / stHalf);
  };
  const drop = (x) => {
    let d = 0;
    for (const [m, from, over] of drops) d += m * fade(clamp01((x - from) / over));
    return d;
  };
  const headland = (x) => 1 - fade(clamp01((x - walls[0]) / walls[1]));
  return {
    /** What the canyon adds to the floor at (x, z): the wall and the floor's detail, less the sea end's drop. */
    relief(x, z) {
      const [xw, zw] = warp(x, z);
      return wall(xw, zw, shifted(xw, outside(xw, zw))) * headland(x) - drop(x) + detail(x, z);
    },
    /** The beach: the finished height at x eased within the band over the water. */
    terrace(h, x) {
      const u = (h - sea) / tH;
      if (u <= 0 || u >= 1) return h;
      const a = u * (1 - u);
      return h - tC * tH * a * a * fade(clamp01((x - tFrom) / tOver));
    },
    /** The wading shelf: the seabed held to `depth` under the water as far as x `to` (the bound), falling `drop` m over `over` past it. */
    shelf(h, x) {
      return smoothmax(h, sea - shDepth - shDrop * fade(clamp01((x - shTo) / shOver)), SHELF_BLEND_M);
    },
    /** How far (x, z) stands outside the floor's edge (negative inside), as the walls see it. */
    outside(x, z) {
      const [xw, zw] = warp(x, z);
      return shifted(xw, outside(xw, zw));
    },
  };
}

/** A valley ringed by mountains, from the terrain's `alpine` block: a floor
 * inside a rounded outline, a scree bank and a cliff at its edge and peaks
 * behind, massifs standing in the valley and a frozen lake let into its
 * floor. The shapes are laid over all of it. The maths is the canyon's
 * (fade'd gates, a PCHIP profile, `ridged` crags). All of it in metres:
 *   seed      the noise's
 *   detail    { h, wave, octaves }: fBm over the floor, ±h at `wave` m (the
 *             wind's drifts)
 *   warp      { m, wave, octaves }: the rim's coordinates moved by ±m
 *   rim       { half: [a, b], round }: the cliff's foot, a rectangle of
 *             those half-extents with its corners rounded to `round`
 *   bays      [{ at: [x, z], r, w, mirror }]: the cliff's foot pushed back by
 *             up to w within r of a point (a cove), or forward with w < 0
 *             (a buttress)
 *   scree     { h, w }: the bank rising h over w m to the cliff's foot
 *   cliff     [[e, h], ...]: the wall's profile, height by distance past its
 *             foot, a monotone cubic; starts at [0, scree.h]
 *   slope     how much it goes on rising past the cliff's last knot, m a m
 *   peaks     { h, wave, from, over }: summits and saddles, ±h at `wave` m,
 *             fading in from `from` over `over` m past the foot
 *   crags     { h, wave, from, over, fine? }: a ridged relief on the
 *             faces; `fine` the share of it at 0.4 of the wave (0.35)
 *   ribs      { m, wave, from, over }?: buttresses and couloirs: the face
 *             read up to 2m further past its foot, broad buttresses
 *             standing out between narrow clefts `wave` m apart that keep
 *             the wall's own line,
 *             taken on from `from` over `over` m (more than 1.5 m, so the
 *             wall never dips; its foot and the floor do not move)
 *   massifs   [{ from: [x, z], to: [x, z], crest: [[u, y], ...],
 *             half: [[u, w], ...], flank?: [a, b], crags?: k, mirror }]: a
 *             ridge along a line, its crest's height and its half-width by
 *             distance u along it (monotone cubics), falling off across it:
 *             all the way from the crest, or with `flank` level out to a of
 *             the half-width, down by b of it and level again (a top to
 *             stand on, a face nobody climbs, a foot to drive round);
 *             `crags` scales the rim's crags onto its flanks
 *   lake      { box: [x0, z0, x1, z1], round, y, shore }: ice, flat at y
 *             inside the rounded rectangle, the floor easing down to it over
 *             `shore` m outside
 *   seam      with it, the noise is the same either side of x = 0 (read at
 *             |x|), dying away over `seam` m to the middle so no crease runs
 *             down it: a map mirrored in x whose two sides stand on the same
 *             ground. The lake's box then spans the middle evenly */
function alpine(a, mirrors, fail) {
  if (!a || typeof a !== 'object') fail('terrain: gen "alpine" needs an "alpine" block');
  const num = (o, k, what) => {
    const v = o?.[k];
    if (typeof v !== 'number' || !Number.isFinite(v)) fail(`alpine.${what}: a number`);
    return v;
  };
  const seed = num(a, 'seed', 'seed') | 0;
  const K = (n) => (Math.imul(seed, 0x9e3779b1) + n * 16) | 0;
  const [dH, dWave, dOct] = [num(a.detail, 'h', 'detail.h'), num(a.detail, 'wave', 'detail.wave'), a.detail.octaves ?? 2];
  const [wM, wWave, wOct] = [num(a.warp, 'm', 'warp.m'), num(a.warp, 'wave', 'warp.wave'), a.warp.octaves ?? 2];
  const rimHalf = a.rim?.half;
  if (!Array.isArray(rimHalf) || rimHalf.length !== 2 || rimHalf.some((v) => !(v > 0))) fail('alpine.rim.half: [a, b]');
  const rimRound = num(a.rim, 'round', 'rim.round');
  if (!(rimRound >= 0 && rimRound <= Math.min(rimHalf[0], rimHalf[1]))) fail('alpine.rim.round: 0 to the smaller half-extent');
  const images = (m) => [[1, 1]].concat(m ? mirrors.map(([sx, sz]) => [sx, sz]) : []);
  const bays = [];
  for (const [k, b] of (a.bays || []).entries()) {
    if (!Array.isArray(b.at) || b.at.length !== 2 || !(b.r > 0) || typeof b.w !== 'number') fail(`alpine.bays ${k}: { at: [x, z], r, w }`);
    for (const [sx, sz] of images(b.mirror)) bays.push([b.at[0] * sx, b.at[1] * sz, b.r, b.w]);
  }
  const [screeH, screeW] = [num(a.scree, 'h', 'scree.h'), num(a.scree, 'w', 'scree.w')];
  const cliff = pchip(a.cliff, fail, 'alpine.cliff');
  const [cliffFoot, footH] = a.cliff[0], [cliffTop, topH] = a.cliff[a.cliff.length - 1];
  if (cliffFoot !== 0 || footH !== screeH) fail('alpine.cliff: starts at [0, scree.h], where the scree ends');
  const slope = num(a, 'slope', 'slope');
  const [pkH, pkWave, pkFrom, pkOver] = [num(a.peaks, 'h', 'peaks.h'), num(a.peaks, 'wave', 'peaks.wave'), num(a.peaks, 'from', 'peaks.from'), num(a.peaks, 'over', 'peaks.over')];
  const [crH, crWave, crFrom, crOver] = [num(a.crags, 'h', 'crags.h'), num(a.crags, 'wave', 'crags.wave'), num(a.crags, 'from', 'crags.from'), num(a.crags, 'over', 'crags.over')];
  const crFine = a.crags.fine ?? 0.35;
  if (!(crFine >= 0 && crFine <= 1)) fail('alpine.crags.fine: 0 to 1');
  const rb = a.ribs;
  const [rbM, rbWave, rbFrom, rbOver] = rb ? [num(rb, 'm', 'ribs.m'), num(rb, 'wave', 'ribs.wave'), num(rb, 'from', 'ribs.from'), num(rb, 'over', 'ribs.over')] : [0, 1, 0, 1];
  // The wall must still rise all the way in: a rib taken on faster than a metre a metre would cut a trench at its foot.
  if (rb && !(rbM >= 0 && rbWave > 0 && rbFrom >= 0 && rbOver > 1.5 * rbM)) fail('alpine.ribs: m and from at least 0, wave over 0, over more than 1.5 m');
  const massifs = [];
  for (const [k, m] of (a.massifs || []).entries()) {
    const what = `alpine.massifs ${k}`;
    if (!Array.isArray(m.from) || !Array.isArray(m.to) || m.from.length !== 2 || m.to.length !== 2) fail(`${what}: from and to are [x, z]`);
    const crest = pchip(m.crest, fail, `${what}.crest`), half = pchip(m.half, fail, `${what}.half`);
    const flank = m.flank ?? [0, 1];
    if (!Array.isArray(flank) || flank.length !== 2 || !(flank[0] >= 0 && flank[0] < flank[1] && flank[1] <= 1)) fail(`${what}.flank: [a, b], 0 ≤ a < b ≤ 1`);
    for (const [sx, sz] of images(m.mirror)) {
      const [ax, az, bx, bz] = [m.from[0] * sx, m.from[1] * sz, m.to[0] * sx, m.to[1] * sz];
      const L = dist(bx - ax, bz - az);
      if (!(L > 0)) fail(`${what}: from and to are two places`);
      massifs.push({ ax, az, ux: (bx - ax) / L, uz: (bz - az) / L, L, crest, half, flank, crags: m.crags ?? 0 });
    }
  }
  let lake = null;
  if (a.lake) {
    const b = a.lake.box;
    if (!Array.isArray(b) || b.length !== 4 || !(b[0] < b[2] && b[1] < b[3])) fail('alpine.lake.box: [x0, z0, x1, z1]');
    const r = num(a.lake, 'round', 'lake.round');
    if (!(r >= 0 && 2 * r <= Math.min(b[2] - b[0], b[3] - b[1]))) fail('alpine.lake.round: 0 to half its smaller side');
    lake = { cx: (b[0] + b[2]) / 2, cz: (b[1] + b[3]) / 2, hx: (b[2] - b[0]) / 2 - r, hz: (b[3] - b[1]) / 2 - r, r, y: num(a.lake, 'y', 'lake.y'), shore: num(a.lake, 'shore', 'lake.shore') };
    if (!(lake.shore > 0)) fail('alpine.lake.shore: over 0');
  }
  /** How far (x, z) is outside a rounded rectangle about (cx, cz): negative inside. */
  const rounded = (x, z, cx, cz, hx, hz, r) => {
    const qx = Math.abs(x - cx) - hx, qz = Math.abs(z - cz) - hz;
    return dist(Math.max(qx, 0), Math.max(qz, 0)) + Math.min(Math.max(qx, qz), 0) - r;
  };
  const seam = a.seam;
  if (seam !== undefined && !(seam > 0)) fail('alpine.seam: over 0');
  /** Where the noise is read for x, and how much of it there is there. */
  const nx = (x) => (seam ? Math.abs(x) : x);
  const amp = (x) => (seam ? fade(clamp01(Math.abs(x) / seam)) : 1);
  const warp = (x, z) => {
    const k = amp(x), sx = seam && x < 0 ? -1 : 1;
    return [x + sx * k * wM * fbm(nx(x), z, K(2), 1 / wWave, wOct), z + k * wM * fbm(nx(x), z, K(3), 1 / wWave, wOct)];
  };
  /** How far past the cliff's foot (x, z) is: negative on the floor. */
  const past = (x, z) => {
    const [xw, zw] = warp(x, z);
    let e = rounded(xw, zw, 0, 0, rimHalf[0] - rimRound, rimHalf[1] - rimRound, rimRound);
    for (const [bx, bz, r, w] of bays) e -= w * fall(dist(x - bx, z - bz), r);
    return e;
  };
  // Two octaves, each turned off the lattice (a 3-4-5 turn, then its mirror): a ridged field on the axes draws streets.
  const crag = (x, z) => {
    const [xw0, zw] = warp(x, z);
    const xw = nx(xw0);
    const [ax, az] = [0.8 * xw - 0.6 * zw, 0.6 * xw + 0.8 * zw], [bx, bz] = [0.6 * xw + 0.8 * zw, 0.8 * xw - 0.6 * zw];
    const fine = crWave * 0.4;
    return amp(x) * crH * ((1 - crFine) * ridged(ax / crWave, az / crWave, K(6)) + crFine * ridged(bx / fine, bz / fine, K(8)));
  };
  // Ribs: the face read further in or further out along the wall, so buttresses stand out of it and couloirs are let into it.
  // The ridged field's sharp line is the couloir's (a cleft a gully lies in), its broad swell the buttress's.
  const rib = (x, z, e) => {
    if (!rbM) return 0;
    const [xw0, zw] = warp(x, z);
    const xw = nx(xw0);
    const [ax, az] = [0.6 * xw - 0.8 * zw, 0.8 * xw + 0.6 * zw];
    // Only ever out: a cleft keeps the wall's own line, so no rib lowers a rim that holds a flier in.
    return amp(x) * rbM * 2 * (1 - ridged(ax / rbWave, az / rbWave, K(9))) * fade(clamp01((e - rbFrom) / rbOver));
  };
  const wall = (x, z, e0) => {
    if (e0 < -screeW) return 0;
    if (e0 < 0) return screeH * fade((e0 + screeW) / screeW);
    const e = e0 + rib(x, z, e0);
    const h = e < cliffTop ? cliff(e) : topH + slope * (e - cliffTop);
    const [px, pz] = [0.8 * nx(x) + 0.6 * z, 0.8 * z - 0.6 * nx(x)];
    return h + crag(x, z) * fade(clamp01((e - crFrom) / crOver)) + amp(x) * pkH * fbm(px, pz, K(7), 1 / pkWave, 3) * fade(clamp01((e - pkFrom) / pkOver));
  };
  const massif = (x, z) => {
    let h = 0;
    for (const m of massifs) {
      const rx = x - m.ax, rz = z - m.az;
      const u = Math.min(Math.max(rx * m.ux + rz * m.uz, 0), m.L);
      const d = dist(rx - u * m.ux, rz - u * m.uz), w = m.half(u);
      if (d >= w) continue;
      const f = 1 - fade(clamp01((d / w - m.flank[0]) / (m.flank[1] - m.flank[0])));
      // Crags on its flanks, none on its crest or at its foot.
      h += m.crest(u) * f + m.crags * crag(x, z) * 4 * f * (1 - f);
    }
    return h;
  };
  const lakeOut = (x, z) => (lake ? rounded(x, z, lake.cx, lake.cz, lake.hx, lake.hz, lake.r) : Infinity);
  return {
    /** The ground before the shapes: the floor's drifts, the massifs and the rim, the lake let into them. */
    land(base, x, z) {
      const e = past(x, z);
      // The drifts die away up the scree: the wall is its own relief.
      const h = base + amp(x) * dH * fbm(nx(x), z, K(1), 1 / dWave, dOct) * (1 - fade(clamp01((e + screeW) / screeW))) + massif(x, z) + wall(x, z, e);
      const d = lakeOut(x, z);
      if (d >= lake?.shore || !lake) return h;
      return h + (lake.y - h) * (1 - fade(clamp01(d / lake.shore)));
    },
    /** How far (x, z) stands outside where a boulder may lie (negative inside): off the wall, off the ice and its shore. */
    outside(x, z) {
      return Math.max(past(x, z) + screeW * 0.5, lake ? lake.shore - lakeOut(x, z) : -Infinity);
    },
  };
}

/** A terrain block rasterised: vertex heights in 1/HEIGHT_Q m, a sampler
 * of them, and what the rocks planner keeps clear of. */
function heightfield(t, [bx0, bx1, bz0, bz1], mirrors, sea, fail) {
  const cell = t.cell ?? 2;
  if (![0.5, 1, 2, 4].includes(cell)) fail('terrain: cell is 0.5, 1, 2 or 4');
  let margin = t.margin ?? 4;
  if (typeof margin === 'number') margin = [margin, margin, margin, margin];
  if (!Array.isArray(margin) || margin.length !== 4 || margin.some((v) => !(v >= 0))) fail('terrain: margin is m, or [-x, +x, -z, +z] m');
  const [mx0, mx1, mz0, mz1] = margin;
  const x0 = Math.floor((bx0 - mx0) / cell) * cell, z0 = Math.floor((bz0 - mz0) / cell) * cell;
  const nx = Math.ceil((bx1 + mx1 - x0) / cell) + 1, nz = Math.ceil((bz1 + mz1 - z0) / cell) + 1;
  if (nx * nz > MAX_VERTICES || nx > 65535 || nz > 65535) fail(`terrain: ${nx} × ${nz} vertices, too many`);
  const shapes = [];
  const padsOf = [];
  // What the rocks keep clear of: the creeks (dips along a line) and the
  // bases' pads.
  const creeks = [];
  const padDiscs = [];
  const padRects = [];
  for (const [k, s] of (t.shapes || []).entries()) {
    const imgs = [[1, 1]].concat(s.mirror ? mirrors.map(([sx, sz]) => [sx, sz]) : []);
    for (const [sx, sz] of imgs) {
      if (s.hill) {
        const [cx, cz] = s.hill, r = s.r, h = s.h;
        if (!(r > 0) || typeof h !== 'number') fail(`terrain shape ${k}: a hill needs r > 0 and h`);
        shapes.push((x, z) => h * fall(dist(x - cx * sx, z - cz * sz), r));
      } else if (s.ridge) {
        const [[ax, az], [qx, qz]] = s.ridge, w = s.w, h = s.h;
        if (!(w > 0) || typeof h !== 'number') fail(`terrain shape ${k}: a ridge needs w > 0 and h`);
        const [x1, z1, x2, z2] = [ax * sx, az * sz, qx * sx, qz * sz];
        shapes.push((x, z) => h * fall(segDist(x1, z1, x2, z2, x, z), w));
        if (h < 0) creeks.push([x1, z1, x2, z2, w]);
      } else if (s.plateau) {
        const [p0, q0, p1, q1] = s.plateau, h = s.h, e = s.edge ?? 4;
        if (typeof h !== 'number' || !(e > 0)) fail(`terrain shape ${k}: a plateau needs h and edge > 0`);
        const [xa, xb] = [p0 * sx, p1 * sx].sort((a, b) => a - b), [za, zb] = [q0 * sz, q1 * sz].sort((a, b) => a - b);
        shapes.push((x, z) => h * fall(dist(Math.max(xa - x, 0, x - xb), Math.max(za - z, 0, z - zb)), e));
      } else if (s.outline) {
        const pts = s.outline, h = s.h, e = s.edge ?? 4;
        if (!Array.isArray(pts) || pts.length < 3 || pts.some((p) => !Array.isArray(p) || p.length !== 2 || p.some((v) => typeof v !== 'number')))
          fail(`terrain shape ${k}: an outline is three or more [x, z]`);
        if (typeof h !== 'number' || !(e > 0)) fail(`terrain shape ${k}: an outline needs h and edge > 0`);
        const poly = pts.map(([x, z]) => [x * sx, z * sz]);
        shapes.push((x, z) => (inPolygon(poly, x, z) ? h : h * fall(polyDist(poly, x, z), e)));
      } else if (s.pad) {
        const [cx, cz] = s.pad, r = s.r, h = s.h, blend = s.blend;
        if (!(r > 0) || typeof h !== 'number' || !(blend > 0)) fail(`terrain shape ${k}: a pad needs r > 0, h and blend > 0`);
        const [px, pz] = [cx * sx, cz * sz];
        padsOf.push((x, z, raw) => {
          const d = dist(x - px, z - pz);
          if (d >= r + blend) return raw;
          return raw + (h - raw) * (1 - fade(clamp01((d - r) / blend)));
        });
        padDiscs.push([px, pz, r + blend]);
      } else if (s.level) {
        const [p0, q0, p1, q1] = s.level, h = s.h;
        // One blend all round, or one a side as written ([-x, +x, -z, +z]), swapped with the mirror.
        const bl = typeof s.blend === 'number' ? [s.blend, s.blend, s.blend, s.blend] : s.blend;
        if (!(p0 < p1 && q0 < q1) || typeof h !== 'number' || !Array.isArray(bl) || bl.length !== 4 || bl.some((v) => !(v > 0)))
          fail(`terrain shape ${k}: a level needs [x0, z0, x1, z1], h and blend > 0 (or [-x, +x, -z, +z])`);
        const [xa, xb] = [p0 * sx, p1 * sx].sort((a, b) => a - b), [za, zb] = [q0 * sz, q1 * sz].sort((a, b) => a - b);
        const [bxa, bxb] = sx < 0 ? [bl[1], bl[0]] : [bl[0], bl[1]], [bza, bzb] = sz < 0 ? [bl[3], bl[2]] : [bl[2], bl[3]];
        padsOf.push((x, z, raw) => {
          // Each side's reach in its own blend: 1 where that side's ends.
          const d = dist(Math.max((xa - x) / bxa, 0, (x - xb) / bxb), Math.max((za - z) / bza, 0, (z - zb) / bzb));
          if (d >= 1) return raw;
          return raw + (h - raw) * (1 - fade(d));
        });
        padRects.push([xa - bxa, za - bza, xb + bxb, zb + bzb]);
      } else fail(`terrain shape ${k}: a hill, a ridge, a plateau, an outline, a pad or a level`);
    }
  }
  let gen = null;
  if (t.gen !== undefined) {
    if (t.gen === 'canyon') gen = canyon(t.canyon, sea, fail);
    else if (t.gen === 'alpine') gen = alpine(t.alpine, mirrors, fail);
    else fail(`terrain: gen "${t.gen}": "canyon", "alpine" or none`);
  }
  const base = t.base ?? 0;
  const heights = [];
  for (let j = 0; j < nz; j++) {
    for (let i = 0; i < nx; i++) {
      const x = x0 + i * cell, z = z0 + j * cell;
      let h;
      // The mountains first, the shapes laid over them (an islet stands on the ice).
      if (gen && gen.land) h = shapes.reduce((a, f) => a + f(x, z), gen.land(base, x, z));
      else {
        h = shapes.reduce((a, f) => a + f(x, z), base);
        if (gen) h = gen.shelf(gen.terrace(h + gen.relief(x, z), x), x);
      }
      for (const p of padsOf) h = p(x, z, h);
      const q = Math.round(h * HEIGHT_Q);
      if (q < -32768 || q > 32767) fail(`terrain: ${h} m at ${x}, ${z} is out of range`);
      heights.push(q);
    }
  }
  /** The ground at (x, z) as the sim's Terrain::height samples it (each cell
   * two triangles split from its low corner), or null off the raster. */
  const ground = (x, z) => {
    const u = (x - x0) / cell, v = (z - z0) / cell;
    if (!(u >= 0 && v >= 0 && u <= nx - 1 && v <= nz - 1)) return null;
    const i = Math.min(Math.floor(u), nx - 2), j = Math.min(Math.floor(v), nz - 2);
    const fu = u - i, fv = v - j;
    const h = (a, b) => heights[b * nx + a] / HEIGHT_Q;
    const h00 = h(i, j), h10 = h(i + 1, j), h01 = h(i, j + 1), h11 = h(i + 1, j + 1);
    return fu >= fv ? h00 + (h10 - h00) * fu + (h11 - h10) * fv : h00 + (h11 - h01) * fu + (h01 - h00) * fv;
  };
  return { cell, x0, z0, nx, nz, heights, ground, gen, creeks, padDiscs, padRects };
}

// ------------------------------------------------------------ the boulders

/** Boulder formations planned from a seed and seated on the terrain, as
 * axis-aligned rock boxes: Gates' sim-core/src/boulder.rs (MIT) at a
 * fraction of its island's sizes. One formation a cell at most (an outcrop
 * of slabs strung along a line with a cap or two, a tor stacking up with a
 * fallen block at its foot, or a pile), and lone strays; a block's top
 * stands its height over the ground at its middle and 0.4 of it over every
 * corner, its bottom is buried under the lowest. Planned where the map's
 * mirror puts its first image, then mirrored, each image seated on its own
 * ground; a block too near anything the game needs clear (spawns, pads, a
 * launcher's ends, roam points, vehicles, the bases' pads, the creeks, the
 * trees, the structures) is dropped, and with it its formation if it was
 * the first. The `rocks` block, metres:
 *   seed      the planner's
 *   cell      the planning grid (40); inset: how far inside a cell an
 *             anchor keeps (8)
 *   x         [x0, x1]: where anchors may lie (the first image's half)
 *   floor     how far inside the floor's edge a block stays (4)
 *   density   the share of cells that grow a formation (0.6); strays: the
 *             share of stray candidates (four a cell) kept (0.25)
 *   big       a formation's biggest half-extent (6); body: how far from its
 *             anchor a formation reaches (16)
 *   stray     [lo, hi]: a stray's half-extent (quadratic skew small); strayMinH
 *   slope     the steepest ground a block seats on, rise over run (0.5)
 *   clear     { spawn, pad, launcher, roam, vehicle, tree, box, creek, base }:
 *             the gap kept to each, beyond the block's own radius
 *   max       the most boxes, all images together (60) */
function planRocks(rk, keep, t, sea, mirrors, [bx0, bx1, bz0, bz1], fail) {
  const num = (k, d) => {
    const v = rk[k] ?? d;
    if (typeof v !== 'number' || !Number.isFinite(v)) fail(`rocks.${k}: a number`);
    return v;
  };
  const seed = num('seed', 1) | 0;
  const cell = num('cell', 40), inset = num('inset', 8);
  const [rx0, rx1] = rk.x ?? [bx0, bx1];
  if (!(rx0 < rx1)) fail('rocks.x: [x0, x1]');
  const floorIn = num('floor', 4);
  const density = num('density', 0.6), strayDensity = num('strays', 0.25);
  const big = num('big', 6), body = num('body', 16);
  const [strayLo, strayHi] = rk.stray ?? [1.2, 2.4];
  if (!(strayLo > 0 && strayHi >= strayLo)) fail('rocks.stray: [lo, hi] half-extents');
  const strayMinH = num('strayMinH', 1.4);
  const maxSlope = num('slope', 0.5);
  const max = num('max', 60);
  const clr = { spawn: 5, pad: 4, launcher: 6, roam: 3, vehicle: 7, tree: 2, box: 2, creek: 3, base: 0, ...(rk.clear || {}) };
  /** The smallest half-extent a block keeps; the most blocks a formation holds. */
  const HALF_FLOOR = 0.5, BLOCKS = 8;
  const STRAY_INSET = 3;
  const K = (n) => (Math.imul(seed, 0x85ebca6b) + n) | 0;
  /** The eight compass directions, unit length (no trig: √½ is a constant). */
  const DIRS8 = [[1, 0], [Math.SQRT1_2, Math.SQRT1_2], [0, 1], [-Math.SQRT1_2, Math.SQRT1_2], [-1, 0], [-Math.SQRT1_2, -Math.SQRT1_2], [0, -1], [Math.SQRT1_2, -Math.SQRT1_2]];
  /** A cell's stream of uniform draws, one hash each, channel after channel. */
  const draw = (bx, bz, ch0) => {
    let ch = ch0;
    const unit = () => hash01(bx, bz, K(ch++));
    return { unit, range: (lo, hi) => lo + (hi - lo) * unit() };
  };
  const radius = (b) => dist(b.hx, b.hz);
  /** A block: its middle, half-extents (x, z), planned height, what it rests on (−1: the ground). */
  const block = (x, z, hx, hz, hgt, on) => ({ x, z, hx, hz, hgt, on });
  /** Half-extents along and across an axis, turned by `q` quarter turns. */
  const turned = (q, along, across) => (q & 1 ? [across, along] : [along, across]);
  const push = (f, b, ax, az) => {
    if (b.hx < HALF_FLOOR || b.hz < HALF_FLOOR || f.length >= BLOCKS) return -1;
    if (dist(b.x - ax, b.z - az) + radius(b) > body) return -1;
    f.push(b);
    return f.length - 1;
  };
  const stackOn = (f, d, parent, lo, hi, ax, az) => {
    const p = f[parent];
    const hx = p.hx * d.range(lo, hi), hz = p.hz * d.range(lo, hi);
    const x = p.x + d.range(-0.3, 0.3) * p.hx, z = p.z + d.range(-0.3, 0.3) * p.hz;
    const hgt = Math.min(hx, hz) * d.range(0.9, 1.6);
    return push(f, block(x, z, hx, hz, hgt, parent), ax, az);
  };
  /** Slabs strung out along an axis, biggest in the middle, overlapping, a smaller one or two on top. */
  const outcrop = (f, d, ax, az, big, q) => {
    const n = 2 + Math.floor(d.unit() * 3);
    const half = [];
    for (let k = 0; k < n; k++) {
      const mid = 1 - Math.abs(k - (n - 1) * 0.5) / n;
      half.push(big * d.range(0.5, 0.75) * (0.55 + 0.45 * mid));
    }
    const [cx, cz] = [[1, 0], [0, 1], [-1, 0], [0, -1]][q & 3];
    const [px, pz] = [-cz, cx];
    let along = -half.reduce((a, v) => a + v, 0) * 1.6 * 0.5;
    let main = -1, widest = 0;
    for (const hx of half) {
      along += hx * 0.8;
      const hz = hx * d.range(0.45, 0.8);
      const lat = d.range(-0.35, 0.35) * hz;
      const [ex, ez] = turned(q, hx, hz);
      const hgt = hz * d.range(0.8, 1.5);
      const i = push(f, block(ax + cx * along + px * lat, az + cz * along + pz * lat, ex, ez, hgt, -1), ax, az);
      if (i >= 0 && hx > widest) {
        widest = hx;
        main = i;
      }
      along += hx * 0.8;
    }
    if (main >= 0) {
      const tops = Math.floor(d.unit() * 3);
      for (let k = 0; k < tops; k++) stackOn(f, d, main, 0.3, 0.55, ax, az);
    }
  };
  /** A stack of shrinking blocks on a broad base, with a fallen block or two at its foot. */
  const tor = (f, d, ax, az, big, q) => {
    const hx = big * d.range(0.35, 0.55), hz = hx * d.range(0.7, 1.0);
    const hgt = hx * d.range(0.8, 1.4);
    const [ex, ez] = turned(q, hx, hz);
    let top = push(f, block(ax, az, ex, ez, hgt, -1), ax, az);
    if (top < 0) return;
    const tiers = 1 + Math.floor(d.unit() * 3);
    for (let k = 0; k < tiers; k++) {
      const i = stackOn(f, d, top, 0.6, 0.85, ax, az);
      if (i < 0) break;
      top = i;
    }
    const fallen = Math.floor(d.unit() * 3);
    for (let k = 0; k < fallen; k++) {
      const [dx, dz] = DIRS8[Math.floor(d.unit() * 8)];
      const r = Math.max(hx, hz) * d.range(1.2, 1.8);
      const fx = hx * d.range(0.25, 0.45);
      const [fex, fez] = turned(Math.floor(d.unit() * 4), fx, fx * d.range(0.6, 1.0));
      push(f, block(ax + dx * r, az + dz * r, fex, fez, fx * d.range(0.8, 1.3), -1), ax, az);
    }
  };
  /** A tumble of middling blocks, a few resting on the others. */
  const pile = (f, d, ax, az, big) => {
    const n = 4 + Math.floor(d.unit() * 4);
    const spread = big * 0.9;
    for (let k = 0; k < n; k++) {
      if (f.length > 0 && d.unit() < 0.3) {
        const on = Math.floor(d.unit() * f.length);
        if (f[on].on < 0) {
          stackOn(f, d, on, 0.4, 0.7, ax, az);
          continue;
        }
      }
      const [dx, dz] = DIRS8[Math.floor(d.unit() * 8)];
      const r = spread * Math.sqrt(d.unit());
      const hx = big * d.range(0.2, 0.42);
      const [ex, ez] = turned(Math.floor(d.unit() * 4), hx, hx * d.range(0.6, 1.0));
      push(f, block(ax + dx * r, az + dz * r, ex, ez, hx * d.range(0.8, 1.4), -1), ax, az);
    }
  };
  /** A cell's formation, from its hash alone: its roll against the density, and the blocks. */
  const plan = (bx, bz) => {
    const d = draw(bx, bz, 0);
    const roll = d.unit();
    const span = cell - 2 * inset;
    const ax = bx * cell + inset + d.unit() * span, az = bz * cell + inset + d.unit() * span;
    // Size skewed small: most formations are house-sized, a few are hills.
    const t = d.unit();
    const size = big * (0.3 + 0.7 * t * Math.sqrt(t));
    const shape = d.unit();
    const q = Math.floor(d.unit() * 4);
    const f = [];
    if (shape < 0.55) outcrop(f, d, ax, az, size, q);
    else if (shape < 0.85) tor(f, d, ax, az, size, q);
    else pile(f, d, ax, az, size);
    return { roll, ax, f };
  };

  // Every image of the map's mirror: a block is kept only where all of them
  // are, so both halves match.
  const imgs = [[1, 1]].concat(mirrors.map(([sx, sz]) => [sx, sz]));
  const perImage = Math.floor(max / imgs.length);
  const boxDist = (b, x, z) => dist(Math.max(b[0] - x, 0, x - b[3]), Math.max(b[2] - z, 0, z - b[5]));
  /** Whether a block at (x, z) of plan radius r keeps clear of everything the game needs. */
  const clear = (x, z, r) => {
    const near = (px, pz, gap) => dist(x - px, z - pz) < r + gap;
    if (keep.spawns.some((s) => near(s.pos[0], s.pos[2], clr.spawn))) return false;
    if (keep.pads.some((p) => near(p.pos[0], p.pos[2], clr.pad))) return false;
    if (keep.throwEnds.some(([px, pz]) => near(px, pz, clr.launcher))) return false;
    if (keep.roam.some(([px, pz]) => near(px, pz, clr.roam))) return false;
    if (keep.vehicles.some((v) => near(v.pos[0], v.pos[2], clr.vehicle))) return false;
    if (keep.boxes.some((b) => boxDist(b.box, x, z) < r + clr.box)) return false;
    if (keep.solids.some((s) => (s.kind === 'ramp' ? boxDist([s.rect[0], 0, s.rect[1], s.rect[2], 0, s.rect[3]], x, z) < r + clr.tree : near(s.x, s.z, (s.r ?? Math.max(s.hx, s.hz)) + clr.tree)))) return false;
    if (t.padDiscs.some(([px, pz, pr]) => near(px, pz, pr + clr.base))) return false;
    if (t.padRects.some((b) => boxDist([b[0], 0, b[1], b[2], 0, b[3]], x, z) < r + clr.base)) return false;
    if (t.creeks.some(([ax, az, qx, qz, w]) => segDist(ax, az, qx, qz, x, z) < r + w + clr.creek)) return false;
    return true;
  };
  /** Seat a ground block of this footprint at (x, z): its box's y0 and y1, or null where it can't stand. */
  const seat = (x, z, hx, hz, hgt) => {
    if (!(x >= bx0 && x <= bx1 && z >= bz0 && z <= bz1)) return null;
    if (t.gen && t.gen.outside(x, z) >= -floorIn) return null;
    const g = (px, pz) => t.ground(px, pz);
    const gc = g(x, z);
    if (gc === null) return null;
    const gxp = g(x + 1, z), gxm = g(x - 1, z), gzp = g(x, z + 1), gzm = g(x, z - 1);
    if (gxp === null || gxm === null || gzp === null || gzm === null) return null;
    if (dist((gxp - gxm) * 0.5, (gzp - gzm) * 0.5) > maxSlope) return null;
    let lo = gc, y1 = gc + hgt;
    for (const [cx, cz] of [[hx, hz], [hx, -hz], [-hx, hz], [-hx, -hz]]) {
      const gk = g(x + cx, z + cz);
      if (gk === null) return null;
      lo = Math.min(lo, gk);
      y1 = Math.max(y1, gk + hgt * 0.4);
    }
    if (sea !== null && lo < sea + 1) return null;
    return [lo - (0.5 + hgt * 0.3), y1];
  };
  /** A block's images, seated: null if any image fails. */
  const settle = (b, parents) => {
    const out = [];
    for (const [k, [sx, sz]] of imgs.entries()) {
      const x = b.x * sx, z = b.z * sz;
      if (k === 0) {
        if (x < rx0 || x > rx1) return null;
        // Its images must not meet it across the mirror.
        for (const [mx, mz] of mirrors) {
          if (mx < 0 && x + b.hx > -0.5) return null;
          if (mz < 0 && z + b.hz > -0.5) return null;
        }
      }
      if (!clear(x, z, radius(b))) return null;
      let ys;
      if (parents) {
        const p = parents[k];
        ys = [p.y1 - 0.3, p.y1 + b.hgt];
      } else {
        ys = seat(x, z, b.hx, b.hz, b.hgt);
        if (!ys) return null;
      }
      out.push({ x, z, hx: b.hx, hz: b.hz, y0: ys[0], y1: ys[1] });
    }
    return out;
  };

  const kept = imgs.map(() => []);
  const cx0 = Math.floor(rx0 / cell), cx1 = Math.ceil(rx1 / cell) - 1;
  const cz0 = Math.floor(bz0 / cell), cz1 = Math.ceil(bz1 / cell) - 1;
  // The formations, cell by cell.
  for (let bz = cz0; bz <= cz1; bz++) {
    for (let bx = cx0; bx <= cx1; bx++) {
      const { roll, f } = plan(bx, bz);
      if (roll >= density || !f.length) continue;
      const got = [];
      const by = new Map();
      for (const [i, b] of f.entries()) {
        let parents = null;
        if (b.on >= 0) {
          parents = by.get(b.on);
          if (!parents) continue;
        }
        const s = settle(b, parents);
        if (!s) {
          // A first block that can't stand takes its formation with it.
          if (i === 0) {
            got.length = 0;
            break;
          }
          continue;
        }
        by.set(i, s);
        got.push(s);
      }
      if (!got.length || kept[0].length + got.length > perImage) continue;
      for (const s of got) for (const [k, img] of s.entries()) kept[k].push(img);
    }
  }
  // The strays: four candidates a cell, kept apart from every block.
  for (let bz = cz0; bz <= cz1; bz++) {
    for (let bx = cx0; bx <= cx1; bx++) {
      const d = draw(bx, bz, 1000);
      const span = cell - 2 * STRAY_INSET;
      for (let k = 0; k < 4; k++) {
        const roll = d.unit();
        const x = bx * cell + STRAY_INSET + d.unit() * span, z = bz * cell + STRAY_INSET + d.unit() * span;
        // Skewed small: most are a car, a few are a cottage.
        const u = d.unit();
        const hx = strayLo + (strayHi - strayLo) * u * u;
        const hz = hx * d.range(0.65, 1.0);
        const hgt = Math.max(hz * d.range(1.0, 1.5), strayMinH);
        const [ex, ez] = turned(Math.floor(d.unit() * 4), hx, hz);
        if (roll >= strayDensity || kept[0].length >= perImage) continue;
        const b = block(x, z, ex, ez, hgt, -1);
        if (kept[0].some((o) => dist(o.x - x, o.z - z) < radius(o) + radius(b))) continue;
        const s = settle(b, null);
        if (!s) continue;
        for (const [k, img] of s.entries()) kept[k].push(img);
      }
    }
  }
  const out = [];
  for (const list of kept) for (const b of list) out.push([b.x - b.hx, b.y0, b.z - b.hz, b.x + b.hx, b.y1, b.z + b.hz]);
  return out;
}

// ---------------------------------------------------------------- Rust out

/** The shortest decimal that is this f32, as a Rust f32 literal. */
const lit = (v) => {
  const x = f32(v);
  if (Object.is(x, -0)) return '-0.0';
  let s = String(x);
  for (let p = 1; p <= 9; p++) {
    const t = String(Number(x.toPrecision(p)));
    if (f32(Number(t)) === x) { s = t; break; }
  }
  return /[.e]/.test(s) ? s : `${s}.0`;
};
const yawU16 = (deg) => ((Math.round((deg / 360) * 65536) % 65536) + 65536) % 65536;

/** A solid as sim::solid::Solid::from_def reads it: kind, then 8 numbers. */
function solidRow(s) {
  let k, n;
  if (s.kind === 'round') [k, n] = [0, [s.x, s.z, s.r, 0, 0, 0, s.y0, s.y1]];
  else if (s.kind === 'turned') {
    const r = (s.angle * Math.PI) / 180;
    // Quarter turns exactly: no 6e-17 for a cosine that is 0.
    const snap = (v) => (Math.abs(v) < 1e-9 ? 0 : Math.abs(Math.abs(v) - 1) < 1e-9 ? Math.sign(v) : v);
    [k, n] = [1, [s.x, s.z, s.hx, s.hz, snap(Math.cos(r)), snap(Math.sin(r)), s.y0, s.y1]];
  } else [k, n] = [2, [...s.rect, s.dir, s.base, s.low, s.high]];
  return `${k}, [${n.map(lit).join(', ')}]`;
}

export function rust(m, src) {
  const L = [];
  L.push(`//! ${m.name}${m.about ? `: ${m.about}` : ''}`);
  L.push(`//!`);
  L.push(`//! Generated from \`${src}\` by \`tools/maps/compile.mjs\`: edit the JSON,`);
  L.push(`//! then run it. CI fails if this file is not what the JSON compiles to.`);
  L.push('');
  // In rustfmt's order, so `cargo fmt` leaves the file as written.
  L.push('use super::Def;');
  L.push('#[allow(unused_imports)]');
  L.push('use crate::arms::*;');
  L.push('#[allow(unused_imports)]');
  L.push('use crate::terrain::TerrainDef;');
  L.push('');
  L.push('#[rustfmt::skip]');
  L.push('pub const DEF: Def = Def {');
  L.push(`    id: ${m.id},`);
  L.push(`    name: ${JSON.stringify(m.name)},`);
  L.push(`    by: ${JSON.stringify(m.by)},`);
  L.push(`    community: ${m.community},`);
  L.push(`    practice: ${m.practice},`);
  L.push(`    modes: ${m.modes},`);
  L.push(`    lo: (${lit(m.lo[0])}, ${lit(m.lo[1])}),`);
  L.push(`    hi: (${lit(m.hi[0])}, ${lit(m.hi[1])}),`);
  L.push(`    void: ${m.void === null ? 'f32::NEG_INFINITY' : lit(m.void)},`);
  L.push('    boxes: &[');
  for (const b of m.boxes) L.push(`        [${b.box.map(lit).join(', ')}],`);
  L.push('    ],');
  L.push(`    looks: &[${m.boxes.map((b) => LOOKS.indexOf(b.look)).join(', ')}],`);
  L.push('    spawns: &[');
  for (const s of m.spawns) L.push(`        ([${s.pos.map(lit).join(', ')}], ${yawU16(s.yaw)}, ${TEAMS[s.team]}),`);
  L.push('    ],');
  L.push('    pads: &[');
  for (const p of m.pads) L.push(`        ([${p.pos.map(lit).join(', ')}], ${p.arm}, ${p.respawn}),`);
  L.push('    ],');
  L.push(`    roam: &[${m.roam.map((r) => `[${[r[0], r[2], r[1]].map(lit).join(', ')}]`).join(', ')}],`);
  if (m.terrain) {
    const t = m.terrain;
    L.push('    terrain: Some(TerrainDef {');
    L.push(`        cell: ${lit(t.cell)},`);
    L.push(`        x0: ${lit(t.x0)},`);
    L.push(`        z0: ${lit(t.z0)},`);
    L.push(`        nx: ${t.nx},`);
    L.push(`        nz: ${t.nz},`);
    L.push('        heights: &[');
    for (let j = 0; j < t.nz; j++) L.push(`            ${t.heights.slice(j * t.nx, (j + 1) * t.nx).join(', ')},`);
    L.push('        ],');
    L.push('    }),');
  } else {
    L.push('    terrain: None,');
  }
  L.push('    launchers: &[');
  for (const l of m.launchers) L.push(`        ([${l.area.map(lit).join(', ')}], [${l.vel.map(lit).join(', ')}]),`);
  L.push('    ],');
  L.push('    vehicles: &[');
  for (const v of m.vehicles) L.push(`        ([${v.pos.map(lit).join(', ')}], ${yawU16(v.yaw)}, ${v.respawn}, ${v.turret}, ${v.kind}),`);
  L.push('    ],');
  L.push('    solids: &[');
  for (const s of m.solids) L.push(`        (${solidRow(s)}),`);
  L.push('    ],');
  L.push(`    solid_looks: &[${m.solids.map((s) => LOOKS.indexOf(s.look)).join(', ')}],`);
  L.push('    dress: &[');
  for (const b of m.dress) L.push(`        ([${b.box.map(lit).join(', ')}], ${LOOKS.indexOf(b.look)}),`);
  L.push('    ],');
  L.push('    dress_solids: &[');
  for (const s of m.dressSolids) L.push(`        (${solidRow(s)}, ${LOOKS.indexOf(s.look)}),`);
  L.push('    ],');
  L.push('    profiles: &[');
  for (const s of m.profiles) L.push(`        (${profileRow(s, lit)}, ${LOOKS.indexOf(s.look)}),`);
  L.push('    ],');
  L.push('    dress_profiles: &[');
  for (const s of m.dressProfiles) L.push(`        (${profileRow(s, lit)}, ${LOOKS.indexOf(s.look)}),`);
  L.push('    ],');
  L.push(`    flags: &[${m.flags.map((f) => `[${f.map(lit).join(', ')}]`).join(', ')}],`);
  L.push(`    siege: &[${m.siege.map((f) => `[${f.map(lit).join(', ')}]`).join(', ')}],`);
  const lt = m.light;
  if (lt.ev100 === 0 && lt.sun === 1 && lt.fill === 1 && !lt.lamps.length && lt.floor === 255 && lt.sea === null && !lt.sky) L.push('    light: crate::map::LightDef::DAY,');
  else {
    L.push('    light: crate::map::LightDef {');
    L.push(`        ev100: ${lit(lt.ev100)},`);
    L.push(`        sun: ${lit(lt.sun)},`);
    L.push(`        fill: ${lit(lt.fill)},`);
    L.push('        lamps: &[');
    for (const l of lt.lamps) L.push(`            ([${l.p.map(lit).join(', ')}], [${l.c.map(lit).join(', ')}], ${lit(l.lm)}),`);
    L.push('        ],');
    L.push(`        floor: ${lt.floor},`);
    L.push(`        sea: ${lt.sea === null ? 'f32::NEG_INFINITY' : lit(lt.sea)},`);
    L.push(`        sky: ${JSON.stringify(lt.sky)},`);
    L.push('    },');
  }
  L.push('};');
  return L.join('\n') + '\n';
}

function modRs(list) {
  const L = [];
  L.push('//! The maps, from `maps/*/map.json` by `tools/maps/compile.mjs`. Generated:');
  L.push('//! run the compiler, never edit by hand.');
  L.push('');
  for (const m of [...list].sort((a, b) => (a.module < b.module ? -1 : 1))) L.push(`pub mod ${m.module};`);
  L.push('');
  L.push('pub use crate::map::Def;');
  L.push('');
  L.push('/// Every map, in id order.');
  // As rustfmt writes it: on one line while the array is within its
  // array_width (60% of max_width 120), else one a line.
  const defs = list.map((m) => `&${m.module}::DEF`);
  const one = `[${defs.join(', ')}]`;
  if (one.length <= 72) L.push(`pub const ALL: [&Def; ${list.length}] = ${one};`);
  else L.push(`pub const ALL: [&Def; ${list.length}] = [`, ...defs.map((d) => `    ${d},`), '];');
  return L.join('\n') + '\n';
}

/** Every map compiled, in id order: [{ ...compile(), module, src }]. */
export function compileAll() {
  const dirs = readdirSync(MAPS).filter((d) => existsSync(join(MAPS, d, 'map.json'))).sort();
  const list = [];
  for (const d of dirs) {
    const src = `maps/${d}/map.json`;
    let spec;
    try {
      spec = JSON.parse(readFileSync(join(MAPS, d, 'map.json'), 'utf8'));
    } catch (e) {
      throw new Error(`${src}: ${e.message}`);
    }
    const m = compile(spec, src);
    if (!/^[a-z][a-z0-9_]*$/.test(d)) throw new Error(`${src}: the directory names a Rust module: lower case, digits, _`);
    list.push({ ...m, module: d, src });
  }
  list.sort((a, b) => a.id - b.id);
  for (let i = 1; i < list.length; i++) if (list[i].id === list[i - 1].id) throw new Error(`${list[i].src}: id ${list[i].id} is ${list[i - 1].src}'s`);
  return list;
}

function main() {
  const check = process.argv.includes('--check');
  const list = compileAll();
  const files = list.map((m) => [join(OUT, `${m.module}.rs`), rust(m, m.src)]);
  files.push([join(OUT, 'mod.rs'), modRs(list)]);
  let stale = 0;
  if (!check) mkdirSync(OUT, { recursive: true });
  for (const [path, text] of files) {
    const have = existsSync(path) ? readFileSync(path, 'utf8') : null;
    if (have === text) continue;
    if (check) {
      console.error(`stale: ${path.slice(ROOT.length + 1)} (node tools/maps/compile.mjs)`);
      stale++;
    } else {
      writeFileSync(path, text);
      console.log(`wrote ${path.slice(ROOT.length + 1)}`);
    }
  }
  for (const m of list) {
    const t = m.terrain ? `, terrain ${m.terrain.nx} × ${m.terrain.nz}` : '';
    const r = m.rocks ? ` (${m.rocks} rocks)` : '';
    console.log(`${m.id} ${m.name}: ${m.boxes.length} boxes${r}, ${m.solids.length} solids, ${m.profiles.length} profiles, ${m.dress.length + m.dressSolids.length + m.dressProfiles.length} dressing, ${m.spawns.length} spawns, ${m.pads.length} pads, ${m.roam.length} roam points, ${m.launchers.length} launchers, ${m.vehicles.length} vehicles${t}`);
  }
  if (stale) process.exit(1);
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  try {
    main();
  } catch (e) {
    // A map's own mistake says where it is; anything else is ours, trace and all.
    console.error(e.message?.startsWith('maps/') ? e.message : e);
    process.exit(1);
  }
}
