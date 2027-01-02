// The desktop's sound in the page: a tone for each ear goes in at one end, and has to come out at the other. With a sound
// server of its own (soundbox.sh): nothing reaches the real speakers, and nothing is recorded from them.
import { spawn } from 'node:child_process';
import { mkdtempSync, rmSync } from 'node:fs';
import { Checks, LAPTOP, desktopPage, near, sleep, until, withBoth } from './check.mjs';
import { REPO } from './server.mjs';

export const BOX = mkdtempSync('/tmp/rds-');                // (a short name: the sound server's own one has to fit behind it)
const RATE = 48000, LEFT = 440, RIGHT = 660;

// Plays a tone on the desktop, so many seconds.
export function tone(seconds, box = BOX) {
  const n = RATE * seconds, pcm = Buffer.alloc(n * 4);
  for (let i = 0; i < n; i++) for (const [k, f] of [LEFT, RIGHT].entries()) pcm.writeInt16LE(Math.round(8000 * Math.sin(2 * Math.PI * f * i / RATE)), i * 4 + k * 2);
  const p = spawn('pacat', [`--server=unix:${box}/pulse/native`, '--raw', '--format=s16le', `--rate=${RATE}`, '--channels=2', '--latency-msec=20'], { stdio: ['pipe', 'ignore', 'ignore'] });
  p.stdin.on('error', () => {});
  p.stdin.end(pcm);
  return new Promise((r) => p.on('exit', r));
}

// In the page: listens at the very end, and says what it hears.
export function ears() {
  const { air, gain } = rd.sound, split = air.createChannelSplitter(2), ear = [0, 1].map((i) => { const a = air.createAnalyser(); a.fftSize = 4096; a.smoothingTimeConstant = 0; split.connect(a, i); return a; });
  gain.connect(split);
  const wave = new Float32Array(4096), bars = new Float32Array(2048);
  window.hear = () => ear.map((a) => {
    a.getFloatTimeDomainData(wave);
    a.getFloatFrequencyData(bars);
    let top = 0, sum = 0;
    for (let i = 1; i < bars.length; i++) if (bars[i] > bars[top]) top = i;
    for (const v of wave) sum += v * v;
    return { loud: +Math.sqrt(sum / wave.length).toFixed(3), tone: Math.round(top * air.sampleRate / 4096) };
  });
  window.came = 0;
  rd.link.on('heard', () => { came++; });
}

export async function listen(c, p) {
  await c.soon('it plays', () => p.run(() => rd.sound.plays && rd.sound.words === 'Playing'), 5000);
  await p.run(ears);
  await sleep(700);
  await p.run(() => { came = 0; });
  await sleep(600);
  c.ok('while it is quiet nothing is sent', await p.run(() => came) <= 1, await p.run(() => came));
  const began = Date.now(), ends = tone(3);
  await until('a tone', () => p.run(() => hear()[0].loud > 0.05), 4000).catch(() => {});
  const first = Date.now() - began;
  await sleep(700);
  const heard = [];
  for (let i = 0; i < 8; i++) { heard.push(await p.run(() => hear())); await sleep(150); }
  const all = (i, f) => heard.every((h) => near(h[i].tone, f, 15) && near(h[i].loud, 8000 / 32768 / Math.SQRT2, 0.02));
  c.ok('the left ear hears its tone', all(0, LEFT), heard.map((h) => h[0]));
  c.ok('and the right one its own', all(1, RIGHT), heard.map((h) => h[1]));
  c.ok('soon enough', first < 900, first);
  const about = await p.run(() => rd.sound.about);
  c.ok('without a hole', about.missed === 0, about);
  c.ok('a little is in store, not much', about.store > 5 && about.store < 120, about);
  await ends;
  await c.soon('then it is quiet again', () => p.run(() => hear()[0].loud < 0.001 && rd.sound.quiet), 3000);
  await p.run(() => { rd.settings.set('sound', false); });
  await c.soon('and off when it is turned off', () => p.run(() => !rd.sound.plays && rd.sound.words === 'Off'));
}

if (process.argv[1].endsWith('sound.mjs')) {
  try {
    await withBoth(6212, async (s, b) => {
      for (const [name, before] of [['the desktop’s sound', ''], ['and for a browser that can’t unpack it', 'delete self.AudioDecoder;']]) {
        const c = new Checks(name), p = await desktopPage(b, s, LAPTOP, { settings: { sound: true }, before });
        await listen(c, p);
        c.is('no errors', p.errors, []);
        c.end();
      }
    }, { server: { near: [REPO + '/tests/soundbox.sh', BOX] } });
  } finally { rmSync(BOX, { recursive: true, force: true }); }
}
