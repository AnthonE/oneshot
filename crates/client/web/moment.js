// A kill's link, opened (`?k=<id>`, and WATCH in the game): a few seconds of
// a match, drawn here from the sketch the server cut of it
// (crates/room/src/moment.rs says what is in one), with nothing of the game
// loaded. Its own small WebGL, no library. boot.js opens it and says what
// its gold button does.
//
// The whole picture is a function of the time on the sketch's clock (ms from
// the kill) and the camera, so it can be stopped, dragged and played again.

/* ── numbers ───────────────────────────────────────────────────────── */

// The loop, ms from the kill: it starts this long before the first kill of
// the chain, is slow round the last, and ends.
const LEAD = 1500;
const SLOW = [-250, 350];
const SLOW_RATE = 0.25;
const TAIL = 1500;
// Then that frame is held, then black (real ms).
const HOLD = 600;
const BLACK = 200;
// A kill the killer wasn't looking at (hundredths of a degree) is seen from
// outside first.
const AIM_OFF = 2500;
// A victim falls for this long; a tracer hangs in the air; a shield's flare.
const FALL = 500;
const TRACER = 400;
const FLARE = 260;
// Round the kill: how far off, and how fast it turns by itself (rad/s).
const AROUND = 5.2;
const TURN = 0.14;
// The fastest a pair of eyes turns (rad/ms).
const WHIP = 0.013;
// Two kills this near are looked round as one, metres.
const NEAR = 6;
// The eye over the feet, metres.
const EYE = 1.6;
const EYE_LOW = 1.1;
const SHADOW = 1024;
const GOLD = [0.91, 0.725, 0.192];
// The sides (the client's look/bodies.rs `team_color`).
const SIDE = [[0.85, 0.27, 0.23], [0.23, 0.48, 0.85]];
// A body's flags.
const CROUCHED = 1;
const AIR = 2;
const SCOPED = 4;
const RELOAD = 8;
const RIDING = 16;
const DEAD = 32;
const HIDDEN = 64;

// A map's own mood, muted, from its pictures (ops/stream/art): the sky over
// it, what far things fade into, the floor, the walls, their tops, the sun,
// what fills the shade, the light on an edge. By the map's id.
const MOODS = {
  0: ['3c434c', '666c73', '8f969e', '6e5d4c', '8b7e6e', 'ffd7a8', '7187a8', 'ffc98a'],
  1: ['1f1c20', '43362f', '56504b', '74503d', '7d7268', 'ffb873', '4c5c7a', 'ffb060'],
  2: ['0e0d0c', '1d1813', '3a4848', '755a3c', '86745a', 'ffd9a6', '4d6478', 'f0b878'],
  3: ['6d8aa4', 'b09c82', '85805a', '9c6040', 'a88262', 'ffe0b0', '7f97b8', 'ffe0b8'],
  5: ['0c0f14', '1a1f27', '4c525a', '3c434c', '69717b', 'fff0dc', '5c7596', 'e8b931'],
  6: ['0f0c18', '1f1930', '3d3753', '40375c', '51486c', 'ffd9d4', '6c698f', 'e07cc8'],
  7: ['5f7180', 'b4b2aa', 'a3936f', '8f7e60', 'b0a07c', 'ffe2b4', '7f95ad', 'fff0cf'],
  8: ['59616a', '908c85', '7a7268', '655f57', '8d8477', 'ffdcae', '70829a', 'ffdba8'],
  9: ['71859a', '9eaab6', '939ea9', '63676e', '868e97', 'ffe4c0', '7790b2', 'ffffff'],
  10: ['6c8eb2', 'a3b3b8', '5e6062', '5b5b4f', '978a76', 'ffe4c0', '7a94b8', 'f0c050'],
  15: ['6a6f78', 'a98a70', '9a7350', '6d675c', '928a7a', 'ffe0b4', '7f8896', 'ffc890'],
  20: ['6f9fd6', 'aebac0', '7d6a4c', 'a08a62', 'c4ae82', 'ffeccc', '7a94b8', '9fe8ea'],
};
const MOOD_OUT = ['3a3834', '59524a', '6b655b', '5b554c', '857d70', 'ffddb0', '6d7f98', 'ffe0b0'];
const MOOD_IN = ['100f0e', '1f1c18', '4a4640', '45403a', '6b645a', 'ffe2bd', '5a6a80', 'f0c890'];

// The guns, by arm: length, thickness, a stock's length behind the grip, a
// scope, its zoom, the light on it, and its own sound's name.
const GUNS = {
  1: [0.62, 0.05, 0.22, 0, 1, null, 'shot_rifle_0'],
  2: [0.72, 0.045, 0.24, 1, 2, null, 'shot_br_0'],
  3: [0.24, 0.03, 0, 0, 1, null, 'shot_magnum_0'],
  4: [1.1, 0.04, 0.28, 2, 5, null, 'shot_sniper_0'],
  5: [0.68, 0.06, 0.26, 0, 1, null, 'shot_shotgun_0'],
  6: [0.95, 0.13, 0.35, 1, 2, null, 'shot_rocket_0'],
  7: [0.36, 0.055, 0.12, 0, 1, null, 'shot_smg_0'],
  8: [1, 0.05, 0, 0, 1, [0.45, 0.85, 1], 'sword_swing_0'],
  9: [0.76, 0.04, 0.26, 1, 2, [0.5, 1, 0.55], 'shot_carbine_0'],
  10: [1.15, 0.05, 0.25, 2, 5, [0.8, 0.45, 1], 'shot_beam_0'],
  11: [0.56, 0.08, 0.14, 0, 1, [0.35, 0.8, 1], 'shot_ion_0'],
  12: [0.26, 0.045, 0, 0, 1, [0.4, 1, 0.6], 'shot_ionp_0'],
  13: [0.42, 0.07, 0.06, 0, 1, [1, 0.45, 0.85], 'shot_shards_0'],
  14: [0.62, 0.085, 0.24, 0, 1, null, 'shot_launcher_0'],
  107: [1.05, 0.1, 0.1, 0, 1, null, 'shot_minigun_0'],
  15: [0.9, 0.12, 0.3, 1, 2, [1, 0.6, 0.25], 'shot_cannon_0'],
};
// What isn't a gun in a hand (proto::moment `gun`'s causes), as it sounds.
const DEEDS = {
  100: 'blast_0', 101: 'melee_hit_0', 102: 'melee_hit_0', 104: 'splat_0', 105: 'blast_1', 106: 'blast_0',
  107: 'shot_minigun_0', 110: 'shot_ion_0', 111: 'shot_ion_0', 112: 'bird_burst_0',
};
// The lines the announcer has (assets/sound/voice).
const VOICED = new Set(['double_kill', 'triple_kill', 'overkill', 'killstorm', 'killquake', 'killcano', 'killossal',
  'killmageddon', 'killennium', 'extermination', 'perfection', 'killing_spree', 'killing_frenzy', 'running_riot',
  'rampage', 'untouchable', 'invincible', 'inconceivable', 'unstoppable']);

/* ── small maths ───────────────────────────────────────────────────── */

const { min, max, abs, sin, cos, sqrt, PI, hypot, floor, round, exp, atan2 } = Math;
const clamp = (v, a, b) => (v < a ? a : v > b ? b : v);
const mix = (a, b, k) => a + (b - a) * k;
const ease = (k) => { const x = clamp(k, 0, 1); return x * x * (3 - 2 * x); };
const add = (a, b, k = 1) => [a[0] + b[0] * k, a[1] + b[1] * k, a[2] + b[2] * k];
const sub = (a, b) => [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
const len = (a) => hypot(a[0], a[1], a[2]);
const norm = (a) => { const l = len(a) || 1; return [a[0] / l, a[1] / l, a[2] / l]; };
const lerp3 = (a, b, k) => [mix(a[0], b[0], k), mix(a[1], b[1], k), mix(a[2], b[2], k)];
const wrap = (a) => a - 2 * PI * round(a / (2 * PI));
const facing = (yaw, pitch) => [cos(yaw) * cos(pitch), sin(pitch), sin(yaw) * cos(pitch)];
const rgb = (hex) => [0, 2, 4].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255);
const linear = (c) => c.map((v) => v ** 2.2);
// The same dice every time: nothing here may differ from one pass to the next.
const dice = (n) => { const s = sin(n * 127.1 + 11.7) * 43758.5453; return s - floor(s); };

// A place and a turn: three axes and an origin, twelve numbers.
const place = (x, y, z, o) => [...x, ...y, ...z, ...o];
const moved = (o) => [1, 0, 0, 0, 1, 0, 0, 0, 1, ...o];
const turnBy = (m, v) => [m[0] * v[0] + m[3] * v[1] + m[6] * v[2], m[1] * v[0] + m[4] * v[1] + m[7] * v[2],
  m[2] * v[0] + m[5] * v[1] + m[8] * v[2]];
const at = (m, v) => add(turnBy(m, v), [m[9], m[10], m[11]]);
const within = (m, n) => place(turnBy(m, n), turnBy(m, [n[3], n[4], n[5]]), turnBy(m, [n[6], n[7], n[8]]), at(m, [n[9], n[10], n[11]]));
// Turned `a` about the unit axis `u`.
function spin(u, a) {
  const c = cos(a);
  const s = sin(a);
  const [x, y, z] = u;
  const k = 1 - c;
  return [c + x * x * k, y * x * k + z * s, z * x * k - y * s, x * y * k - z * s, c + y * y * k, z * y * k + x * s,
    x * z * k + y * s, y * z * k - x * s, c + z * z * k, 0, 0, 0];
}
// The elbow or knee between `a` and `b`: two bones that long, bent toward `pole`.
function bend(a, b, l0, l1, pole) {
  const d = sub(b, a);
  const D = clamp(len(d), 0.02, (l0 + l1) * 0.999);
  const u = norm(d);
  const x = (l0 * l0 - l1 * l1 + D * D) / (2 * D);
  const h = sqrt(max(0, l0 * l0 - x * x));
  const side = norm(add(pole, u, -dot(pole, u)));
  return [add(add(a, u, x), side, h), add(a, u, D)];
}

/* ── the sketch, read ──────────────────────────────────────────────── */

const list = (v) => (Array.isArray(v) ? v : []);

class Kill {
  constructor(o) {
    if (!o || !o.kill || !o.map) throw new Error('not a sketch');
    this.from = Number(o.from) || -3000;
    this.to = Number(o.to) || 2000;
    this.kill = o.kill;
    this.killer = o.kill.killer;
    this.victim = o.kill.victim;
    this.chain = list(o.kill.chain).length ? list(o.kill.chain) : [0];
    this.who = new Map(list(o.who).map((w) => [w.s, w]));
    this.map = o.map;
    this.runs = new Map();
    this.asSeen = new Map();
    for (const [of, into] of [[o.bodies, this.runs], [o.seen, this.asSeen]]) {
      for (const r of list(of)) {
        if (!into.has(r.s)) into.set(r.s, []);
        into.get(r.s).push(Kill.run(r, 6));
      }
    }
    this.rounds = list(o.rounds).map((r) => ({ ...Kill.run(r, 3), kind: r.kind }));
    this.hulls = list(o.hulls).map((r) => ({ ...Kill.run(r, 6), kind: r.kind, team: r.team, size: list(r.size).map((v) => v / 100) }));
    this.minions = list(o.minions).map((r) => ({ ...Kill.run(r, 4), team: r.team }));
    this.shots = list(o.shots).map(([t, s, cause, a, b, c, d, e, f, hit]) =>
      ({ t, s, cause, a: [a / 100, b / 100, c / 100], b: [d / 100, e / 100, f / 100], hit }));
    this.blasts = list(o.blasts).map(([t, kind, x, y, z, r]) => ({ t, kind, p: [x / 100, y / 100, z / 100], r: r / 100 }));
    this.acts = list(o.acts);
    this.kills = list(o.kills);
    if (!this.kills.some((k) => k[0] === 0 && k[2] === this.victim)) this.kills.push([0, this.killer, this.victim, o.kill.cause, !!o.kill.head]);
    this.arms = Kill.perSeat(o.arms);
    this.shields = Kill.perSeat(o.shields);
    this.falls = new Map();
    this.start = max(this.from, min(...this.chain) - LEAD);
    this.end = min(this.to, TAIL);
  }

  // `n` numbers a frame, in metres and radians; the angles come after the
  // first three. And how far it has gone, for the feet.
  static run(r, n) {
    const p = Float64Array.from(list(r.p), Number);
    const count = floor(p.length / n);
    const gone = new Float64Array(count);
    for (let i = 0; i < count; i++) {
      for (let k = 0; k < 3; k++) p[i * n + k] /= 100;
      for (let k = 3; k < min(n, r.size ? 6 : 5); k++) p[i * n + k] *= PI / 18000;
      if (i) gone[i] = gone[i - 1] + hypot(p[i * n] - p[(i - 1) * n], p[i * n + 2] - p[(i - 1) * n + 2]);
    }
    return { s: r.s, t: Number(r.t) || 0, step: 1000 / (r.hz || 16), n, count, p, gone };
  }

  static perSeat(rows) {
    const by = new Map();
    for (const [t, s, v] of list(rows)) {
      if (!by.has(s)) by.set(s, []);
      by.get(s).push([t, v]);
    }
    return by;
  }

  // Run `r` at `t`: its numbers between two frames, the short way round.
  static read(r, t) {
    const x = (t - r.t) / r.step;
    if (!r.count || x < -2 || x > r.count + 1) return null;
    const i = clamp(floor(x), 0, r.count - 1);
    const j = min(i + 1, r.count - 1);
    const k = clamp(x - i, 0, 1);
    const a = r.p.subarray(i * r.n, i * r.n + r.n);
    const b = r.p.subarray(j * r.n, j * r.n + r.n);
    const v = Array.from(a, (from, c) => (c < 3 ? mix(from, b[c], k) : from + wrap(b[c] - from) * k));
    const dt = r.step / 1000;
    v.go = [(b[0] - a[0]) / dt, (b[1] - a[1]) / dt, (b[2] - a[2]) / dt];
    v.gone = mix(r.gone[i], r.gone[j], k);
    if (r.n === 6 && !r.size) v[5] = a[5];
    return v;
  }

  static last(rows, t) {
    let v = null;
    for (const r of rows ?? []) if (r[0] <= t) v = r[1];
    return v ?? rows?.[0]?.[1] ?? null;
  }

  // Seat `s` at `t`, as it was or (`seen`) as the killer's screen had it.
  body(s, t, seen) {
    const kept = seen && this.asSeen.has(s) ? this.asSeen.get(s) : this.runs.get(s);
    // The life that holds it, or one that ends or begins a blink off.
    for (const r of [...(kept ?? []).filter((r) => t >= r.t && t <= r.t + (r.count - 1) * r.step), ...(kept ?? [])]) {
      if (t < r.t - 40 || t > r.t + (r.count - 1) * r.step + 60) continue;
      const v = Kill.read(r, t);
      if (!v) continue;
      return { s, p: [v[0], v[1], v[2]], yaw: v[3], pitch: v[4], f: v[5], go: v.go, gone: v.gone };
    }
    return null;
  }

  team(s) { return (this.who.get(s)?.team ?? 0) & 1; }

  arm(s, t) { return Kill.last(this.arms.get(s), t) ?? 1; }

  shield(s, t) { return Kill.last(this.shields.get(s), t) ?? 100; }

  // How its shield flares at `t`, and how long ago it broke.
  flare(s, t) {
    let flare = 0;
    let broke = null;
    let was = null;
    for (const [at, v] of this.shields.get(s) ?? []) {
      if (at > t) break;
      if (was !== null && v < was) flare = max(flare, 1 - (t - at) / FLARE);
      if (v === 0 && was > 0) broke = t - at;
      was = v;
    }
    return { flare: clamp(flare, 0, 1), broke };
  }

  // How long seat `s` has lain dead at `t`, and by whom (null: it hasn't,
  // or since before the sketch).
  death(s, t) {
    let k = null;
    for (const x of this.kills) if (x[2] === s && x[0] <= t) k = x;
    return k;
  }

  swing(s, t) {
    for (const [at, who, what] of this.acts) if (who === s && t >= at && t < at + 420) return { what, k: (t - at) / 420 };
    return null;
  }
}

/* ── the map, as one mesh ──────────────────────────────────────────── */

// A vertex: place, normal, where it is on its face and how big that is (its
// edges catch the light), what it is of (0 built, 1 ground, 2 round), a tint.
const V = 12;
const RUN = 24;
// Of a face with no edges to catch it.
const SMOOTH = [99, 99];

class Shapes {
  constructor(map) {
    this.v = [];
    const m = (a) => a.map((x) => x / 100);
    let n = 0;
    for (const b of list(map.boxes)) this.box(m(b), dice(++n));
    for (const h of list(map.hexas)) this.hexa(m(h), dice(++n));
    for (const r of list(map.rounds)) this.round(m(r), dice(++n));
    for (const p of list(map.profiles)) this.profile(p, dice(++n));
    this.built = this.v.length / V;
    this.ground(map);
    this.data = new Float32Array(this.v);
    this.v = null;
    this.count = this.data.length / V;
    this.bounds = this.boxesOf(this.data);
    this.all = Uint32Array.from({ length: this.bounds.length / 6 }, (_, i) => i * 6);
  }

  // The runs within `far` of any of `spots`.
  near(spots, far) {
    const b = this.bounds;
    return this.all.filter((j) => spots.some((p) => [0, 1, 2].every((c) => p[c] > b[j + c] - far && p[c] < b[j + c + 3] + far)));
  }

  quad(a, b, c, d, size, kind, tint, normals) {
    const n = normals ? null : norm(cross(sub(d, a), sub(b, a)));
    const [su, sv] = size ?? [len(sub(b, a)), len(sub(d, a))];
    const uv = [[0, 0], [su, 0], [su, sv], [0, sv]];
    const p = [a, b, c, d];
    for (const i of [0, 2, 1, 0, 3, 2]) this.v.push(...p[i], ...(normals ? normals[i] : n), ...uv[i], su, sv, kind, tint);
  }

  // Eight corners: four underneath, four on top, the same way round. On an
  // upright face v runs up.
  hexa(h, tint) {
    const c = Array.from({ length: 8 }, (_, i) => h.slice(i * 3, i * 3 + 3));
    const mid = c.reduce((a, b) => add(a, b, 1 / 8), [0, 0, 0]);
    const face = (a, b, d, e) => {
      const out = dot(cross(sub(e, a), sub(b, a)), sub(a, mid)) > 0;
      if (out) this.quad(a, b, d, e, null, 0, tint);
      else this.quad(b, a, e, d, null, 0, tint);
    };
    for (let i = 0; i < 4; i++) face(c[i], c[(i + 1) % 4], c[4 + ((i + 1) % 4)], c[4 + i]);
    face(c[4], c[5], c[6], c[7]);
    face(c[3], c[2], c[1], c[0]);
  }

  box([x0, y0, z0, x1, y1, z1], tint) {
    this.hexa([x0, y0, z0, x1, y0, z0, x1, y0, z1, x0, y0, z1, x0, y1, z0, x1, y1, z0, x1, y1, z1, x0, y1, z1], tint);
  }

  round([x, z, r, y0, y1], tint) {
    const N = 20;
    const on = (i, y, s = 1) => [x + r * s * cos(i / N * 2 * PI), y, z + r * s * sin(i / N * 2 * PI)];
    const out = (i) => [cos(i / N * 2 * PI), 0, sin(i / N * 2 * PI)];
    for (let i = 0; i < N; i++) {
      this.quad(on(i + 1, y0), on(i, y0), on(i, y1), on(i + 1, y1), [9, y1 - y0], 2, tint, [out(i + 1), out(i), out(i), out(i + 1)]);
      const up = [0, 1, 0];
      this.quad(on(i, y1), on(i + 1, y1), [x, y1, z], [x, y1, z], SMOOTH, 2, tint, [up, up, up, up]);
      const dn = [0, -1, 0];
      this.quad(on(i + 1, y0), on(i, y0), [x, y0, z], [x, y0, z], SMOOTH, 2, tint, [dn, dn, dn, dn]);
    }
  }

  // A cross-section spun about an upright axis, or carried along a level one.
  profile([x, z, y, turn, sweep, half, knots], tint) {
    const a0 = turn * PI / 18000;
    const whole = sweep * PI / 18000;
    const k = [];
    for (let i = 0; i + 2 < knots.length; i += 3) k.push([knots[i] / 100, (y + knots[i + 1]) / 100, (y + knots[i + 2]) / 100]);
    if (k.length < 2) return;
    [x, z] = [x / 100, z / 100];
    const spun = !(half > 0);
    const steps = spun ? max(2, round(abs(whole) / (2 * PI) * 28)) : 1;
    const put = (j, s, h) => {
      if (spun) {
        const a = a0 + whole * j / steps;
        return [x + s * cos(a), h, z + s * sin(a)];
      }
      const l = (j * 2 - 1) * half / 100;
      return [x + l * cos(a0) - s * sin(a0), h, z + l * sin(a0) + s * cos(a0)];
    };
    const across = (j) => { const p = put(j, 1, 0); const o = put(j, 0, 0); return sub(p, o); };
    // Its normal at knot `i`, top or underneath: the slope there.
    const lean = (i, w) => {
      const p = k[max(0, i - 1)];
      const q = k[min(k.length - 1, i + 1)];
      return (q[w] - p[w]) / max(0.01, q[0] - p[0]);
    };
    const nrm = (j, i, w) => { const e = across(j); const g = lean(i, w); const f = w === 2 ? 1 : -1; return norm([-e[0] * g * f, f, -e[2] * g * f]); };
    for (let j = 0; j < steps; j++) {
      for (let i = 0; i + 1 < k.length; i++) {
        for (const w of [1, 2]) {
          const q = [put(j, k[i][0], k[i][w]), put(j + 1, k[i][0], k[i][w]), put(j + 1, k[i + 1][0], k[i + 1][w]), put(j, k[i + 1][0], k[i + 1][w])];
          const n = [nrm(j, i, w), nrm(j + 1, i, w), nrm(j + 1, i + 1, w), nrm(j, i + 1, w)];
          this.quad(...q, SMOOTH, 2, tint, n);
        }
      }
      for (const [i, f] of [[0, -1], [k.length - 1, 1]]) {
        if (k[i][2] - k[i][1] < 0.01 || (spun && k[i][0] < 0.01)) continue;
        const n = [j, j + 1, j + 1, j].map((q) => across(q).map((v) => v * f));
        this.quad(put(j, k[i][0], k[i][1]), put(j + 1, k[i][0], k[i][1]), put(j + 1, k[i][0], k[i][2]), put(j, k[i][0], k[i][2]),
          [9, k[i][2] - k[i][1]], 2, tint, n);
      }
    }
    if (spun && abs(whole) > 6.28) return;
    for (const j of [0, steps]) {
      const e = across(j);
      const f = j ? 1 : -1;
      const n = spun ? [-e[2] * f, 0, e[0] * f] : [cos(a0) * f, 0, sin(a0) * f];
      for (let i = 0; i + 1 < k.length; i++) {
        this.quad(put(j, k[i][0], k[i][1]), put(j, k[i + 1][0], k[i + 1][1]), put(j, k[i + 1][0], k[i + 1][2]), put(j, k[i][0], k[i][2]),
          SMOOTH, 2, tint, [n, n, n, n]);
      }
    }
  }

  ground(map) {
    const g = map.ground;
    if (!g) {
      if (typeof map.void === 'number') return;
      const [x0, z0] = [map.lo[0] / 100 - 80, map.lo[1] / 100 - 80];
      const [x1, z1] = [map.hi[0] / 100 + 80, map.hi[1] / 100 + 80];
      this.quad([x0, 0, z0], [x1, 0, z0], [x1, 0, z1], [x0, 0, z1], SMOOTH, 1, 0.5);
      return;
    }
    const h = (i, j) => g.h[clamp(j, 0, g.nz - 1) * g.nx + clamp(i, 0, g.nx - 1)] / 100;
    const s = g.step / 100;
    const p = (i, j) => [g.x / 100 + i * s, h(i, j), g.z / 100 + j * s];
    const n = (i, j) => norm([h(i - 1, j) - h(i + 1, j), 2 * s, h(i, j - 1) - h(i, j + 1)]);
    for (let j = 0; j + 1 < g.nz; j++) {
      for (let i = 0; i + 1 < g.nx; i++) {
        this.quad(p(i, j), p(i + 1, j), p(i + 1, j + 1), p(i, j + 1), SMOOTH, 1, 0.5, [n(i, j), n(i + 1, j), n(i + 1, j + 1), n(i, j + 1)]);
      }
    }
  }

  // How far along `d` (unit) from `o` the first thing is, up to `far`. The
  // triangles come in runs of `RUN` that lie together, each with its box;
  // `among` is which of them to ask (`near`), all if none is said.
  ray(o, d, far, among = this.all) {
    const t = this.data;
    const b = this.bounds;
    const [ox, oy, oz] = o;
    const [dx, dy, dz] = d.map((v) => v || 1e-9);
    let best = far;
    for (const j of among) {
      const [p, q] = [(b[j] - ox) / dx, (b[j + 3] - ox) / dx];
      const [p1, q1] = [(b[j + 1] - oy) / dy, (b[j + 4] - oy) / dy];
      const [p2, q2] = [(b[j + 2] - oz) / dz, (b[j + 5] - oz) / dz];
      if (max(0, min(p, q), min(p1, q1), min(p2, q2)) > min(best, max(p, q), max(p1, q1), max(p2, q2))) continue;
      const from = j / 6 * RUN * 3 * V;
      const end = min(t.length, from + RUN * 3 * V);
      for (let i = from; i < end; i += 3 * V) {
        const ex = t[i + V] - t[i];
        const ey = t[i + V + 1] - t[i + 1];
        const ez = t[i + V + 2] - t[i + 2];
        const fx = t[i + 2 * V] - t[i];
        const fy = t[i + 2 * V + 1] - t[i + 1];
        const fz = t[i + 2 * V + 2] - t[i + 2];
        const hx = dy * fz - dz * fy;
        const hy = dz * fx - dx * fz;
        const hz = dx * fy - dy * fx;
        const k = ex * hx + ey * hy + ez * hz;
        if (k > -1e-9 && k < 1e-9) continue;
        const sx = ox - t[i];
        const sy = oy - t[i + 1];
        const sz = oz - t[i + 2];
        const u = (sx * hx + sy * hy + sz * hz) / k;
        if (u < 0 || u > 1) continue;
        const qx = sy * ez - sz * ey;
        const qy = sz * ex - sx * ez;
        const qz = sx * ey - sy * ex;
        const v = (dx * qx + dy * qy + dz * qz) / k;
        if (v < 0 || u + v > 1) continue;
        const w = (fx * qx + fy * qy + fz * qz) / k;
        if (w > 1e-4 && w < best) best = w;
      }
    }
    return best;
  }

  boxesOf(t) {
    const b = new Float32Array(Math.ceil(t.length / V / 3 / RUN) * 6);
    for (let j = 0; j < b.length; j++) b[j] = j % 6 < 3 ? 1e9 : -1e9;
    for (let i = 0; i < t.length; i += V) {
      const j = floor(i / (V * 3 * RUN)) * 6;
      for (let c = 0; c < 3; c++) { b[j + c] = min(b[j + c], t[i + c]); b[j + c + 3] = max(b[j + c + 3], t[i + c]); }
    }
    return b;
  }
}

// How much of each half metre or so of the map is solid, blurred: read just
// off a surface it is how shut in that surface is, which is the dark where
// things meet.
function crowding(map, spots) {
  const pad = 26;
  const lo = [0, 1, 2].map((c) => min(...spots.map((s) => s[c])) - (c === 1 ? 5 : pad));
  const hi = [0, 1, 2].map((c) => max(...spots.map((s) => s[c])) + (c === 1 ? 14 : pad));
  const cell = max(0.5, ((hi[0] - lo[0]) * (hi[1] - lo[1]) * (hi[2] - lo[2]) / 7e5) ** (1 / 3));
  const n = [0, 1, 2].map((c) => min(256, Math.ceil((hi[c] - lo[c]) / cell)));
  const [nx, ny, nz] = n;
  let v = new Float32Array(nx * ny * nz);
  const span = (a, b, c) => [clamp(floor((a - lo[c]) / cell), 0, n[c]), clamp(Math.ceil((b - lo[c]) / cell), 0, n[c])];
  const fill = (x0, y0, z0, x1, y1, z1, how) => {
    const [i0, i1] = span(x0, x1, 0);
    const [j0, j1] = span(y0, y1, 1);
    const [k0, k1] = span(z0, z1, 2);
    for (let k = k0; k < k1; k++) for (let j = j0; j < j1; j++) for (let i = i0; i < i1; i++) v[(k * ny + j) * nx + i] += how(i, j, k);
  };
  const part = (a, b, c, i) => max(0, min(b, lo[c] + (i + 1) * cell) - max(a, lo[c] + i * cell)) / cell;
  const mid = (i, c) => lo[c] + (i + 0.5) * cell;
  for (const b of list(map.boxes)) {
    const [x0, y0, z0, x1, y1, z1] = b.map((q) => q / 100);
    fill(x0, y0, z0, x1, y1, z1, (i, j, k) => part(x0, x1, 0, i) * part(y0, y1, 1, j) * part(z0, z1, 2, k));
  }
  for (const [x, z, r, y0, y1] of list(map.rounds).map((a) => a.map((q) => q / 100))) {
    fill(x - r, y0, z - r, x + r, y1, z + r, (i, j, k) => part(y0, y1, 1, j) * clamp((r - hypot(mid(i, 0) - x, mid(k, 2) - z)) / cell + 0.5, 0, 1));
  }
  for (const h of list(map.hexas)) {
    const p = Array.from({ length: 8 }, (_, i) => [h[i * 3] / 100, h[i * 3 + 1] / 100, h[i * 3 + 2] / 100]);
    const c = p.reduce((a, b) => add(a, b, 1 / 8), [0, 0, 0]);
    const planes = [[0, 1, 5], [1, 2, 6], [2, 3, 7], [3, 0, 4], [4, 5, 6], [0, 1, 2]].map(([a, b, d]) => {
      const u = norm(cross(sub(p[b], p[a]), sub(p[d], p[a])));
      return dot(u, sub(c, p[a])) > 0 ? [u.map((q) => -q), p[a]] : [u, p[a]];
    });
    const e = [0, 1, 2].map((q) => [min(...p.map((w) => w[q])), max(...p.map((w) => w[q]))]);
    fill(e[0][0], e[1][0], e[2][0], e[0][1], e[1][1], e[2][1], (i, j, k) => {
      const q = [mid(i, 0), mid(j, 1), mid(k, 2)];
      return clamp(0.5 - max(...planes.map(([u, o]) => dot(u, sub(q, o)))) / cell, 0, 1);
    });
  }
  const g = map.ground;
  const floorAt = (x, z) => {
    if (!g) return typeof map.void === 'number' ? -1e3 : 0;
    const i = clamp(round((x * 100 - g.x) / g.step), 0, g.nx - 1);
    const j = clamp(round((z * 100 - g.z) / g.step), 0, g.nz - 1);
    return g.h[j * g.nx + i] / 100;
  };
  for (let k = 0; k < nz; k++) for (let i = 0; i < nx; i++) {
    const h = floorAt(mid(i, 0), mid(k, 2));
    for (let j = 0; j < ny; j++) { const q = part(-1e4, h, 1, j); if (!q) break; v[(k * ny + j) * nx + i] += q; }
  }
  for (let i = 0; i < v.length; i++) if (v[i] > 1) v[i] = 1;
  let w = new Float32Array(v.length);
  for (let pass = 0; pass < 2; pass++) {
    for (const [d, size] of [[1, nx], [nx, ny], [nx * ny, nz]]) {
      for (let from = 0; from < v.length; from += d * size) {
        for (let c = 0; c < size; c++) {
          const [a, b] = [c ? -d : 0, c < size - 1 ? d : 0];
          const i0 = from + c * d;
          for (let i = i0; i < i0 + d; i++) w[i] = (v[i + a] + v[i] + v[i + b]) / 3;
        }
      }
      [v, w] = [w, v];
    }
  }
  return { lo, cell, n, bytes: Uint8Array.from(v, (q) => q * 255) };
}

/* ── what draws it ─────────────────────────────────────────────────── */

// Light, in every shader that takes some: the sun with its shadow, the
// cool fill from over it, and how shut in a place is.
const SKY = `vec3 sky(vec3 d, vec3 low, vec3 high) { return mix(low, high, smoothstep(.02, .55, d.y)) * (1. - .45 * smoothstep(-.02, -.5, d.y)); }`;
const LIGHT = `
uniform highp sampler2DShadow uShade; uniform highp sampler3D uCrowd;
uniform mat4 uSunView; uniform vec3 uSun, uSunCol, uFill, uEye, uVolLo, uVolSize; uniform vec3 uFog, uSkyCol; uniform vec4 uHaze; uniform float uDim;
${SKY}
float shade(vec3 p, vec3 n) {
  vec4 q = uSunView * vec4(p + n * uHaze.w, 1.); vec3 c = q.xyz * .5 + .5;
  vec2 e = abs(q.xy); if (max(e.x, e.y) > .99 || c.z > 1.) return 1.;
  float s = 0., t = 1. / ${SHADOW}.;
  s += texture(uShade, c + vec3(-.7, -.4, 0.) * t); s += texture(uShade, c + vec3(.7, -.6, 0.) * t);
  s += texture(uShade, c + vec3(-.5, .8, 0.) * t); s += texture(uShade, c + vec3(.6, .5, 0.) * t);
  return mix(s * .25, 1., smoothstep(.8, .99, max(e.x, e.y)));
}
float open(vec3 p, vec3 n) {
  vec3 a = (p + n * uHaze.z * .9 - uVolLo) / uVolSize, b = (p + n * uHaze.z * 2.4 - uVolLo) / uVolSize;
  float x = texture(uCrowd, a).r - .2, y = texture(uCrowd, b).r - .03;
  return (1. - clamp(x * 1.5, 0., .8)) * (1. - clamp(y * .9, 0., .55));
}
float hash(vec2 p) { vec3 q = fract(vec3(p.xyx) * .1031); q += dot(q, q.yzx + 33.33); return fract((q.x + q.y) * q.z); }
float noise(vec2 p) { vec2 i = floor(p), f = fract(p); f = f * f * (3. - 2. * f);
  return mix(mix(hash(i), hash(i + vec2(1, 0)), f.x), mix(hash(i + vec2(0, 1)), hash(i + 1.), f.x), f.y); }
vec3 film(vec3 c) { c = c * (2.51 * c + .03) / (c * (2.43 * c + .59) + .14); return pow(clamp(c, 0., 1.), vec3(1. / 2.2)); }
vec3 faded(vec3 c, vec3 p, float much) {
  float d = distance(p, uEye), k = clamp((d - uHaze.x) / (uHaze.y - uHaze.x), 0., 1.);
  return mix(c, sky((p - uEye) / d, uFog, uSkyCol) * mix(1., .5, uDim), k * (2. - k) * much);
}`;

const HEAD = '#version 300 es\nprecision highp float;\n';

const WORLD_V = `${HEAD}layout(location=0) in vec3 p; layout(location=1) in vec3 n; layout(location=2) in vec4 e; layout(location=3) in vec2 k;
uniform mat4 uView; out vec3 vP, vN; out vec4 vE; flat out vec2 vK;
void main() { vP = p; vN = n; vE = e; vK = k; gl_Position = uView * vec4(p, 1.); }`;
const WORLD_F = `${HEAD}in vec3 vP, vN; in vec4 vE; flat in vec2 vK; out vec4 o; ${LIGHT}
uniform vec3 uGround, uWall, uTop, uEdge; uniform float uPx;
void main() {
  vec3 n = normalize(vN); if (vK.x != 1. && dot(n, normalize(uEye - vP)) < -.12) n = -n;
  float d = distance(vP, uEye), top = smoothstep(.55, .85, n.y);
  bool land = vK.x > .5 && vK.x < 1.5;
  vec3 base = land ? mix(uWall, uGround, smoothstep(.62, .85, n.y)) : mix(uWall, uTop, top) * (.82 + .36 * vK.y);
  vec2 q = abs(n.y) > .6 ? vP.xz : vec2(vP.x + vP.z, vP.y);
  float grain = noise(q * .35) * .5 + noise(q * 1.7) * .3 + noise(q * 7.) * .2 * clamp(1.5 - d * .06, 0., 1.);
  base *= .74 + .52 * grain;
  float ao = open(vP, n), up = max(dot(n, uSun), 0.);
  float sun = up > 0. ? up * shade(vP, n) : 0.;
  vec3 c = base * (uSunCol * sun + uFill * (.42 + .58 * n.y) * ao + uSunCol * .09 * ao * (1.2 - n.y));
  if (vK.x < .5 || vK.x > 1.5) {
    float w = max(.016, uPx * d);
    float side = vK.x > 1.5 ? 9. : min(vE.x, vE.z - vE.x), ends = vE.w > 98. ? 9. : top > .5 ? min(vE.y, vE.w - vE.y) : vE.w - vE.y;
    float l = 1. - smoothstep(w * .5, w * 1.7, ends), m = 1. - smoothstep(w * .5, w * 1.7, side);
    float catches = min(1., .05 / w) * step(-.5, n.y);
    c += uEdge * (l * .75 + m * (top > .5 ? .75 : .25)) * catches * (.10 + .5 * sun) * ao;
    if (top < .5 && vE.w < 98.) c *= mix(.62, 1., smoothstep(0., .5, vE.y));
  }
  c = film(c * mix(1., .5, uDim)); c = mix(vec3(dot(c, vec3(.3, .59, .11))), c, .7);
  o = vec4(faded(c, vP, 1.), 1.);
}`;

// The shadow's own pass: a roof over the people (uCut) casts none, or a hall
// would be all shade.
const DARK_F = `${HEAD}in vec3 vP; uniform float uCut; void main() { if (vP.y > uCut) discard; }`;
const DARK_V = `${HEAD}layout(location=0) in vec3 p; uniform mat4 uView; out vec3 vP; void main() { vP = p; gl_Position = uView * vec4(p, 1.); }`;

// One rounded box, drawn hundreds of times: each its own place, size,
// rounding, taper, paint. Everything that moves is made of it.
const PART = `layout(location=0) in vec3 c; layout(location=1) in vec3 s;
layout(location=2) in vec4 ix; layout(location=3) in vec4 iy; layout(location=4) in vec4 iz;
layout(location=5) in vec4 half_; layout(location=6) in vec4 shape; layout(location=7) in vec4 paint; layout(location=8) in vec4 trim;
uniform mat4 uView; out vec3 vP, vN, vL; flat out vec4 vPaint, vTrim, vShape; flat out vec3 vHalf;
void main() {
  vec3 r = min(vec3(shape.x, shape.y, shape.x), half_.xyz);
  vec3 l = c * (half_.xyz - r) + s * r, n = normalize(s / max(r, vec3(.002)));
  float h = l.y / half_.y * .5 + .5, k = mix(1., shape.z, h); l.xz *= k;
  n.y += (1. - shape.z) * max(half_.x, half_.z) / (2. * half_.y) * (abs(n.y) < .95 ? 1. : 0.); n = normalize(n);
  vL = l / half_.xyz; vHalf = half_.xyz; vPaint = paint; vTrim = trim; vShape = vec4(shape.w, half_.w, 0, 0);
  vP = ix.xyz * l.x + iy.xyz * l.y + iz.xyz * l.z + vec3(ix.w, iy.w, iz.w);
  vN = ix.xyz * n.x + iy.xyz * n.y + iz.xyz * n.z;
  gl_Position = uView * vec4(vP, 1.);
}`;
// shape.w: how it is painted (0 plain, 1 bark, 2 the log with its face, 3
// metal, 4 lit from inside, 5 an eye). half_.w: its rim (0 none, 1 the
// killer's gold) plus ten times its shield's flare.
const PART_F = `${HEAD}in vec3 vP, vN, vL; flat in vec4 vPaint, vTrim, vShape; flat in vec3 vHalf; out vec4 o; ${LIGHT}
uniform float uLit; uniform vec3 uGold;
void main() {
  vec3 n = normalize(vN), v = normalize(uEye - vP), base = vPaint.rgb; float kind = vShape.x, shine = 0., glow = 0.;
  if (kind > .5 && kind < 2.5) {
    float a = atan(vL.z, vL.x) * (kind > 1.5 ? 5. : 2.), y = vL.y * vHalf.y;
    float g = noise(vec2(a * 2.2, y * 7. + 3.)) * .6 + noise(vec2(a * 5., y * 16.)) * .4;
    float crack = smoothstep(.42, .28, g); base *= mix(.72 + .62 * g, .34, crack * .8);
    if (kind > 1.5) {
      float cap = smoothstep(.985, .995, vL.y); vec2 rr = vL.xz;
      if (cap > .5) base = vPaint.rgb * (1.25 + .3 * sin(length(rr) * 24.));
      float band = smoothstep(vTrim.w, vTrim.w + .012, vL.y) * (1. - smoothstep(.90, .915, vL.y)) * (1. - cap);
      base = mix(base, vTrim.rgb * (.75 + .5 * g), band * .96);
      if (vL.x > 0.) {
        float my = -.215 + .5 * vL.z * vL.z, w = .022 * (1.15 - 1.6 * vL.z * vL.z), dm = abs(vL.y - my);
        float in_ = 1. - smoothstep(.5, .58, abs(vL.z));
        base *= 1. - .85 * in_ * (1. - smoothstep(w * .6, w, dm)); base *= 1. + .28 * in_ * (1. - smoothstep(.02, .05, abs(vL.y - my + .05)));
      }
    }
  } else if (kind > 2.5 && kind < 3.5) { shine = .35; }
  else if (kind > 3.5 && kind < 4.5) { glow = 1.; }
  else if (kind > 4.5) { shine = .9; }
  float up = max(dot(n, uSun), 0.), ao = open(vP + vec3(0, .1, 0), n * .4 + vec3(0, .6, 0));
  float sun = up * mix(shade(vP, n), .8, uLit);
  vec3 c = base * (uSunCol * sun * 1.15 + uFill * (.45 + .3 * n.y) * (ao * .8 + .2) + uSunCol * mix(.26, .1, vPaint.a));
  float edge = pow(1. - max(dot(n, v), 0.), 3.), flare = floor(vShape.y * .1) * .01, rim = vShape.y - floor(vShape.y * .1) * 10.;
  c += shine * pow(max(dot(n, normalize(uSun + v)), 0.), 40.) * uSunCol * (sun > 0. ? 1.6 : 0.) + shine * edge * uFill * .8;
  c += (uFill * .35 + uSunCol * .12) * edge;
  c += rim * uGold * (edge * 2.6 + .05) * (1. - uLit);
  c = mix(c, vPaint.rgb * 2.4, glow);
  float hex = .6 + .4 * sin(vP.y * 60.) * sin((vP.x + vP.z) * 45.);
  c = mix(c, vec3(.10, .32, .75), flare * .45) + flare * vec3(.2, .55, 1.) * (edge * 1.1 + .16 * hex);
  c = film(c * mix(1., .42, uDim * vPaint.a));
  o = vec4(faded(c, vP, rim > 0. ? .25 : .55), 1.);
}`;

const SKY_V = `${HEAD}out vec2 q; void main() { q = vec2(gl_VertexID == 1 ? 3. : -1., gl_VertexID == 2 ? 3. : -1.); gl_Position = vec4(q, 1., 1.); }`;
const SKY_F = `${HEAD}in vec2 q; out vec4 o; uniform vec3 uF, uR, uU, uSkyCol, uFogCol, uSunD, uSunC; uniform vec4 uLens; uniform float uDark; ${SKY}
void main() {
  vec3 d = normalize(uF + uR * q.x * uLens.x + uU * (q.y - uLens.z) * uLens.y);
  vec3 c = sky(d, uFogCol, uSkyCol);
  float s = max(dot(d, uSunD), 0.); c += uSunC * (.10 * pow(s, 5.) + .16 * pow(s, 60.));
  c += (fract(sin(dot(gl_FragCoord.xy, vec2(12.9898, 78.233))) * 43758.5453) - .5) / 255.;
  o = vec4(c * uDark, 1.);
}`;

// Light and smoke: flat cards turned to the eye. 0 a glow, 1 a ring, 2 a
// streak, 3 smoke, 4 a chip, 5 the dark under somebody.
const FX_V = `${HEAD}layout(location=0) in vec3 p; layout(location=1) in vec3 u; layout(location=2) in vec4 c;
uniform mat4 uView; out vec3 vU; out vec4 vC; void main() { vU = u; vC = c; gl_Position = uView * vec4(p, 1.); }`;
const FX_F = `${HEAD}in vec3 vU; in vec4 vC; out vec4 o;
void main() {
  float r = length(vU.xy), a = 0., solid = 0.; vec3 c = vC.rgb; float k = vU.z;
  if (k < .5) { a = pow(max(0., 1. - r), 2.4); c = mix(c, vec3(1), smoothstep(.55, 1., a) * .8); }
  else if (k < 1.5) { a = smoothstep(.06, 0., abs(r - .9)) * .9 + .10 * smoothstep(.3, .9, r) * step(r, .9); }
  else if (k < 2.5) { float x = abs(vU.y); a = pow(max(0., 1. - x), 3.) * .8 + smoothstep(.34, .2, x); c = mix(c, vec3(1), smoothstep(.3, .12, x) * .85); }
  else if (k < 3.5) { a = smoothstep(1., .25, r) * .8; solid = 1.; }
  else if (k < 4.5) { a = step(abs(vU.x) + abs(vU.y), 1.); solid = .5; }
  else { a = smoothstep(1., .1, r); solid = 1.; }
  a *= vC.a; if (a < .003) discard; o = vec4(c * a, a * solid);
}`;

// The rounded box: eight corners' octants, joined by flat faces, with its
// ends closed.
function roundedBox(seg) {
  const v = [];
  const f = [];
  const lon = [];
  const lat = [];
  for (let q = 0; q < 4; q++) for (let i = 0; i <= seg; i++) lon.push([(q + i / seg) * PI / 2, [1, -1, -1, 1][q], [1, 1, -1, -1][q]]);
  for (const [y, from] of [[-1, -PI / 2], [1, 0]]) for (let i = 0; i <= seg; i++) lat.push([from + i / seg * PI / 2, y]);
  for (const [b, y] of lat) for (const [a, x, z] of lon) v.push([x, y, z, cos(b) * cos(a), sin(b), cos(b) * sin(a)]);
  const n = lon.length;
  for (let j = 0; j + 1 < lat.length; j++) for (let i = 0; i < n; i++) {
    const [a, b, c, d] = [j * n + i, j * n + (i + 1) % n, (j + 1) * n + (i + 1) % n, (j + 1) * n + i];
    f.push(a, c, b, a, d, c);
  }
  const end = (j, flip) => { const q = [0, 1, 2, 3].map((k) => j * n + k * (seg + 1)); f.push(...(flip ? [q[0], q[1], q[2], q[0], q[2], q[3]] : [q[0], q[2], q[1], q[0], q[3], q[2]])); };
  end(0, true);
  end(lat.length - 1, false);
  return { v: new Float32Array(v.flat()), f: new Uint16Array(f) };
}

const PARTS = 900;
const PART_N = 28;
const CARDS = 1400;
const CARD_N = 10;

class Stage {
  constructor(canvas, kill) {
    const gl = canvas.getContext('webgl2', { antialias: true, alpha: false, powerPreference: 'high-performance' });
    if (!gl) throw new Error('no WebGL');
    this.gl = gl;
    this.canvas = canvas;
    this.kill = kill;
    this.scale = 1;
    const map = kill.map;
    const mood = (MOODS[map.id] ?? (map.snow ? MOODS[0] : map.indoors ? MOOD_IN : MOOD_OUT)).map(rgb);
    const [sky, fog, ground, wall, top, sun, fill, edge] = mood;
    this.mood = { sky, fog, ground: linear(ground), wall: linear(wall), top: linear(top), edge: linear(edge),
      sun: linear(sun).map((v) => v * (map.indoors ? 2.1 : 2.7)), glow: map.indoors ? [0, 0, 0] : sun, fill: linear(fill).map((v) => v * (map.indoors ? 2.6 : 1.6)) };
    this.shapes = new Shapes(map);
    const spots = [];
    for (const s of [kill.killer, kill.victim]) {
      for (const t of [kill.start, 0]) { const b = kill.body(s, t); if (b) spots.push(b.p); }
    }
    this.spots = spots.length ? spots : [[0, 0, 0]];
    this.crowd = crowding(map, this.spots);
    // The sun stands low off the line of the shot, so what it was shot at has
    // a lit side and a dark one.
    const a = kill.body(kill.killer, 0)?.p ?? [1, 0, 0];
    const b = kill.body(kill.victim, 0)?.p ?? [0, 0, 0];
    const along = atan2(b[2] - a[2], b[0] - a[0]);
    this.sun = norm([cos(along + 2.2), map.indoors ? 1.15 : 0.72, sin(along + 2.2)]);
    this.parts = new Float32Array(PARTS * PART_N);
    this.cards = new Float32Array(CARDS * 6 * CARD_N);
    this.build();
  }

  program(vs, fs) {
    const gl = this.gl;
    const p = gl.createProgram();
    for (const [kind, src] of [[gl.VERTEX_SHADER, vs], [gl.FRAGMENT_SHADER, fs]]) {
      const s = gl.createShader(kind);
      gl.shaderSource(s, src);
      gl.compileShader(s);
      gl.attachShader(p, s);
    }
    gl.linkProgram(p);
    return p;
  }

  build() {
    const gl = this.gl;
    const names = ['world', 'part', 'sky', 'fx', 'dark', 'darkPart'];
    const p = [this.program(WORLD_V, WORLD_F), this.program(HEAD + PART, PART_F), this.program(SKY_V, SKY_F), this.program(FX_V, FX_F),
      this.program(DARK_V, DARK_F), this.program(HEAD + PART, DARK_F)];
    this.prog = {};
    p.forEach((q, i) => {
      if (!gl.getProgramParameter(q, gl.LINK_STATUS)) {
        if (gl.isContextLost()) return;
        throw new Error(`${names[i]}: ${gl.getProgramInfoLog(q)} ${gl.getAttachedShaders(q).map((s) => gl.getShaderInfoLog(s)).join(' ')}`);
      }
      const u = {};
      for (let k = gl.getProgramParameter(q, gl.ACTIVE_UNIFORMS) - 1; k >= 0; k--) { const n = gl.getActiveUniform(q, k).name; u[n] = gl.getUniformLocation(q, n); }
      this.prog[names[i]] = { q, u };
    });
    const buffer = (data, use = gl.STATIC_DRAW, kind = gl.ARRAY_BUFFER) => {
      const b = gl.createBuffer();
      gl.bindBuffer(kind, b);
      gl.bufferData(kind, data, use);
      return b;
    };
    const attr = (i, n, stride, off, per = 0) => {
      gl.enableVertexAttribArray(i);
      gl.vertexAttribPointer(i, n, gl.FLOAT, false, stride * 4, off * 4);
      gl.vertexAttribDivisor(i, per);
    };
    this.worldVao = gl.createVertexArray();
    gl.bindVertexArray(this.worldVao);
    buffer(this.shapes.data);
    attr(0, 3, V, 0); attr(1, 3, V, 3); attr(2, 4, V, 6); attr(3, 2, V, 10);
    const cube = roundedBox(3);
    this.partVao = gl.createVertexArray();
    gl.bindVertexArray(this.partVao);
    buffer(cube.v);
    attr(0, 3, 6, 0); attr(1, 3, 6, 3);
    buffer(cube.f, gl.STATIC_DRAW, gl.ELEMENT_ARRAY_BUFFER);
    this.partLen = cube.f.length;
    this.partBuf = buffer(this.parts.byteLength, gl.DYNAMIC_DRAW);
    this.partFrom = (first) => {
      gl.bindBuffer(gl.ARRAY_BUFFER, this.partBuf);
      for (let k = 0; k < 7; k++) attr(2 + k, 4, PART_N, first * PART_N + k * 4, 1);
    };
    this.partFrom(0);
    this.fxVao = gl.createVertexArray();
    gl.bindVertexArray(this.fxVao);
    this.fxBuf = buffer(this.cards.byteLength, gl.DYNAMIC_DRAW);
    attr(0, 3, CARD_N, 0); attr(1, 3, CARD_N, 3); attr(2, 4, CARD_N, 6);
    this.skyVao = gl.createVertexArray();
    gl.bindVertexArray(null);
    const texture = (unit, kind, wraps, more = []) => {
      const t = gl.createTexture();
      gl.activeTexture(gl.TEXTURE0 + unit);
      gl.bindTexture(kind, t);
      const knobs = [[gl.TEXTURE_MIN_FILTER, gl.LINEAR], [gl.TEXTURE_MAG_FILTER, gl.LINEAR], ...wraps.map((w) => [w, gl.CLAMP_TO_EDGE]), ...more];
      for (const [k, v] of knobs) gl.texParameteri(kind, k, v);
      return t;
    };
    const c = this.crowd;
    this.crowdTex = texture(1, gl.TEXTURE_3D, [gl.TEXTURE_WRAP_S, gl.TEXTURE_WRAP_T, gl.TEXTURE_WRAP_R]);
    gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
    gl.texImage3D(gl.TEXTURE_3D, 0, gl.R8, c.n[0], c.n[1], c.n[2], 0, gl.RED, gl.UNSIGNED_BYTE, c.bytes);
    this.shadeTex = texture(0, gl.TEXTURE_2D, [gl.TEXTURE_WRAP_S, gl.TEXTURE_WRAP_T],
      [[gl.TEXTURE_COMPARE_MODE, gl.COMPARE_REF_TO_TEXTURE], [gl.TEXTURE_COMPARE_FUNC, gl.LEQUAL]]);
    gl.texStorage2D(gl.TEXTURE_2D, 1, gl.DEPTH_COMPONENT24, SHADOW, SHADOW);
    this.shadeFbo = gl.createFramebuffer();
    gl.bindFramebuffer(gl.FRAMEBUFFER, this.shadeFbo);
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.DEPTH_ATTACHMENT, gl.TEXTURE_2D, this.shadeTex, 0);
    gl.drawBuffers([gl.NONE]);
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    gl.enable(gl.DEPTH_TEST);
    gl.depthFunc(gl.LEQUAL);
  }

  size() {
    const c = this.canvas;
    const dpr = min(devicePixelRatio || 1, 2) * this.scale;
    const [w, h] = [max(1, round(c.clientWidth * dpr)), max(1, round(c.clientHeight * dpr))];
    if (c.width !== w || c.height !== h) [c.width, c.height] = [w, h];
    this.aspect = w / h;
    this.tall = h;
  }

  /* One rounded box: `m` its place, its half sizes, how it is rounded
     across and at its ends, its top's width against its foot's, its paint. */
  part(m, [hx, hy, hz], [rx, ry], taper, kind, color, rim = 0, trim = null) {
    if (this.partN >= PARTS) return;
    const p = this.parts;
    let i = this.partN++ * PART_N;
    p[i++] = m[0]; p[i++] = m[1]; p[i++] = m[2]; p[i++] = m[9];
    p[i++] = m[3]; p[i++] = m[4]; p[i++] = m[5]; p[i++] = m[10];
    p[i++] = m[6]; p[i++] = m[7]; p[i++] = m[8]; p[i++] = m[11];
    p[i++] = hx; p[i++] = hy; p[i++] = hz; p[i++] = rim;
    p[i++] = rx; p[i++] = ry; p[i++] = taper; p[i++] = kind;
    p[i++] = color[0]; p[i++] = color[1]; p[i++] = color[2]; p[i++] = this.dims;
    p[i++] = trim ? trim[0] : 0; p[i++] = trim ? trim[1] : 0; p[i++] = trim ? trim[2] : 0; p[i] = trim ? trim[3] : 2;
  }

  // A limb from `a` to `b`, in `m`'s space.
  limb(m, a, b, r0, r1, kind, color, rim) {
    const d = sub(b, a);
    const l = len(d);
    const y = norm(d);
    const x = norm(cross(y, abs(y[2]) < 0.9 ? [0, 0, 1] : [1, 0, 0]));
    const w = within(m, place(x, y, cross(x, y), lerp3(a, b, 0.5)));
    this.part(w, [r0, l / 2 + r0 * 0.4, r0], [r0, r0 * 0.5], r1 / r0, kind, color, rim);
  }

  // A card between `a` and `b`, turned to the eye; or a square one at `a`.
  streak(a, b, w, color, k, kind = 2) {
    const side = norm(cross(sub(b, a), sub(this.eye, lerp3(a, b, 0.5))));
    const wa = max(w, len(sub(a, this.eye)) * this.px * 2.6);
    const wb = max(w, len(sub(b, this.eye)) * this.px * 2.6);
    this.card([add(a, side, -wa), add(b, side, -wb), add(b, side, wb), add(a, side, wa)], color, k, kind);
  }

  glow(p, r, color, k, kind = 0, turn = 0) {
    const [c, s] = [cos(turn) * r, sin(turn) * r];
    const x = add(this.right.map((v) => v * c), this.up, s);
    const y = add(this.up.map((v) => v * c), this.right, -s);
    this.card([sub(sub(p, x), y), sub(add(p, x), y), add(add(p, x), y), add(sub(p, x), y)], color, k, kind);
  }

  // Laid on a floor.
  flat(p, r, color, k, kind = 5) {
    this.card([[p[0] - r, p[1], p[2] - r], [p[0] + r, p[1], p[2] - r], [p[0] + r, p[1], p[2] + r], [p[0] - r, p[1], p[2] + r]], color, k, kind);
  }

  card(q, c, a, kind) {
    if (this.cardN >= CARDS || a <= 0) return;
    const d = this.cards;
    let i = this.cardN++ * 6 * CARD_N;
    for (const k of [0, 1, 2, 0, 2, 3]) {
      d[i++] = q[k][0]; d[i++] = q[k][1]; d[i++] = q[k][2];
      d[i++] = k === 1 || k === 2 ? 1 : -1; d[i++] = k > 1 ? 1 : -1; d[i++] = kind;
      d[i++] = c[0]; d[i++] = c[1]; d[i++] = c[2]; d[i++] = a;
    }
  }

  // The camera: where, which way (forward, right, up), how much of up and
  // down it takes in (rad), and how far down the picture its middle is.
  look(cam) {
    this.size();
    this.eye = cam.eye;
    this.fwd = cam.fwd;
    this.right = cam.right;
    this.up = cam.up;
    this.ty = Math.tan(cam.fov / 2);
    this.cy = cam.cy;
    this.px = 2 * this.ty / this.tall;
    this.view = this.project(this.ty, 0.05, 400);
    this.partN = 0;
    this.cardN = 0;
    this.dims = 1;
  }

  project(ty, near, far) {
    const { right: r, up: u, fwd: f, eye: e } = this;
    const [sx, sy] = [1 / (ty * this.aspect), 1 / ty];
    const [a, b] = [(far + near) / (far - near), 2 * far * near / (far - near)];
    const y0 = 1 - 2 * this.cy;
    const row = (v) => [v[0], v[1], v[2], -dot(v, e)];
    const [R, U, F] = [row(r), row(u), row(f)];
    const out = new Float32Array(16);
    for (let c = 0; c < 4; c++) {
      out[c * 4] = R[c] * sx;
      out[c * 4 + 1] = U[c] * sy + F[c] * y0;
      out[c * 4 + 2] = F[c] * a - (c === 3 ? b : 0);
      out[c * 4 + 3] = F[c];
    }
    return out;
  }

  // Where `p` is on the page, CSS px from its top left; null behind the eye.
  screen(p) {
    const m = this.view;
    const q = [0, 1, 3].map((r) => m[r] * p[0] + m[4 + r] * p[1] + m[8 + r] * p[2] + m[12 + r]);
    if (q[2] < 0.1) return null;
    return [(q[0] / q[2] * 0.5 + 0.5) * this.canvas.clientWidth, (0.5 - q[1] / q[2] * 0.5) * this.canvas.clientHeight, q[2]];
  }

  sunView(mid, r) {
    const f = this.sun.map((v) => -v);
    const x = norm(cross(f, [0, 1, 0]));
    const y = cross(x, f);
    // In whole texels, or its edges crawl as it follows.
    const texel = 2 * r / SHADOW;
    const [cx, cy] = [round(dot(mid, x) / texel) * texel, round(dot(mid, y) / texel) * texel];
    const [deep, cz] = [90, dot(mid, f)];
    const out = new Float32Array(16);
    for (let c = 0; c < 3; c++) {
      out[c * 4] = x[c] / r;
      out[c * 4 + 1] = y[c] / r;
      out[c * 4 + 2] = f[c] / deep;
    }
    out[12] = -cx / r;
    out[13] = -cy / r;
    out[14] = -cz / deep;
    out[15] = 1;
    return out;
  }

  /* What `part` and the cards were given, drawn. `solid` of the parts are in
     the picture, those to `dark` only cast a shadow, the rest are in the
     hands of whose eyes these are. */
  draw({ solid, dark, dim, focus, reach, haze, cut }) {
    const gl = this.gl;
    const m = this.mood;
    const sunView = this.sunView(focus, reach);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.partBuf);
    gl.bufferSubData(gl.ARRAY_BUFFER, 0, this.parts, 0, this.partN * PART_N);
    const parts = (first, n) => {
      if (n <= 0) return;
      this.partFrom(first);
      gl.drawElementsInstanced(gl.TRIANGLES, this.partLen, gl.UNSIGNED_SHORT, 0, n);
    };
    gl.bindFramebuffer(gl.FRAMEBUFFER, this.shadeFbo);
    gl.viewport(0, 0, SHADOW, SHADOW);
    gl.depthMask(true);
    gl.clear(gl.DEPTH_BUFFER_BIT);
    gl.disable(gl.BLEND);
    gl.disable(gl.CULL_FACE);
    gl.enable(gl.POLYGON_OFFSET_FILL);
    gl.polygonOffset(1.5, 3);
    for (const [name, vao, go] of [['dark', this.worldVao, () => gl.drawArrays(gl.TRIANGLES, 0, this.shapes.count)],
      ['darkPart', this.partVao, () => parts(0, dark)]]) {
      const { q, u } = this.prog[name];
      gl.useProgram(q);
      gl.uniformMatrix4fv(u.uView, false, sunView);
      gl.uniform1f(u.uCut, cut);
      gl.bindVertexArray(vao);
      go();
    }
    gl.disable(gl.POLYGON_OFFSET_FILL);
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    gl.viewport(0, 0, this.canvas.width, this.canvas.height);
    gl.clear(gl.DEPTH_BUFFER_BIT);
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, this.shadeTex);
    gl.activeTexture(gl.TEXTURE1);
    gl.bindTexture(gl.TEXTURE_3D, this.crowdTex);

    const vec = (u, of) => { for (const k in of) gl[`uniform${of[k].length}fv`](u[k], of[k]); };
    const lit = (name) => {
      const { q, u } = this.prog[name];
      gl.useProgram(q);
      gl.uniformMatrix4fv(u.uView, false, this.view);
      gl.uniformMatrix4fv(u.uSunView, false, sunView);
      gl.uniform1i(u.uShade, 0);
      gl.uniform1i(u.uCrowd, 1);
      vec(u, { uSun: this.sun, uSunCol: m.sun, uFill: m.fill, uEye: this.eye, uFog: m.fog, uSkyCol: m.sky, uDim: [dim],
        uHaze: [haze[0], haze[1], this.crowd.cell, 2 * reach / SHADOW * 1.2],
        uVolLo: this.crowd.lo, uVolSize: this.crowd.n.map((v) => v * this.crowd.cell) });
      return u;
    };
    let u = lit('part');
    vec(u, { uLit: [0], uGold: linear(GOLD) });
    gl.bindVertexArray(this.partVao);
    gl.enable(gl.CULL_FACE);
    parts(0, solid);
    gl.disable(gl.CULL_FACE);
    vec(lit('world'), { uGround: m.ground, uWall: m.wall, uTop: m.top, uEdge: m.edge, uPx: [this.px] });
    gl.bindVertexArray(this.worldVao);
    gl.drawArrays(gl.TRIANGLES, 0, this.shapes.count);

    gl.useProgram(this.prog.sky.q);
    vec(this.prog.sky.u, { uF: this.fwd, uR: this.right, uU: this.up, uLens: [this.ty * this.aspect, this.ty, 1 - 2 * this.cy, 0],
      uSkyCol: m.sky, uFogCol: m.fog, uSunD: this.sun, uSunC: m.glow, uDark: [mix(1, 0.5, dim)] });
    gl.bindVertexArray(this.skyVao);
    gl.drawArrays(gl.TRIANGLES, 0, 3);

    if (this.cardN) {
      gl.bindBuffer(gl.ARRAY_BUFFER, this.fxBuf);
      gl.bufferSubData(gl.ARRAY_BUFFER, 0, this.cards, 0, this.cardN * 6 * CARD_N);
      gl.useProgram(this.prog.fx.q);
      gl.uniformMatrix4fv(this.prog.fx.u.uView, false, this.view);
      gl.enable(gl.BLEND);
      gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
      gl.depthMask(false);
      gl.bindVertexArray(this.fxVao);
      gl.drawArrays(gl.TRIANGLES, 0, this.cardN * 6);
      gl.depthMask(true);
      gl.disable(gl.BLEND);
    }
    if (this.partN > dark) {
      // The hands are nearer than any wall, and never narrowed by a scope.
      u = lit('part');
      gl.uniformMatrix4fv(u.uView, false, this.project(Math.tan(0.5), 0.02, 10));
      gl.uniform1f(u.uLit, 1);
      gl.depthRange(0, 0.05);
      gl.enable(gl.CULL_FACE);
      gl.bindVertexArray(this.partVao);
      parts(dark, this.partN - dark);
      gl.disable(gl.CULL_FACE);
      gl.depthRange(0, 1);
    }
    gl.bindVertexArray(null);
  }

  free() { this.gl.getExtension('WEBGL_lose_context')?.loseContext(); }
}

/* ── who and what is in it ─────────────────────────────────────────── */

const WOOD = linear(rgb('94704a'));
const TWIG = linear(rgb('84633f'));
const STEEL = linear(rgb('2a2c2f'));
const DARKER = linear(rgb('17181a'));
const WHITE = [0.86, 0.84, 0.78];
const PUPIL = linear(rgb('3a2113'));
const sideOf = (team) => linear(SIDE[team & 1]);
// How hot a colour a gun's round has.
const HOT = [1, 0.78, 0.38];
const roundsLight = (cause) => (cause === 110 || cause === 111 ? [0.4, 0.9, 1] : GUNS[cause]?.[5] ?? HOT);

// A gun, its grip at `m`'s middle and its muzzle along `m`'s x. How far off
// the muzzle is.
function gun(st, m, arm, rim) {
  const [long, thick, stock, scope, , light] = GUNS[arm] ?? GUNS[1];
  const box = (x, y, z, hx, hy, hz, color = STEEL, kind = 3, r = 0.012, taper = 1) =>
    st.part(within(m, moved([x, y, z])), [hx, hy, hz], [r, r], taper, kind, color, rim);
  if (arm === 8) {
    for (const z of [-0.055, 0.055]) box(0.55, 0.02, z, 0.48, 0.012, 0.03, light, 4, 0.012);
    box(0.03, 0.01, 0, 0.035, 0.03, 0.075);
    return 1;
  }
  const body = min(long * 0.55, 0.46);
  box(body / 2 - 0.04, 0.03, 0, body / 2 + 0.05, thick, thick * 0.62);
  st.limb(m, [body * 0.8, 0.045, 0], [long, 0.045, 0], thick * (arm === 6 || arm === 15 ? 0.85 : 0.34), thick * (arm === 6 || arm === 15 ? 0.85 : 0.34), 3, DARKER, rim);
  if (scope || long > 0.9) st.limb(m, [long - 0.07, 0.045, 0], [long + 0.02, 0.045, 0], thick * 0.55, thick * 0.55, 3, STEEL, rim);
  box(-0.005, -0.06, 0, 0.022, 0.06, 0.018);
  if (stock) box(-stock * 0.62, 0.005, 0, stock * 0.5, thick * 0.85, thick * 0.42, STEEL, 3, 0.02);
  if (arm !== 6 && arm !== 3) box(body * 0.52, -0.075, 0, 0.032, 0.075, 0.018, DARKER);
  if (scope) {
    const l = scope > 1 ? 0.13 : 0.06;
    st.limb(m, [0.1 - l, 0.03 + thick + 0.045, 0], [0.1 + l, 0.03 + thick + 0.045, 0], 0.03, 0.034, 3, DARKER, rim);
    box(0.1 - l - 0.014, 0.03 + thick + 0.045, 0, 0.006, 0.022, 0.022, [0.02, 0.05, 0.10], 5, 0.022);
  }
  if (light) for (const z of [-1, 1]) box(body * 0.5, 0.05, z * thick * 0.6, body * 0.32, 0.008, 0.006, light, 4, 0.006);
  return long;
}

const FORE = 0.33;

// Triple T: one log with a face, on twigs. `m` is where his feet are, his
// front along x. Returns where his gun's muzzle and his eyes are.
function tripleT(st, b, look) {
  const { team, arm, rim = 0, flare = 0, dead = null, swing = null, held = true } = look;
  const paint = sideOf(team);
  const shine = rim + 10 * round(clamp(flare, 0, 1) * 100);
  const speed = hypot(b.go[0], b.go[2]);
  const ahead = [cos(b.yaw), 0, sin(b.yaw)];
  const side = [-sin(b.yaw), 0, cos(b.yaw)];
  const run = dead ? 0 : clamp(speed / 5.5, 0, 1.15);
  const step = b.gone / 2.3 * 2 * PI;
  const low = b.f & CROUCHED ? 1 : 0;
  const air = b.f & AIR ? 1 : 0;
  const ride = b.f & RIDING && !held ? 1 : 0;
  const limp = dead ? ease(dead.age / 300) : 0;
  let m = place(ahead, [0, 1, 0], side, b.p);
  if (dead) {
    // Felled: turned over his feet, away from what hit him, and thrown.
    const k = clamp(dead.age / FALL, 0, 1);
    const down = k * k * (2.2 - 1.2 * k) + (dead.age > FALL ? 0.05 * exp(-(dead.age - FALL) / 90) * abs(sin((dead.age - FALL) / 45)) * -1 : 0);
    const axis = [dead.dir[2], 0, -dead.dir[0]];
    const t = spin(axis, down * (PI / 2 - dead.tilt));
    m = within(moved([dead.p[0], dead.p[1] + 0.2 * down, dead.p[2]]), within(t, place(ahead, [0, 1, 0], side, [0, 0, 0])));
  } else if (speed > 0.4 && !ride) {
    // Into his run.
    const to = [b.go[0] / speed, 0, b.go[2] / speed];
    const t = spin([to[2], 0, -to[0]], 0.13 * run);
    m = within(moved(b.p), within(t, place(ahead, [0, 1, 0], side, [0, 0, 0])));
  }
  const bob = run * 0.045 * abs(sin(step)) - 0.02 * run;
  const hip = mix(mix(0.74, 0.40, low), 0.52, ride) + bob;
  const way = speed > 0.3 ? [dot(b.go, ahead) / speed, dot(b.go, side) / speed] : [1, 0];

  // The log leans over his gun.
  const bow = mix(0.12 + 0.10 * low + 0.05 * run, -0.05, limp) - clamp(b.pitch, -0.7, 0.7) * 0.18 * (1 - limp);
  const log = within(m, within(moved([-0.02, hip - 0.04, 0]), spin([0, 0, 1], -bow)));
  const TALL = 0.545;
  st.part(within(log, moved([0, TALL, 0])), [0.215, TALL, 0.2], [0.3, 0.02], 0.96, 2, WOOD, shine, [...paint, 0.62]);
  const upright = (x, y, z, h, r, kind, color, tilt = 0) =>
    st.part(within(log, within(moved([x, y, z]), spin([0, 0, 1], tilt))), h, r, 1, kind, color, shine);
  const shut = dead ? clamp(dead.age / 200, 0, 1) : 0;
  for (const z of [-0.082, 0.082]) {
    upright(0.172, 0.80, z, [0.05, 0.062, 0.062], [0.062, 0.062], 5, WHITE);
    if (shut < 0.5) upright(0.213, 0.795, z * 0.93, [0.016, 0.030, 0.030], [0.03, 0.03], 5, PUPIL);
    // The brow comes down over it, shut for good once he is dead.
    st.part(within(log, within(moved([0.188, mix(0.868, 0.81, shut), z]), spin([1, 0, 0], z > 0 ? 0.22 : -0.22))),
      [0.05, mix(0.022, 0.06, shut), 0.078], [0.03, 0.02], 1, 1, TWIG, shine);
  }
  st.limb(log, [0.17, 0.78, 0], [0.292, 0.625, 0], 0.028, 0.052, 1, WOOD, shine);

  // Legs: two bones to a foot that strides, tucks up in the air, or trails.
  for (const z of [-1, 1]) {
    const s = step + (z > 0 ? PI : 0);
    const h = [-0.02, hip, z * 0.095];
    let foot = [0.44 * run * cos(s) * way[0], 0.055 + 0.24 * run * max(0, sin(s)), z * 0.11 + 0.44 * run * cos(s) * way[1]];
    let toe = run * max(0, sin(s)) * -0.7;
    if (air) { foot = [mix(0.16, -0.2, z > 0 ? 1 : 0), 0.26 + 0.08 * z, z * 0.12]; toe = -0.5; }
    if (ride) foot = [0.42, 0.16, z * 0.16];
    if (!run && !air && !ride) foot[0] = z * 0.09 * (1 + low);
    if (dead) foot = lerp3(foot, [0.1 * z - 0.05, 0.08, z * 0.2], limp);
    const [knee, end] = bend(h, foot, 0.37, 0.37, [1, 0, z * 0.25]);
    st.limb(m, h, knee, 0.052, 0.042, 1, TWIG, shine);
    st.limb(m, knee, end, 0.044, 0.034, 1, TWIG, shine);
    st.part(within(m, within(moved(end), within(spin([0, 0, 1], toe), moved([0.075, -0.012, 0])))),
      [0.145, 0.045, 0.062], [0.06, 0.03], 0.8, 0, paint, shine);
  }

  // The gun, along where he looks, and both hands on it.
  const reload = b.f & RELOAD && !dead ? 1 : 0;
  const strike = swing && swing.what !== 'throw' ? sin(clamp(swing.k * 1.6, 0, 1) * PI) : 0;
  const lift = mix(b.pitch, -0.5, reload * 0.6);
  let grip = [0.27 + strike * 0.28, mix(1.17, 0.83, low) - (ride ? 0.2 : 0) + bob, 0.15];
  let g = place([cos(lift), sin(lift), 0], [-sin(lift), cos(lift), 0], [0, 0, 1], grip);
  g = within(g, spin([0, 1, 0], strike * 0.9 - 0.02));
  const hands = [];
  let muzzle = at(m, add(grip, [cos(lift), sin(lift), 0], 0.6));
  if (dead) {
    // It leaves his hands and lies where it fell.
    const t = min(dead.age / 1000, 0.55);
    const y = max(0.05, max(0, dead.p[1] - dead.floor) + 1.15 + 1.2 * t - 7.5 * t * t);
    const w = within(place(ahead, [0, 1, 0], side, [dead.p[0] + dead.dir[2] * 0.7 * t + dead.dir[0] * t, dead.floor + y, dead.p[2] - dead.dir[0] * 0.7 * t + dead.dir[2] * t]),
      within(spin([0, 1, 0], t * 3), spin([1, 0, 0], ease(t / 0.55) * PI / 2)));
    if (held) gun(st, w, arm, 0);
    const fling = ease(dead.age / 260);
    hands.push(lerp3(at(g, [0, 0, 0]), [0.12, 1.45, 0.42], fling), lerp3(at(g, [FORE, 0, 0]), [0.2, 1.38, -0.42], fling));
  } else if (held) {
    const far = gun(st, within(m, g), arm, shine);
    muzzle = at(within(m, g), [far, 0.045, 0]);
    const fore = min(FORE, far * 0.5);
    hands.push(at(g, [0, -0.045, 0]), at(g, [reload ? 0.1 : fore, reload ? -0.2 : -0.02, 0]));
  } else {
    hands.push([0.4, 0.8, 0.2], [0.4, 0.8, -0.2]);
  }
  const shoulder = (z) => at(within(moved([-0.02, hip - 0.04, 0]), spin([0, 0, 1], -bow)), [0.02, 0.52, z]);
  if (swing?.what === 'throw') {
    const k = swing.k;
    hands[1] = [mix(-0.3, 0.6, ease(k * 2)), mix(1.75, 1.0, ease(k * 1.6 - 0.4)), -0.25];
  }
  hands.forEach((hand, i) => {
    const z = i ? -0.2 : 0.2;
    const [elbow, end] = bend(shoulder(z), hand, 0.33, 0.33, [-0.3, -1, i ? -0.6 : 0.7]);
    st.limb(m, shoulder(z), elbow, 0.04, 0.032, 1, TWIG, shine);
    st.limb(m, elbow, end, 0.034, 0.028, 1, TWIG, shine);
    st.part(within(m, moved(end)), [0.055, 0.04, 0.045], [0.03, 0.03], 0.9, 1, TWIG, shine);
  });
  return { muzzle, eyes: at(log, [0.2, 0.82, 0]), top: at(log, [0, 1.1, 0]), turn: m };
}

// What he sees of himself: the gun low on the right, kicking, and two hands.
function inHands(st, arm, kick, sway, swing) {
  const strike = swing && swing.what !== 'throw' ? sin(clamp(swing.k * 1.5, 0, 1) * PI) : 0;
  const thrown = swing?.what === 'throw' ? sin(clamp(swing.k * 1.3, 0, 1) * PI) : 0;
  const o = add(add(add(st.eye, st.fwd, 0.72 - kick * 0.09 + strike * 0.22), st.right, (st.aspect < 0.8 ? 0.17 : 0.29) - strike * 0.12 + sway[0]), st.up, -0.30 + strike * 0.05 + sway[1] - thrown * 0.12);
  const m = within(place(st.fwd, st.up, st.right, o), within(spin([0, 0, 1], 0.03 + kick * 0.13), spin([0, 1, 0], 0.09 + strike * 0.8)));
  const far = gun(st, m, arm, 0);
  const hand = (p, r) => st.part(within(m, moved(p)), r, [0.03, 0.03], 0.9, 1, TWIG, 0);
  const fore = min(FORE, far * 0.5);
  hand([-0.01, -0.05, 0.005], [0.045, 0.05, 0.04]);
  st.limb(m, [-0.02, -0.07, 0.01], [-0.42, -0.24, 0.12], 0.034, 0.05, 1, TWIG, 0);
  if (!thrown) {
    hand([fore, -0.035, -0.012], [0.06, 0.035, 0.045]);
    st.limb(m, [fore - 0.01, -0.05, -0.02], [fore - 0.36, -0.28, -0.3], 0.03, 0.048, 1, TWIG, 0);
  }
  return at(m, [far, 0.045, 0]);
}

// What is driven: `m` its bottom's middle, its front along x.
function hull(st, h, v) {
  const [cy, sy, cp, sp, cr, sr] = [cos(v[3]), sin(v[3]), cos(v[4]), sin(v[4]), cos(v[5]), sin(v[5])];
  const x = [cy * cp, sp, sy * cp];
  const flat = [-sy, 0, cy];
  const up = cross(flat, x);
  const y = add(up.map((q) => q * cr), flat, sr);
  const m = place(x, y, cross(x, y), [v[0], v[1], v[2]]);
  const [L, H, W] = h.size.length === 3 ? h.size : [2.8, 0.9, 1.1];
  const box = (p, s, r, taper, kind, color) => st.part(within(m, moved(p)), s, r, taper, kind, color);
  const body = linear(rgb('8b8f94'));
  const paint = sideOf(h.team ?? 0);
  if (h.kind === 'truck') {
    const wheel = L * 0.155;
    box([0, wheel + H * 0.28, 0], [L, H * 0.30, W * 0.96], [0.12, 0.05], 0.94, 3, body);
    box([L * 0.12, wheel + H * 0.78, 0], [L * 0.62, H * 0.36, W * 0.90], [0.06, 0.03], 0.52, 3, body);
    box([L * 0.13, wheel + H * 0.80, 0], [L * 0.52, H * 0.30, W * 0.905], [0.05, 0.03], 0.6, 3, DARKER);
    box([-L * 0.62, wheel + H * 0.62, 0], [L * 0.34, 0.03, W * 0.8], [0.05, 0.02], 1, 3, DARKER);
    for (const s of [-1, 1]) {
      box([L * 0.985 * s, wheel + H * 0.40, 0], [0.03, 0.03, W * 0.84], [0.02, 0.02], 1, 4, s > 0 ? [1, 0.95, 0.85] : paint);
      box([-L * 0.02, wheel + H * 0.60, W * 0.93 * s], [L * 0.86, 0.025, 0.02], [0.02, 0.02], 1, 0, paint);
      for (const e of [-1, 1]) {
        const o = [L * 0.66 * e, wheel, W * 0.88 * s];
        st.part(within(m, place([1, 0, 0], [0, 0, 1], [0, -1, 0], o)), [wheel, 0.16, wheel], [wheel, 0.04], 1, 0, DARKER);
        st.part(within(m, place([1, 0, 0], [0, 0, 1], [0, -1, 0], o)), [wheel * 0.5, 0.17, wheel * 0.5], [wheel, 0.03], 1, 3, body);
      }
    }
    return m;
  }
  // A one-seater: a lofted body, its wings or skids, its engines alight.
  const wing = h.kind === 'flier';
  box([0, H * 0.55, 0], [L, H * 0.34, W * (wing ? 0.32 : 0.55)], [0.3, 0.2], 0.6, 3, paint.map((c) => c * 0.55 + 0.05));
  box([L * 0.15, H * 0.8, 0], [L * 0.42, H * 0.22, W * 0.24], [0.3, 0.15], 0.5, 3, DARKER);
  for (const s of [-1, 1]) {
    if (wing) box([-L * 0.2, H * 0.45, W * 0.62 * s], [L * 0.32, 0.07, W * 0.38], [0.1, 0.05], 0.8, 3, paint);
    else box([0, H * 0.25, W * 0.7 * s], [L * 0.8, H * 0.14, W * 0.16], [0.1, 0.06], 0.8, 3, paint);
    box([-L * 0.98, H * 0.5, W * 0.22 * s], [0.05, 0.1, 0.1], [0.1, 0.05], 1, 4, [0.4, 0.8, 1]);
  }
  return m;
}

// Siege's minion: a squat machine with one eye.
function minion(st, v, team) {
  const [c, s] = [cos(v[3]), sin(v[3])];
  const m = place([c, 0, s], [0, 1, 0], [-s, 0, c], [v[0], v[1], v[2]]);
  const box = (p, h, r, taper, kind, color) => st.part(within(m, moved(p)), h, r, taper, kind, color);
  const paint = sideOf(team);
  box([0, 1.02, 0], [0.24, 0.26, 0.26], [0.14, 0.12], 0.8, 3, linear(rgb('5c6066')));
  box([0.0, 1.3, 0], [0.18, 0.05, 0.2], [0.1, 0.04], 0.7, 0, paint);
  box([0.23, 1.08, 0], [0.02, 0.05, 0.1], [0.04, 0.05], 1, 4, SIDE[team & 1]);
  for (const z of [-1, 1]) {
    const k = sin(v.gone / 1.3 * 2 * PI + (z > 0 ? PI : 0)) * clamp(hypot(v.go[0], v.go[2]) / 2.5, 0, 1);
    const [knee, end] = bend([0, 0.82, z * 0.17], [0.26 * k, 0.05 + 0.1 * max(0, -k), z * 0.2], 0.42, 0.42, [1, 0, 0]);
    st.limb(m, [0, 0.82, z * 0.17], knee, 0.05, 0.045, 3, STEEL);
    st.limb(m, knee, end, 0.05, 0.05, 3, STEEL);
    box([end[0] + 0.05, 0.04, end[2]], [0.13, 0.04, 0.08], [0.03, 0.02], 0.8, 0, paint);
    st.limb(m, [0.05, 1.05, z * 0.3], [0.42, 0.98, z * 0.3], 0.05, 0.035, 3, DARKER);
  }
}

/* ── light, smoke and splinters ────────────────────────────────────── */

const BLUE = [0.35, 0.68, 1];
const FIRE = [1, 0.55, 0.18];
const SMOKE = [0.09, 0.085, 0.08];

// Bits thrown from `p`, mostly along `dir`: `age` s old, `life` s long.
function burst(st, p, dir, age, life, n, seed, speed, size, color, fall = 6) {
  if (age < 0 || age > life) return;
  for (let i = 0; i < n; i++) {
    const [a, b, c, d] = [dice(seed + i * 4), dice(seed + i * 4 + 1), dice(seed + i * 4 + 2), dice(seed + i * 4 + 3)];
    const v = add([a * 2 - 1, b * 1.6 - 0.45, c * 2 - 1], dir, 0.9);
    const s = speed * (0.35 + 0.9 * d);
    const slow = (1 - exp(-age * 5)) / 5;
    const on = (t) => [p[0] + v[0] * s * t, p[1] + v[1] * s * t - fall * age * age * 0.5, p[2] + v[2] * s * t];
    const k = 1 - age / (life * (0.5 + 0.5 * b));
    if (k > 0) st.streak(on(max(0, slow - 0.02)), on(slow), size, color, k);
  }
}

function blast(st, b, age) {
  if (age < 0 || age > 1.4) return;
  const big = clamp((b.r || 5) / 5, 0.5, 1.6);
  const cold = b.kind === 'sticky' || b.kind === 'ion' || b.kind === 'shard' || b.kind === 'charged' || b.kind === 'bird';
  const c = cold ? BLUE : FIRE;
  const k = age / 0.45;
  if (k < 1) {
    st.glow(b.p, big * (1.2 + 3.2 * sqrt(k)), c, (1 - k) ** 1.5 * 1.3);
    st.glow(b.p, big * (0.7 + 1.4 * sqrt(k)), [1, 0.93, 0.8], (1 - k) ** 2 * 1.5);
    st.glow(b.p, big * 4 * sqrt(k), c, (1 - k) * 0.7, 1);
  }
  for (let i = 0; i < 9; i++) {
    const s = 0.4 + 1.5 * sqrt(age);
    const p = [b.p[0] + (dice(i + 50) * 2 - 1) * s * big, b.p[1] + dice(i + 70) * s * 1.1 * big, b.p[2] + (dice(i + 90) * 2 - 1) * s * big];
    // Thin where it hangs before the lens: what it did is behind it.
    const near = ease((dot(sub(p, st.eye), st.fwd) - 1.5) / 6);
    st.glow(p, big * (0.5 + 0.8 * sqrt(age)), SMOKE, clamp(age * 8, 0, 1) * (1 - age / 1.4) ** 1.6 * 0.6 * near, 3);
    if (age < 0.3) st.glow(p, big * 0.75, c, (1 - age / 0.3) * 0.9);
  }
  burst(st, b.p, [0, 0.5, 0], age, 0.8, 26, 400, 13 * big, 0.02, cold ? BLUE : HOT, 9);
}

// A round in the air.
function flying(st, r, v, t) {
  const p = [v[0], v[1], v[2]];
  const speed = len(v.go);
  const way = speed > 0.1 ? v.go.map((q) => q / speed) : [1, 0, 0];
  const m = () => { const y = norm(cross([0, 0, 1], way)); return place(way, len(y) < 0.5 ? [0, 1, 0] : y, cross(way, y), p); };
  if (r.kind === 'rocket' || r.kind === 'grenade' || r.kind === 'ball') {
    st.limb(moved([0, 0, 0]), add(p, way, -0.16), add(p, way, 0.16), 0.055, 0.04, 3, STEEL);
    if (r.kind !== 'ball') for (let i = 1; i < 14; i++) {
      const q = Kill.read(r, t - i * 24);
      if (!q || t - i * 24 < r.t) break;
      st.glow([q[0], q[1], q[2]], 0.09 + i * 0.022, i < 4 && r.kind === 'rocket' ? FIRE : [0.32, 0.31, 0.3], 0.55 * (1 - i / 14), i < 4 && r.kind === 'rocket' ? 0 : 3);
    }
    if (r.kind === 'rocket') st.glow(add(p, way, -0.25), 0.34, FIRE, 1);
    return;
  }
  if (r.kind === 'frag') {
    st.part(m(), [0.065, 0.075, 0.065], [0.06, 0.06], 1, 3, linear(rgb('5a6148')));
    st.glow(p, 0.2, HOT, 0.5 + 0.4 * sin(t / 25));
    return;
  }
  const c = r.kind === 'shard' ? [1, 0.45, 0.85] : r.kind === 'bird' ? [0.75, 0.93, 1] : BLUE;
  const s = r.kind === 'charged' || r.kind === 'bird' ? 2.2 : r.kind === 'sticky' ? 1.3 : 1;
  st.glow(p, 0.26 * s, c, 1);
  st.glow(p, 0.1 * s, [1, 1, 1], 1);
  if (r.kind === 'sticky') st.part(m(), [0.06, 0.06, 0.06], [0.06, 0.06], 1, 4, c);
  st.streak(add(p, way, -min(0.09 * speed * 0.18, 1.6)), p, 0.05 * s, c, 0.8);
}

/* ── the shot, the cameras and the picture ─────────────────────────── */

// How fast the sketch's clock runs at `t`, and how far round a camera has
// turned by itself by then (rad).
const pace = (t) => mix(1, SLOW_RATE, ease((t - SLOW[0] + 40) / 60) * (1 - ease((t - SLOW[1]) / 80)));
const swung = (t) => TURN / 1000 * (0.6 * t + 2.2 * clamp(t, SLOW[0], SLOW[1]));
// What is asked about the room behind a camera: the middle, and either side.
const SIDES = [[0, 0], [0.07, 0], [-0.07, 0], [0, 0.07], [0, -0.05]];

class Film {
  constructor(canvas, kill) {
    this.kill = kill;
    this.st = new Stage(canvas, kill);
    this.fell = new Map();
    this.behind = new Map();
    this.map = this.st.shapes;
    this.sound = null;
    const { killer, victim } = kill;
    this.deadAt = kill.body(victim, 0) ?? kill.body(victim, -40) ?? kill.body(killer, 0) ?? { p: [0, 0, 0], f: 0 };
    const v = this.deadAt.p;
    const k = kill.body(killer, 0)?.p ?? add(v, [6, 0, 0]);
    // Every place somebody else falls to the killer in this, to look round.
    const his = (x) => x[1] === killer && x[2] !== killer;
    this.targets = [...kill.kills, ...(kill.kills.some((x) => his(x) && abs(x[0]) < 2) ? [] : [[0, killer, victim]])].filter((x) => his(x) && kill.chain.some((c) => abs(c - x[0]) < 2))
      .map((x) => ({ t: x[0], s: x[2], p: (kill.body(x[2], x[0]) ?? this.deadAt).p }))
      .sort((a, b) => a.t - b.t || (a.s === victim) - (b.s === victim));
    // When each has been looked at long enough: once the next is there to be
    // seen, and well before he falls.
    this.targets.forEach((x, i) => {
      const next = this.targets[i + 1];
      const there = next ? this.life(next.s, next.t)?.t ?? -1e9 : 0;
      x.till = next ? max(min(max(x.t + 700, there + 60), next.t - 600), min(x.t, next.t - 350)) : 1e9;
    });
    this.far = len(sub(v, k));
    this.light(v, k);
    this.legs();
  }

  // The sun where it reaches the two of them, from the side if it can.
  light(v, k) {
    const st = this.st;
    if (this.kill.map.indoors) return;
    let best = -1e9;
    const along = atan2(v[2] - k[2], v[0] - k[0]);
    for (let i = 0; i < 10; i++) for (const y of [0.62, 1.1]) {
      const a = along + i / 12 * 2 * PI;
      const s = norm([cos(a), y, sin(a)]);
      const lit = (p) => (this.map.ray(add(p, [0, 1.1, 0]), s, 80) > 79 ? 1 : 0);
      // Best over the shoulder and off to a side: never behind what is seen.
      const score = lit(v) * 3 + lit(k) * 1.5 - y * 0.5 - abs(cos(a - along) + 0.45) * 0.9;
      if (score > best) { best = score; st.sun = s; }
    }
  }

  // The kills looked round one after another: those within a few metres are one
  // leg, gone between smoothly; to one further off it is a cut, not a flight
  // through the walls between. Each leg has its own place to stand.
  legs() {
    this.legsOf = [];
    this.targets.forEach((x, i) => {
      const last = this.targets[i - 1];
      const then = last && Kill.read(this.life(x.s, x.t) ?? { count: 0 }, last.t + 250);
      if (last && then && len(sub(x.p, last.p)) <= NEAR && hypot(then[0] - last.p[0], then[2] - last.p[2]) <= NEAR) { this.legsOf[this.legsOf.length - 1].of.push(x); return; }
      this.legsOf.push({ from: last ? last.till : -1e9, of: [x] });
    });
    this.legsOf.forEach((leg, i) => {
      leg.to = this.legsOf[i + 1]?.from ?? this.kill.end;
      this.stand(leg);
    });
  }

  // How far it has turned by itself from where it stood at the leg's last kill.
  swing(t, leg = this.legsOf[this.leg(t)]) { return swung(t) - swung(leg.of[leg.of.length - 1].t); }

  leg(t) { let i = this.legsOf.length - 1; while (i > 0 && t < this.legsOf[i].from) i--; return i; }

  // How far back there is room for, from `at` out along `out`, up to `far`,
  // with some to either side.
  room(at, out, far, sides = SIDES, among = undefined) {
    const flat = norm(cross(out, [0, 1, 0]));
    const over = cross(flat, out);
    let room = far;
    for (const [x, y] of sides) room = min(room, this.map.ray(at, norm(add(add(out, flat, x), over, y)), far + 0.35, among) - 0.3);
    return room;
  }

  // Where to stand to look round a leg's kills: on the killer's side, off to
  // whichever hand has the most room from before the kill until he lies, and
  // nothing parked in front.
  stand(leg) {
    const { t, s } = leg.of[leg.of.length - 1];
    const v = leg.of[leg.of.length - 1].p;
    const k = this.kill.body(this.kill.killer, t)?.p ?? add(v, [6, 0, 0]);
    const far = len(sub(v, k));
    const back = atan2(k[2] - v[2], k[0] - v[0]);
    const off = mix(1.35, 0.62, ease((far - 2) / 12));
    // What it must have room for most is the kill and the fall, then the rest.
    const at = [0, -300, -150, 100, 200, 300, 500, 800, -500, -800, -1100, -1400, 1200].map((q) => clamp(t + q, max(leg.from, this.kill.start), leg.to));
    const on = at.map((q) => this.aimed(q, leg));
    const about = this.map.near(on, AROUND + 1);
    const ways = [];
    const score = (way, sides, n) => {
      const [o, p] = way;
      const rooms = on.slice(0, n).map((q, i) => this.room(q, facing(back + o + swung(at[i]) - swung(t), p), AROUND, sides, about));
      const mean = (a) => a.reduce((x, y) => x + min(y, 4.5), 0) / a.length;
      const room = min(...rooms.slice(0, 8)) * 0.5 + mean(rooms.slice(0, 8)) * 0.25 + (n > 8 ? mean(rooms.slice(8)) * 0.25 : 1);
      const eye = add(on[0], facing(back + o, p), rooms[0] * 0.9);
      const sees = this.map.ray(eye, norm(sub(add(k, [0, 1.3, 0]), eye)), min(far, 8)) >= min(far, 8) * 0.9 ? 1 : 0;
      let cars = 0;
      at.forEach((q, i) => { if (i < min(n, 8) && this.parked(add(on[i], facing(back + o, p), max(0.7, rooms[i])), on[i], q, s)) cars += 0.6; });
      way[2] = room * 1.6 - abs(abs(o) - off) * 1.3 - abs(p - 0.24) * 1.6 + sees * 0.8 - cars;
    };
    for (const o of [off, -off, off * 1.5, -off * 1.5, off * 2.2, -off * 2.2, PI, 1, -1, 2.4, -2.4, 0.5, -0.5]) for (const p of [0.24, 0.05, 0.5, 0.95]) ways.push([o, p, 0]);
    // All of them looked at once over, then the best few with care.
    for (const w of ways) score(w, SIDES.slice(0, 1), 8);
    ways.sort((a, b) => b[2] - a[2]).length = 6;
    for (const w of ways) score(w, SIDES.slice(0, 4), on.length);
    const [o, p] = ways.reduce((a, w) => (w[2] > a[2] ? w : a));
    leg.yaw = back + o;
    leg.pitch = p;
    // The room there is all the way along, the least of what is near in time
    // and then smoothed: a pillar passing behind it is no jolt.
    const a = max(leg.from, this.kill.start - 200);
    const step = max(25, (leg.to + 200 - a) / 140);
    const n = Math.ceil((leg.to + 200 - a) / step) + 1;
    const path = Array.from({ length: n }, (_, i) => this.aimed(a + i * step, leg));
    const along = this.map.near(path, 9.5);
    const raw = path.map((p, i) => this.room(p, facing(leg.yaw + this.swing(a + i * step, leg), leg.pitch), 9, SIDES, along));
    const by = round(300 / step);
    const over = (rows, how) => rows.map((_, i) => how(rows.slice(max(0, i - by), i + by + 1)));
    leg.rooms = { a, step, rows: over(over(raw, (w) => min(...w)), (w) => w.reduce((x, y) => x + y, 0) / w.length) };
  }

  // The room there is at `t` for the way it goes by itself.
  roomy(t, { rooms: { a, step, rows } }) {
    const q = clamp((t - a) / step, 0, rows.length - 1.001);
    return mix(rows[floor(q)], rows[floor(q) + 1], q - floor(q));
  }

  // Whether something driven (but by `but`, or with him aboard) stands between
  // `a` and `b` at `t`.
  parked(a, b, t, but) {
    const on = but >= 0 ? this.kill.body(but, t) : null;
    return this.kill.hulls.some((h) => {
      if (h.s === but || t < h.t - 60 || t > h.t + h.count * h.step) return false;
      const v = Kill.read(h, t);
      if (!v || (on && on.f & RIDING && hypot(v[0] - on.p[0], v[2] - on.p[2]) < h.size[0])) return false;
      const [c, s] = [cos(v[3]), sin(v[3])];
      const into = (p) => { const [x, z] = [p[0] - v[0], p[2] - v[2]]; return [x * c + z * s, p[1] - v[1], z * c - x * s]; };
      const [p, q] = [into(a), into(b)];
      for (let i = 0; i < 24; i++) {
        const m = lerp3(p, q, i / 24);
        if (abs(m[0]) < h.size[0] + 0.3 && abs(m[2]) < h.size[2] + 0.3 && m[1] > -0.3 && m[1] < h.size[1] * 2 + 0.2) return true;
      }
      return false;
    });
  }

  // How seat `s` lies, `null` standing: the way it was thrown and how far a
  // wall lets it go, worked out once.
  fall(s, t, seen) {
    const b = this.kill.body(s, t, seen);
    if (!b) return null;
    // Its frames say so a blink before the kill does; and not by what felled
    // him in the life before.
    let k = this.kill.death(s, b.f & DEAD ? t + 35 : t);
    if (k && k[0] < (this.life(s, t)?.t ?? -1e9) - 40) k = null;
    if (!(b.f & DEAD || k)) return null;
    if (!k) return { age: 1e5, dir: [1, 0, 0], tilt: 0, p: b.p, floor: b.p[1] };
    if (!(b.f & DEAD) && t - k[0] > 200) return null;
    const key = `${s} ${k[0]} ${seen ? 1 : 0}`;
    let f = this.fell.get(key);
    if (!f) {
      const at0 = this.kill.body(s, k[0], seen) ?? b;
      const by = this.kill.body(k[1], k[0])?.p ?? at0.p;
      const boom = this.kill.blasts.filter((x) => abs(x.t - k[0]) < 60).sort((x, y) => len(sub(x.p, at0.p)) - len(sub(y.p, at0.p)))[0];
      let dir = sub(at0.p, boom ? boom.p : by);
      dir[1] = 0;
      if (len(dir) < 0.05) dir = facing(at0.yaw, 0).map((q) => -q);
      dir = norm(dir);
      // Out of a seat he is thrown clear of it (the dead are in none: a blink
      // before).
      const power = (this.kill.body(s, k[0] - 40, seen)?.f ?? 0) & RIDING ? 3.2 : boom || k[3] === 104 ? 2.6 : 1.1;
      // To the clearest way near that one: with room to lie in, not over an
      // edge, and in sight of who did it.
      const from = this.kill.body(k[1], k[0]);
      const eyes = from && this.kill.body(k[1], k[0] + 150) ? [0, 150].map((q) => add(this.kill.body(k[1], k[0] + q).p, [0, EYE, 0])) : [];
      let best = -1e9;
      for (const w of [0, 0.5, -0.5, 1, -1, 1.6, -1.6, 2.4, -2.4]) for (const far of [1, 0.3]) {
        const a = atan2(dir[2], dir[0]) + w;
        const way = [cos(a), 0, sin(a)];
        const room = this.map.ray(add(at0.p, [0, 0.5, 0]), way, power * far + 2);
        const slide = clamp(room - 1.9, 0, power * far);
        const end = add(at0.p, way, slide);
        const lies = this.map.ray(add(end, [0, 0.6, 0]), [0, -1, 0], 40.6) - 0.6;
        // How much higher his head comes to lie than his feet.
        const up = 1.4 - this.map.ray(add(add(end, way, 1.6), [0, 1.4 - lies, 0]), [0, -1, 0], 2.4);
        const tilt = up > -0.6 ? clamp(atan2(up, 1.6), -0.36, 0.7) : 0;
        const mid = add(add(end, way, 0.9), [0, 0.4 - lies + 0.9 * sin(tilt), 0]);
        const hid = eyes.filter((e) => { const d = sub(mid, e); const l = len(d); return this.map.ray(e, norm(d), l) < l - 0.3 || this.parked(e, mid, k[0] + 500, -1); }).length;
        const score = min(room, 1.9) * 1.2 - abs(w) * 0.5 - (1 - far) * 0.6 - max(0, lies - 0.5) * 0.5 - abs(up) * 0.6 - hid * 1.2;
        if (score > best) { best = score; f = { dir: way, slide, floor: end[1] - lies, tilt }; }
      }
      f.from = at0.p;
      f.hop = power > 2 ? 1.1 : 0.12;
      this.fell.set(key, f);
    }
    const age = max(0, t - k[0]);
    const x = age / 1000;
    const on = 1 - exp(-x * 5);
    const p = add(f.from, f.dir, f.slide * on);
    p[1] = max(min(f.floor, f.from[1]), f.from[1] + f.hop * 6 * x - 4.9 * (1 + f.hop) * x * x);
    return { age, dir: f.dir, tilt: f.tilt, p, floor: f.floor, by: k[1], how: k[3], since: k[0] };
  }

  // Whose eyes: where they are and which way they look, felled with him.
  eyes(s, now) {
    // The killer comes to a stand after it, or he would lose sight of who fell;
    // nor does he fall himself, if that comes next.
    const stood = s === this.kill.killer && now > 0 && !this.fall(s, 0);
    const t = stood ? this.stop(now) : now;
    const b = this.kill.body(s, t) ?? this.kill.body(s, clamp(t, -200, 0)) ?? this.deadAt;
    let low = 0;
    for (let i = 0; i < 6; i++) low += (this.kill.body(s, t - i * 30)?.f ?? b.f) & CROUCHED ? 1 / 6 : 0;
    const eye = add(b.p, [0, mix(EYE, EYE_LOW, low), 0]);
    const down = stood ? null : this.fall(s, t);
    // A turn no neck could make is made in a tenth of a second, but where he
    // aims as he shoots is just where he aims.
    const still = this.kill.kills.reduce((a, k) => (k[1] === s ? min(a, max(k[0] === 0 ? 0 : 35, abs(k[0] - t) / 2)) : a), 90);
    let [yaw, sum, tilt, n] = [null, 0, 0, 0];
    for (let i = -3; i <= 3; i++) {
      const q = this.kill.body(s, s === this.kill.killer && t <= 0 ? min(t + i * still / 3, 0) : t + i * still / 3);
      if (!q || len(sub(q.p, b.p)) > 3) continue;
      yaw = yaw === null ? q.yaw : yaw + wrap(q.yaw - yaw);
      sum += yaw; tilt += q.pitch; n++;
    }
    let fwd = n ? facing(sum / n, tilt / n) : facing(b.yaw ?? 0, b.pitch ?? 0);
    let up = [0, 1, 0];
    if (down) {
      const k = clamp(down.age / FALL, 0, 1);
      const lie = k * k * (2.2 - 1.2 * k);
      const h = EYE * (1 - lie * 0.86);
      const e = add(add(down.p, down.dir, sin(min(1, lie) * PI / 2) * 1.35), [0, max(0.3, h), 0]);
      // The last thing seen is who it was.
      const who = this.kill.body(down.by, t);
      if (who) fwd = norm(lerp3(fwd, norm(sub(add(who.p, [0, 1.45, 0]), e)), ease((down.age - 40) / 420)));
      const roll = 0.55 * ease(down.age / FALL);
      up = norm([sin(roll) * -fwd[2], cos(roll), sin(roll) * fwd[0]]);
      return this.basis(e, fwd, up, b, down);
    }
    if (s === this.kill.killer && now > 0) {
      // He may turn away the next instant: the eye stays with who fell.
      const shot = this.kill.body(s, 0) ?? b;
      const fallen = this.fall(this.kill.victim, now, true);
      const to = fallen ? norm(sub(this.middle(fallen), eye)) : fwd;
      fwd = norm(lerp3(facing(shot.yaw, shot.pitch), to, 0.85 * ease(now / 700)));
    }
    return this.basis(eye, fwd, up, b, null);
  }

  // Where on the clock a killer has come to `t` ms after his kill: he stops
  // within a step or two, sooner if a wall would come between, and before he
  // dies.
  stop(t) {
    const { kill } = this;
    const by = (far, q) => far * (1 - exp(-q / far));
    if (this.steps === undefined) {
      const next = kill.kills.find((k) => k[2] === kill.killer && k[0] > 0);
      this.dies = next ? next[0] - 20 : 1e9;
      const hid = (far) => [50, 120, 250, 450, 800].filter((q) => {
        const f = this.fall(kill.victim, q, true);
        const e = kill.body(kill.killer, by(far, q));
        if (!f || !e) return false;
        const eye = add(e.p, [0, EYE, 0]);
        const d = sub(this.middle(f), eye);
        return this.map.ray(eye, norm(d), len(d)) < len(d) - 0.3;
      }).length;
      this.steps = [280, 120, 30, 5].reduce((a, far) => (hid(far) < hid(a) ? far : a), 280);
    }
    return min(by(this.steps, t), this.dies);
  }

  // The middle of somebody falling or fallen (`fall`).
  middle(f) {
    const k = ease(f.age / FALL);
    return add(add(f.p, f.dir, 0.9 * k), [0, mix(1.2, 0.35 + 0.9 * sin(f.tilt), k), 0]);
  }

  // The camera turned toward `p`, only as far as has it well in the picture:
  // `k` 0 to 1 how much of that. A quick hand turns further than a small
  // screen is wide in the moment before it shoots.
  bring(cam, p, fov, cy, k) {
    if (k <= 0) return cam;
    const to = norm(sub(p, cam.eye));
    const ty = Math.tan(fov / 2);
    const tx = ty * this.st.aspect;
    const fits = (c) => {
      const z = dot(to, c.fwd);
      const [x, y] = [dot(to, c.right) / z, dot(to, c.up) / z];
      return z > 0 && abs(x) < tx * 0.62 && y < ty * 2 * cy * 0.6 && y > -ty * 0.45;
    };
    if (fits(cam)) return cam;
    let [a, b] = [0, 1];
    for (let i = 0; i < 9; i++) {
      const m = (a + b) / 2;
      if (fits(this.basis(cam.eye, norm(lerp3(cam.fwd, to, m)), [0, 1, 0]))) b = m; else a = m;
    }
    return { ...cam, ...this.basis(cam.eye, norm(lerp3(cam.fwd, to, b * k)), [0, 1, 0], cam.b, cam.down) };
  }

  // The eyes turned no faster than can be followed, from where they were.
  steady(cam, t) {
    const { at, cut, fwd } = this.eyed ?? { at: 1e9 };
    const dt = abs(t - at);
    if (dt < 100 && cut === this.cut) {
      const [most, turned] = [WHIP * max(dt, 1), Math.acos(clamp(dot(fwd, cam.fwd), -1, 1))];
      if (turned > most) cam = { ...cam, ...this.basis(cam.eye, norm(lerp3(fwd, cam.fwd, most / turned)), cam.down ? cam.up : [0, 1, 0], cam.b, cam.down) };
    }
    this.eyed = { at: t, cut: this.cut, fwd: cam.fwd };
    return cam;
  }

  // At the wheel: from behind and over what seat `s` drives.
  chase(cam, s, t) {
    const f = norm([cam.fwd[0], 0, cam.fwd[2]]);
    const h = this.hullOf(s, t);
    const o = add(h ? [h[0], h[1], h[2]] : cam.b.p, [0, 3.9, 0]);
    // A post passing behind it is no jolt.
    const { at, back } = this.tow ?? { at: 1e9 };
    let far = this.map.ray(o, f.map((q) => -q), 8.6);
    if (abs(t - at) < 100) far = mix(back, far, 1 - exp(-max(abs(t - at), 4) / 90));
    this.tow = { at: t, back: far };
    const e = add(o, f, 0.4 - far);
    return { ...this.basis(e, norm(sub(add(o, f, 9), add(e, [0, 2.4, 0]))), [0, 1, 0], cam.b, null) };
  }

  basis(eye, fwd, up, b, down) {
    const right = norm(cross(fwd, up));
    return { eye, fwd, right, up: cross(right, fwd), b, down };
  }

  // The run of seat `s` that holds `t`: a life begins and ends with one.
  life(s, t) {
    const runs = this.kill.runs.get(s) ?? [];
    return runs.find((r) => t >= r.t && t <= r.t + (r.count - 1) * r.step) ?? runs.find((r) => t >= r.t - 40 && t <= r.t + (r.count - 1) * r.step + 60);
  }

  // Which of a leg's kills is being looked at, moving on after each falls and
  // there well before the next does.
  focus(t, leg = this.legsOf[this.leg(t)]) {
    const where = (x) => {
      const f = t >= x.t && this.fall(x.s, t);
      if (f) return add(add(f.p, f.dir, 0.8 * ease(f.age / FALL)), [0, 0.8 * sin(f.tilt) * ease(f.age / FALL), 0]);
      // Not where he was in the life before.
      const v = Kill.read(this.life(x.s, x.t) ?? { count: 0 }, clamp(t, this.life(x.s, x.t)?.t ?? 0, x.t));
      return v ? [v[0], v[1], v[2]] : x.p;
    };
    let p = where(leg.of[0]);
    leg.of.slice(1).forEach((x, i) => {
      const from = min(leg.of[i].t + 250, x.t - 750);
      p = lerp3(p, where(x), ease((t - from) / clamp(len(sub(x.p, p)) * 35, 300, max(301, min(900, x.t - 350 - from)))));
    });
    return p;
  }

  // The middle of the picture, looking round: his chest, lower as he falls.
  aimed(t, leg) {
    const x = leg.of[leg.of.length - 1];
    return add(this.focus(t, leg), [0, mix(1.15, 0.5, t >= x.t ? ease((t - x.t) / 500) : 0), 0]);
  }

  // Where `camera` ('eyes', 'victim', 'around') is at `t` and what it takes in;
  // `turn` is how far round it has been turned: yaw, pitch, closer or further.
  view(t, camera, turn) {
    const { kill, st } = this;
    const { killer, victim } = kill;
    const upright = st.aspect < 0.8;
    const cy = upright ? 0.4 : st.canvas.clientHeight < 480 ? 0.37 : 0.46;
    const base = upright ? 1.16 : min(1.06, 2 * Math.atan(1 / st.aspect));
    let cam;
    let fov = base;
    let own = null;
    let scope = 0;
    let haze = [25, 62];
    let focus = this.focus(t);
    let reach = 13;

    if (camera === 'eyes') {
      cam = this.eyes(killer, t);
      own = killer;
      // Who he is after: each of the chain in turn.
      const n = this.targets.findIndex((q) => q.till === 1e9 || t < min(q.t + 300, q.till));
      const [was, x] = [this.targets[n - 1], this.targets[n]];
      const since = was ? min(was.t + 300, was.till) : -1e9;
      const last = x.till === 1e9;
      const them = kill.body(x.s, min(t, x.t), true) ?? kill.body(x.s, x.t, true) ?? this.deadAt;
      const d = max(1, len(sub(them.p, cam.eye)));
      const near = (from, long) => min(ease((t - x.t + from) / long), ease((t - since) / 300)) * (last ? 1 : 1 - ease((t - min(x.t + 60, x.till - 240)) / 240));
      if (cam.b.f & RIDING && !cam.down) {
        own = null;
        cam = this.chase(cam, killer, t > 0 ? this.stop(t) : t);
      } else if (!cam.down) {
        const tall = 1.8 / (2 * Math.tan(base / 2) * d);
        const zoom = GUNS[kill.arm(killer, t)]?.[4] ?? 1;
        if (cam.b.f & SCOPED && zoom > 1) {
          scope = 1;
          fov = 2 * Math.atan(Math.tan(base / 2) / mix(zoom, max(zoom, 0.24 / tall), near(520, 480)));
        } else {
          // Far off with no scope: the picture closes in for the kill.
          // And a little more on who lies there, who is half as tall.
          const more = last && t > 0 ? mix(1, clamp(d / 5, 1, 1.45), ease((t - 150) / 550)) : 1;
          fov = 2 * Math.atan(Math.tan(base / 2) / mix(1, clamp(0.17 / tall, 1, 3), near(420, 420)) / more);
        }
      }
      if (!cam.down) {
        const lies = t >= x.t && this.fall(x.s, t, true);
        const p = lies ? this.middle(lies) : add(them.p, [0, 1.2, 0]);
        cam = this.bring(cam, p, fov, cy, near(720, 400));
      }
      if (scope || d > 26) focus = them.p;
      else { focus = lerp3(cam.eye, them.p, 0.6); reach = clamp(d * 0.75 + 4, 9, 22); }
      haze = [max(25, d + 3), max(62, d + 42)];
      this.cut = `${this.life(killer, t)?.t} ${own}`;
    } else if (camera === 'victim') {
      cam = this.eyes(victim, t);
      own = victim;
      const d = len(sub(kill.body(killer, t)?.p ?? cam.eye, cam.eye));
      fov = 2 * Math.atan(Math.tan(base / 2) / mix(1, clamp(d / 14, 1, 2.6), ease((t + 100) / 500)));
      if (cam.b.f & RIDING && !cam.down) { own = null; cam = this.chase(cam, victim, t); }
      haze = [max(25, d + 3), max(62, d + 42)];
      focus = lerp3(cam.eye, add(cam.eye, cam.fwd, 8), 0.7);
      this.cut = `${this.life(victim, t)?.t} ${own}`;
      reach = 15;
    } else {
      const i = this.leg(t);
      const leg = this.legsOf[i];
      const target = this.aimed(t, leg);
      const big = kill.hulls.some((h) => { const v = Kill.read(h, 0); return v && hypot(v[0] - this.deadAt.p[0], v[2] - this.deadAt.p[2]) < 8; }) ? 1.6 : 1;
      const out = facing(leg.yaw + turn.yaw + (turn.held ? 0 : this.swing(t, leg)), clamp(leg.pitch + turn.pitch, -0.15, 1.35));
      // Upright it stands further off a kill hand to hand, to have both in.
      const want = clamp(AROUND * big * turn.zoom * (upright ? mix(1.6, 1.12, ease((this.far - 2) / 4)) : 1), 1.6, 16);
      // Pulled in by a wall behind it: as was worked out for the way it goes
      // by itself, or by what is there.
      const { a: from, step, rows } = leg.rooms;
      const known = !turn.held && !turn.pitch && turn.zoom === 1 && turn.yaw < 0.15 && t >= from && t <= from + step * (rows.length - 1);
      let room = known ? min(want, this.roomy(t, leg)) : this.room(target, out, want);
      const dt = abs(t - (this.roomAt ?? 1e9));
      if (dt < 100 && this.cut === i) room = mix(this.pulled, room, 1 - exp(-max(dt, 4) / (room < this.pulled ? 50 : 160)));
      [this.pulled, this.roomAt, this.cut] = [room, t, i];
      cam = this.basis(add(target, out, max(0.4, room)), out.map((q) => -q), [0, 1, 0], null, null);
      // Close to, it takes in more.
      fov = base * mix(1.5, 0.82, ease((this.pulled - 0.7) / 3));
    }
    if (camera !== 'around') cam = this.steady(cam, t);
    return { ...cam, fov, cy, upright, own, scope, haze, focus, reach };
  }

  // The kill at `t` by `camera`, drawn.
  frame(t, camera, turn) {
    const { kill, st } = this;
    const { killer, victim } = kill;
    st.size();
    const slow = ease((t - SLOW[0]) / 90) * (1 - ease((t - SLOW[1] + 60) / 160));
    // What he takes up after it isn't what he did it with.
    const arm = kill.arm(killer, camera === 'eyes' ? min(t, 0) : t);
    const cam = this.view(t, camera, turn);
    const { cy, upright, own, scope, haze, focus, reach } = cam;
    st.look(cam);
    const bodies = [];
    const labels = [];
    const slots = [...kill.runs.keys()];
    const seen = camera === 'eyes';
    // His own body last of those that cast a shadow: he doesn't see it.
    slots.sort((a, b) => (a === own) - (b === own));
    let solid = 0;
    for (const s of slots) {
      if (s === own) solid = st.partN;
      const b = kill.body(s, t, seen);
      // Nor is whoever walks into the lens drawn, looking round.
      if (!b || (camera === 'around' && s !== victim && hypot(b.p[0] - cam.eye[0], b.p[2] - cam.eye[2]) < 1.5 && abs(b.p[1] + 1 - cam.eye[1]) < 1.8)) continue;
      const mine = s === killer;
      st.dims = mine || (s === victim && t > -1200) || kill.kills.some((k) => k[1] === killer && k[2] === s && abs(t - k[0]) < 900 && kill.chain.includes(k[0])) ? 0 : 1;
      const lit = kill.flare(s, t);
      const dead = this.fall(s, t, seen);
      if (b.f & HIDDEN && !dead) st.dims = 1;
      const drives = b.f & RIDING && kill.hulls.some((h) => h.s === s && t >= h.t - 60 && t <= h.t + h.count * h.step);
      const fig = tripleT(st, b, { team: kill.team(s), arm: kill.arm(s, dead ? dead.since ?? t : t), rim: mine ? 1 : 0, flare: lit.flare, dead,
        swing: dead ? null : kill.swing(s, t), held: !drives });
      bodies.push({ s, b, fig, lit, dead });
      const who = kill.who.get(s);
      if (s !== own && !dead && who && (mine || !who.bot) && who.name) labels.push({ s, name: who.name, mine, team: kill.team(s), at: add(b.p, [0, b.f & CROUCHED ? 1.75 : 2.12, 0]) });
    }
    if (own === null || !slots.includes(own)) solid = st.partN;
    st.dims = 1;
    const ownParts = st.partN - solid;
    for (const h of kill.hulls) { const v = Kill.read(h, t); if (v && t >= h.t - 60 && t <= h.t + h.count * h.step) hull(st, h, v); }
    for (const q of kill.minions) { const v = Kill.read(q, t); if (v && t >= q.t - 60 && t <= q.t + q.count * q.step) minion(st, v, q.team); }
    this.effects(t, camera, own, cam, bodies, slow, seen);
    // What came after his own body goes before it.
    if (ownParts) {
      const p = st.parts;
      const mineAt = p.slice(solid * PART_N, (solid + ownParts) * PART_N);
      p.copyWithin(solid * PART_N, (solid + ownParts) * PART_N, st.partN * PART_N);
      p.set(mineAt, (st.partN - ownParts) * PART_N);
    }
    solid = st.partN - ownParts;
    const dark = st.partN;
    if (own === killer && !scope && !cam.down && !kill.hulls.some((h) => h.s === own)) {
      st.dims = 0;
      let kick = 0;
      for (const s of kill.shots) if (s.s === killer && s.t <= t && t - s.t < 260) kick = max(kick, (1 - (t - s.t) / 260) ** 2);
      const run = clamp(hypot(cam.b.go[0], cam.b.go[2]) / 6, 0, 1);
      const a = cam.b.gone / 2.3 * 2 * PI;
      inHands(st, arm, kick, [sin(a) * 0.008 * run, abs(cos(a)) * -0.01 * run], kill.swing(killer, t));
    }
    const top = max(this.deadAt.p[1], kill.body(killer, t)?.p[1] ?? -1e9, kill.body(victim, t)?.p[1] ?? -1e9);
    this.hide(labels, camera);
    st.draw({ solid, dark, dim: slow, focus, reach, haze, cut: kill.map.indoors ? top + 3.1 : 1e9 });
    return { scope: scope && !cam.down, aim: camera === 'eyes' && !cam.down && !(cam.b.f & RIDING), hurt: camera === 'victim' && cam.down ? cam.down.age : null,
      cy, upright, labels: labels.map((l) => ({ ...l, xy: st.screen(l.at) })) };
  }

  // The passes nobody asked for: his eyes, round it, the victim's; from outside
  // first where he wasn't looking or lay dead himself (a grenade's kill), and
  // none by eyes that wouldn't show it.
  order() {
    const { kill } = this;
    const blind = kill.kill.aim_off > AIM_OFF || kill.chain.some((c) => (kill.body(kill.killer, c)?.f ?? DEAD) & DEAD);
    const ways = blind ? ['around', 'eyes', 'victim'] : ['eyes', 'around', 'victim'];
    return ways.filter((c) => c === 'around' || this.shows(c));
  }

  // Whether `s` is to be seen at `t` by `camera`: in the picture and over the
  // buttons, nothing in front, and no speck.
  sees(t, camera, s) {
    const { kill, st } = this;
    const eyes = camera === 'eyes';
    const b = kill.body(s, t, eyes);
    if (!b) return false;
    const cam = this.view(t, camera, { yaw: 0, pitch: 0, zoom: 1, held: false });
    st.look(cam);
    const f = this.fall(s, t, eyes);
    const { clientWidth: w, clientHeight: h } = st.canvas;
    // His chest, or his head.
    return (f ? [this.middle(f), add(this.middle(f), f.dir, 0.6)] : [1, 1.65].map((y) => add(b.p, [0, b.f & CROUCHED ? y * 0.65 : y, 0]))).some((p) => {
      const q = st.screen(p);
      if (!q || q[0] < 0 || q[0] > w || q[1] < 0 || q[1] > h * 0.66 || 1.8 / (2 * st.ty * q[2]) < 1 / 40) return false;
      if (cam.scope && hypot(q[0] - w / 2, q[1] - h * cam.cy) > min(w, h) * 0.45) return false;
      const d = sub(p, cam.eye);
      const far = len(d);
      return this.map.ray(cam.eye, norm(d), far) > far - 0.3 && !this.parked(cam.eye, p, t, f ? -1 : s);
    });
  }

  // Whether the kill can be watched by these eyes: he who falls, or for him
  // who did it, in sight from before it until it is over.
  shows(camera) {
    const at = [-300, -200, -100, 0, 100, 200, 300, 400, 500, 600, 700, 800];
    const s = camera === 'eyes' ? this.kill.victim : this.kill.killer;
    return at.filter((t) => this.sees(t, camera, s)).length > at.length * (camera === 'eyes' ? 0.9 : 0.8);
  }

  // Where on the clock a pass opens: as long before the first kill as there is
  // somebody to see (no glimpse in passing), and in the life it is about. A
  // victim's is his own alone.
  opens(camera) {
    const { kill } = this;
    const own = camera === 'eyes' ? kill.killer : camera === 'victim' ? kill.victim : null;
    const first = camera === 'victim' ? 0 : kill.chain[0];
    // (A life may begin at the kill itself: Siege's Rewind.)
    const start = max(kill.start, min(this.life(own ?? this.targets[0].s, first)?.t ?? kill.start, first - 350));
    for (let t = start; t < first - 400; t += 100) {
      if (camera === 'around' && this.roomy(t, this.legsOf[0]) < 2) continue;
      for (const s of kill.runs.keys()) if (s !== own && this.sees(t, camera, s) && this.sees(t + 200, camera, s)) return max(start, t - 300);
    }
    return max(start, first - 350);
  }

  // A name behind a wall isn't told, but for the killer's: one looked at a frame.
  hide(labels, camera) {
    const all = labels.filter((l) => !l.mine);
    const all_ = this.lastEye !== camera ? all : all.length ? [all[(this.turnOf = (this.turnOf ?? 0) + 1) % all.length]] : [];
    this.lastEye = camera;
    for (const l of all_) {
      const d = sub(add(l.at, [0, -0.35, 0]), this.st.eye);
      const far = len(d);
      this.behind.set(l.s, far > max(45, this.far + 8) || this.map.ray(this.st.eye, norm(d), far) < far - 0.3);
    }
    for (const l of all) l.gone = this.behind.get(l.s) ?? true;
  }

  hullOf(s, t) {
    for (const h of this.kill.hulls) {
      if (t < h.t - 60 || t > h.t + h.count * h.step) continue;
      const v = Kill.read(h, t);
      const b = this.kill.body(s, t);
      if (v && b && (h.s === s || hypot(v[0] - b.p[0], v[2] - b.p[2]) < (h.size[0] ?? 2))) return v;
    }
    return null;
  }

  effects(t, camera, own, cam, bodies, slow, seen) {
    const { kill, st } = this;
    const by = new Map(bodies.map((b) => [b.s, b]));
    for (const { b, dead, lit, s } of bodies) {
      // The dark under them, on what they stand on.
      if (s !== own && !(b.f & (AIR | RIDING))) st.flat(dead ? add([dead.p[0], dead.floor + 0.02, dead.p[2]], dead.dir, 0.9 * ease(dead.age / FALL)) : add(b.p, [0, 0.02, 0]), dead ? 0.8 : 0.42, [0, 0, 0], 0.45);
      const chest = add(dead ? dead.p : b.p, [0, 1.15, 0]);
      if (s === own) continue;
      if (lit.flare > 0) st.glow(chest, 1.3, BLUE, lit.flare * 0.25);
      if (lit.broke !== null && lit.broke < 420) {
        const k = lit.broke / 420;
        st.glow(chest, 0.75 + 0.8 * sqrt(k), BLUE, (1 - k) ** 1.5 * 0.4, 1);
        burst(st, chest, [0, 0.3, 0], lit.broke / 1000, 0.42, 18, 900 + s, 7, 0.012, BLUE, 5);
      }
    }
    for (const x of kill.shots) {
      const age = t - x.t;
      if (age < 0 || age > TRACER) continue;
      const last = x.s === kill.killer && kill.chain.some((c) => abs(c - x.t) < 60);
      const k = 1 - age / (last ? TRACER : 130);
      if (k <= 0) continue;
      const color = roundsLight(x.cause);
      let from = by.get(x.s)?.fig.muzzle ?? x.a;
      if (x.s === own && camera === 'eyes') from = add(add(add(st.eye, st.fwd, 1.1), st.right, 0.2), st.up, -0.2);
      let to = x.b;
      if (!seen && x.hit && x.s === kill.killer) {
        // The round met them where the killer saw them: on the others' screens
        // they stood a step on.
        const near = kill.chain.reduce((a, c) => (abs(c - x.t) < abs(a - x.t) ? c : a), 0);
        const who = kill.kills.find((q) => q[0] === near && q[1] === kill.killer)?.[2];
        const [p, q] = [kill.body(who, x.t), kill.body(who, x.t, true)];
        if (p && q && len(sub(p.p, q.p)) < 3) to = add(to, sub(p.p, q.p));
      }
      st.streak(from, to, last ? 0.034 : 0.018, color, k ** 0.7 * (last ? 1 : 0.8));
      if (last) st.streak(from, to, 0.12, color, k * k * 0.3, 0.2);
      if (age < 70 && x.s !== own) { st.glow(from, 0.42, color, 1 - age / 70); st.glow(from, 0.16, [1, 1, 1], 1 - age / 70); }
      if (age < 60 && x.s === own && camera === 'eyes') st.glow(add(from, st.fwd, 0.1), 0.2, color, (1 - age / 60) * 0.9);
      if (x.hit === 0 && age < 300) {
        burst(st, to, norm(sub(from, to)), age / 1000, 0.3, 6, 40 + x.t, 4, 0.008, HOT);
        st.glow(to, 0.12 + age / 900, [0.35, 0.33, 0.3], (1 - age / 300) * 0.5, 3);
      }
    }
    for (const k of kill.kills) {
      const age = t - k[0];
      if (age < 0 || age > 900) continue;
      const b = by.get(k[2]);
      if (!b || k[2] === own) continue;
      const shot = kill.shots.find((x) => x.s === k[1] && abs(x.t - k[0]) < 60 && x.hit);
      const spot = shot && age < 80 ? shot.b : add(b.dead?.p ?? b.b.p, [0, k[4] ? 1.6 : 1.15, 0]);
      const origin = add(b.dead ? kill.body(k[2], k[0], seen)?.p ?? b.b.p : b.b.p, [0, k[4] ? 1.62 : 1.15, 0]);
      const dir = b.dead?.dir ?? [0, 0, 0];
      const mine = k[1] === kill.killer;
      if (age < 160) { st.glow(spot, 1.5 * (0.4 + age / 200), HOT, (1 - age / 160) * (mine ? 1.2 : 0.6)); st.glow(spot, 0.45, [1, 1, 1], 1 - age / 160); }
      if (age < 260 && mine) st.glow(origin, 0.2 + 1.1 * sqrt(age / 260), HOT, (1 - age / 260) ** 1.5 * 0.45, 1);
      burst(st, origin, add(dir, [0, 0.25, 0]), age / 1000, 0.6, mine ? 30 : 14, 700 + k[2] * 9, mine ? 9 : 6, 0.014, HOT, 7);
      // Splinters: he is made of wood.
      burst(st, origin, add(dir, [0, 0.4, 0]), age / 1000, 0.9, mine ? 16 : 8, 300 + k[2] * 7, 5, 0.022, [0.42, 0.28, 0.15], 9);
    }
    for (const b of kill.blasts) blast(st, b, (t - b.t) / 1000);
    for (const r of kill.rounds) {
      if (t < r.t || t > r.t + (r.count - 1) * r.step) continue;
      const v = Kill.read(r, t);
      if (v) flying(st, r, v, t);
    }
  }
}

/* ── its sounds: none till the first tap or key, then three files ──── */

class Sounds {
  constructor(kill) {
    this.kill = kill;
    const cause = kill.kill.cause;
    this.shot = DEEDS[cause] ?? GUNS[cause]?.[6] ?? null;
    this.gun = cause < 100;
    const slug = String(kill.kill.line ?? '').toLowerCase().replace(/ /g, '_').replace(/[^a-z0-9_]/g, '');
    this.voice = VOICED.has(slug) ? `voice/${slug}` : null;
    this.clips = {};
    this.ctx = null;
  }

  start() {
    if (this.ctx) { if (this.ctx.state === 'suspended') this.ctx.resume().catch(() => {}); return; }
    try { this.ctx = new AudioContext(); } catch { return; }
    this.ctx.resume().catch(() => {});
    for (const name of [this.shot, 'shield_pop_0', this.voice]) {
      if (!name) continue;
      fetch(`assets/sound/${name}.ogg`).then((r) => (r.ok ? r.arrayBuffer() : Promise.reject(new Error(r.status))))
        .then((b) => this.ctx.decodeAudioData(b)).then((b) => { this.clips[name] = b; }).catch(() => { /* silent */ });
    }
  }

  play(name, gain, rate = 1) {
    const clip = this.clips[name];
    if (!clip || this.ctx?.state !== 'running') return;
    const s = this.ctx.createBufferSource();
    const g = this.ctx.createGain();
    s.buffer = clip;
    s.playbackRate.value = rate;
    g.gain.value = gain;
    s.connect(g).connect(this.ctx.destination);
    s.start();
  }

  // What was heard between `a` and `b` on the sketch's clock.
  pass(a, b) {
    if (!this.ctx || b <= a || b - a > 400) return;
    const { kill } = this;
    const over = (t) => t > a && t <= b;
    if (this.gun) { for (const s of kill.shots) if (s.s === kill.killer && s.cause === kill.kill.cause && over(s.t)) this.play(this.shot, 0.7, s.t === 0 ? 0.92 : 1); }
    else if (over(0)) this.play(this.shot, 0.8);
    for (const [s, rows] of kill.shields) {
      if (s === kill.killer) continue;
      rows.forEach(([t, v], i) => { if (i && v === 0 && rows[i - 1][1] > 0 && over(t)) this.play('shield_pop_0', 0.6); });
    }
    if (this.voice && over(40)) this.play(this.voice, 0.9);
  }

  stop() { this.ctx?.close().catch(() => {}); this.ctx = null; }
}

/* ── the page ──────────────────────────────────────────────────────── */

const CAMERAS = [['eyes', "KILLER'S EYES"], ['victim', "VICTIM'S EYES"], ['around', 'AROUND']];
const X = '<svg width="20" height="20" viewBox="0 0 20 20" aria-hidden="true"><path d="M3 3l14 14M17 3L3 17"/></svg>';
const SHARE = '<svg width="20" height="22" viewBox="0 0 20 22" aria-hidden="true"><path d="M10 14V2M5.5 6.5L10 2l4.5 4.5M4 10H2.5v10h15V10H16"/></svg>';

// The feed's capitals as a sentence has them (proto::moment `cased`).
const cased = (s) => String(s ?? '').split(' ').map((w) => (w.length > 3 ? w[0] + w.slice(1).toLowerCase() : w)).join(' ');

function says(kill) {
  const k = kill.kill;
  const line = String(k.line || k.gun || 'A KILL');
  const m = k.cause < 100 && k.dist >= 500 ? floor((k.dist + 50) / 100) : 0;
  const parts = [kill.who.get(k.killer)?.name || 'Somebody'];
  if (k.gun && k.gun !== line) parts.push(cased(k.gun));
  if (m && !line.startsWith(`${m} `)) parts.push(`${m} m`);
  if (parts.length === 1 && kill.map.name) parts.push(kill.map.name);
  return { line, under: parts.join(' · ') };
}

const el = (tag, cls = '', text = '') => {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text) e.textContent = text;
  return e;
};

/* The player, over everything on the page. `o`:
   id, src (the sketch's address, or a promise of it), first (a promise of its
   first answer, asked for already), link (what SHARE hands
   out), over (the game is under it), go() (the gold button), close() (its ✕),
   seen() (past the first kill, once), held(pass) (at each pass's last frame).
   What comes back: button(text, small, share) paints the gold button (`share`
   0..1 a wait, null none), close(), and what the tests read. */
export function openMoment(o) {
  const quiet = matchMedia('(prefers-reduced-motion: reduce)').matches;
  const root = el('section');
  root.id = 'moment';
  root.setAttribute('role', 'dialog');
  root.setAttribute('aria-label', 'A kill');
  const canvas = el('canvas');
  const [scope, dot, hurt, shade, names, flash, black] = ['scope', 'dot', 'hurt', 'shade', 'names', 'flash', 'black'].map((c) => el('div', `over ${c}`));
  const head = el('header');
  const [title, under, pips] = [el('h1'), el('p'), el('div', 'pips')];
  head.append(title, under, pips);
  const slam = el('div', 'slam');
  const say = el('div', 'say');
  const x = el('button', 'x');
  x.type = 'button';
  x.setAttribute('aria-label', 'Close');
  x.innerHTML = X;
  const foot = el('footer');
  const cams = el('div', 'cams');
  const camBtn = {};
  for (const [name, words] of CAMERAS) {
    const b = el('button');
    b.type = 'button';
    b.append(el('span', '', words));
    b.addEventListener('click', () => pick(name));
    camBtn[name] = b;
    cams.append(b);
  }
  const share = el('button', 'icon');
  share.type = 'button';
  share.setAttribute('aria-label', 'Share');
  share.innerHTML = SHARE;
  cams.append(share);
  const line = el('div', 'line');
  const done = el('i', 'done');
  line.append(el('i'), done);
  const go = el('button', 'go');
  go.type = 'button';
  const goText = el('span');
  const goBar = el('i');
  go.append(goBar, goText);
  const small = el('p', 'small');
  const told = el('div', 'told');
  told.hidden = true;
  foot.append(told, cams, line, go, small);
  root.append(canvas, scope, dot, hurt, shade, names, flash, black, slam, say, head, foot, x);
  document.body.append(root);

  let kill = null;
  let film = null;
  let sounds = null;
  let gestured = !!o.over;
  let closed = false;
  let state = 'loading';
  let camera = 'eyes';
  let picked = false;
  let pass = 0;
  let playing = true;
  let t = 0;
  let phase = 'play';
  let waited = 0;
  let frames = 0;
  let seen = false;
  let lit = 0;
  let shone = 0;
  const turn = { yaw: 0, pitch: 0, zoom: 1, held: false };
  const labels = new Map();
  const timers = new Set();
  const later = (f, ms) => { const id = setTimeout(() => { timers.delete(id); f(); }, ms); timers.add(id); };

  const setCamera = (name) => {
    camera = name;
    if (name === 'around') { turn.yaw = 0; turn.pitch = 0; turn.held = false; }
    for (const k in camBtn) camBtn[k].classList.toggle('on', k === name);
  };
  const pick = (name) => { if (!kill) return; picked = true; if (camera !== name) setCamera(name); };

  /* ── getting it ── */
  const tell = (words, again) => {
    say.replaceChildren();
    if (words) say.append(words);
    if (again) {
      const b = el('button', '', 'TRY AGAIN');
      b.type = 'button';
      b.addEventListener('click', () => { tell('Getting the kill'); get(0); });
      say.append(b);
    }
  };
  const get = async (failed) => {
    if (closed) return;
    let res = null;
    let body = null;
    // The page's own first ask, once: if it failed, so has what it said.
    const first = o.first;
    o.first = null;
    try {
      // A network that never answers is one that failed.
      const asked = first || o.src.then((at) => fetch(at));
      res = await Promise.race([asked, new Promise((_, no) => { setTimeout(no, 12000); })]);
      body = res.status === 200 || res.status === 202 ? await res.json() : null;
    } catch { res = null; }
    if (closed || kill) return;
    if (res?.status === 200 && body) { begin(body); return; }
    if (res?.status === 202) {
      state = 'waiting';
      const on = body?.wait === 'match';
      tell(on ? 'This kill opens when its match ends. It will start by itself.' : 'Getting the kill');
      later(() => get(0), on ? 10000 : 1000);
      return;
    }
    if (res?.status === 404 || res?.status === 410) { state = 'gone'; tell('This kill is gone.'); return; }
    state = 'failed';
    const waits = [1000, 2000, 4000, 8000];
    tell("Couldn't fetch the kill.", true);
    if (failed < waits.length) later(() => { if (state === 'failed') get(failed + 1); }, waits[failed]);
  };
  const begin = (body) => {
    try {
      kill = new Kill(body);
    } catch (e) {
      console.warn('oneshot: the kill', e);
      kill = null;
      state = 'failed';
      tell('This kill could not be read.');
      return;
    }
    const words = says(kill);
    title.textContent = words.line;
    under.textContent = words.under;
    slam.textContent = words.line;
    if (kill.chain.length > 1) pips.append(...kill.chain.map(() => el('i')));
    for (const c of kill.chain) {
      const b = el('b');
      b.style.left = `${(c - kill.from) / (kill.to - kill.from) * 100}%`;
      line.append(b);
    }
    try {
      film = new Film(canvas, kill);
    } catch (e) {
      // Its words are true all the same.
      console.warn('oneshot: the kill is not drawn', e);
      film = null;
      state = 'nogl';
      // A community map has no picture of its own: the game's shows through.
      root.style.background = `url(k/${Number(kill.map.id) || 0}.jpg) center / cover, #1b1916 url(share.jpg) center / cover`;
      tell("This browser can't draw it.");
      return;
    }
    sounds = new Sounds(kill);
    if (gestured) sounds.start();
    tell('');
    state = 'playing';
    pass = 0;
    film.st.size();
    setCamera(film.order()[0]);
    t = began = film.opens(camera);
    requestAnimationFrame(tick);
  };

  /* ── playing it ── */
  const paint = () => {
    if (!film || film.st.gl.isContextLost()) return;
    const r = film.frame(t, camera, turn);
    root.style.setProperty('--cy', `${r.cy * 100}%`);
    const scopeR = round(r.upright ? root.clientWidth * 0.46 : root.clientHeight * 0.45);
    root.style.setProperty('--r', `${scopeR}px`);
    scope.style.display = r.scope ? 'block' : 'none';
    dot.style.display = r.aim && !r.scope ? 'block' : 'none';
    hurt.style.opacity = r.hurt === null ? 0 : clamp(1 - r.hurt / 700, 0.25, 1);
    const live = new Set();
    for (const l of r.labels) {
      live.add(l.s);
      let e = labels.get(l.s);
      if (!e) {
        e = el('span', l.mine ? 'mine' : '', l.name);
        names.append(e);
        labels.set(l.s, e);
      }
      const show = l.xy && !l.gone && l.xy[1] > 110
        && !(r.scope && hypot(l.xy[0] - root.clientWidth / 2, l.xy[1] - root.clientHeight * r.cy) > scopeR);
      e.style.display = show ? '' : 'none';
      if (show) e.style.transform = `translate(${l.xy[0].toFixed(1)}px, ${l.xy[1].toFixed(1)}px) translate(-50%, -100%)`;
    }
    for (const [s, e] of labels) if (!live.has(s)) e.style.display = 'none';
    const n = kill.chain.filter((c) => c <= t).length;
    if (n !== lit) {
      lit = n;
      [...pips.children].forEach((p, i) => p.classList.toggle('lit', i < n));
    }
    // The medal comes down on the last of a chain, and goes with the tail.
    const k = t / 60;
    slam.style.opacity = kill.chain.length > 1 && t >= 0 ? clamp(k * 1.5, 0, 1) * (1 - ease((t - 700) / 350)) : 0;
    slam.style.transform = `scale(${1 + 0.35 * (1 - ease(k)) ** 2})`;
    title.style.opacity = 1 - slam.style.opacity;
    title.style.transform = t >= 0 && t < 260 ? `scale(${1 + 0.09 * (1 - t / 260)})` : '';
    done.style.transform = `scaleX(${clamp((t - kill.from) / (kill.to - kill.from), 0, 1)})`;
    canvas.dataset.t = round(t);
    frames++;
    if (frames === 1) root.classList.add('on');
  };
  let began = 0;
  let before = 0;
  let mean = 16;
  let count = 0;
  const tick = (now) => {
    if (closed) return;
    requestAnimationFrame(tick);
    const dt = before ? min(now - before, 120) : 0;
    before = now;
    if (document.hidden) return;
    // A slow graphics card draws fewer dots, not fewer frames.
    if (dt && now - shone > 200) {
      mean += (dt - mean) * 0.06;
      if (++count > 45 && mean > 23 && film.st.scale > 0.5) { film.st.scale *= 0.82; count = 0; mean = 16; }
    }
    if (camera === 'around' && !turn.held && phase !== 'play') turn.yaw += TURN * dt / 1000;
    if (playing && frames) {
      if (phase === 'play') {
        const was = t;
        t = min(kill.end, t + dt * pace(t));
        if (was < 0 && t >= 0) { shone = now; if (!quiet) flash.style.opacity = 0.9; }
        sounds.pass(was, t);
        if (!seen && t > kill.chain[0]) { seen = true; o.seen?.(); }
        if (t >= kill.end) { phase = 'hold'; waited = 0; o.held?.(pass + 1); }
      } else {
        waited += dt;
        if (phase === 'hold' && waited > HOLD) { phase = 'black'; waited = 0; }
        else if (phase === 'black') {
          black.style.opacity = clamp(waited / BLACK, 0, 1);
          if (waited > BLACK + 60) {
            pass++;
            phase = 'play';
            if (!picked) { const ways = film.order(); setCamera(ways[pass % ways.length]); }
            else if (camera === 'around' && !turn.held) setCamera('around');
            t = began = film.opens(camera);
          }
        }
      }
    }
    if (phase === 'play') black.style.opacity = clamp(1 - (t - began) / 180, 0, 1) * (pass ? 1 : 0);
    if (now - shone > 34) flash.style.opacity = clamp(0.55 * (1 - (now - shone - 34) / 130), 0, 1) * (shone && !quiet ? 1 : 0);
    paint();
  };
  canvas.addEventListener('webglcontextlost', (e) => e.preventDefault());
  canvas.addEventListener('webglcontextrestored', () => { try { film?.st.build(); } catch { /* as it was */ } });

  /* ── hands on it ── */
  const start = () => { if (gestured) { sounds?.start(); return; } gestured = true; sounds?.start(); };
  const toggle = () => { playing = !playing; };
  // A tap stops it, a drag turns it.
  let grab = null;
  canvas.addEventListener('pointerdown', (e) => {
    if (!film || grab) return;
    grab = { id: e.pointerId, x: e.clientX, y: e.clientY, at: performance.now(), moved: false };
    try { canvas.setPointerCapture(e.pointerId); } catch { /* a test's */ }
  });
  canvas.addEventListener('pointermove', (e) => {
    if (!grab || e.pointerId !== grab.id) return;
    const [dx, dy] = [e.clientX - grab.x, e.clientY - grab.y];
    if (!grab.moved && hypot(dx, dy) < 8) return;
    if (!grab.moved) { grab.moved = true; pick('around'); }
    // From where it had turned to by itself.
    if (!turn.held) turn.yaw += film.swing(t);
    turn.held = true;
    turn.yaw += dx * 0.007;
    turn.pitch = clamp(turn.pitch + dy * 0.005, -0.5, 1.1);
    [grab.x, grab.y] = [e.clientX, e.clientY];
  });
  const drop = (e) => { if (grab && e.pointerId === grab.id) { if (!grab.moved && e.type === 'pointerup') toggle(); grab = null; } };
  canvas.addEventListener('pointerup', drop);
  canvas.addEventListener('pointercancel', drop);
  canvas.addEventListener('wheel', (e) => { e.preventDefault(); if (camera === 'around') turn.zoom = clamp(turn.zoom * exp(e.deltaY * 0.001), 0.4, 2.6); }, { passive: false });
  let resume = false;
  const drag = (e) => {
    const r = line.getBoundingClientRect();
    t = mix(kill.from, kill.to, clamp((e.clientX - r.left) / r.width, 0, 1));
    phase = 'play';
    // No fade from black here, however early it is.
    began = -1e9;
    black.style.opacity = 0;
  };
  line.addEventListener('pointerdown', (e) => {
    if (!film) return;
    line.classList.add('held');
    try { line.setPointerCapture(e.pointerId); } catch { /* a test's */ }
    resume = playing;
    playing = false;
    drag(e);
  });
  line.addEventListener('pointermove', (e) => { if (line.classList.contains('held')) drag(e); });
  const let_ = () => { if (!line.classList.contains('held')) return; line.classList.remove('held'); playing = resume; };
  line.addEventListener('pointerup', let_);
  line.addEventListener('pointercancel', let_);
  // Any tap or key is what a browser wants before a sound.
  for (const g of ['pointerup', 'touchend', 'click']) root.addEventListener(g, start, true);

  const hand = async () => {
    const words = kill ? `${says(kill).line}, ${says(kill).under}` : 'A kill in oneshot';
    told.hidden = true;
    let ok = false;
    if (navigator.share && matchMedia('(pointer: coarse)').matches) {
      try { await navigator.share({ url: o.link, title: words }); return; } catch (e) { if (e?.name === 'AbortError') return; }
    }
    try { await navigator.clipboard.writeText(o.link); ok = true; } catch { /* the address itself, below */ }
    if (closed) return;
    told.replaceChildren();
    if (ok) told.append('LINK COPIED');
    else {
      const box = el('input');
      box.readOnly = true;
      box.value = o.link;
      told.append(box);
    }
    told.hidden = false;
    if (ok) later(() => { told.hidden = true; }, 1800);
    else told.firstChild.select();
  };
  share.addEventListener('click', hand);
  const press = () => { if (!go.classList.contains('busy')) o.go?.(); };
  go.addEventListener('click', press);
  const shut = () => { if (!closed) o.close?.(); };
  x.addEventListener('click', shut);
  const key = (e) => {
    if (closed || e.ctrlKey || e.metaKey || e.altKey) return;
    if (/^F\d+$/.test(e.key)) return;
    // Nothing goes on to the game under it.
    if (o.over) e.stopImmediatePropagation();
    if (e.type !== 'keydown' || e.repeat) return;
    start();
    const on = document.activeElement;
    const typed = on instanceof HTMLButtonElement && root.contains(on) && on.matches(':focus-visible');
    if (e.key === 'Escape') { e.preventDefault(); shut(); } else if (e.key === ' ' && !typed) { e.preventDefault(); toggle(); } else if (e.key === 'Enter' && !typed && on?.tagName !== 'INPUT') { e.preventDefault(); press(); } else {
      const i = '123'.indexOf(e.key);
      if (i >= 0 && e.key.length === 1) pick(CAMERAS[i][0]);
    }
  };
  addEventListener('keydown', key, true);
  addEventListener('keyup', key, true);
  // A pad's A and B, over the game only: let go of first, as one of them may
  // have opened this.
  let padWas = true;
  const pads = o.over ? setInterval(() => {
    let [a, b] = [false, false];
    try { for (const p of navigator.getGamepads()) if (p) { a ||= !!p.buttons[0]?.pressed; b ||= !!p.buttons[1]?.pressed; } } catch { return; }
    if (!padWas && a) press();
    else if (!padWas && b) shut();
    padWas = a || b;
  }, 50) : 0;

  const player = {
    button(text, note, share01 = null) {
      goText.textContent = text;
      if (note !== undefined) small.textContent = note;
      go.classList.toggle('busy', share01 !== null);
      goBar.style.transform = `scaleX(${share01 === null ? 0 : clamp(share01, 0, 1)})`;
    },
    // SHARE, asked for by another button.
    send: hand,
    close() {
      if (closed) return;
      closed = true;
      state = 'closed';
      for (const id of timers) clearTimeout(id);
      clearInterval(pads);
      removeEventListener('keydown', key, true);
      removeEventListener('keyup', key, true);
      sounds?.stop();
      film?.st.free();
      root.remove();
    },
    // For the tests: stopped at `at` ms from the kill, by `by`.
    show(at, by) {
      if (!film) return false;
      playing = false;
      phase = 'play';
      t = clamp(at, kill.from, kill.to);
      if (by) { picked = true; setCamera(by); }
      flash.style.opacity = 0;
      black.style.opacity = 0;
      paint();
      return true;
    },
    id: o.id,
    get t() { return t; },
    get camera() { return camera; },
    get pass() { return pass; },
    get playing() { return playing; },
    get frames() { return frames; },
    get state() { return state; },
    get over() { return !!o.over; },
    get ms() { return mean; },
    get film() { return film; },
  };
  later(() => { if (state === 'loading') tell('Getting the kill'); }, 500);
  get(0);
  return player;
}
