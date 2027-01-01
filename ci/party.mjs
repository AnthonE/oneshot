// node ci/party.mjs: two pages make a party and play together, in headless
// Chromium against the real server (build first: ci/client.sh and
// `cargo build --release -p server`). The first page's party code (the
// title's PARTY, `__oneshot.party`) brings the second in by its link
// (`?party=CODE`); the first talks (Chromium's fake microphone, a beep, on
// open mic) and the second plays its frames; the leader picks Free for all
// on the title and presses PLAY, and both pages land in one match, each
// naming the other. Screenshots of PARTY go to traces/party-*.png.
//   node ci/party.mjs 12    the same in a private match, on the map with that
//                           id, picked on the PARTY tab (a community map's)

import { spawn } from 'node:child_process';
import { createRequire } from 'node:module';
import { existsSync, mkdirSync } from 'node:fs';

const require = createRequire(new URL('../package.json', import.meta.url));
const { chromium } = (() => {
  for (const n of ['playwright', 'playwright-core', '/opt/node-tools/node_modules/playwright']) {
    try { return require(n); } catch { /* next */ }
  }
  throw new Error('playwright not found: npm ci');
})();

/** The map of a private match, by id; null: a public one. */
const on = process.argv[2] === undefined ? null : Number(process.argv[2]);
const server = spawn('target/release/oneshot-server', [
  '--bind', '127.0.0.1:0', '--http', '127.0.0.1:0', '--web', 'crates/client/dist', '--passive-bots', '--all-modes',
], { stdio: ['ignore', 'pipe', 'inherit'] });
const url = await new Promise((ok, fail) => {
  let out = '';
  server.stdout.on('data', (d) => {
    out += d;
    const m = out.match(/play: (http:\/\/\S+)/);
    if (m) ok(m[1]);
  });
  server.on('exit', (c) => fail(new Error(`server exited ${c}`)));
  setTimeout(() => fail(new Error('server never said where to play')), 20000);
});

const exe = process.env.CHROMIUM_PATH || (existsSync('/opt/pw-browsers/chromium') ? '/opt/pw-browsers/chromium' : undefined);
const browser = await chromium.launch({
  executablePath: exe,
  args: ['--no-sandbox', '--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--ignore-gpu-blocklist',
    '--autoplay-policy=no-user-gesture-required', '--use-fake-ui-for-media-stream', '--use-fake-device-for-media-stream'],
});
const errors = [];
const checks = [];
const until = async (what, fn, ms = 180000) => {
  const t = Date.now();
  while (Date.now() - t < ms) {
    try {
      const v = await fn();
      if (v) return v;
    } catch { /* not yet */ }
    await new Promise((r) => setTimeout(r, 400));
  }
  throw new Error(`timed out: ${what}`);
};
try {
  mkdirSync('traces', { recursive: true });
  const ctx = await browser.newContext({ viewport: { width: 1280, height: 720 }, permissions: ['microphone'] });
  const open = async (q) => {
    const p = await ctx.newPage();
    p.on('pageerror', (e) => errors.push(e.message));
    p.on('console', (m) => { if (m.type() === 'error') errors.push(m.text()); });
    // ?lite=1: a quarter of the pixels, POTATO. Two games at once on a
    // software GPU starve each other otherwise.
    await p.goto(`${url}?lite=1&${q}`);
    return p;
  };
  const party = (p) => p.evaluate(() => window.__oneshot?.party ?? null);
  // A control on the title, where the game says it is (`__oneshot.ui`),
  // pressed for a few frames (SwiftShader draws slowly), and seen before the
  // next: two presses in one frame are one, at the second's place.
  const press = async (p, tag) => {
    const r = await until(`the title shows ${tag}`, () => p.evaluate((t) => {
      const r = window.__oneshot?.ui?.[t];
      const c = document.getElementById('game');
      const k = c.getBoundingClientRect().width / c.clientWidth;
      return r ? r.map((v) => v * k) : null;
    }, tag), 300000);
    await p.mouse.move(r[0], r[1]);
    await p.waitForTimeout(400);
    await p.mouse.down();
    await p.waitForTimeout(250);
    await p.mouse.up();
    const drawn = () => p.evaluate(() => window.__oneshot.frames);
    const at = await drawn();
    await until('the title draws on', async () => (await drawn()) > at + 1);
  };
  const a = await open('name=alpha&mic=open');
  // The second page once the first is in: its level loaded, its party up.
  const pa = await until('the first page has a party', async () => {
    const x = await party(a);
    return x?.connected && x.code ? x : null;
  });
  const b = await open(`name=bravo&party=${pa.code}`);
  const both = await until("the second page is in the first one's party", async () => {
    const [x, y] = [await party(a), await party(b)];
    return x?.n === 2 && y?.code === x.code ? [x, y] : null;
  });
  checks.push([`the link ?party=${pa.code} brought the second page in`, !!both]);
  await press(a, 'nav-party');
  await a.screenshot({ path: 'traces/party-leader.png' });
  await press(b, 'nav-party');
  await b.screenshot({ path: 'traces/party-member.png' });

  const heard = await until("the second page plays the first one's voice", async () => {
    const [x, y] = [await party(a), await party(b)];
    return x.sent > 25 && y.heard > 25 ? [x.sent, y.heard] : null;
  }, 30000).catch((e) => { errors.push(e.message); return null; });
  checks.push([`voice: ${heard ? `${heard[0]} frames sent, ${heard[1]} played` : 'none'}`, !!heard]);

  // The leader picks Free for all and presses PLAY: both go.
  await press(a, 'nav-play');
  await press(a, 'mode3');
  if (on !== null) {
    await press(a, 'nav-party');
    await press(a, 'party-alone');
    for (let i = 0; i < 40 && (await party(a)).map !== on; i++) await press(a, 'map-next');
    await a.screenshot({ path: 'traces/party-map.png' });
  }
  await press(a, 'go');
  const playing = async (p) => p.evaluate(() => (window.__oneshot?.connected && window.__oneshot.screen === 'playing'
    ? window.__oneshot.names : null));
  const [na, nb] = [await until('the leader is in the match', () => playing(a)),
    await until('the member is in the match', () => playing(b))];
  checks.push([`the leader's PLAY started Free for all for both (${na.length} in it)`, na.length === 8 && nb.length === 8]);
  // The leader is in first: the member's name comes a moment after.
  const seen = await until('each page names the other', async () => {
    const [x, y] = [await playing(a), await playing(b)];
    return x?.includes('bravo') && y?.includes('alpha') ? x : null;
  }, 60000).catch(() => null);
  checks.push([`one match: each page names the other (${(seen ?? na).join(', ')})`, !!seen]);
  if (on !== null) {
    const maps = [await a.evaluate(() => window.__oneshot.map), await b.evaluate(() => window.__oneshot.map)];
    checks.push([`the private match is on map ${on} (${maps.join(', ')})`, maps.every((m) => m === on)]);
  }
  const still = await party(b);
  checks.push(['the party stays up through the match', still.connected && still.n === 2]);
} catch (e) {
  errors.push(String(e));
} finally {
  await browser.close();
  server.kill('SIGINT');
}
// The 404 is the favicon or the sign-in SDK offline; anything else is ours.
const real = errors.filter((e) => !/404|ERR_|elopros\.com/.test(e));
checks.push([`no page errors${real.length ? `: ${real.slice(0, 3).join(' | ')}` : ''}`, real.length === 0]);
let failed = false;
for (const [what, ok] of checks) {
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}`);
  failed ||= !ok;
}
process.exit(failed ? 1 : 0);
