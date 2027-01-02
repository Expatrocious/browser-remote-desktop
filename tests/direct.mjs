// The direct line: the page moves over to it in the middle of everything, loses nothing, and finds its way back.
import { Browser, until, sleep } from './browser.mjs';
import { Server, PASSWORD, REPO, lab } from './server.mjs';

let bad = 0;
const check = (what, ok, more = '') => { if (!ok) bad++; console.log(ok ? 'ok  ' : 'BAD ', what, more); };
const s = await Server.start({ page: REPO + '/page', port: 6194, env: { RD_DIRECT: '127.0.0.1:6284' } });
const b = await Browser.start();
try {
  const p = await b.page('about:blank', { w: 912, h: 420, dots: 3, phone: true, before: 'window.kinds = [];' });
  await p.login(s.url, PASSWORD);
  await p.wait('the first picture', () => window.rd?.screen.newest?.shown);
  await p.wait('the direct line', () => rd.link.way?.kind === 'direct', 5000);
  const t = await p.run(() => ({ ways: rd.link.ways.length, trip: rd.link.trip, held: rd.link.way.held, began: rd.link.way.began, now: performance.now() }));
  await sleep(300);
  check('it moved over', true, JSON.stringify(t));
  check('the old line is closed', await p.run(() => rd.link.ways.length) === 1);
  const pos = () => JSON.parse(lab('ctl', '-j', 'cursorpos'));
  await p.run(() => rd.send.move(0.3, 0.3));
  await until('the pointer', () => { const c = pos(); return c.x === 720 && c.y === 405; }, 3000).then(() => check('the pointer moves', true), () => check('the pointer moves', false, JSON.stringify(pos())));
  // pictures keep coming: move in circles for two seconds
  const r = await p.run(async () => {
    const n0 = rd.link.stats.pictures, t0 = performance.now(), late = [];
    const un = rd.link.on('picture', (q) => late.push(q.there - q.began));
    for (let i = 0; i < 120; i++) { rd.send.move(0.5 + 0.3 * Math.cos(i / 10), 0.5 + 0.3 * Math.sin(i / 10)); await new Promise((r) => setTimeout(r, 16)); }
    await new Promise((r) => setTimeout(r, 200));
    un();
    return { pictures: rd.link.stats.pictures - n0, ms: performance.now() - t0, open: rd.send.open.length, trip: rd.link.trip };
  });
  check('pictures keep coming', r.pictures > 60, JSON.stringify(r));
  check('every event was confirmed', r.open === 0);
  // the direct line breaks: back to the other one, and over again
  await p.run(() => { window.old = rd.link.way; rd.link.way.close(); });
  await p.wait('a new line', () => rd.link.way && rd.link.way !== window.old, 4000);
  const k = await p.run(() => rd.link.way.kind);
  await p.wait('the direct line again', () => rd.link.way?.kind === 'direct', 5000);
  check('it comes back by itself', true, 'first as ' + k);
  const n = await p.run(() => rd.link.stats.pictures);
  await p.run(async () => { for (let i = 0; i < 40; i++) { rd.send.move(0.4 + i / 400, 0.5); await new Promise((r) => setTimeout(r, 16)); } });
  check('and shows pictures', await p.run(() => rd.link.stats.pictures) > n + 15);
  // twice broken within two minutes: it stays with the ordinary line
  await p.run(() => { window.old = rd.link.way; rd.link.way.close(); });
  await p.wait('a new line', () => rd.link.way && rd.link.way !== window.old, 4000);
  await sleep(1200);
  check('a line that breaks again and again is left alone', await p.run(() => rd.link.way.kind) === 'web');
  check('errors on the page', p.errors.length === 0, p.errors.join('\n'));
  // without a ticket nobody gets in there
  const no = await p.run(async () => {
    const t = await fetch('/ticket', { method: 'POST', headers: { 'X-RD-Request': '1' } }).then((r) => r.json()).catch((e) => String(e));
    return t;
  });
  console.log(JSON.stringify(no).replace(/"ticket":"[^"]+"/, '"ticket":"…"'));
} catch (e) { bad++; console.log('BAD ', e.message); } finally { console.log(s.said.trim()); await b.stop(); await s.stop(); }
console.log(bad ? `${bad} BAD` : 'all good');
process.exit(bad ? 1 : 0);
