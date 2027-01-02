// The control socket: wayvnc's own tool has to understand it, and our commands have to do what they say.
import { execFile, execFileSync } from 'node:child_process';
import { readFileSync, rmSync } from 'node:fs';
import { homedir } from 'node:os';
import { Browser, until, sleep } from './browser.mjs';
import { Server, PASSWORD, PROGRAM, REPO, lab } from './server.mjs';

const sock = `/run/user/${process.getuid()}/rd-test-ctl.sock`, home = homedir() + '/.cache/desktop-lab/home';
const ctl = (...a) => execFileSync('wayvncctl', ['-S', sock, ...a], { encoding: 'utf8' }).trim();
const tool = (...a) => execFileSync(PROGRAM, a, { encoding: 'utf8', env: { ...process.env, RD_CONTROL: sock } }).trim();
let bad = 0;
const check = (what, is, want) => { const ok = JSON.stringify(is) === JSON.stringify(want); if (!ok) bad++; console.log(ok ? 'ok  ' : 'BAD ', what, ok ? '' : `${JSON.stringify(is)} and not ${JSON.stringify(want)}`); };
const s = await Server.start({ page: REPO + '/page', port: 6193, env: { RD_CONTROL: sock } });
const b = await Browser.start();
try {
  // (right after the start, before any page was open)
  tool('move', '700', '300');
  check('the first thing it is asked to do', JSON.parse(lab('ctl', '-j', 'cursorpos')), { x: 700, y: 300 });
  check('the monitors before anybody looked', /^\* LAB:/m.test(ctl('output-list')), true);
  check('nobody is there yet', [ctl('-j', 'client-list'), ctl('client-list')], ['[]', '']);
  const p = await b.page('about:blank', { w: 912, h: 420, dots: 3, phone: true });
  await p.login(s.url, PASSWORD);
  await p.wait('the first picture', () => window.rd?.screen.newest?.shown);
  check('one is there', JSON.parse(ctl('-j', 'client-list')).length, 1);
  await until('the pointer', () => p.run(() => rd.send.at[0] !== 0.5), 1500).catch(() => {});
  check('the page knows where the pointer rests', await p.run(() => [Math.round(rd.send.at[0] * 2400 - 0.5), Math.round(rd.send.at[1] * 1350 - 0.5)]), [700, 300]);
  check('and as text', ctl('client-list').split('\n').length, 1);
  check('the monitors as the privacy screen reads them', /^\* LAB:/m.test(ctl('output-list')), true);
  ctl('output-set', 'LAB');
  let no = '';
  try { execFileSync('wayvncctl', ['-S', sock, 'output-set', 'NOWHERE'], { stdio: 'pipe' }); } catch (e) { no = 'refused'; }
  check('a monitor that is not there', no, 'refused');
  console.log(tool('status'));
  const pos = () => JSON.parse(lab('ctl', '-j', 'cursorpos'));
  tool('move', '500', '400');
  check('move', pos(), { x: 500, y: 400 });
  // another monitor comes (so does the privacy screen), is looked at, and goes again
  const shown = () => ctl('output-list').split('\n').find((l) => l.startsWith('*'))?.match(/^\* ([^:]+):/)[1];
  const part = () => p.run(() => [Math.round(rd.send.at[0] * rd.screen.size.w - 0.5), Math.round(rd.send.at[1] * rd.screen.size.h - 0.5)]);
  lab('ctl', 'output', 'create', 'headless', 'SECOND');
  lab('ctl', 'eval', 'hl.monitor({ output = "SECOND", mode = "1920x1080@60", position = "20000x0", scale = 1 })');
  ctl('output-set', 'SECOND');
  await until('the other monitor', () => shown() === 'SECOND' && /1920x1080\+20000|"x":20000|"x": 20000/.test(lab('ctl', '-j', 'monitors')), 4000).catch(() => {});
  await until('its picture', () => p.run(() => rd.screen.size.w === 1920), 4000).catch(() => {});
  tool('move', '20700', '300');
  check('the pointer on a monitor that is new', pos(), { x: 20700, y: 300 });
  await until('the page', async () => (await part())[0] === 700, 1500).catch(() => {});
  check('and the page knows', await part(), [700, 300]);
  await p.run(() => rd.send.move(0.25, 0.5));
  await sleep(150);
  check('the page moves it there', pos(), { x: 20480, y: 540 });
  lab('ctl', 'output', 'remove', 'SECOND');
  await until('the first again', () => shown() === 'LAB', 3000).catch(() => {});
  tool('move', '500', '400');
  check('it goes, and all is as before', [shown(), pos()], ['LAB', { x: 500, y: 400 }]);
  await until('its picture', () => p.run(() => rd.screen.size.w === 3840), 4000).catch(() => {});
  check('and its picture', await p.run(() => rd.screen.size.w), 3840);
  rmSync(home + '/typed', { force: true });
  lab('bg', 'ghostty', '-e', 'bash', '-c', 'stty raw -echo; cat > ~/typed');
  await until('the terminal', () => /ghostty/.test(lab('ctl', 'clients')), 10000);
  await sleep(1200);
  const w = JSON.parse(lab('ctl', '-j', 'clients'))[0];
  tool('click', String(w.at[0] + 200), String(w.at[1] + 200));
  tool('type', 'grüße #@? "quotes" 1½');
  tool('key', 'ctrl+a', 'Return');
  await sleep(200);
  check('typed', readFileSync(home + '/typed', 'utf8'), 'grüße #@? "quotes" 1½\x01\r');
  tool('drag', String(w.at[0] + 300), String(w.at[1] + 6), String(w.at[0] + 500), String(w.at[1] + 206));
  check('the pointer after a drag', pos(), { x: w.at[0] + 500, y: w.at[1] + 206 });
  ctl('client-disconnect', JSON.parse(ctl('-j', 'client-list'))[0].id);
  await until('the page is back by itself', () => JSON.parse(ctl('-j', 'client-list')).length === 1, 6000);
  check('errors on the page', p.errors, []);
  // started while the privacy screen is on, it shows the private copy by itself
  lab('ctl', 'output', 'create', 'headless', 'PRIVACY-LAB');
  await until('the copy', () => /PRIVACY-LAB/.test(ctl('output-list')), 3000);
  check('whoever looks already is not carried off', shown(), 'LAB');
  const late = await Server.start({ port: 6194, env: { RD_CONTROL: sock + '3' } });
  try { check('started behind the privacy screen', execFileSync('wayvncctl', ['-S', sock + '3', 'output-list'], { encoding: 'utf8' }).split('\n').find((l) => l.startsWith('*'))?.split(':')[0], '* PRIVACY-LAB'); } finally { await late.stop(); lab('ctl', 'output', 'remove', 'PRIVACY-LAB'); }
  // asked in the very moment it starts; and whoever stops reading is no reason to break down
  const at = { encoding: 'utf8', env: { ...process.env, RD_CONTROL: sock + '2', P: PROGRAM } };
  const early = new Promise((yes) => execFile(PROGRAM, ['status'], at, (e, out) => yes(e ? e.message : out.trim().split('\n').at(-1))));
  // without a desktop nothing is clicked just anywhere
  const none = await Server.start({ inLab: false, port: 6194, env: { RD_CONTROL: sock + '2' } });
  check('asked while it starts', await early, 'nobody is connected');
  check('cut off', execFileSync('bash', ['-c', '{ "$P" help; echo $? >&2; } 2>&1 > >(exec >&-; sleep 0.1)'], at).trim(), '0');
  try {
    const refused = (...a) => { try { execFileSync(PROGRAM, a, { stdio: 'pipe', encoding: 'utf8', env: { ...process.env, RD_CONTROL: sock + '2' } }); return ''; } catch (e) { return e.stderr.trim(); } };
    check('without a desktop', refused('click', '10', '10'), 'there is no desktop');
  } finally { await none.stop(); }
} finally { console.log(s.said.trim()); await b.stop(); await s.stop(); for (const c of JSON.parse(lab('ctl', '-j', 'clients'))) lab('ctl', 'dispatch', `hl.dsp.window.close({ window = "address:${c.address}" })`); }
console.log(bad ? `${bad} BAD` : 'all good');
process.exit(bad ? 1 : 0);
