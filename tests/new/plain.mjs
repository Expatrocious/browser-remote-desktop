// Plain pictures instead of a video: where the browser can't unpack one, or the computer can't make one. What is on the
// glass has to be what is on the desktop, just the same.
import { execFileSync } from 'node:child_process';
import { Checks, LAPTOP, desktopPage, sleep, until, withBoth } from './check.mjs';
import { LAB, REPO, lab } from './server.mjs';

const shot = () => execFileSync(LAB, ['run', 'grim', '-l', '1', '-'], { maxBuffer: 1 << 28 }).toString('base64');
// How close the page's picture is to the real one, in dB (brightness), and the worst square of 32 pixels.
const close = (p, png) => p.run(async (png) => {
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

if (!/ghostty/.test(lab('ctl', 'clients'))) {
  lab('bg', 'ghostty', '--font-size=9', '-e', REPO + '/tests/new/pages.sh');
  await until('the terminal', () => /ghostty/.test(lab('ctl', 'clients')), 10000);
  await sleep(1500);
}

async function looksRight(c, p, codec) {
  c.is('this is how it comes', await p.run(() => rd.screen.about.codec), codec);
  // (a few tries: a cursor that blinks may do so between the two pictures)
  const same = async (what) => { let d; for (let i = 0; i < 4 && !(d?.all > 38 && d.worst > 24); i++) { await sleep(i ? 400 : 1500); d = await close(p, shot()); } c.ok(`${what} (${d.all} dB, the worst place ${d.worst})`, d.all > 38 && d.worst > 24, d); };
  await same('the same picture');
  const before = await p.run(() => rd.link.stats.pictures);
  // another page of text
  await p.run(() => { rd.send.click(0, 0.5, 0.5); });
  await sleep(300);
  await p.run(() => { rd.send.key(57, true); rd.send.key(57, false); });
  await same('and after a change');
  c.ok('new pictures came', await p.run(() => rd.link.stats.pictures) > before);
  await c.soon('nothing waits to be unpacked', () => p.run(() => rd.film.behind === 0));
  c.is('errors on the page', p.errors, []);
}

await withBoth(6210, async (s, b) => {
  const c = new Checks('a browser without video');
  await looksRight(c, await desktopPage(b, s, LAPTOP, { real: true, before: 'delete self.VideoDecoder;' }), 'jpeg');
  c.end();

  const d = new Checks('a browser that can’t do this video');
  const p = await desktopPage(b, s, LAPTOP, { real: true, before: 'if (self.VideoDecoder) VideoDecoder.isConfigSupported = async () => ({ supported: false });' });
  await d.soon('it asks for plain pictures', () => p.run(() => rd.screen.about.codec === 'jpeg'));
  await looksRight(d, p, 'jpeg');
  d.end();

  const e = new Checks('a browser whose video breaks');
  const q = await desktopPage(b, s, LAPTOP, { real: true });
  e.is('it begins with a video', await q.run(() => rd.screen.about.codec), 'avc1.640034');
  await q.run(() => { VideoDecoder.prototype.decode = () => { throw new Error('broken'); }; rd.link.say({ do: 'again' }); });
  await e.soon('after a few tries it goes on with plain pictures', () => q.run(() => rd.screen.about.codec === 'jpeg'), 6000);
  await looksRight(e, q, 'jpeg');
  e.end();
}, { browser: { hard: true } });

await withBoth(6210, async (s, b) => {
  const c = new Checks('a computer without video');
  const p = await desktopPage(b, s, LAPTOP, { real: true });
  await looksRight(c, p, 'jpeg');
  c.ok('it says so, once', s.said.split('no video on this computer').length === 2, s.said);
  c.end();
}, { server: { env: { RD_VIDEO: 'off' } }, browser: { hard: true } });
