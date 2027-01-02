// The control socket: wayvnc's own tool has to understand it, and our commands have to do what they say.
import { execFileSync } from 'node:child_process';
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
  check('nobody is there yet', [ctl('-j', 'client-list'), ctl('client-list')], ['[]', '']);
  const p = await b.page('about:blank', { w: 912, h: 420, dots: 3, phone: true });
  await p.login(s.url, PASSWORD);
  await p.wait('the first picture', () => window.rd?.screen.newest?.shown);
  check('one is there', JSON.parse(ctl('-j', 'client-list')).length, 1);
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
} finally { console.log(s.said.trim()); await b.stop(); await s.stop(); for (const c of JSON.parse(lab('ctl', '-j', 'clients'))) lab('ctl', 'dispatch', `hl.dsp.window.close({ window = "address:${c.address}" })`); }
console.log(bad ? `${bad} BAD` : 'all good');
process.exit(bad ? 1 : 0);
