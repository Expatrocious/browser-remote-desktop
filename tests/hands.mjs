// Everything a hand can do, tried in real programs of the lab's desktop: what the page sends has to arrive as it was meant.
import { readFileSync, rmSync } from 'node:fs';
import { homedir } from 'node:os';
import { Checks, LAPTOP, PHONE, desktopPage, near, press, sleep, swipe, until, way, withBoth } from './check.mjs';
import { REPO, lab } from './server.mjs';

const HOME = homedir() + '/.cache/desktop-lab/home', PROFILE = HOME + '/rd-probe';
const clients = () => JSON.parse(lab('ctl', '-j', 'clients'));
const cursor = () => { const c = JSON.parse(lab('ctl', '-j', 'cursorpos')); return [c.x, c.y]; };
const probe = () => { const w = clients().find((c) => c.title.startsWith('{"n"')); return w && JSON.parse(w.title.slice(0, w.title.lastIndexOf('}') + 1)); };
const closeAll = () => { for (const c of clients()) lab('ctl', 'dispatch', `hl.dsp.window.close({ window = "address:${c.address}" })`); };

await withBoth(6192, async (s, b) => {
  closeAll();
  const p = await desktopPage(b, s, PHONE, { real: true }), q = await desktopPage(b, s, LAPTOP, { real: true });
  await keys(p);
  closeAll();
  await until('the desktop to be empty', () => clients().length === 0);
  lab('bg', 'chromium', '--ozone-platform=wayland', '--password-store=basic', '--no-first-run', '--no-default-browser-check', '--disable-extensions', `--user-data-dir=${PROFILE}`, '--kiosk', `file://${REPO}/tests/probe.html`);
  await until('the browser in the lab', () => probe(), 15000);
  await until('it to fill the screen', () => { const c = clients()[0]; return c.size[0] === 2400 && c.size[1] === 1350; });
  await sleep(500);
  await fingers(p);
  await mouse(q);
  await clipboard(p, q);
  await desktop(p, q);
  for (const x of [p, q]) for (const e of x.errors) console.log('  error on the page:', e);
});
closeAll();
await sleep(300);
try { rmSync(PROFILE, { recursive: true, force: true }); } catch { /* it is just closing */ }

async function keys(p) {
  const c = new Checks('keys in a terminal');
  for (const [x, y, want] of [[0.25, 0.5, [600, 675]], [0, 0, [0, 0]], [1 / 2400, 1 / 1350, [1, 1]], [1, 1, [2399, 1349]], [1201 / 2400, 677 / 1350, [1201, 677]]]) {
    await p.run((x, y) => rd.send.move(x, y), x, y);
    await c.soon(`the pointer comes to ${want}`, () => JSON.stringify(cursor()) === JSON.stringify(want) || cursor(), 1000);
  }
  rmSync(HOME + '/typed', { force: true });
  lab('bg', 'ghostty', '-e', 'bash', '-c', 'stty raw -echo; cat > ~/typed');
  await until('the terminal', () => clients().some((x) => /ghostty/.test(x.class)), 10000);
  await sleep(1100);
  await p.run(() => rd.send.click(0, 0.5, 0.5)); await sleep(200);
  const typed = () => readFileSync(HOME + '/typed', 'utf8');
  // (everything a phone's keyboards have, and more: see characters() in src/input/keymap.rs)
  const span = (a, b, not = '') => Array.from({ length: b - a + 1 }, (_, i) => String.fromCodePoint(a + i)).filter((x) => !not.includes(x)).join('');
  const all = 'Hello, World! ' + [...new Set(span(0x20, 0x7e) + '€£¥•¢₩₽₹…–—°§¿¡«»‰‹›≠≈±©®™×÷·¶†‡≤≥∞√−πµЄєІіЇїҐґЎў₺₪₫₦₱₴₸₿₡₲₵₭₮₼₾₣₤₧฿¤←↑→↓✓✗Ёё№' + span(0x410, 0x44f) + span(0xa0, 0xff, '\u00ad')
    + '‼⁄‒―∑∆∂∫∈∅∩∪≡∀∃Ω℃℉⅓⅔⅛⅜⅝⅞⁰⁴⁵⁶⁷⁸⁹' + span(0x100, 0x17f, 'ĲĳĸĿŀŉſ') + '↔↕⇐⇒⇔★☆◦‣●○■□♪♫♠♣♥♦')].join('');
  await p.run((t) => rd.send.text(t), all);
  await c.soon('every character as it was written', () => typed() === all || typed());
  await p.run(() => { for (const [k, d] of [[29, 1], [30, 1], [30, 0], [29, 0], [42, 1], [48, 1], [48, 0], [42, 0], [46, 1], [46, 0], [103, 1], [103, 0]]) rd.send.key(k, !!d); });
  await c.soon('Ctrl+A, B, c, an arrow', () => typed().slice(all.length) === '\x01Bc\x1b[A' || typed().slice(all.length));
  let n = typed().length;
  await p.run(() => { rd.send.key(45, true); }); await sleep(900); await p.run(() => { rd.send.key(45, false); }); await sleep(80);
  const held = typed().length - n;
  c.ok('a key that is held repeats', held > 5, held);
  n = typed().length; await sleep(300);
  c.is('and stops when it is let go', typed().length, n);
  // while it is held, the page falls silent: it must not go on
  await p.run(() => { rd.send.key(45, true); const w = rd.link.way; w.real = w.send; w.send = () => {}; });
  await sleep(1300);
  c.ok('a key of a page that fell silent is let go', typed().length - n <= 2, typed().length - n);
  await p.run(() => { rd.link.way.close(); }); await p.wait('the line', () => rd.link.up);
  c.end();
}

async function fingers(p) {
  const c = new Checks('fingers in a browser');
  // like a phone first: there a place is a place
  await p.run(() => rd.settings.set('mode', 'touch'));
  const glass = (x, y) => p.run((x, y) => rd.screen.toGlass(x / 2400, y / 1350), x, y);
  const last = () => probe().all;
  let at = await glass(1500, 700);
  await swipe(p, [[at]]);
  await c.soon('a tap is a click just there', () => { const [d, u] = last().slice(-2).map((x) => x.split(' ')); return d[0] === 'mousedown' && u?.[0] === 'mouseup' && near(+d[2], 1500, 2) && near(+d[3], 700, 2) || last(); });
  await swipe(p, [[at]]); await sleep(60); await swipe(p, [[at]]);
  await c.soon('two quick ones are a double click', () => last().some((x) => x.startsWith('dblclick 0')) || last());
  await swipe(p, [[at]], { last: 560 });
  await c.soon('hold and lift: the right button', () => last().some((x) => x.startsWith('contextmenu 2')) || last());
  // the page follows the finger exactly
  const unit = await p.run(() => 1 / (rd.screen.view.scale * rd.screen.dense));
  const before = probe().y;
  await swipe(p, [way([450, 330], [450, 130], 25)], { ms: 12, last: 160 });
  await c.soon('a swipe scrolls exactly as far as the finger went', () => near(probe().y - before, 200 * unit, 1.5) || [probe().y - before, 200 * unit]);
  const y1 = probe().y;
  await swipe(p, [way([450, 300], [450, 120], 9)], { ms: 10 });
  // (the window's title, where the tests read it, comes up to 200 ms late)
  await sleep(300); const y2 = probe().y; await sleep(300); const y3 = probe().y;
  c.ok('let go while moving, it rolls on', y3 > y2 + 20 && y2 > y1 + 180 * unit, [y1, y2, y3]);
  await swipe(p, [[[450, 200]]]); await sleep(300); const y4 = probe().y, n4 = probe().n; await sleep(300);
  c.ok('a touch stops it', near(probe().y, y4, 1) && probe().n === n4, [y4, probe().y]);
  await swipe(p, [way([450, 120], [450, 300], 9)], { ms: 10 }); await sleep(2600);
  const y5 = probe().y; await sleep(200);
  c.ok('by itself it comes to rest', probe().y === y5 && y5 < y4, [y4, y5]);
  // selecting text
  await press(p, 'F9', 'F9'); await c.soon('back at the top', () => probe().y === 0 && probe().n === 0);
  const a = await glass(101, 320), z = await glass(700, 320);
  await swipe(p, [way(a, z, 14)], { hold: 560, ms: 14 });
  await c.soon('hold, then move: text is selected', () => /^the quick brown fox/.test(probe().sel) || probe().sel);
  // like a trackpad
  await p.run(() => { rd.settings.set('mode', 'trackpad'); rd.send.move(0.5, 0.5); });
  await sleep(300); const k = probe().n;
  await swipe(p, [way([300, 200], [380, 240], 12)], { ms: 10 }); await sleep(80);
  const there = cursor();
  c.ok('like a trackpad: a swipe moves the pointer', there[0] > 1260 && there[1] > 700 && probe().n === k, there);
  await swipe(p, [[[200, 100]]]);
  await c.soon('and a tap clicks where it is', () => { const d = last().filter((x) => x.startsWith('mousedown')).at(-1)?.split(' '); return d && near(+d[2], there[0], 1) && near(+d[3], there[1], 1) || [d, there]; });
  await swipe(p, [way([400, 300], [400, 200], 20), way([470, 300], [470, 200], 20)], { ms: 12, last: 150 });
  await c.soon('two fingers scroll exactly as far', () => near(probe().y, 100 * unit, 1.5) || [probe().y, 100 * unit]);
  c.end();
}

async function mouse(q) {
  const c = new Checks('a mouse in a browser');
  await press(q, 'F9', 'F9'); await c.soon('the top', () => probe().y === 0);
  const at = await q.run(() => rd.screen.toGlass(1801 / 2400, 901 / 1350));
  await q.mouse('mouseMoved', ...at);
  await c.soon('the pointer', () => near(cursor()[0], 1801, 1) && near(cursor()[1], 901, 1) || cursor());
  for (const [name, n, bits] of [['left', 0, 1], ['middle', 1, 4], ['right', 2, 2], ['back', 3, 8], ['forward', 4, 16]]) {
    await q.mouse('mousePressed', ...at, { button: name, buttons: bits, clickCount: 1 }); await q.mouse('mouseReleased', ...at, { button: name, buttons: 0, clickCount: 1 });
    await c.soon(`the ${name} button`, () => probe().all.some((x) => x.startsWith(`mouseup ${n} `)) || probe().all);
  }
  await q.mouse('mouseWheel', ...at, { deltaX: 0, deltaY: 120 });
  await c.soon('a notch of the wheel', () => probe().y > 20 || probe().y); await sleep(300);
  const y = probe().y;
  for (let i = 0; i < 20; i++) { await q.mouse('mouseWheel', ...at, { deltaX: 0, deltaY: 11 }); await sleep(8); }
  const unit = await q.run(() => 1 / (rd.screen.view.scale * rd.screen.dense));
  await c.soon('a trackpad scrolls exactly as far as the fingers', () => near(probe().y - y, 220 * unit, 2) || [probe().y - y, 220 * unit]);
  c.end();
}

async function clipboard(p, q) {
  const c = new Checks('one clipboard');
  await press(q, 'F9', 'F9'); await c.soon('the top', () => probe().y === 0);
  const field = async () => { await q.run(() => rd.send.click(0, 300 / 2400, 130 / 1350)); await sleep(80); };
  await field();
  await q.run(() => rd.send.text('typed – with ünîcode'));
  await c.soon('typed into a field', () => probe().text === 'typed – with ünîcode' || probe().text);
  await press(q, 'F9', 'F9'); await field();
  await q.run(() => rd.clip.paste('pasted from\nthe other side ✓'));
  await c.soon('a text from here, pasted there', () => probe().text === 'pasted from\nthe other side ✓' || probe().text);
  await q.run(async () => { const v = document.createElement('canvas'); v.width = v.height = 90; const g = v.getContext('2d'); for (let i = 0; i < 90; i++) { g.fillStyle = `hsl(${i * 4} 90% 50%)`; g.fillRect(i, 0, 1, 90); } rd.clip.pastePicture(await new Promise((r) => v.toBlob(r, 'image/png'))); });
  await c.soon('a picture', () => probe().all.some((x) => x === 'paste image/png true') || probe().all, 4000);
  // copied there. (Safari on a phone lets nobody write to the clipboard without a tap: there it is offered)
  await p.run(() => { rd.clip.free = false; });
  await q.run(() => rd.send.chord(29, 30)); await sleep(60); await q.run(() => rd.send.chord(29, 46));
  await c.soon('copied there, known here', () => p.run(() => rd.clip.last?.text === 'pasted from\nthe other side ✓' || rd.clip.last), 3000);
  await c.soon('and offered on a phone', () => p.run(() => /Copied there/.test(document.querySelector('#toast.on.acts')?.textContent)));
  c.end();
}

async function desktop(p, q) {
  const c = new Checks('the desktop itself');
  const space = () => JSON.parse(lab('ctl', '-j', 'activeworkspace')).id, one = space(), go = (n) => lab('ctl', 'dispatch', `hl.dsp.focus({ workspace = "${n}" })`);
  await swipe(p, [0, 1, 2].map((i) => way([500 + i * 60, 250], [380 + i * 60, 250], 8))); await sleep(200);
  c.ok('with one workspace, three fingers say so', space() === one && await p.run(() => /No other/.test(document.querySelector('#toast.on')?.textContent)));
  go(one + 1);
  lab('bg', 'ghostty'); await until('a window there', () => clients().length === 2, 8000); await sleep(200);
  go(one); await sleep(300);
  // (while something still rolls)
  await p.run(() => rd.send.move(0.5, 0.7)); await swipe(p, [way([450, 300], [450, 120], 9), way([520, 300], [520, 120], 9)], { ms: 10 });
  await swipe(p, [0, 1, 2].map((i) => way([500 + i * 60, 250], [380 + i * 60, 250], 8)));
  await c.soon('three fingers to the left: another workspace', () => space() !== one, 2000);
  await sleep(150);
  await swipe(p, [0, 1, 2].map((i) => way([400 + i * 60, 250], [520 + i * 60, 250], 8)));
  await c.soon('and back', () => space() === one, 2000);
  const layers = () => JSON.stringify(JSON.parse(lab('ctl', '-j', 'layers')));
  const was = layers();
  await q.run(() => rd.send.chord(125, 57));
  await c.soon('Super+Space opens the search', () => layers() !== was, 2000);
  await q.run(() => rd.send.chord(1)); await sleep(400);
  // all windows, with the desktop's own overview
  if (await p.run(() => rd.windows.there)) {
    await p.run(() => rd.windows.toggle());
    await c.soon('all windows at once', () => p.run(() => rd.windows.open), 4000);
    await sleep(500);
    await q.run(() => rd.send.chord(1));
    await c.soon('closed there, and the page knows', () => p.run(() => !rd.windows.open), 3000);
  } else c.ok('this desktop has an overview', false);
  // another monitor
  lab('ctl', 'output', 'create', 'headless', 'LAB2');
  try {
    await c.soon('a second monitor is noticed', () => p.run(() => rd.menu.monitors?.all.length === 2), 4000);
    await p.run(() => rd.link.ask({ do: 'watch', name: 'LAB2' }));
    await c.soon('and can be looked at', () => p.run(() => rd.screen.about.monitor === 'LAB2' && rd.screen.newest.shown && rd.screen.size.w > 0), 4000);
  } finally { lab('ctl', 'output', 'remove', 'LAB2'); }
  await c.soon('unplugged, the first one is there again', () => p.run(() => rd.screen.about.monitor === 'LAB' && rd.link.up), 4000);
  const n = await p.run(() => rd.link.stats.pictures);
  await p.run(async () => { for (let i = 0; i < 10; i++) { rd.send.move(0.2 + i / 20, 0.2); await new Promise((r) => setTimeout(r, 20)); } });
  await c.soon('with pictures', async () => await p.run(() => rd.link.stats.pictures) > n + 3);
  await c.soon('everybody sees the same one', () => q.run(() => rd.screen.about.monitor === 'LAB'));
  c.end();
}
