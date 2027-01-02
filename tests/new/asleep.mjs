// Nobody looks at the page: no pictures, later no connection, and everything at once when somebody comes back.
import { Checks, LAPTOP, PHONE, close, desktopPage, shot, sleep, withBoth } from './check.mjs';

const hide = (p, on) => p.run((on) => { Object.defineProperty(document, 'hidden', { get: () => on, configurable: true }); document.dispatchEvent(new Event('visibilitychange')); }, on);
const pictures = (p) => p.run(() => rd.link.stats.pictures);

await withBoth(6208, sleeping, { server: { env: { RD_WARM: '60' } } });

async function sleeping(s, b) {
  const c = new Checks('nobody looks'), p = await desktopPage(b, s, PHONE, { real: true, settings: { bgPauseMs: 900 } }), q = await desktopPage(b, s, LAPTOP, { real: true });
  // (the lab's own screen shows the pointer as part of the picture: a movement is a new picture)
  let line = 0.2;
  const stir = async () => { line += 0.1; for (let i = 0; i < 8; i++) { await q.run((i, y) => rd.send.move(0.3 + i * 0.02, y), i, line); await sleep(25); } await sleep(60); };
  const a = await pictures(p); await stir();
  c.ok('pictures come while something moves', await pictures(p) > a + 3, [a, await pictures(p)]);
  await hide(p, true); await sleep(80);
  const n = await pictures(p), m = await pictures(q); await stir();
  c.ok('a hidden page gets none', await pictures(p) === n, [n, await pictures(p)]);
  c.ok('the others still do', await pictures(q) > m + 3);
  await hide(p, false);
  await c.soon('looked at again, it is up to date at once', async () => (await pictures(p)) > n, 400);
  await hide(p, true);
  await c.soon('hidden for longer, it hangs up', () => p.run(() => !rd.link.up), 2500);
  await hide(p, false);
  await c.soon('and is there again when you come back', () => p.run(() => rd.link.up && !!rd.screen.newest.shown), 2000);
  // (everything was put away on the computer meanwhile, see RD_WARM)
  await Promise.all([hide(p, true), hide(q, true)]); await sleep(1500);
  const films = await q.run(() => rd.film.about.film);
  await hide(q, false);
  await c.soon('after a long sleep a new film begins', async () => (await q.run(() => rd.film.about.film)) !== films, 1500);
  await sleep(1200);
  const like = await close(q, shot());
  c.ok(`with the right picture (${like.all} dB)`, like.all > 40, like);
  await hide(p, false);
  await c.soon('and the other one comes back, too', () => p.run(() => rd.link.up && !!rd.screen.newest.shown), 2000);
  c.is('no errors', [...p.errors, ...q.errors], []);
  c.end();
}
