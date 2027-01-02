// Pictures of every part of the page, as a phone on its side, upright, and as a laptop, to look at: looks.mjs FOLDER
import { execFileSync } from 'node:child_process';
import { mkdirSync } from 'node:fs';
import { Browser, sleep } from './browser.mjs';
import { Server, PASSWORD, REPO } from './server.mjs';

const out = process.argv[2];
mkdirSync(out, { recursive: true });
const s = await Server.start({ page: REPO + '/page', port: 6196 });
const b = await Browser.start();
const SHAPES = { side: { w: 912, h: 420, dots: 1.5, phone: true }, up: { w: 420, h: 912, dots: 1.5, phone: true }, laptop: { w: 1280, h: 800, dots: 1, phone: false } };
const page = (name) => `rd.menu.open(); rd.menu.go(rd.menu.${name}); `;
const STATES = [
  ['menu', 'rd.menu.open()'], ['keys', page('shortcuts')], ['clip', page('clipboard')], ['files', page('files')], ['hand', page('pointing')], ['net', page('connection')], ['help', page('help')], ['privacy', page('privacy')],
  ['bars', "rd.settings.set('keysbar', true); rd.settings.set('arrows', true); rd.zoom.to(2); rd.tabs.shine(rd.tabs.type, 5000); rd.keys.stick('Ctrl', 1); rd.keys.stick('Shift', 2)"],
  ['toast', "rd.toast('Copied there: a text that is a little longer than one line on a phone held upright', 9000, { label: 'Copy here', run() {} })"],
  ['off', 'rd.leave()'],
];
try {
  await Promise.all(Object.entries(SHAPES).map(async ([shape, how]) => {
    const p = await b.page('about:blank', { ...how, before: "localStorage.setItem('rd.settings.v1', JSON.stringify({ seen: 1, unkept: 1 }))" });
    await p.login(s.url, PASSWORD);
    await p.wait('the first picture', () => window.rd?.screen.newest?.shown);
    await sleep(3200);                                  // (the tab shines for a moment after the start)
    await p.shot(`${out}/${shape}-start.png`);
    for (const [name, what] of STATES) {
      await p.run(what + '; 0');
      await sleep(name === 'off' ? 700 : 620);
      await p.shot(`${out}/${shape}-${name}.png`);
      await p.run('rd.menu.close(); 0');
      await sleep(360);
      if (name === 'bars') { await p.run("rd.settings.set('keysbar', false); rd.settings.set('arrows', false); rd.zoom.to(1); rd.keys.stick('Ctrl', 0); rd.keys.stick('Shift', 0); 0"); await sleep(300); }
    }
    for (const e of p.errors) console.log(shape, e);
    await p.go(s.url + '/login');
    await p.shot(`${out}/${shape}-login.png`);
  }));
} finally { await b.stop(); await s.stop(); }
// sheets of all of them
const order = ['start', ...STATES.map((x) => x[0]), 'login'];
await Promise.all([['side', 3], ['up', 7], ['laptop', 3]].map(([shape, wide]) => new Promise((yes) => {
  const { w, h, dots } = SHAPES[shape], W = w * dots, H = h * dots, part = (names, n) => {
    const args = names.flatMap((x) => ['-i', `${out}/${shape}-${x}.png`]), lay = names.map((_, i) => `${(i % wide) * (W + 12)}_${Math.floor(i / wide) * (H + 12)}`).join('|');
    execFileSync('ffmpeg', ['-v', 'error', '-y', ...args, '-filter_complex', `${names.map((_, i) => `[${i}:v]`).join('')}xstack=inputs=${names.length}:layout=${lay}:fill=white`, '-frames:v', '1', `${out}/sheet-${shape}${n}.png`]);
  };
  if (wide === 7) part(order.slice(0, 7), 1), part(order.slice(7), 2); else part(order.slice(0, 6), 1), part(order.slice(6), 2);
  yes();
})));
console.log('done');
