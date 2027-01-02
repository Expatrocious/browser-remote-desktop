// The page in Safari's engine. iPhones know no other, and there is no Safari for Linux, but WebKitGTK is built from the
// same source and brings a driver. What only an iPhone has (its touches, its keyboard, WebTransport) is not in it.
// (Left out where WebKitGTK is not installed. A video is only unpacked if GStreamer can: RD_GST=folder with its plugins.)
import { execFileSync, spawn } from 'node:child_process';
import { existsSync, mkdtempSync, rmSync } from 'node:fs';
import { Checks, close, near, sleep, until } from './check.mjs';
import { LAB, PASSWORD, REPO, Server, lab } from './server.mjs';
import { BOX, listen } from './sound.mjs';

const BROWSER = '/usr/lib/webkit2gtk-4.1/MiniBrowser', DRIVER = '/usr/bin/WebKitWebDriver', PORT = 4479;
if (!existsSync(BROWSER) || !existsSync(DRIVER)) { console.log('left out  Safari’s engine: WebKitGTK is not installed'); rmSync(BOX, { recursive: true }); process.exit(0); }
const IPHONE = 'Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/27.3 Mobile/15E148 Safari/604.1';

class Safari {
  static async start(env) {
    const b = new Safari();
    b.proc = spawn(LAB, ['run', 'env', ...env, DRIVER, `--port=${PORT}`, '--host=127.0.0.1'], { stdio: 'ignore', detached: true });
    await until('the driver', async () => (await fetch(`http://127.0.0.1:${PORT}/status`)).ok);
    const made = await b.say('POST', '/session', { capabilities: { alwaysMatch: { 'webkitgtk:browserOptions': { binary: BROWSER, args: ['--automation', `--user-agent=${IPHONE}`] } } } });
    b.at = '/session/' + made.sessionId;
    return b;
  }
  async say(method, path, body) {
    const r = await fetch(`http://127.0.0.1:${PORT}${this.at || ''}${path}`, { method, headers: { 'content-type': 'application/json' }, body: body && JSON.stringify(body) }), v = (await r.json()).value;
    if (!r.ok) throw new Error(`${path}: ${v?.error} ${v?.message}`.slice(0, 500));
    return v;
  }
  go(url) { return this.say('POST', '/url', { url }); }
  async run(f, ...args) {
    const v = await this.say('POST', '/execute/async', { script: `const done = arguments[arguments.length - 1]; (async () => (${f})(...[...arguments].slice(0, -1)))().then((v) => done({ v }), (e) => done({ e: String(e?.stack || e) }));`, args });
    if (v?.e) throw new Error(v.e);
    return v?.v;
  }
  // a real click and real keys, as the window system brings them
  click(x, y) { return this.say('POST', '/actions', { actions: [{ type: 'pointer', id: 'm', parameters: { pointerType: 'mouse' }, actions: [{ type: 'pointerMove', duration: 0, x, y }, { type: 'pointerDown', button: 0 }, { type: 'pointerUp', button: 0 }] }] }); }
  type(text) { return this.say('POST', '/actions', { actions: [{ type: 'key', id: 'k', actions: [...text].flatMap((value) => [{ type: 'keyDown', value }, { type: 'keyUp', value }]) }] }); }
  async stop() { await this.say('DELETE', '').catch(() => {}); try { process.kill(-this.proc.pid); } catch { /* it is gone */ } }
}

// In the page: writes down what it would do, and has fingers (made up, as this WebKit has none).
function prepare() {
  window.errors = [];
  addEventListener('error', (e) => errors.push(e.message));
  addEventListener('unhandledrejection', (e) => errors.push(String(e.reason?.stack || e.reason)));
  const s = rd.send, move = s.move, button = s.button;
  window.did = [];
  s.go = () => {};
  s.move = function (x, y) { move.call(this, x, y); did.push(['move', ...this.at]); };
  s.button = function (b, down, x, y) { button.call(this, b, down, x, y); did.push([down ? 'press' : 'release', b]); };
  for (const n of ['scroll', 'fling', 'halt', 'text']) s[n] = (...a) => { did.push([n, ...a]); };
  let on = null;
  const finger = (type, at) => {
    on ||= document.elementFromPoint(...at[0]);
    const touches = at.map(([clientX, clientY], i) => ({ identifier: i + 1, target: on, clientX, clientY }));
    on.dispatchEvent(Object.assign(new Event(type, { bubbles: true, cancelable: true }), { touches, targetTouches: touches, changedTouches: touches }));
    if (!at.length) on = null;
  };
  const nap = (ms) => new Promise((r) => setTimeout(r, ms));
  window.swipe = async (fingers, hold = 0, rest = 0) => {
    const at = (k) => fingers.map(([x0, y0, x1 = x0, y1 = y0]) => [x0 + (x1 - x0) * k, y0 + (y1 - y0) * k]), moves = fingers.some((f) => f.length > 2);
    finger('touchstart', at(0));
    await nap(hold);
    for (let i = 1; moves && i <= 10; i++) { await nap(12); finger('touchmove', at(i / 10)); }
    await nap(rest);
    finger('touchend', []);
  };
}

const own = mkdtempSync('/tmp/rdo-'), speakers = spawn(REPO + '/tests/soundbox.sh', [own, 'sleep', '90'], { detached: true, stdio: 'ignore' });
const windows = () => JSON.parse(lab('ctl', '-j', 'clients'));
// (a second monitor for the browser, or it would show itself in itself; as large as an iPhone on its side)
lab('ctl', 'output', 'create', 'headless', 'SECOND');
lab('ctl', 'eval', 'hl.monitor({ output = "SECOND", mode = "2736x1500@60", position = "20000x0", scale = 3 })');
let s, b;
const c = new Checks('in Safari’s engine');
try {
  s = await Server.start({ page: REPO + '/page', port: 6213, env: { RD_MONITOR: 'LAB' }, near: [REPO + '/tests/soundbox.sh', BOX] });
  if (!windows().some((w) => /ghostty/.test(w.class))) {
    lab('bg', 'ghostty', '--font-size=9', '-e', REPO + '/tests/pages.sh');
    await until('the terminal', () => windows().some((w) => /ghostty/.test(w.class)), 10000);
  }
  await until('its speakers', () => existsSync(own + '/pulse/native'));
  lab('ctl', 'dispatch', 'hl.dsp.focus({ monitor = "SECOND" })');
  const gst = process.env.RD_GST;
  b = await Safari.start([`PULSE_SERVER=unix:${own}/pulse/native`, `PIPEWIRE_RUNTIME_DIR=${own}`, ...(gst ? [`GST_PLUGIN_PATH=${gst}`, `GST_REGISTRY=${own}/plugins`] : [])]);
  lab('ctl', 'dispatch', 'hl.dsp.window.fullscreen({ mode = "maximized" })');
  await b.go(s.url + '/login');
  await b.run(() => { localStorage.setItem('rd.settings.v1', JSON.stringify({ seen: 1, sound: true })); });
  await b.run((p) => { document.querySelector('input[type=password]').value = p; document.querySelector('form').requestSubmit(); }, PASSWORD).catch(() => { /* the page is gone before it can answer */ });
  await until('the first picture', () => b.run(() => !!window.rd?.screen.newest?.shown), 12000);
  await b.run(prepare);
  const codec = await b.run(() => rd.screen.about.codec);
  c.is('as a video if it can, as pictures if not', codec, gst ? 'avc1.640034' : 'jpeg');
  let d;
  for (let i = 0; i < 4 && !(d?.all > 36 && d.worst > 22); i++) { await sleep(1000); d = await close(b, execFileSync(LAB, ['run', 'grim', '-o', 'LAB', '-l', '1', '-'], { maxBuffer: 1 << 28 }).toString('base64')); }
  c.ok('it shows what is on the desktop', d.all > 36 && d.worst > 22, d);
  // sound begins with the first real tap, not before
  c.is('a browser makes no sound before a tap', await b.run(() => rd.sound.words), 'Starts with your next tap');
  await b.click(300, 200);
  await listen(c, b);
  // fingers
  const did = async () => (await b.run(() => did.splice(0))), kinds = (d) => [...new Set(d.map((x) => x[0]))].join(' ');
  const pressed = (d) => d.filter((x) => x[0] === 'press' || x[0] === 'release').map((x) => x.join(' ')).join(', ');
  await did();
  await b.run(() => swipe([[300, 150, 400, 200]]));
  c.is('a swipe moves the pointer', kinds(await did()), 'move');
  c.is('which is drawn', await b.run(() => [rd.byMouse, document.querySelector('#pointer').classList.contains('on')]), [false, true]);
  await b.run(() => swipe([[300, 200]]));
  await sleep(400);
  c.is('a tap clicks', pressed(await did()), 'press 0, release 0');
  await b.run(() => swipe([[300, 200], [360, 200]]));
  await sleep(400);
  c.is('one with two fingers on the right', pressed(await did()), 'press 2, release 2');
  await b.run(() => swipe([[300, 200, 304, 200]], 620));
  c.is('held, it grips', pressed(await did()), 'press 0, release 0');
  await b.run(() => swipe([[300, 250, 300, 150], [360, 250, 360, 150]]));
  c.ok('two fingers scroll, and it rolls on', /scroll.*fling/.test(kinds(await did())));
  await b.run(() => swipe([[420, 190, 300, 190], [480, 190, 600, 190]], 0, 120));
  c.ok('or zoom', await b.run(() => rd.screen.zoom) > 1.5);
  await b.run(() => { rd.screen.zoomTo(1, undefined, false); });
  // the keyboard and the menu
  await b.run(() => swipe([[300, 260, 300, 160], [360, 260, 360, 160], [420, 260, 420, 160]]));
  await c.soon('three fingers up: the keyboard', () => b.run(() => rd.keys.open));
  await did();
  await b.type('Hi 2!');
  await c.soon('what is typed', async () => (await b.run(() => did.filter((x) => x[0] === 'text').map((x) => x[1]).join(''))) === 'Hi 2!');
  await b.run(() => { rd.keys.hide(); });
  await b.run(() => swipe([[300, 160, 300, 260], [360, 160, 360, 260], [420, 160, 420, 260]]));
  await c.soon('three fingers down: the menu', () => b.run(() => !!rd.menu.shown));
  await sleep(400);
  const pages = await b.run(async () => {
    const nap = () => new Promise((r) => setTimeout(r, 420)), seen = [];
    for (const l of [...document.querySelectorAll('#menu .line')].filter((l) => !l.hidden)) {
      l.click();
      await nap();
      const p = document.querySelector('#menu .page:last-child'), r = p.getBoundingClientRect();
      seen.push(p.textContent.length > 20 && r.width > 200 && r.right <= innerWidth);
      p.querySelector('header button').click();
      await nap();
    }
    rd.menu.close();
    return seen;
  });
  c.ok('each of its pages', pages.length >= 7 && pages.every(Boolean), pages);
  c.is('no errors', await b.run(() => errors), []);
} catch (e) { console.log(`  BROKE OFF  ${e.stack}`); process.exitCode = 1; } finally {
  c.end();
  await b?.stop();
  await s?.stop();
  lab('ctl', 'output', 'remove', 'SECOND');
  try { process.kill(-speakers.pid); } catch { /* it is gone */ }
  await sleep(300);
  for (const d of [own, BOX]) rmSync(d, { recursive: true, force: true });
  for (const w of windows().filter((w) => /MiniBrowser/.test(w.class))) lab('ctl', 'dispatch', `hl.dsp.window.close({ window = "address:${w.address}" })`);
}
process.exit();
