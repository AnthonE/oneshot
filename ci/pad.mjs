// node ci/pad.mjs [out dir]: the page played on a pad alone, with no mouse,
// key or touch (crates/client/src/sticks.rs, and pad.rs on the title), in
// headless Chromium (WebGL2 on SwiftShader): a faked `navigator.getGamepads`
// walks the title to FREE FOR ALL and PLAY, then pushes the left stick four
// ways, turns with the right one, fires, holds BACK for the board, opens the
// Esc menu with START, leaves it with B and turns again. Bots that don't
// shoot (`--passive-bots`), so a death doesn't spoil a check. Pictures of
// each into the out dir (traces/pad). Needs the release server and the page
// (ci/client.sh, or ci/client.sh dev). Exit 1 on a failed check.
import { spawn } from 'node:child_process';
import { existsSync, mkdirSync } from 'node:fs';
import { createRequire } from 'node:module';
const require = createRequire(new URL('../package.json', import.meta.url));
const { chromium } = require('playwright');
const out = process.argv[2] || 'traces/pad';
mkdirSync(out, { recursive: true });
// The standard mapping's buttons, by their place in it.
const [A, B, RT, BACK, START, UP, DOWN, LEFT, RIGHT] = [0, 1, 7, 8, 9, 12, 13, 14, 15];
const server = spawn('target/release/oneshot-server', ['--bind', '127.0.0.1:0', '--http', '127.0.0.1:0', '--web', 'crates/client/dist',
  '--all-modes', '--passive-bots', '--map', '3'], { stdio: ['ignore', 'pipe', 'ignore'] });
const url = await new Promise((ok) => { let o = ''; server.stdout.on('data', (d) => { o += d; const m = o.match(/play: (http:\/\/\S+)/); if (m) ok(m[1]); }); });
const exe = process.env.CHROMIUM_PATH || (existsSync('/opt/pw-browsers/chromium') ? '/opt/pw-browsers/chromium' : undefined);
const browser = await chromium.launch({ executablePath: exe,
  args: ['--no-sandbox', '--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--ignore-gpu-blocklist'] });
const ctx = await browser.newContext({ viewport: { width: 1280, height: 720 }, deviceScaleFactor: 1 });
// The pad as a browser hands one to gilrs (gilrs-core's src/platform/wasm):
// a real array with null in an empty place, `mapping` "standard" and its
// order, the sticks' x and y with down positive, the triggers by `value`.
await ctx.addInitScript(() => {
  const pad = {
    id: 'Xbox 360 Controller (STANDARD GAMEPAD Vendor: 045e Product: 028e)',
    index: 0, connected: true, mapping: 'standard', timestamp: 0,
    axes: [0, 0, 0, 0],
    buttons: Array.from({ length: 17 }, () => ({ pressed: false, touched: false, value: 0 })),
  };
  let polls = 0;
  Object.defineProperty(navigator, 'getGamepads', { value: () => { polls++; return [pad, null, null, null]; } });
  // Until the game has run a frame on the pad as it is now (it looks once a
  // frame at least), and no longer: here a frame can outlast a press, and a
  // D-pad held into the next one steps again.
  const seen = () => new Promise((ok) => {
    const [from, t] = [polls, performance.now()];
    const look = () => { if (polls > from || performance.now() - t > 10000) ok(); else setTimeout(look, 0); };
    look();
  });
  const hold = (i, on) => { Object.assign(pad.buttons[i], { pressed: on, touched: on, value: on ? 1 : 0 }); return seen(); };
  window.__pad = {
    hold,
    tap: async (i) => { await hold(i, true); await hold(i, false); },
    sticks: (axes) => { pad.axes = axes; return seen(); },
  };
});
const page = await ctx.newPage();
const errors = [];
page.on('pageerror', (e) => errors.push(e.message));
page.on('console', (m) => { if (m.type() === 'error') errors.push(m.text().slice(0, 300)); });
const st = () => page.evaluate(() => {
  const o = window.__oneshot ?? {};
  return { screen: o.screen, connected: o.connected, pad: o.pad, focus: o.focus, alive: o.alive, pos: o.pos, yaw: o.yaw, shots: o.shots,
    ready: o.ready, locked: !!document.pointerLockElement };
});
const until = async (f, ms) => {
  const t = Date.now();
  while (Date.now() - t < ms) { const v = await f(); if (v) return v; await page.waitForTimeout(500); }
  return null;
};
const hold = (i, on) => page.evaluate(([k, v]) => window.__pad.hold(k, v), [i, on]);
const tap = (i) => page.evaluate((k) => window.__pad.tap(k), i);
const sticks = (...axes) => page.evaluate((a) => window.__pad.sticks(a), axes);
const rect = (tag) => page.evaluate((t) => window.__oneshot?.ui?.[t] ?? null, tag);
// The focus walked onto a control by its tag, a press of the D-pad at a time
// toward it; the other way round where nothing lies that way.
const walk = async (tag) => {
  let was = null;
  for (let i = 0; i < 40; i++) {
    const { focus: f } = await st();
    const r = await rect(tag);
    if (f && r && Math.hypot(r[0] - f[0], r[1] - f[1]) < 3) return true;
    const [dx, dy] = f && r ? [r[0] - f[0], r[1] - f[1]] : [0, 1];
    const ways = [dx > 0 ? RIGHT : LEFT, dy > 0 ? DOWN : UP];
    if (Math.abs(dy) > Math.abs(dx)) ways.reverse();
    const stuck = f && was && was.way === ways[0] && Math.hypot(was.f[0] - f[0], was.f[1] - f[1]) < 3;
    const way = ways[stuck ? 1 : 0];
    was = f && { f, way };
    await tap(way);
    // What the page says of itself is written ten times a second.
    await page.waitForTimeout(250);
  }
  return false;
};
const checks = [];
const check = (what, ok) => { checks.push(ok); console.log(ok ? 'ok  ' : 'FAIL', what); };
const turned = (a, b) => Math.atan2(Math.sin(b.yaw - a.yaw), Math.cos(b.yaw - a.yaw)) * 180 / Math.PI;
// The right stick held part way to a side until the view has come round
// some (54 degrees a second at the speed it starts at; a long frame counts
// for less), then let go.
const turn = async (x) => {
  const a = await st();
  await sticks(0, 0, x, 0);
  await until(async () => Math.abs(turned(a, await st())) > 20, 20000);
  await sticks(0, 0, 0, 0);
  await page.waitForTimeout(400);
  return turned(a, await st());
};
try {
  await page.goto(`${url}?name=pad`);
  if (!(await until(() => rect('mode3'), 300000))) throw new Error('the title never showed its rows');
  await page.waitForTimeout(1500);
  check('the D-pad walked to FREE FOR ALL', await walk('mode3'));
  await page.screenshot({ path: `${out}/title.png` });
  await tap(A);
  await page.waitForTimeout(500);
  check('and on to PLAY', await walk('go'));
  await tap(A);
  const s = await until(async () => { const v = await st(); return v.connected && v.screen === 'playing' && v.ready && v.alive ? v : null; }, 240000);
  check('A on PLAY got us into a match', !!s);
  check('the pad is what plays, with no mouse taken', !!s?.pad && !s.locked);
  await page.waitForTimeout(3000);
  await page.screenshot({ path: `${out}/match.png` });
  // The left stick pushed a while: we walk, each way as it is pushed
  // (forward is where we face: 0 is +x, growing toward +z; right a quarter
  // turn on). A spawn boxed in walks nowhere far, but still the right way.
  let walked = 0;
  let right = 0;
  for (const [dx, dy] of [[0, -1], [0, 1], [-1, 0], [1, 0]]) {
    const a = await st();
    await sticks(dx, dy, 0, 0);
    await page.waitForTimeout(2000);
    const b = await st();
    await sticks(0, 0, 0, 0);
    const [fwd, side] = [-dy, dx];
    const way = [fwd * Math.cos(a.yaw) - side * Math.sin(a.yaw), fwd * Math.sin(a.yaw) + side * Math.cos(a.yaw)];
    const [mx, mz] = [b.pos[0] - a.pos[0], b.pos[2] - a.pos[2]];
    if (a.alive && b.alive && Math.abs(turned(a, b)) < 1) {
      walked = Math.max(walked, Math.hypot(mx, mz));
      if (mx * way[0] + mz * way[1] > 0.005) right++;
    }
    if (process.env.PAD_DEBUG) console.log('stick', dx, dy, JSON.stringify(a), JSON.stringify(b));
  }
  check(`the left stick walked us ${walked.toFixed(2)} m at most, ${right} of 4 pushes the way pushed`,
    walked < 20 && (right === 4 || walked > 1.5));
  const t = await turn(0.6);
  check(`the right stick turned us ${t.toFixed(1)} degrees to the right`, t > 20);
  const c = await st();
  await page.waitForTimeout(800);
  const still = turned(c, await st());
  check(`let go, the view is still (${still.toFixed(2)} degrees)`, Math.abs(still) < 0.1);
  const before = (await st()).shots;
  await hold(RT, true);
  await page.waitForTimeout(1500);
  await page.screenshot({ path: `${out}/fire.png` });
  await hold(RT, false);
  await page.waitForTimeout(300);
  const fired = (await st()).shots - before;
  check(`the right trigger fired ${fired} rounds`, fired > 0);
  await hold(BACK, true);
  await page.waitForTimeout(500);
  await page.screenshot({ path: `${out}/scores.png` });
  await hold(BACK, false);
  await tap(START);
  check('START opened the Esc menu', !!(await until(async () => (await st()).screen === 'paused', 10000)));
  await page.waitForTimeout(800);
  await page.screenshot({ path: `${out}/menu.png` });
  await tap(B);
  check('B went back to the match', !!(await until(async () => (await st()).screen === 'playing', 10000)));
  const l = await turn(-0.6);
  check(`and the pad still plays there: ${l.toFixed(1)} degrees`, l < -20);
  const e = await st();
  check('no mouse was ever taken', !!e.pad && !e.locked);
} catch (e) {
  errors.push(String(e?.stack ?? e));
}
check(`no page errors${errors.length ? ': ' + errors.slice(0, 5).join(' | ') : ''}`, errors.length === 0);
console.log('pictures in', out);
await browser.close();
server.kill();
process.exit(checks.every(Boolean) ? 0 : 1);
