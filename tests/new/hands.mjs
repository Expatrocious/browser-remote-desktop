// Pointer, buttons, scrolling and keys, tried in real programs of the lab.
import { execFileSync } from 'node:child_process';
import { Browser, until, sleep } from './browser.mjs';
import { Server, PASSWORD, REPO, lab } from './server.mjs';
import { readFileSync, writeFileSync, rmSync } from 'node:fs';
import { homedir } from 'node:os';
const S = process.argv[2] || '/tmp';
const s = await Server.start({ page: REPO + '/page', port: 6192 });
const b = await Browser.start();
const home = homedir() + '/.cache/desktop-lab/home';
try {
  const p = await b.page('about:blank', { w: 912, h: 420, dots: 3, phone: true });
  await p.login(s.url, PASSWORD);
  await p.wait('the first picture', () => window.rd?.screen.newest?.shown);
  const pos = () => JSON.parse(lab('ctl', '-j', 'cursorpos'));
  await p.run(() => rd.send.move(0.25, 0.5));
  await until('the pointer', () => { const c = pos(); return c.x === 600 && c.y === 675 && c; }).then((c) => console.log('pointer', c), (e) => console.log(String(e), pos()));
  // a terminal that writes down every byte it gets
  rmSync(home + '/typed', { force: true });
  lab('bg', 'ghostty', '-e', 'bash', '-c', 'stty raw -echo; cat > ~/typed');
  await until('the terminal', () => /ghostty/.test(lab('ctl', 'clients')), 10000);
  await sleep(1200);
  await p.run(() => { rd.send.click(0, 0.5, 0.5); });
  await sleep(300);
  const all = 'Hello, World! $ ( ) [ ] { } @ # ~ | \\ "quotes" €£¥•¢ éÉñ Привет ёЁ ½ → ✓ ♥';
  await p.run((t) => rd.send.text(t), all);
  await sleep(500);
  await p.run(() => { for (const [k, d] of [[29, 1], [30, 1], [30, 0], [29, 0], [42, 1], [48, 1], [48, 0], [42, 0], [46, 1], [46, 0], [103, 1], [103, 0]]) rd.send.key(k, !!d); });
  await sleep(500);
  const typed = readFileSync(home + '/typed');
  const text = typed.toString();
  console.log(text.startsWith(all) ? 'all characters came' : 'WRONG: ' + JSON.stringify(text));
  console.log('then', JSON.stringify(text.slice(all.length)), '(Ctrl+A, B, c, arrow up)');
  // held, and the page falls silent: it must not repeat on and on
  const before = readFileSync(home + '/typed').length;
  await p.run(() => { rd.send.key(45, true); rd.link.way.send = () => {}; });
  await sleep(1500);
  console.log('x held by a page that fell silent came', readFileSync(home + '/typed').length - before, 'times');
  console.log('errors', p.errors);
  await p.shot(S + '/hands.png');
} finally { console.log(s.said); await b.stop(); await s.stop(); for (const c of JSON.parse(lab('ctl', '-j', 'clients'))) lab('ctl', 'dispatch', `hl.dsp.window.close({ window = "address:${c.address}" })`); }
