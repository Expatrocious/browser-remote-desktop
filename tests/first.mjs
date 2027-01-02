import { Browser, until } from './browser.mjs';
import { Server, PASSWORD, REPO } from './server.mjs';
const s = await Server.start({ page: REPO + '/page' });
const b = await Browser.start();
try {
  const p = await b.page('about:blank', { w: 912, h: 420, dots: 3, phone: true });
  const t0 = Date.now();
  await p.login(s.url, PASSWORD);
  await p.wait('the first picture', () => window.rd?.screen.newest?.shown, 8000).catch((e) => console.log(String(e)));
  console.log('first picture after', Date.now() - t0, 'ms');
  await p.run(() => new Promise((r) => setTimeout(r, 800)));
  console.log(JSON.stringify(await p.run(() => ({ stats: rd.link.stats, trip: rd.link.trip, size: rd.screen.size, newest: { ...rd.screen.newest, data: 0 }, about: rd.screen.about }))));
  await p.shot(process.argv[2] || '/tmp/x.png');
  console.log('log', p.log, 'errors', p.errors);
} finally {
  console.log('server said:', s.said);
  await b.stop();
  await s.stop();
}
