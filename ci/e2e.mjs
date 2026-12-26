// node ci/e2e.mjs [seconds] [mode] [map]: the real server and the game's
// page (the Bevy client, crates/client/dist) in headless Chromium, WebGL2 on
// SwiftShader. First the title: a listed mode's row (Big Team or free for
// all, front.rs's `LISTED`; any other mode's run goes in by free for all)
// and PLAY must get a person into the match. Then the client drives itself (?autoplay=1: it walks the
// map's route, closes on whoever fog shows and fires; inputs only; ?lite=1:
// a quarter of the pixels, no shadows or grass, for the software GPU;
// ?capsules=1 past a duel) against bots
// that stand still: one (mode 0, the default), seven (3 free for all, 4 Gun
// Game) or fifteen (6 Big Team). Passes when it connected, drew, snapshots
// flowed, its predictions confirmed and it scored a kill. The map is
// Proving Grounds (id 0) unless named (several: `0,7`, the server's
// rotation). `E2E_AGAIN=N` (`E2E_MATCH_SECS`, 30): matches on that clock,
// and the title's player, a key pressed in each, sits through its end:
// each next match must start by itself with no title between, draw, and
// (given two maps or more) be on another map than the last, N times; the
// last one, no key pressed, ends on the title. `node ci/e2e.mjs 60 0 0,7` with
// `E2E_AGAIN=2` goes 0, 7, 0 or 7, 0, 7. Build first: ci/client.sh and
// `cargo build --release -p server`. A screenshot goes to
// traces/e2e-<mode>-<map>.png.
//
// The page is two modules (ci/client.sh): here it must pick WebGL2, since
// SwiftShader's WebGPU adapter is a software one and the page refuses
// those. `E2E_WEBGPU=1` then smokes the WebGPU module too, in a Chromium
// that draws WebGPU on SwiftShader's Vulkan (`--enable-unsafe-webgpu
// --enable-features=Vulkan --use-vulkan=swiftshader --use-angle=vulkan`;
// with ANGLE on GL the device is destroyed at once): the page must still
// refuse the software adapter by itself, and with `?gfx=webgpu` the module
// must start, keep its device (no fall back to WebGL2), join and draw.
// Off by default: another browser and another minute or two.

import { spawn } from 'node:child_process';
import { createRequire } from 'node:module';
import { existsSync, mkdirSync, readFileSync, realpathSync, rmSync } from 'node:fs';
import { dirname } from 'node:path';

const seconds = Number(process.argv[2] || 90);
const mode = Number(process.argv[3] || 0);
const map = process.argv[4] || '0';
const maps = map.split(',');
// A screenshot waits for a frame: under software GL the title can take minutes.
const SHOT_MS = 180_000;
const again = Number(process.env.E2E_AGAIN || 0);
const matchSecs = Number(process.env.E2E_MATCH_SECS || 30);
// Playwright is the repo's one Node dependency (package.json).
const require = createRequire(new URL('../package.json', import.meta.url));
const { chromium } = (() => {
  for (const n of ['playwright', 'playwright-core', '/opt/node-tools/node_modules/playwright']) {
    try { return require(n); } catch { /* next */ }
  }
  throw new Error('playwright not found: npm ci');
})();

const server = spawn('target/release/oneshot-server', [
  '--bind', '127.0.0.1:0', '--http', '127.0.0.1:0', '--web', 'crates/client/dist', '--passive-bots', '--all-modes',
  ...maps.flatMap((m) => ['--map', m]),
  ...(again ? ['--match-secs', String(matchSecs)] : []),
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
    '--autoplay-policy=no-user-gesture-required'],
});
const errors = [];
const watch = (p) => {
  p.on('pageerror', (e) => errors.push(e.message));
  p.on('console', (m) => { if (m.type() === 'error') errors.push(m.text()); });
};
const checks = [];
try {
  // The title: a person's way in, drawn by the game (front.rs), so its
  // controls are clicked where the game says they are (`__oneshot.ui`).
  // Ranked's rows wait for a sign-in, so only casual modes go through it.
  if ([0, 3, 4, 6].includes(mode)) {
    const p = await browser.newPage({ viewport: { width: 960, height: 540 } });
    watch(p);
    // Full size, not ?lite=1: the title is laid out for 1280 by 720 and
    // scaled down, and a canvas scaled up by the page moves the clicks.
    await p.goto(`${url}?name=menu`);
    let m = null;
    // In the canvas' pixels; ?lite=1 draws it at half and scales it up.
    const rect = (tag) => p.evaluate((t) => {
      const r = window.__oneshot?.ui?.[t];
      const c = document.getElementById('game');
      const k = c.getBoundingClientRect().width / c.clientWidth;
      return r ? r.map((v) => v * k) : null;
    }, tag);
    const press = async (tag) => {
      const t = Date.now();
      let r = null;
      // The title takes clicks once it is all there (loading.rs: under its
      // loading screen it takes none), minutes on SwiftShader.
      while (!r && Date.now() - t < 300000) {
        r = await rect(tag);
        if (!r) await p.waitForTimeout(500);
      }
      if (!r) throw new Error(`the title never showed ${tag}`);
      // Held for a few frames: SwiftShader draws slowly, and a press that
      // came and went between two frames is still one, but a move first
      // gives the game the pointer's place.
      await p.mouse.move(r[0], r[1]);
      await p.waitForTimeout(400);
      await p.mouse.down();
      await p.waitForTimeout(250);
      await p.mouse.up();
      await p.waitForTimeout(400);
    };
    // The row pressed: the mode's own if the title lists it.
    const row = [3, 6].includes(mode) ? mode : 3;
    try {
      await press(`mode${row}`);
      await press('go');
      const t = Date.now();
      while (Date.now() - t < 60000) {
        await p.waitForTimeout(500);
        m = await p.evaluate(() => ({ connected: !!window.__oneshot?.connected, screen: window.__oneshot?.screen }));
        if (m.connected && m.screen === 'playing') break;
      }
    } catch (e) {
      errors.push(`title: ${e.message}`);
    }
    mkdirSync('traces', { recursive: true });
    await p.screenshot({ path: `traces/e2e-title-${mode}.png`, timeout: SHOT_MS });
    const NAMES = ['vs the bot', 'duel', 'doubles', 'free for all', 'gun game', 'cup', 'big team'];
    checks.push([`the title's ${NAMES[row]} row and PLAY got us into a match`, !!m?.connected && m.screen === 'playing']);
    // Again and again: each match runs out its clock and the next starts
    // from its report, on another map; whoever touched nothing in one is
    // let go to the title.
    if (again && m?.connected) {
      const look = () => p.evaluate(() => ({
        connected: !!window.__oneshot?.connected, screen: window.__oneshot?.screen, match: window.__oneshot?.match,
        next: window.__oneshot?.next, map: window.__oneshot?.map, frames: window.__oneshot?.frames ?? 0,
      }));
      let s = await look();
      const played = [s.map];
      let ok = true;
      for (let k = 1; k <= again && ok; k++) {
        await p.keyboard.press('KeyR');
        // The clock, the countdown and the report, at SwiftShader's pace.
        const t = Date.now();
        const was = s.match;
        const seen = new Set();
        while (Date.now() - t < (matchSecs + 90) * 1000 && !(s.connected && s.match !== was)) {
          await p.waitForTimeout(500);
          s = await look();
          seen.add(s.screen);
        }
        const on = s.connected && s.match !== was && !seen.has('title');
        checks.push([`match ${k} ran out and the next began from its report (screens: ${[...seen].join(', ')})`, on]);
        if (!on) { ok = false; break; }
        const f0 = s.frames;
        await p.waitForTimeout(8000);
        const drew = (await look()).frames - f0;
        await p.screenshot({ path: `traces/e2e-again-${k}.png`, timeout: SHOT_MS });
        played.push(s.map);
        const fresh = maps.length < 2 || s.map !== played[played.length - 2];
        checks.push([`match ${k + 1} is on map ${s.map} and drew (${drew} frames in 8 s)`, drew > 0]);
        checks.push([`match ${k + 1} is on another map than the last (${played.join(' → ')})`, fresh]);
        ok = fresh;
      }
      if (ok) {
        const t = Date.now();
        while (Date.now() - t < (matchSecs + 90) * 1000 && s.screen !== 'title') {
          await p.waitForTimeout(1000);
          s = await look();
        }
        checks.push(['nobody touched the last one: it ended on the title', s.screen === 'title' && !s.connected]);
      }
    }
    await p.close();
  }

  // Matches on a short clock (`E2E_AGAIN`) are the title's loop alone: the
  // driven match below wants its whole clock for a kill.
  if (!again) {
  // Small, as the three.js page's gate ran: SwiftShader is fill-bound.
  const page = await browser.newPage({ viewport: { width: 480, height: 270 } });
  watch(page);
  // Every gap between animation frames, from when the page is told to
  // start counting (once it draws steadily): hitches show as gaps far over
  // the median.
  await page.addInitScript(() => {
    // What reaches the speakers: every node wired to a context's output
    // also feeds an analyser here, and its loudest sample is kept. The
    // mixer's own gauges can count voices that never sound.
    window.__heard = 0;
    const connect = AudioNode.prototype.connect;
    AudioNode.prototype.connect = function (dst, ...rest) {
      if (dst instanceof AudioDestinationNode) {
        const an = this.context.createAnalyser();
        an.fftSize = 2048;
        connect.call(this, an);
        const buf = new Float32Array(an.fftSize);
        setInterval(() => {
          an.getFloatTimeDomainData(buf);
          for (const x of buf) window.__heard = Math.max(window.__heard, Math.abs(x));
        }, 100);
      }
      return connect.call(this, dst, ...rest);
    };
    window.__gaps = [];
    let last = 0;
    const tick = (t) => {
      if (window.__countGaps && last) window.__gaps.push(t - last);
      last = t;
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  });
  // Eight seats or more: capsules, not Triple T (SwiftShader can't skin a
  // room of them), as the three.js page's gate drew them.
  await page.goto(`${url}?mode=${mode}&name=e2e&autoplay=1&lite=1${mode ? '&capsules=1' : ''}`);
  const state = () => page.evaluate(() => window.__oneshot ?? null);
  // Predictions count from the end of the second sample in a row the page
  // drew steadily (5 fps or more): before that it is loading models and
  // compiling shaders (the page warms up before it joins, so the match's
  // first seconds still draw its bodies for the first time), frames take
  // seconds, and inputs made in one miss their ticks.
  const STEADY_FPS = 5;
  const COUNT = 600;
  let s = null, base = null, prev = null, steady = 0;
  const t0 = Date.now();
  while (Date.now() - t0 < seconds * 1000) {
    await page.waitForTimeout(2000);
    s = await state();
    if (!s?.stats) continue;
    const [snaps, conf, corr] = s.stats;
    const now = Date.now();
    const fps = prev ? (s.frames - prev.frames) / ((now - prev.at) / 1000) : 0;
    console.log(`${Math.round((now - t0) / 1000)}s frames ${s.frames} (${fps.toFixed(1)} fps) snapshots ${snaps} confirmed ${conf} corrected ${corr} kills ${s.kills}`);
    steady = fps >= STEADY_FPS ? steady + 1 : 0;
    if (!base && steady >= 2) {
      base = s.stats.slice();
      await page.evaluate(() => { window.__countGaps = true; });
    }
    prev = { frames: s.frames, at: now, stats: s.stats.slice() };
    const counted = base ? conf - base[1] + corr - base[2] : 0;
    if (s.kills >= 1 && counted >= COUNT) break;
  }
  // Hitches: the worst gaps between frames once steady, against the median.
  const gaps = (await page.evaluate(() => window.__gaps)).sort((a, b) => a - b);
  if (gaps.length) {
    const at = (q) => gaps[Math.min(gaps.length - 1, Math.floor(q * gaps.length))];
    const med = at(0.5);
    const over = gaps.filter((g) => g > 3 * med).length;
    console.log(`frames ${gaps.length}: median ${med.toFixed(0)} ms, p99 ${at(0.99).toFixed(0)} ms, worst ${gaps[gaps.length - 1].toFixed(0)} ms, ${over} over 3x the median`);
  }
  mkdirSync('traces', { recursive: true });
  await page.screenshot({ path: `traces/e2e-${mode}-${map}.png`, timeout: SHOT_MS });
  console.log(JSON.stringify(s));
  const mixed = await page.evaluate(() => window.__oneshotMix?.stats() ?? null);
  const heard = await page.evaluate(() => window.__heard ?? 0);
  const [snaps = 0, conf = 0, corr = 0] = s?.stats ?? [];
  const b = base ?? [conf, conf, corr];
  const counted = conf - b[1] + corr - b[2];
  const ratio = (conf - b[1]) / Math.max(1, counted);
  const fps = (s?.frames ?? 0) / ((Date.now() - t0) / 1000);
  // Noted, never a gate: at SwiftShader's 2 to 20 frames a second every
  // input made in a long frame reaches the server at once, and how many
  // miss their tick is the clock's luck. A real GPU draws 60+ and confirms
  // 99%+ (the native e2e).
  console.log(`note: ${!!base && counted >= COUNT ? 'drew' : 'never drew'} steadily (${STEADY_FPS}+ fps) for ${COUNT} predictions; ${(ratio * 100).toFixed(1)}% of ${counted} confirmed once steady, ${fps.toFixed(1)} fps overall`);
  checks.push(
    ['connected', !!s?.connected],
    ['drew frames', (s?.frames ?? 0) >= 30],
    ['snapshots flowed', snaps > 200],
    ['scored a kill', (s?.kills ?? 0) >= 1],
    [`drew with the WebGL2 module (${s?.gfx}: ${s?.tier})`, s?.gfx === 'webgl2'],
    // The sound (crates/client/src/sound): clips handed to the mixer and
    // cues sent it; on the browser's audio thread (web/mix.js), the context
    // running, the clips decoded, blocks rendered, voices started, nothing
    // thrown there.
    [`sound: ${s?.sound?.[0]} clips handed, ${s?.sound?.[1]} loading, ${s?.sound?.[2]} commands`,
      (s?.sound?.[0] ?? 0) > 100 && (s?.sound?.[1] ?? 99) <= 5 && (s?.sound?.[2] ?? 0) > 30],
    // The announcer (sound/mod.rs): the mode as the countdown starts, and
    // our kill is the lead taken.
    [`the announcer spoke of the match (${s?.sound?.[3]} lines)`, (s?.sound?.[3] ?? 0) >= 1],
    [`the audio thread: ${JSON.stringify(mixed)}`,
      mixed?.state === 'running' && mixed.installed > 100 && mixed.failed === 0 && mixed.errors === 0
        && (mixed.mixer?.[0] ?? 0) > 100 && (mixed.mixer?.[1] ?? 0) > 10
        // Big Team's maps have wind, held all match long.
        && (mode !== 6 || (mixed.mixer?.[6] ?? 0) >= 1)],
    // Sound out of the speakers, not only voices counted: the match's
    // shots and the announcer peak far over this.
    [`the match was heard (peak ${heard.toFixed(3)} at the output)`, heard > 0.01],
  );
  }
} catch (e) {
  errors.push(String(e));
} finally {
  await browser.close();
}
if (process.env.E2E_WEBGPU === '1') {
  // Chromium's own log (its GPU process crashing, the watchdog, the Vulkan
  // driver it found), kept in traces/ and its GPU lines printed if the
  // WebGPU checks fail: a device lost on a CI runner says nothing else.
  mkdirSync('traces', { recursive: true });
  const gpuLog = `${process.cwd()}/traces/e2e-webgpu-chromium.log`;
  rmSync(gpuLog, { force: true });
  // The full Chromium (Playwright's default headless is its shell) and only
  // its own SwiftShader Vulkan driver: a Mesa on the box (lavapipe) is
  // otherwise what Chromium's Vulkan picks, so the smoke would draw on
  // whichever driver each machine happens to have. Without it (a box with
  // only the shell), Playwright's default.
  const full = exe ?? chromium.executablePath();
  const gpuExe = existsSync(full) ? full : undefined;
  const icd = gpuExe ? `${dirname(realpathSync(gpuExe))}/vk_swiftshader_icd.json` : '';
  const gpu = await chromium.launch({
    executablePath: gpuExe,
    env: existsSync(icd) ? { ...process.env, VK_ICD_FILENAMES: icd, VK_DRIVER_FILES: icd } : process.env,
    args: ['--no-sandbox', '--enable-unsafe-webgpu', '--enable-features=Vulkan', '--use-vulkan=swiftshader',
      '--use-angle=vulkan', '--ignore-gpu-blocklist', '--autoplay-policy=no-user-gesture-required',
      '--enable-logging', `--log-file=${gpuLog}`],
  });
  console.log(`webgpu: ${gpuExe ?? `no ${full}: Playwright's default`}${existsSync(icd) ? ', SwiftShader Vulkan only' : ", the box's Vulkan"}`);
  const gpuChecks = checks.length;
  try {
    // Left to itself, the page refuses SwiftShader's adapter.
    const p = await gpu.newPage({ viewport: { width: 480, height: 270 } });
    watch(p);
    await p.goto(`${url}?name=pick`);
    await p.waitForFunction(() => !!window.__oneshotGfx, null, { timeout: 120000 }).catch(() => {});
    const picked = await p.evaluate(() => [window.__oneshotGfx, document.getElementById('gfx')?.title]);
    checks.push([`webgpu: the page refused the software adapter (${picked.join(': ')})`, picked[0] === 'webgl2']);
    await p.close();
    // Forced: the WebGPU module joins and draws, and keeps its device.
    const g = await gpu.newPage({ viewport: { width: 480, height: 270 } });
    const gpuErrors = [];
    g.on('console', (m) => { if (/webgpu: |switching to WebGL2/.test(m.text())) gpuErrors.push(m.text().slice(0, 200)); });
    watch(g);
    await g.goto(`${url}?mode=${mode}&name=gpu&autoplay=1&lite=1&gfx=webgpu${mode ? '&capsules=1' : ''}`);
    let w = null;
    const t = Date.now();
    while (Date.now() - t < 150000) {
      await g.waitForTimeout(2000);
      w = await g.evaluate(() => ({ ...(window.__oneshot ?? {}), page: window.__oneshotGfx, at: location.search }));
      if (w.connected && w.frames >= 60 && (w.stats?.[0] ?? 0) > 200) break;
    }
    // For a person to look at, never a check: SwiftShader's Vulkan can
    // take longer than Playwright's half minute to hand a frame over.
    await g.screenshot({ path: `traces/e2e-webgpu-${mode}-${map}.png`, timeout: SHOT_MS })
      .catch((e) => console.log(`note: webgpu: no screenshot (${String(e).split('\n')[0]})`));
    console.log(`webgpu: ${w?.gfx}: ${w?.tier}; frames ${w?.frames}, snapshots ${w?.stats?.[0]}, kills ${w?.kills}`);
    checks.push(
      [`webgpu: the WebGPU module drew (${w?.gfx}, ${w?.at})`, w?.gfx === 'webgpu' && w?.page === 'webgpu'],
      [`webgpu: kept its device${gpuErrors.length ? `: ${gpuErrors.slice(0, 2).join(' | ')}` : ''}`, gpuErrors.length === 0],
      ['webgpu: connected, drew 60 frames, snapshots flowed', !!w?.connected && w.frames >= 60 && (w.stats?.[0] ?? 0) > 200],
    );
  } catch (e) {
    errors.push(`webgpu: ${e}`);
  } finally {
    await gpu.close();
  }
  if (checks.slice(gpuChecks).some(([, ok]) => !ok) && existsSync(gpuLog)) {
    const lines = readFileSync(gpuLog, 'utf8').split('\n')
      .filter((l) => (/:CONSOLE:/.test(l)
        ? /webgpu: |device lost|switching to WebGL2|AdapterInfo|gpu\.rs/.test(l)
        : /gpu|vulkan|dawn|watchdog|crash|lost/i.test(l) && !/ReadPixels|dbus/i.test(l)));
    console.log(`webgpu: Chromium's GPU lines (${lines.length}; all in ${gpuLog}):`);
    for (const l of lines.slice(-30)) console.log(`  ${l.slice(0, 300)}`);
  }
}
server.kill('SIGINT'); // at once; SIGTERM would drain
// The 404 is the favicon or the sign-in SDK offline; anything else is ours.
const real = errors.filter((e) => !/404|ERR_|elopros\.com/.test(e));
checks.push([`no page errors${real.length ? `: ${real.slice(0, 3).join(' | ')}` : ''}`, real.length === 0]);
let failed = false;
for (const [what, ok] of checks) {
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}`);
  failed ||= !ok;
}
process.exit(failed ? 1 : 0);
