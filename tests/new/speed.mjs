// How long a whole new page of text needs from the key on the phone until it is there, over a pretended line:
//   line.sh 50 75 0 node speed.mjs [direct|web] [COUNT]
// RD_SAVER=1: with few bytes. RD_VIDEO=off: with plain pictures.
import { spawn } from 'node:child_process';
import { Browser, until, sleep } from './browser.mjs';
import { Server, PASSWORD, REPO, lab } from './server.mjs';

const [how = 'direct', count = '12'] = process.argv.slice(2), near = (process.env.RD_NEAR || '').split(' ').filter(Boolean);
const host = near.length ? '10.77.0.1' : '127.0.0.1', port = 6195;
const s = await Server.start({ page: REPO + '/page', port, near, env: { RD_DIRECT: how === 'direct' ? `${host}:6285` : 'off', ...(process.env.RD_VIDEO ? { RD_VIDEO: process.env.RD_VIDEO } : {}) } });
const relay = near.length && spawn(near[0], [...near.slice(1), 'socat', `TCP-LISTEN:${port},bind=${host},fork,reuseaddr,nodelay`, `TCP:127.0.0.1:${port},nodelay`], { stdio: 'ignore' });
const b = await Browser.start({ args: ['--no-sandbox', `--unsafely-treat-insecure-origin-as-secure=http://${host}:${port}`] });
const middle = (a) => [...a].sort((x, y) => x - y)[a.length >> 1];
try {
  const p = await b.page('about:blank', { w: 912, h: 420, dots: 3, phone: true });
  if (!/ghostty/.test(lab('ctl', 'clients'))) {
    lab('bg', 'ghostty', '--font-size=9', '-e', REPO + '/tests/new/pages.sh');
    await until('the terminal', () => /ghostty/.test(lab('ctl', 'clients')), 10000);
    await sleep(800);
    lab('ctl', 'dispatch', 'hl.dsp.window.fullscreen({})');
    await sleep(700);
  }
  await p.login(`http://${host}:${port}`, PASSWORD);
  await p.wait('the first picture', () => window.rd?.screen.newest?.shown);
  if (how === 'direct') await p.wait('the direct line', () => rd.link.way?.kind === 'direct', 5000);
  if (process.env.RD_SAVER) await p.run(() => rd.settings.set('saver', true));
  await sleep(1500);
  const all = await p.run(async (n) => {
    const all = [], pause = (ms) => new Promise((r) => setTimeout(r, ms));
    await new Promise((r) => { rd.send.click(0, 0.5, 0.5); setTimeout(r, 800); });
    for (let i = 0; i < n; i++) {
      const got = [], t0 = performance.now();
      const un = rd.link.on('picture', (q) => got.push({ t: Math.round(q.there - t0), size: q.size, q: q.q, key: q.key, step: q.step, took: Math.round(q.there - q.began) }));
      rd.send.key(57, true); rd.send.key(57, false);
      await pause(1100);
      un();
      all.push(got);
      await pause(200);
    }
    return { all, trip: rd.link.trip, kind: rd.link.way.kind };
  }, +count);
  const first = [], sharp = [], bytes = [], q = [], sum = [];
  for (const g of all.all) {
    const i = g.findIndex((x) => x.size > 30000);
    if (i < 0) { console.log('no page change', JSON.stringify(g)); continue; }
    sum.push(g.reduce((a, x) => a + x.size, 0));
    first.push(g[i].t); q.push(g[i].q); bytes.push(g[i].size);
    const end = g.findLastIndex((x) => x.size > 3000);
    sharp.push(g[Math.max(i, end)].t);
  }
  if (process.env.RD_ALL) for (const g of all.all) console.log(g.map((x) => `${x.t}:${Math.round(x.size / 1024)}K/q${x.q}${x.key ? 'K' : ''}${x.step ? 's' : ''}(${x.took})`).join(' '));
  console.log(`${all.kind.padEnd(7)} trip ${all.trip} ms, ${first.length} pages: there after ${middle(first)} ms (${Math.min(...first)} to ${Math.max(...first)}), ${Math.round(middle(bytes) / 1024)} KB at q ${middle(q)}, ${Math.round(middle(sum) / 1024)} KB all in all; all sharp after ${middle(sharp)} ms (up to ${Math.max(...sharp)}); ${JSON.stringify((await (await fetch(`http://${host}:${port}/session`)).status))}`);
  if (p.errors.length) console.log('errors', p.errors);
} catch (e) { console.log('BAD', e.message); } finally {
  if (process.env.RD_TELL) console.log(s.said.trim());
  await b.stop(); await s.stop(); relay && relay.kill();
}
process.exit(0);
