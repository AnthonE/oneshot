// node ci/kill.mjs [--samples [folder]]: a kill's link, end to end, in
// headless Chromium. First each sample sketch (crates/client/web/test/k, or
// `folder`) is drawn alone by the page as it is in web/, upright and wide: the
// kill is on the screen, each camera shows another picture of it, a name with
// markup in it reads as itself. Needs no build; `--samples` stops there.
// Then the whole way (build first: ci/client.sh dev, and
// `cargo build --release -p server`): a page plays a short match with bots,
// its kill's link is copied from the report (L) and watched over it (K), and
// NEXT MATCH there brings the next; a second page opens the link, looks from
// each side, presses PLAY and is in a match without a reload.
// Pictures go to traces/kill-*.png.

import { spawn } from 'node:child_process';
import { createRequire } from 'node:module';
import { createServer } from 'node:http';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const require = createRequire(new URL('../package.json', import.meta.url));
const { chromium } = (() => {
  for (const n of ['playwright', 'playwright-core', '/opt/node-tools/node_modules/playwright']) {
    try { return require(n); } catch { /* next */ }
  }
  throw new Error('playwright not found: npm ci');
})();

const alone = process.argv.indexOf('--samples');
const folder = (alone > 0 && process.argv[alone + 1]) || 'crates/client/web/test/k';
const MATCH_SECS = 45;
// The tests' name, on all sides: it must show as itself.
const ROGUE = '"><img src=x>\\';
const SIZES = { phone: { width: 390, height: 844 }, wide: { width: 1440, height: 900 } };

const exe = process.env.CHROMIUM_PATH || (existsSync('/opt/pw-browsers/chromium') ? '/opt/pw-browsers/chromium' : undefined);
const browser = await chromium.launch({
  executablePath: exe,
  args: ['--no-sandbox', '--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--ignore-gpu-blocklist',
    '--autoplay-policy=no-user-gesture-required'],
});
mkdirSync('traces', { recursive: true });
const checks = [];
const check = (what, ok) => { checks.push([what, !!ok]); console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}`); };
const until = async (what, fn, ms = 180000) => {
  const t = Date.now();
  while (Date.now() - t < ms) {
    try {
      const v = await fn();
      if (v) return v;
    } catch { /* not yet */ }
    await new Promise((r) => setTimeout(r, 300));
  }
  throw new Error(`timed out: ${what}`);
};

// The kill at `at` ms by `camera`, as a small grey picture (read in the same
// task as it is drawn: a canvas keeps nothing after it).
const look = (p, at, camera) => p.evaluate(([at, camera]) => {
  if (!window.__moment.show(at, camera)) return null;
  const c = document.createElement('canvas');
  [c.width, c.height] = [48, 48];
  const g = c.getContext('2d');
  g.drawImage(document.querySelector('#moment canvas'), 0, 0, 48, 48);
  const d = g.getImageData(0, 0, 48, 48).data;
  return Array.from({ length: 48 * 48 }, (_, i) => (d[i * 4] + d[i * 4 + 1] + d[i * 4 + 2]) / 3);
}, [at, camera]);
const apart = (a, b) => a.reduce((s, v, i) => s + Math.abs(v - b[i]), 0) / a.length;
const spread = (a) => { const m = a.reduce((x, y) => x + y) / a.length; return Math.sqrt(a.reduce((s, v) => s + (v - m) ** 2, 0) / a.length); };

async function samples() {
  const names = existsSync(folder) ? readdirSync(folder).filter((f) => f.endsWith('.json')) : [];
  if (!names.length) { check(`there are samples in ${folder}`, false); return; }
  // An id each, as links have them; and one still being played, then one gone.
  const ids = new Map(names.map((f, i) => [`0000000000${String(i).padStart(3, '0')}`, f]));
  const LATE = '0000000000zz0';
  let late = 2;
  const kinds = { html: 'text/html', js: 'text/javascript', css: 'text/css', ttf: 'font/ttf', otf: 'font/otf', ogg: 'audio/ogg' };
  const server = createServer((q, r) => {
    const path = decodeURIComponent(q.url.split('?')[0]);
    const send = (code, kind, body) => { r.writeHead(code, { 'Content-Type': kind }); r.end(body); };
    const id = path.match(/^\/k\/(.*)\.json$/)?.[1];
    if (path === '/origin.json') return send(200, 'application/json', '{}');
    if (id === LATE && late-- > 0) return send(202, 'application/json', '{"wait":"cut"}');
    if (id) {
      const f = ids.get(id === LATE ? [...ids.keys()][0] : id);
      return f ? send(200, 'application/json', readFileSync(join(folder, f))) : send(404, 'text/plain', '');
    }
    const file = path === '/' ? 'web/index.html' : path.startsWith('/assets/') ? path.slice(1) : `web${path}`;
    if (path.includes('..') || !existsSync(`crates/client/${file}`)) return send(404, 'text/plain', '');
    return send(200, kinds[file.split('.').pop()] ?? 'application/octet-stream', readFileSync(`crates/client/${file}`));
  });
  await new Promise((ok) => server.listen(0, '127.0.0.1', ok));
  const url = `http://127.0.0.1:${server.address().port}/`;
  const open = async (size, id) => {
    const phone = size === 'phone';
    const ctx = await browser.newContext({ viewport: SIZES[size], hasTouch: phone, isMobile: phone, deviceScaleFactor: 1 });
    const p = await ctx.newPage();
    const errors = [];
    // Wide, the page goes on to ask for the game, which isn't here.
    p.on('pageerror', (e) => { if (!/didn't download|didn't answer|dynamically imported/.test(e.message)) errors.push(e.message); });
    const asked = [];
    p.on('request', (r) => asked.push(r.url()));
    await p.goto(`${url}?k=${id}`);
    return { p, ctx, errors, asked };
  };
  try {
    for (const [id, f] of ids) {
      for (const size of Object.keys(SIZES)) {
        const { p, ctx, errors, asked } = await open(size, id);
        const name = `${f.replace('.json', '')}, ${size}`;
        try {
          await until(`${name}: it plays`, () => p.evaluate(() => window.__moment?.frames > 3 && window.__moment.state === 'playing'), 60000);
          const t = await p.evaluate(() => window.__moment.t);
          await until(`${name}: its clock runs`, () => p.evaluate((t) => window.__moment.t > t + 100, t), 30000);
          const before = await look(p, -400, 'eyes');
          const shot = await look(p, 30, 'eyes');
          await p.screenshot({ path: `traces/kill-${f.replace('.json', '')}-${size}.png` });
          const around = await look(p, 30, 'around');
          const victim = await look(p, 500, 'victim');
          check(`${name}: a picture of it from each side`, [before, shot, around, victim].every((a) => a && spread(a) > 4));
          check(`${name}: the kill is seen, and no two cameras show the same`,
            apart(before, shot) > 2 && apart(shot, around) > 4 && apart(around, victim) > 4 && apart(shot, victim) > 4);
          const said = await p.evaluate(() => ({ line: document.querySelector('#moment h1').textContent, under: document.querySelector('#moment header p').textContent,
            go: document.querySelector('#moment .go').textContent, all: document.querySelector('#moment').textContent, img: document.querySelectorAll('#moment img').length }));
          const o = JSON.parse(readFileSync(join(folder, f)));
          const who = o.who.find((w) => w.s === o.kill.killer).name;
          check(`${name}: it says ${JSON.stringify(said.line)}, ${JSON.stringify(said.under)}`, said.line === o.kill.line && said.under.startsWith(who) && said.go === 'PLAY FREE');
          if (o.who.some((w) => w.name === ROGUE)) check(`${name}: a name with markup in it is only a name`, said.img === 0);
          check(`${name}: BOT is nobody's name`, !/\bBOT\b/.test(said.all));
          if (size === 'phone') check(`${name}: nothing of the game is fetched before PLAY`, !asked.some((u) => /\.wasm|oneshot_client/.test(u)));
          check(`${name}: no page errors${errors.length ? `: ${errors[0]}` : ''}`, errors.length === 0);
        } finally { await ctx.close(); }
      }
    }
    const a = await open('phone', LATE);
    await until('a kill still being cut is waited for', () => a.p.evaluate(() => window.__moment?.state === 'waiting'), 20000);
    await until('and starts by itself', () => a.p.evaluate(() => window.__moment.state === 'playing' && window.__moment.frames > 3), 60000);
    check('a kill still being cut is waited for, and starts by itself', true);
    // Round once, and back along its line: the kill, not the black between two
    // passes.
    await until('it goes round again', () => a.p.evaluate(() => window.__moment.pass > 0 && window.__moment.playing), 60000);
    const line = await a.p.locator('#moment .line').boundingBox();
    await a.p.mouse.move(line.x + line.width * 0.1, line.y + line.height / 2);
    await a.p.mouse.down();
    const held = await a.p.evaluate(() => window.__moment.frames);
    await until('drawn since', () => a.p.evaluate((n) => window.__moment.frames > n + 2, held), 20000);
    const dark = await a.p.evaluate(() => Number(document.querySelector('#moment .black').style.opacity));
    await a.p.mouse.up();
    check('dragged back on a later pass, it is there to see', dark === 0);
    // Its ways about: a key for each camera, Space stops it, Esc is the way out.
    await a.p.keyboard.press('3');
    const keys = [await a.p.evaluate(() => window.__moment.camera)];
    await a.p.keyboard.press('2');
    keys.push(await a.p.evaluate(() => window.__moment.camera));
    await a.p.keyboard.press(' ');
    keys.push(await a.p.evaluate(() => window.__moment.playing));
    await a.p.keyboard.press('Escape');
    keys.push(await a.p.evaluate(() => !!document.getElementById('moment') || document.body.classList.contains('moment') || location.search.includes('k=')));
    check('3 is around, 2 the victim, Space stops it, Esc leaves for the title', keys.join() === 'around,victim,false,false');
    await a.ctx.close();
    const b = await open('phone', '0000000000zz1');
    await until('a link to nothing says so', () => b.p.evaluate(() => document.querySelector('#moment .say')?.textContent === 'This kill is gone.'
      && document.querySelector('#moment .go').textContent === 'PLAY FREE'), 20000);
    check('a link to nothing says so, and still offers PLAY', true);
    await b.ctx.close();
  } finally { server.close(); }
}

async function whole() {
  const kept = mkdtempSync(join(tmpdir(), 'oneshot-kill-'));
  const server = spawn('target/release/oneshot-server', [
    '--bind', '127.0.0.1:0', '--http', '127.0.0.1:0', '--web', 'crates/client/dist', '--passive-bots', '--all-modes', '--map', '0',
    '--match-secs', String(MATCH_SECS), '--moments', kept,
  ], { stdio: ['ignore', 'pipe', 'inherit'] });
  const errors = [];
  try {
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
    const ctx = await browser.newContext({ viewport: { width: 480, height: 270 }, permissions: ['clipboard-read', 'clipboard-write'] });
    const open = async (at, size) => {
      const p = await ctx.newPage();
      if (size) await p.setViewportSize(size);
      p.on('pageerror', (e) => errors.push(e.message));
      p.on('console', (m) => { if (m.type() === 'error') errors.push(m.text()); });
      await p.goto(at);
      return p;
    };
    const game = (p) => p.evaluate(() => { const o = window.__oneshot; return o ? { kills: o.kills, end: !!o.carnage, screen: o.screen, in: !!(o.in_match && o.connected), loaded: o.loaded, status: o.status } : null; });
    const a = await open(`${url}?mode=3&name=alpha&autoplay=1&lite=1&capsules=1`);
    await until('the first page makes a kill', async () => (await game(a))?.kills > 0, 400000);
    await until('its match ends', async () => (await game(a))?.end, (MATCH_SECS + 180) * 1000);
    // L copies it, inside its own key's press.
    await a.evaluate(() => navigator.clipboard.writeText(''));
    const link = await until('L copies the best kill off the report', async () => {
      await a.focus('#game');
      await a.keyboard.press('l', { delay: 250 });
      await a.waitForTimeout(700);
      const s = await a.evaluate(() => navigator.clipboard.readText());
      return /\/k\/[0-9a-hjkmnp-tv-z]{13}$/.test(s) ? s : null;
    }, 60000);
    await a.screenshot({ path: 'traces/kill-report.png' });
    check(`the report's L copied ${link}`, true);
    // K plays it over the report, which waits; the gold button there is the
    // next match, and the kill stays till that is on the screen.
    await until('K plays the kill over the report', async () => {
      await a.focus('#game');
      await a.keyboard.press('k', { delay: 250 });
      await a.waitForTimeout(700);
      return a.evaluate(() => document.body.classList.contains('moment') && window.__moment.over && window.__moment.frames > 3);
    }, 90000);
    const over = await a.evaluate(() => ({ go: document.querySelector('#moment .go').textContent, held: window.__oneshot.kill?.held }));
    check(`K plays the kill over the report, which is held: ${JSON.stringify(over.go)}`, over.held && over.go === 'NEXT MATCH');
    await a.click('#moment .go');
    let dropped = false;
    await until('the next match is there, the kill gone', async () => {
      const [o, up] = [await game(a), await a.evaluate(() => document.body.classList.contains('moment'))];
      dropped ||= !up && !!o?.end;
      return o?.in && !o.end && o.loaded && !up;
    }, 400000);
    check('NEXT MATCH under the kill is the next match, and the kill stays till then', !dropped);
    // Two games starve each other on a software GPU.
    await a.close();
    const card = await (await fetch(link)).text();
    check('the link has a card to unfold: a title, a picture', /og:title/.test(card) && /og:image/.test(card));

    const b = await open(link, { width: 960, height: 600 });
    await until('the second page plays the kill', () => b.evaluate(() => window.__moment?.state === 'playing' && window.__moment.frames > 3), 90000);
    check('the link plays the kill', true);
    const seen = [];
    for (const c of ['eyes', 'victim', 'around']) seen.push(await look(b, 30, c));
    check('from each side', seen.every((s) => s && spread(s) > 3) && apart(seen[0], seen[2]) > 3 && apart(seen[1], seen[2]) > 3);
    await b.screenshot({ path: 'traces/kill-link.png' });
    // A reload would lose this.
    await b.evaluate(() => { window.__sameVisit = true; });
    await b.click('#moment .go');
    const words = await until('PLAY says how far it is', () => b.evaluate(() => {
      const s = document.querySelector('#moment .go')?.textContent;
      return s && s !== 'PLAY FREE' ? s : null;
    }), 20000);
    check(`PLAY says ${JSON.stringify(words)} and the kill stays`, true);
    await until('it is in a match, the kill gone', async () => {
      const [o, up] = [await game(b), await b.evaluate(() => document.body.classList.contains('moment'))];
      return o?.in && o.screen === 'playing' && o.loaded && !up;
    }, 400000);
    check('PLAY is in a match, on the same page', await b.evaluate(() => window.__sameVisit === true));
    await b.screenshot({ path: 'traces/kill-match.png' });
  } finally {
    server.kill('SIGINT');
    rmSync(kept, { recursive: true, force: true });
  }
  // The 404 is the favicon or the sign-in SDK offline; anything else is ours.
  const real = errors.filter((e) => !/404|ERR_|elopros\.com/.test(e));
  check(`no page errors${real.length ? `: ${real.slice(0, 3).join(' | ')}` : ''}`, real.length === 0);
}

try {
  await samples();
  if (alone < 0) await whole();
} catch (e) {
  check(String(e?.message ?? e), false);
} finally {
  await browser.close();
}
process.exit(checks.every(([, ok]) => ok) ? 0 : 1);
