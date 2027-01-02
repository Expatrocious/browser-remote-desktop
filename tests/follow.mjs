// Things have to stay under the finger that moves them, whatever program they are in: each of them makes something else of
// the same scrolling. Read from the picture itself. `follow.mjs [PROGRAM…]`, for the names see below.
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { Checks, PHONE, desktopPage, near, sleep, swipe, until, way, withBoth } from './check.mjs';
import { LAB, lab } from './server.mjs';

const HOME = homedir() + '/.cache/desktop-lab/home/rd-follow';
mkdirSync(HOME + '/many', { recursive: true });
const words = 'amber brook cedar delta ember frost grove harbor island jungle kettle lantern meadow north ocean pepper quartz river stone timber umber valley willow yellow zephyr'.split(' ');
const line = (i) => `${i} ${words[(i * 7) % 25]} ${words[(i * 11 + 3) % 25]} ${words[(i * i) % 25]} ${'#'.repeat(i * 13 % 29)} ${words[(i * 3 + (i >> 4)) % 25]}`;
const lines = Array.from({ length: 1500 }, (_, i) => line(i));
writeFileSync(HOME + '/lines.txt', lines.join('\n'));
writeFileSync(HOME + '/lines.html', `<!doctype html><meta charset=utf-8><title>lines</title><body style="font:18px/26px monospace;background:#fff;color:#000;white-space:pre">${lines.join('\n')}`);
for (const l of lines.slice(0, 500)) writeFileSync(`${HOME}/many/${l.replace(/#+ /, '')}.txt`, '');
mkdirSync(HOME + '/fox', { recursive: true });
writeFileSync(HOME + '/fox/user.js', ['browser.aboutwelcome.enabled', 'browser.preonboarding.enabled', 'datareporting.healthreport.uploadEnabled'].map((k) => `user_pref("${k}", false);`).join('\n') + '\nuser_pref("termsofuse.bypassNotification", true);\nuser_pref("datareporting.policy.dataSubmissionPolicyBypassNotification", true);');

const chromium = (kind) => ['chromium', `--ozone-platform=${kind}`, '--password-store=basic', '--no-first-run', '--no-default-browser-check', '--disable-extensions', `--user-data-dir=${HOME}/${kind}`, `file://${HOME}/lines.html`];
// name: the command, and how far off it may be, in units of the desktop (a part: of the whole way). Ghostty scrolls by whole
// rows, and before version 1.5 it forgets what is left over every time. left: from where on it is looked at, a part of its
// width (things are small in programs for X11). alike: its rows look so alike that one of the two gestures has to do.
const ALL = {
  chromium: { run: chromium('wayland'), off: 0 }, chromiumX11: { run: chromium('x11'), off: 3, left: 0.02 },
  ghostty: { run: ['ghostty', '-e', 'sh', '-c', `cat ${HOME}/lines.txt; sleep 60`], off: 0.45 }, files: { run: ['folio', HOME + '/many'], off: 2, alike: true },
  firefox: { run: ['firefox', '--profile', HOME + '/fox', '--no-remote', `file://${HOME}/lines.html`], off: 0 }, gtk4: { run: ['zenity', '--text-info', `--filename=${HOME}/lines.txt`, '--width=1200', '--height=1000'], off: 0 },
  libreoffice: { run: ['soffice', '--norestore', '--nologo', '--writer', HOME + '/lines.txt'], off: 6 },
};
const clients = () => JSON.parse(lab('ctl', '-j', 'clients'));
const closeAll = async () => { for (const c of clients()) lab('ctl', 'dispatch', `hl.dsp.window.close({ window = "address:${c.address}" })`); await until('the windows to be gone', () => clients().length === 0, 6000); };

// The rows of a part of the screen, each as a text that says what is dark in it.
function rows(x, y, w, h) {
  const d = execFileSync(LAB, ['run', 'grim', '-t', 'ppm', '-g', `${x},${y} ${w}x${h}`, '-'], { maxBuffer: 1 << 28 });
  const head = d.subarray(0, 40).toString('latin1').match(/^P6\s+(\d+)\s+(\d+)\s+255\s/), W = +head[1], H = +head[2], at = head[0].length;
  return Array.from({ length: H }, (_, r) => { let s = ''; for (let c = 0; c < W; c += 2) s += d[at + (r * W + c) * 3 + 1] > 150 ? '1' : '0'; return s; });
}
// How many pixels further up things are now: where most rows lie again.
function moved(a, b) {
  const at = new Map(), votes = new Map();
  a.forEach((r, i) => at.set(r, [...(at.get(r) || []), i]));
  b.forEach((r, j) => { if (!r.includes('0') || !r.includes('1')) return; const l = at.get(r) || []; if (l.length < 4) for (const i of l) votes.set(i - j, (votes.get(i - j) || 0) + 1); });
  return [...votes].sort((p, q) => q[1] - p[1])[0] || [NaN, 0];
}

const wanted = process.argv.slice(2), c = new Checks('things stay under the finger');
// (this server runs outside of the lab's walls, or it could not see what the programs are made of; it writes nowhere else)
const inside = Object.fromEntries(lab('run', 'env').split('\n').map((l) => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1)]).filter(([k]) => /^(HOME|WAYLAND_DISPLAY|DISPLAY|HYPRLAND_INSTANCE_SIGNATURE|XDG_RUNTIME_DIR|DBUS_SESSION_BUS_ADDRESS|XDG_CONFIG_HOME|XDG_STATE_HOME|XDG_DATA_HOME|DESKTOP_LAB)$/.test(k)));
await withBoth(6209, async (s, b) => {
  const p = await desktopPage(b, s, PHONE, { real: true, settings: { mode: 'touch' } });
  const unit = await p.run(() => 1 / (rd.screen.view.scale * rd.screen.dense));
  for (const [name, { run: command, off, left = 0.35, alike }] of Object.entries(ALL)) {
    if (wanted.length && !wanted.includes(name)) continue;
    if (!existsSync(`/usr/bin/${command[0]}`)) { console.log(`  (${name} is not there)`); continue; }
    await closeAll();
    lab('bg', ...command);
    await until(name, () => clients().some((w) => w.mapped && w.size[0] > 300), 15000);
    // until its picture stands still
    let w, old, now;
    for (let i = 0; i < 30; i++) { await sleep(250); w = clients().at(-1); if (!w) continue; now = rows(w.at[0] + 150, w.at[1] + 150, 500, 300).join(); if (i > 2 && now === old && now.includes('1') && now.includes('0')) break; old = now; }
    await sleep(300); w = clients().at(-1);
    const [x, y, W, H] = [w.at[0] + w.size[0] * left | 0, w.at[1] + 110, w.size[0] * 0.55 | 0, w.size[1] - 190], glass = (x, y) => p.run((x, y) => rd.screen.toGlass(x / 2400, y / 1350), x, y);
    const from = await glass(x + W / 2, y + H * 0.8), up = name === 'ghostty' ? -1 : 1, far = Math.min(110, H * 0.5 / unit);
    // twice: a first gesture, and one after another one
    const a = rows(x, y, W, H), go = (way_) => swipe(p, [way_], { ms: 12, last: 200 });
    await go(way(from, [from[0], from[1] - far * up], 22)); await sleep(700);
    const b = rows(x, y, W, H), [d1, n1] = moved(a, b);
    await go(way(from, [from[0], from[1] - far * up], 22)); await sleep(700);
    const [d2, n2] = moved(b, rows(x, y, W, H)), want = far * unit * 1.6 * up, [d, n] = Math.abs(d1 - want) > Math.abs(d2 - want) === !alike ? [d1, n1] : [d2, n2];
    c.ok(`${name}: ${(d / 1.6).toFixed(1)} of ${(want / 1.6).toFixed(1)} (${n} rows)`, n > 30 && near(d, want, off < 1 ? 2.5 + Math.abs(want) * off : off * 1.6), { window: w.class, size: w.size });
    console.log(`  ${name.padEnd(12)} the finger went ${(want / 1.6).toFixed(1)}, things ${(d1 / 1.6).toFixed(1)} and ${(d2 / 1.6).toFixed(1)}  (${(d1 / want * 100).toFixed(1)} % and ${(d2 / want * 100).toFixed(1)} %)`);
  }
}, { server: { inLab: false, env: inside } });
await closeAll();
c.end();
