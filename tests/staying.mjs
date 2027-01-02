// The connection: it comes back by itself, sleeps when nobody looks, and a newer page takes the place of the old one.
import { cpSync, readFileSync, writeFileSync } from 'node:fs';
import { Checks, LAPTOP, PHONE, desktopPage, press, sleep, withBoth } from './check.mjs';
import { PASSWORD, REPO } from './server.mjs';

const pictures = (p) => p.run(() => rd.link.stats.pictures);

await Promise.all([
  withBoth(6205, restarts), withBoth(6206, async (s, b) => { await signingIn(s, b); }),
  withBoth(6207, newer, { server: { env: (d) => { cpSync(REPO + '/page', d + '/page', { recursive: true }); return { RD_PAGE: d + '/page' }; }, page: undefined } }),
]);

async function restarts(s, b) {
  const c = new Checks('coming back'), p = await desktopPage(b, s, PHONE), q = await desktopPage(b, s, LAPTOP);
  c.ok('two look at the same time', await p.run(() => rd.link.up) && await q.run(() => rd.link.up));
  await p.run(() => { window.states = []; rd.link.on('state', (x) => states.push([x, Math.round(performance.now())])); });
  await p.run(() => rd.link.way.close());
  await c.soon('a broken line comes back', () => p.run(() => rd.link.up && states.length >= 2));
  const st = await p.run(() => states);
  c.ok('within a quarter of a second', st.at(-1)[1] - st[0][1] < 250, st);
  c.ok('and nobody has to read anything about it', !await p.run(() => document.querySelector('#wait').classList.contains('on')));
  const n = await pictures(p);
  await c.soon('with a picture', async () => (await p.run(() => !!rd.screen.newest?.key)) || (await pictures(p)) > n);
  // the program itself is started again (an update)
  await p.run(() => { states.length = 0; });
  await s.end();
  await sleep(1000);
  c.ok('while it is away, the page says so', await p.run(() => document.querySelector('#wait').classList.contains('on') && /Reconnecting/.test(document.querySelector('#wait').textContent)));
  const t0 = Date.now();
  await s.run();
  await c.soon('started again, everybody is back by itself', async () => await p.run(() => rd.link.up && !document.querySelector('#wait').classList.contains('on')) && await q.run(() => rd.link.up), 5000);
  c.ok(`without a password, after ${Date.now() - t0} ms`, await p.run(() => location.pathname) === '/');
  // a line that says nothing any more, without ever being closed
  await p.run(() => { states.length = 0; const w = rd.link.way; w.real = w.send; for (const o of [w]) { o.send = () => {}; } const h = rd.link.hear; rd.link.hear = function (x, v) { if (x !== w) h.call(this, x, v); }; });
  await c.soon('a line that fell silent is replaced', () => p.run(() => states.some((x) => x[0] === 'again') && rd.link.up && states.at(-1)[0] === 'on'), 6000);
  const gap = await p.run(() => states);
  c.ok('soon', gap.at(-1)[1] - gap[0][1] < 1200, gap);
  c.is('no errors but of the way there', p.errors.filter((e) => !/ERR_CONNECTION|WebSocket|Failed to load/.test(e)), []);
  c.end();
}

async function signingIn(s, b) {
  const c = new Checks('signing in'), p = await b.page(s.url + '/', { ...PHONE, before: "try { localStorage.setItem('rd.settings.v1', '{\"seen\":1,\"unkept\":1}'); } catch {}" });
  c.is('without a password there is only the way to it', await p.run(() => location.pathname), '/login');
  await p.run(() => { document.querySelector('input[type=password]').value = 'wrong'; document.querySelector('form').requestSubmit(); });
  await c.soon('a wrong one is told', () => p.run(() => /[Ww]rong|not right|doesn.t/.test(document.body.textContent) && document.readyState === 'complete'), 4000);
  await p.run((w) => { document.querySelector('input[type=password]').value = w; document.querySelector('form').requestSubmit(); }, PASSWORD);
  await c.soon('the right one opens the desktop', () => p.run(() => location.pathname === '/' && !!window.rd?.screen.newest?.shown), 5000);
  c.is('no errors', p.errors.filter((e) => !/401/.test(e)), []);
  c.end();
}

async function newer(s, b) {
  const c = new Checks('a newer page'), p = await desktopPage(b, s, LAPTOP, { settings: { unkept: 0 } });
  await c.soon('the page is kept in the browser', () => p.run(async () => !!(await caches.match('/'))), 4000);
  const was = await p.run(() => rd.page);
  const file = s.dir + '/page/main.js';
  writeFileSync(file, readFileSync(file, 'utf8') + "\nwindow.newer = true;\n");
  await p.run(() => rd.link.way.close());
  await c.soon('a newer one takes its place by itself', () => p.run(() => window.newer === true && rd.link.up && !!rd.screen.newest?.shown), 6000);
  c.ok('once', was !== await p.run(() => rd.page) && await p.run(() => performance.getEntriesByType('navigation')[0].type) === 'reload');
  await sleep(300);
  await p.run(() => { window.still = true; }); await sleep(700);
  c.ok('and not again and again', await p.run(() => window.still === true));
  // the computer is off: the page opens all the same, and waits for it
  await s.end();
  await p.say('Page.reload'); await sleep(900);
  c.ok('the computer is away: the page opens all the same', await p.run(() => location.pathname === '/' && !!window.rd && !rd.link.up), await p.run(() => document.body?.innerText.slice(0, 80)));
  await s.run();
  await c.soon('and shows the desktop as soon as it is back', () => p.run(() => rd.link.up && !!rd.screen.newest?.shown), 6000);
  c.end();
}
