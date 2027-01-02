import { $, Bell, IOS, NAME, TOUCH, make, now, onTap } from './util.js';
import { settings } from './settings.js';
import { icon } from './icons.js';
import { Link } from './link.js';
import { Film } from './decode.js';
import { Screen } from './screen.js';
import { Sender } from './send.js';
import { Pointer } from './pointer.js';
import { Keys } from './keys.js';
import { Touch } from './touch.js';
import { Mouse } from './mouse.js';
import { Arrows, KeysBar, Tabs, Zoom, toaster } from './bars.js';
import { Sound } from './sound.js';
import { Clip } from './clip.js';
import { Files } from './files.js';
import { FACE, Face } from './face.js';
import { Windows } from './windows.js';
import { Menu } from './menu.js';

const film = new Film(), link = new Link(() => film.kinds), screen = new Screen();
const rd = Object.assign(new Bell(), { page: PAGE, settings, link, film, screen, send: new Sender(link), byMouse: !TOUCH, toast: toaster() });
window.rd = rd;
rd.pointer = new Pointer(rd);
rd.keys = new Keys(rd);
rd.touch = new Touch(rd);
rd.mouse = new Mouse(rd);
rd.clip = new Clip(rd);
rd.files = new Files(rd);
rd.face = new Face();
rd.sound = new Sound(rd);
rd.windows = new Windows(rd);
rd.bars = [new KeysBar(rd), new Arrows(rd)];
rd.zoom = new Zoom(rd);
rd.tabs = new Tabs(rd);
rd.menu = new Menu(rd);

document.title = `${NAME} · Remote desktop`;
const byMouse = () => screen.stage.classList.toggle('mouse', rd.byMouse);
rd.on('mouse', byMouse);
byMouse();
screen.on('cover', (px) => document.documentElement.style.setProperty('--low', `${px}px`));
const asYouLike = () => { screen.crisp = !settings.get('smooth'); screen.draw(); };
settings.on('smooth', asYouLike);
asYouLike();

// ---- the picture ----
link.behind = () => film.behind;
link.on('film', (a) => { film.film(a); screen.film(a); });
link.on('picture', (p) => film.picture(p));
film.on('frame', (f, p) => screen.show(f, p));
film.on('trouble', (e, n) => {
  link.say({ do: 'note', say: `decoder: ${e.message}` });
  if (n < 12) link.say({ do: 'again' });
  else cover('There is no picture', `This browser can’t unpack what comes: ${e.message}`, 'Try again', () => location.reload());
});
film.on('kinds', (codecs) => link.say({ do: 'speaks', codecs }));
settings.on('saver', (on) => link.say({ do: 'saver', on }));

// ---- what stands in front of it ----
function cover(title, words, label, f) {
  const box = $('#cover');
  box.replaceChildren(make('div.card', {}, make('span.badge', {}, icon('monitor', 28, 1.9)), make('h1', {}, title), make('p', {}, words), label ? make('button.button.main', { type: 'button', onclick: f }, label) : null));
  box.classList.add('on');
}
const uncover = () => $('#cover').classList.remove('on');
const pill = make('div#wait', { role: 'status' }, make('i.spin'), make('span'));
document.body.append(pill);
let waiting = 0, far = 0, since = 0;
function say(words) { clearTimeout(waiting); pill.lastChild.textContent = words; pill.classList.toggle('on', !!words); }

let left = false;
link.on('state', (s) => {
  if (s === 'on') { clearTimeout(far); say(''); since = 0; return; }
  if (s === 'off') { clearTimeout(far); say(''); return; }
  if (s === 'login') { location.replace('/login'); return; }
  // (a short break nobody has to know about)
  if (since) return;
  since = now();
  waiting = setTimeout(() => say(s === 'first' ? 'Connecting…' : 'Reconnecting…'), s === 'first' ? 350 : 700);
  clearTimeout(far);
  far = setTimeout(() => say('The computer is out of reach. Trying again…'), 9000);
});
link.on('trouble', (m) => { rd.trouble = m.why; waiting = setTimeout(() => say(`The desktop shows no picture: ${m.why}`), 1500); });
link.on('film', () => { if (rd.trouble) { rd.trouble = null; say(''); } });

rd.leave = () => {
  left = true;
  const p = rd.menu.private;
  // (the privacy screen stays if it is meant to)
  if (p?.on && p.keep) link.say({ do: 'privacy', action: 'keep-on' });
  setTimeout(() => link.stop(), 60);
  cover('Disconnected', 'Your desktop goes on running.', 'Connect', () => { left = false; uncover(); link.start(); });
};
rd.signOut = async () => {
  // (whoever signs out doesn't want to be asked for their face the next moment)
  try { sessionStorage.setItem('rd.out', '1'); } catch { /* then they are */ }
  await forgetPage();
  const f = make('form', { method: 'post', action: '/logout' });
  document.body.append(f);
  f.submit();
};

// ---- nobody looks: no pictures, and after a while no connection ----
let hidden = document.hidden ? now() : 0, rest = 0, asleep = false;
document.addEventListener('visibilitychange', () => {
  if (document.hidden) {
    hidden = now();
    link.say({ do: 'sleep', on: true });
    rest = setTimeout(() => { asleep = true; link.stop(); }, settings.get('bgPauseMs'));
    return;
  }
  clearTimeout(rest);
  const gone = now() - hidden;
  if (left) return;
  if (asleep) { asleep = false; link.start(); return; }
  link.say({ do: 'sleep', on: false });
  // (a phone cuts the connections of what is not in front, and tells nobody)
  if (gone > 8000) link.doubt(IOS);
});

// As long as something goes on, the display stays on.
let lock = null, asked = false;
const busy = () => !document.hidden && link.up && !left && now() - Math.max(rd.pointer.touched, rd.active || 0) < 300000;
async function awake() {
  if (asked || !navigator.wakeLock) return;
  const want = busy();
  if (want === !!lock) return;
  asked = true;
  try {
    if (want) { lock = await navigator.wakeLock.request('screen'); lock.addEventListener('release', () => { lock = null; }); } else await lock.release();
  } catch { /* the battery is low, or it is not allowed */ } finally { asked = false; }
}
setInterval(awake, 5000);
for (const t of ['touchstart', 'keydown', 'pointerdown']) addEventListener(t, () => { rd.active = now(); }, { capture: true, passive: true });

// ---- the browser around it ----
// Its back button doesn't leave.
try {
  history.pushState({ rd: 1 }, '');
  addEventListener('popstate', () => {
    history.pushState({ rd: 1 }, '');
    if (rd.menu.shown) rd.menu.pages.length > 1 ? rd.menu.back() : rd.menu.close();
    else rd.toast('To leave, open the menu: Disconnect');
  });
} catch { /* then it does */ }

// In full screen some browsers hand over the keys they keep for themselves otherwise.
document.addEventListener('fullscreenchange', async () => {
  const k = navigator.keyboard;
  if (!k?.lock) return;
  if (document.fullscreenElement && settings.get('captureKeys')) {
    await k.lock().then(() => rd.toast('Every key goes to the desktop now. Hold Esc to leave.', 3500), () => {});
  } else k.unlock();
});

// The page is kept in the browser and opens at once. If the computer has a newer one, that is fetched and takes its place.
const KEPT = 'desktop-page';
async function forgetPage() { try { await caches.delete(KEPT); } catch { /* nothing was kept */ } }
link.on('welcome', async (m) => {
  $('#theme').textContent = m.theme;
  if (m.page === PAGE || sessionStorage.getItem('rd.page') === m.page) return;
  sessionStorage.setItem('rd.page', m.page);
  try {
    const r = await fetch('/', { cache: 'reload' });
    if (!r.ok || r.redirected) return;
    if (self.caches) await (await caches.open(KEPT)).put('/', r);
    location.reload();
  } catch { /* next time */ }
});
if (navigator.serviceWorker && !settings.get('unkept')) navigator.serviceWorker.register('/sw.js').catch(() => {});

// ---- once: how fingers work here ----
function guide() {
  const choice = rd.menu.choice('mode', [['trackpad', 'Like a trackpad'], ['touch', 'Like a phone']], () => fill()), list = make('div.ways');
  const way = (sign, what, does) => make('div.way', {}, make('span.sign', {}, icon(sign, 20, sign === 'grip' ? 3 : 1.8)), make('div', {}, make('b', {}, what), make('span', {}, does)));
  const fill = () => list.replaceChildren(
    ...(settings.get('mode') === 'touch' ? [way('hand', 'Tap', 'clicks there. Swipe to scroll')] : [way('hand', 'Swipe', 'moves the pointer, a tap clicks')]),
    way('hold', 'Hold', settings.get('mode') === 'touch' ? 'lift for a right click, move to drag' : 'then move: drags'), way('zoom', 'Two fingers', 'scroll, pinch to zoom, tap for a right click'),
    way('keyboard', 'Three fingers', 'up: keyboard. Down: menu. Sideways: next workspace'), way('windows', 'Four fingers up', 'all windows'), way('grip', 'The tabs at the right edge', 'the menu, and below it the keyboard'));
  const box = make('div#sheet', { role: 'dialog', 'aria-label': 'How it works' }), done = onTap(make('button.button.main', { type: 'button' }, 'Got it'), () => { settings.set('seen', 1); box.remove(); });
  for (const t of ['touchstart', 'touchmove', 'pointerdown', 'wheel']) box.addEventListener(t, (e) => e.stopPropagation(), { passive: true });
  box.append(make('div.card', {}, make('h1', {}, 'How your fingers work here'), choice, list, done));
  fill();
  document.body.append(box);
}
const first = screen.on('shown', () => {
  first();
  rd.tabs.shine(rd.tabs.menu, 3000);
  if (TOUCH && !rd.byMouse && settings.get('seen') < 1) guide();
  setTimeout(offer, 4000);
});

// ---- once: the face instead of the password ----
async function offer() {
  const { face } = rd;
  if (!face.there || face.mine || settings.get('faceOffered')) return;
  if (document.hidden || rd.menu.shown || $('#sheet') || !link.up) { setTimeout(offer, 4000); return; }
  try { await face.ready(); } catch { return; }
  settings.set('faceOffered', true);
  rd.toast(`Next time with ${FACE} instead of the password?`, 15000, { label: 'Turn on', run: () => face.learn().then(() => rd.toast(`From now on ${FACE} lets you in`), (e) => rd.toast(e.name === 'NotAllowedError' ? 'Not now. It is in the menu whenever you like' : `That did not work: ${e.message}`, 4500)) });
}

// ---- how it runs, for the computer's log: one line, once ----
const sum = { n: 0, unpack: 0, wait: 0 };
screen.on('shown', (p) => {
  if (!p.ready || p.key) return;
  sum.n++;
  sum.unpack += p.ready - p.sent;
  sum.wait += p.shown - p.ready;
  film.ms = (film.ms || p.ready - p.sent) * 0.9 + (p.ready - p.sent) * 0.1;
  if (sum.n !== 300) return;
  link.say({ do: 'note', say: `${IOS ? 'iOS' : TOUCH ? 'touch' : 'desktop'} ${innerWidth}x${innerHeight}@${devicePixelRatio}: unpacked in ${(sum.unpack / sum.n).toFixed(1)} ms, shown ${(sum.wait / sum.n).toFixed(1)} ms later, `
    + `painted in ${(screen.ms || 0).toFixed(1)} ms${screen.flat ? ' (flat)' : ''}, ${link.trip} ms away, ${Math.round(link.rate * 8 / 1000)} Mbit/s, ${link.way?.kind}` });
});

link.start();
