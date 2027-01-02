// What the checks share: a server on the lab's desktop, a browser, pages that write down what they would send, and a list
// of what was right and what was not.
import { execFileSync } from 'node:child_process';
import { Browser, sleep, until } from './browser.mjs';
import { LAB, PASSWORD, REPO, Server } from './server.mjs';

export { sleep, until };
export const near = (a, b, e = 1) => Math.abs(a - b) <= e;

export class Checks {
  constructor(name) { Object.assign(this, { name, good: 0, bad: [], at: Date.now() }); }
  ok(what, is, more) { if (is) this.good++; else { this.bad.push(what); console.log(`  NO  ${what}${more === undefined ? '' : '   ' + JSON.stringify(more).slice(0, 400)}`); } return is; }
  is(what, got, want) { return this.ok(what, JSON.stringify(got) === JSON.stringify(want), { got, want }); }
  // the same after a moment at the latest
  async soon(what, f, ms = 2500) { let last; try { await until(what, async () => (last = await f()) === true, ms); return this.ok(what, true); } catch { return this.ok(what, false, last); } }
  end() {
    console.log(`${this.bad.length ? 'FAILED' : 'passed'}  ${this.name}: ${this.good} of ${this.good + this.bad.length}, ${((Date.now() - this.at) / 1000).toFixed(1)} s`);
    if (this.bad.length) process.exitCode = 1;
  }
}

// One server, one browser; `run` gets both. Whatever happens, both are ended.
export async function withBoth(port, run, { server = {}, browser = {} } = {}) {
  const [s, b] = await Promise.all([Server.start({ page: REPO + '/page', port, ...server }), Browser.start(browser)]);
  try { return await run(s, b); } catch (e) { console.log(`  BROKE OFF  ${e.stack}`); process.exitCode = 1; } finally { await Promise.all([b.stop(), s.stop()]); }
}

export const PHONE = { w: 912, h: 420, dots: 2, phone: true };
export const LAPTOP = { w: 1280, h: 800, dots: 1 };

// A page that is signed in and shows the desktop. What it would do there is only written down, in `did`, unless `real`.
export async function desktopPage(b, s, how = PHONE, { settings = {}, real = false, before = '' } = {}) {
  const kept = JSON.stringify(JSON.stringify({ seen: 1, unkept: 1, ...settings }));
  const p = await b.page('about:blank', { ...how, before: `try { if (!localStorage.getItem('rd.settings.v1')) localStorage.setItem('rd.settings.v1', ${kept}); } catch {} ${before}` });
  p.url = s.url;
  await p.login(s.url, PASSWORD);
  await p.wait('the first picture', () => window.rd?.screen.newest?.shown, 10000);
  // (until its first frame is on the glass, Chromium throws every touch away)
  await p.wait('the first frame', () => performance.getEntriesByName('first-contentful-paint').length > 0, 10000);
  await p.run(() => new Promise((yes) => requestIdleCallback(yes, { timeout: 2000 })));
  if (!real) await p.run(listen);
  p.did = () => p.run(() => did.splice(0));
  // what it did since, once nothing more comes
  p.settled = async (ms = 60) => { await sleep(ms); return p.did(); };
  // until nothing glides or slides any more
  p.still = async () => { await until('it to stand still', () => p.run(() => new Promise((yes) => requestAnimationFrame(() => requestAnimationFrame(() => yes(!rd.screen.goal && !document.getAnimations().some((a) => a.playState === 'running' && a.effect.getTiming().iterations !== Infinity))))))); };
  return p;
}

function listen() {
  const s = rd.send, r = (v) => Math.round(v * 1e5) / 1e5;
  window.did = [];
  s.go = () => {};
  const keep = { button: s.button, move: s.move };
  s.move = function (x, y) { keep.move.call(this, x, y); did.push(['move', r(this.at[0]), r(this.at[1])]); };
  s.button = function (b, down, x, y) { keep.button.call(this, b, down, x, y); did.push([down ? 'press' : 'release', b, r(this.at[0]), r(this.at[1])]); };
  s.scroll = function (x, y) { did.push(['scroll', x, y]); };
  s.wheel = function (x, y) { did.push(['wheel', x, y]); };
  s.fling = function (x, y) { did.push(['fling', x, y]); };
  s.halt = function () { did.push(['stop']); };
  s.key = function (c, d) { if (d === this.keys.has(c)) return; d ? this.keys.add(c) : this.keys.delete(c); did.push([d ? 'down' : 'up', c]); };
  s.text = function (t) { did.push(['text', t]); };
  s.allUp = function () { this.keys.clear(); did.push(['allUp']); };
  // what would be put on the desktop's clipboard, too
  const ask = rd.link.ask;
  rd.link.ask = function (o, ms) { if (o.do === 'space') { did.push(['space', o.by]); return Promise.resolve({ name: '2', of: 3 }); } if (o.do !== 'clip') return ask.call(this, o, ms); did.push(['clip', o.text, o.keys]); return Promise.resolve({}); };
  rd.clip.post = async (data, keys) => { did.push(['post', data.type, data.size, keys]); };
}

// Fingers: each a list of places; they go through them together, one step every `ms`.
export async function swipe(p, fingers, { ms = 8, hold = 0, lift = true, last = 0 } = {}) {
  const n = Math.max(...fingers.map((f) => f.length)), at = (i) => fingers.map((f) => f[Math.min(i, f.length - 1)]);
  await p.touch('touchStart', at(0));
  if (hold) await sleep(hold);
  for (let i = 1; i < n; i++) { await sleep(ms); await p.touch('touchMove', at(i)); }
  if (last) await sleep(last);
  if (lift) await p.touch('touchEnd', []);
}
// A key as a browser tells of it. mods: 1 Alt, 2 Ctrl, 4 Meta, 8 Shift
export const MODS = { Alt: 1, Control: 2, Meta: 4, Shift: 8 };
export async function key(p, type, code, k, { mods = 0, text, repeat = false } = {}) {
  await p.say('Input.dispatchKeyEvent', { type: type === 'down' ? (text ? 'keyDown' : 'rawKeyDown') : 'keyUp', code, key: k, modifiers: mods, autoRepeat: repeat, ...(text && type === 'down' ? { text, unmodifiedText: text } : {}) });
}
export async function press(p, code, k, more = {}) { await key(p, 'down', code, k, more); await key(p, 'up', code, k, { ...more, text: undefined }); }
// from one place to another in so many steps
export const way = ([x0, y0], [x1, y1], n = 10) => Array.from({ length: n + 1 }, (_, i) => [x0 + (x1 - x0) * i / n, y0 + (y1 - y0) * i / n]);
export const sum = (did, what, i) => did.filter((d) => d[0] === what).reduce((a, d) => a + d[i], 0);
export const names = (did, not = []) => did.map((d) => d[0]).filter((n) => !not.includes(n));

// What is on the lab's screen right now.
export const shot = () => execFileSync(LAB, ['run', 'grim', '-l', '1', '-'], { maxBuffer: 1 << 28 }).toString('base64');
// How close the page's picture is to the real one, in dB (brightness), and the worst square of 32 pixels.
export const close = (p, png) => p.run(async (png) => {
  const bytes = Uint8Array.from(atob(png), (c) => c.charCodeAt(0)), real = await createImageBitmap(new Blob([bytes], { type: 'image/png' }));
  const { w, h } = rd.screen.size, of = (image) => { const g = new OffscreenCanvas(w, h).getContext('2d', { willReadFrequently: true }); g.drawImage(image, 0, 0); return g.getImageData(0, 0, w, h).data; };
  const a = of(rd.screen.frame), b = of(real), cols = Math.ceil(w / 32), tiles = new Float64Array(cols * Math.ceil(h / 32));
  let sum = 0;
  for (let i = 0, n = 0; i < a.length; i += 4, n++) {
    const d = (a[i] - b[i]) * 0.2126 + (a[i + 1] - b[i + 1]) * 0.7152 + (a[i + 2] - b[i + 2]) * 0.0722;
    sum += d * d;
    tiles[((n / w | 0) >> 5) * cols + ((n % w) >> 5)] += d * d;
  }
  const db = (v) => +(10 * Math.log10(65025 / Math.max(v, 1e-9))).toFixed(1);
  return { all: db(sum / (w * h)), worst: db(Math.max(...tiles) / 1024) };
}, png);
