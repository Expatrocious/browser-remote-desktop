// The menu and everything in it: shortcuts, files, privacy, all windows, settings. What changes the computer itself is a
// stand-in here.
import { chmodSync, existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { Checks, LAPTOP, PHONE, desktopPage, names, sleep, until, withBoth } from './check.mjs';

const PRIVACY = `#!/bin/bash
echo "$*" >> "$RD_PRIVACY_STATE.log"
case "$*" in
  "on --keep") echo '{"on":true,"keep":true}' > "$RD_PRIVACY_STATE";;
  on) sleep .2; echo '{"on":true,"keep":false}' > "$RD_PRIVACY_STATE";;
  off*) echo '{"on":false}' > "$RD_PRIVACY_STATE";;
  "keep on") echo '{"on":true,"keep":true}' > "$RD_PRIVACY_STATE";;
  "keep off") echo '{"on":true,"keep":false}' > "$RD_PRIVACY_STATE";;
esac`;
const OVERVIEW = `#!/bin/bash
case "$1" in open) echo open > "$RD_OVERVIEW.is";; close) echo closed > "$RD_OVERVIEW.is";; state) cat "$RD_OVERVIEW.is";; esac`;

const env = (d) => {
  for (const [n, t] of [['privacy', PRIVACY], ['overview', OVERVIEW]]) { writeFileSync(`${d}/${n}`, t); chmodSync(`${d}/${n}`, 0o755); }
  writeFileSync(`${d}/overview.is`, 'closed\n');
  mkdirSync(`${d}/home/Docs/Inside`, { recursive: true });
  writeFileSync(`${d}/home/Docs/Inside/a letter.txt`, 'Dear reader');
  writeFileSync(`${d}/home/Docs/<b>odd & name.txt`, 'x');
  return { RD_PRIVACY: `${d}/privacy`, RD_PRIVACY_STATE: `${d}/privacy.json`, RD_PRIVACY_CONFIG: `${d}/none.json`, RD_OVERVIEW: `${d}/overview` };
};

const shown = (p) => p.run(() => document.querySelector('#toast.on')?.textContent || '');
const title = (p) => p.run(() => { const e = [...document.querySelectorAll('#menu .page')].at(-1); return e?.querySelector('h1, h2')?.textContent; });
const click = (p, text, where = '#menu .page:last-child button') => p.run((t, w) => { const all = [...document.querySelectorAll(w)], b = all.find((b) => !b.hidden && (b.querySelector('b')?.textContent === t || b.getAttribute('aria-label') === t || b.children[1]?.textContent === t || b.textContent === t)); if (!b) throw new Error(`no button ${t} among ${all.map((x) => x.textContent)}`); b.click(); }, text, where);

await withBoth(6204, async (s, b) => { await Promise.all([phone(s, b), files(s, b), laptop(s, b)]); }, { server: { env } });

async function phone(s, b) {
  const c = new Checks('the menu on a phone'), p = await desktopPage(b, s, PHONE);
  const at = (q) => p.run((q) => { const r = document.querySelector(q).getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; }, q);
  const tap = async (xy) => { await p.touch('touchStart', [xy]); await sleep(20); await p.touch('touchEnd', []); };
  await tap(await at('.tab'));
  c.ok('the tab opens it', await p.run(() => rd.menu.shown));
  c.is('the first page', await p.run(() => [...document.querySelectorAll('.tile')].filter((t) => !t.hidden).map((t) => t.querySelector('b').textContent)), ['Keyboard', 'All windows', 'Paste', 'Sound', 'Privacy', 'Zoom']);
  await sleep(460); await p.still();
  c.ok('it lies on the glass as a whole', await p.run(() => { const r = document.querySelector('#menu').getBoundingClientRect(); return r.x >= 0 && r.right <= innerWidth && r.y >= 0 && r.bottom <= innerHeight; }));
  for (const line of ['Keys & shortcuts', 'Clipboard', 'Files', 'Privacy screen', 'Touch & pointer', 'Sound & connection', 'Help']) {
    await click(p, line);
    const got = await title(p); await sleep(30);
    await click(p, 'Back'); await p.still();
    c.ok(`${line}, and back`, got === line && await p.run(() => rd.menu.pages.length === 1 && document.querySelectorAll('#menu .page').length === 1), got);
  }
  await tap([150, 200]);
  c.ok('a tap beside it closes it', !await p.run(() => rd.menu.shown));
  c.is('and clicks nothing there', await p.settled(), []);
  await sleep(40); await tap([150, 200]);
  c.is('the next tap does', names(await p.settled(), ['move']), ['press', 'release']);
  // the keyboard: within the tap, or an iPhone would not open it
  await p.run(() => rd.menu.open()); await p.still();
  await tap(await at('.tile'));
  c.ok('Keyboard opens the keyboard', await p.run(() => rd.keys.open && !rd.menu.shown));
  await p.run(() => rd.keys.hide());
  // privacy
  await p.run(() => rd.menu.open());
  await click(p, 'Privacy', '.tile');
  await c.soon('Privacy covers the screens', () => p.run(() => rd.menu.private.on && document.querySelectorAll('.tile')[4].classList.contains('on')));
  c.ok('and says so', /covered/.test(await shown(p)), await shown(p));
  await click(p, 'Privacy screen');
  await p.run(() => document.querySelector('#menu .page:last-child input').click());
  await c.soon('it can stay when everybody has left', () => p.run(() => rd.menu.private.keep && !rd.menu.hiding));
  await click(p, 'Turn off and lock');
  await c.soon('and ends, locked', () => p.run(() => !rd.menu.private.on && !rd.menu.hiding));
  await click(p, 'Turn on');
  await c.soon('on again', () => p.run(() => rd.menu.private.on && !rd.menu.hiding));
  await click(p, 'Turn off without locking');
  await c.soon('off, without the lock', () => p.run(() => !rd.menu.private.on && !rd.menu.hiding));
  c.is('this is what was asked of the computer', readFileSync(s.dir + '/privacy.json.log', 'utf8').trim().split('\n'), ['on', 'keep on', 'off --lock', 'on', 'off']);
  await p.run(() => rd.menu.close());
  // all windows at once
  await p.run(() => rd.screen.zoomTo(3, [300, 100], false));
  const was = await p.run(() => ({ ...rd.screen.view }));
  await p.run(() => rd.windows.toggle());
  await c.soon('all windows at once: the whole desktop is to be seen', () => p.run(() => rd.windows.open && rd.screen.zoom === 1));
  writeFileSync(s.dir + '/overview.is', 'closed\n');
  await c.soon('closed at the desktop: what was seen before comes back', () => p.run((x) => !rd.windows.open && Math.abs(rd.screen.view.x - x) < 1, was.x), 3000);
  await p.run(() => rd.zoom.to(1));
  // shortcuts
  await p.run(() => { rd.menu.open(); rd.menu.go(rd.menu.shortcuts); });
  await c.soon('it knows the desktop’s shortcuts', () => p.run(() => rd.menu.all?.length > 50));
  c.ok('and offers only those it has', await p.run(() => { const t = [...document.querySelectorAll('.keys .key b')].map((b) => b.textContent); return t.includes('Search') && t.includes('Close window') && t.length >= 12; }));
  await p.run(() => { const i = document.querySelector('input[type=search]'); i.value = 'overv'; i.dispatchEvent(new Event('input')); });
  c.ok('the search finds others', await p.run(() => [...document.querySelectorAll('.keys:not([hidden]) .key b')].some((b) => /overview/i.test(b.textContent))), await p.run(() => [...document.querySelectorAll('.keys:not([hidden])')].map((b) => b.textContent)));
  await p.run(() => { const i = document.querySelector('input[type=search]'); i.value = ''; i.dispatchEvent(new Event('input')); });
  await p.did();
  await click(p, 'Close window', '.key');
  c.is('a tap presses it', [await p.did(), await p.run(() => rd.menu.shown)], [[['down', 125], ['down', 17], ['up', 17], ['up', 125]], false]);
  await p.run(() => { rd.menu.open(); rd.menu.go(rd.menu.shortcuts); });
  await click(p, 'Workspace 3', '.numbers button'); await click(p, 'Move window 2', '.numbers button');
  c.is('workspaces', names(await p.did()).length === 10 && await p.run(() => rd.menu.shown), true);
  // settings stay
  await p.run(() => { rd.menu.close(); rd.menu.open(); rd.menu.go(rd.menu.pointing); });
  await click(p, 'Like a phone', '.choice button');
  await p.run(() => { const i = document.querySelector('.page:last-child input.slider'); i.value = 1.7; i.dispatchEvent(new Event('input')); });
  c.is('settings are kept', await p.run(() => { const a = JSON.parse(localStorage.getItem('rd.settings.v1')); return [a.mode, a.speed]; }), ['touch', 1.7]);
  // the browser's back button
  await p.run(() => history.back()); await sleep(120);
  c.ok('the browser’s back button goes one step back', await p.run(() => rd.menu.pages.length === 1 && rd.menu.shown));
  await p.run(() => history.back()); await sleep(120);
  c.ok('then closes the menu', await p.run(() => !rd.menu.shown));
  await p.run(() => history.back()); await sleep(120);
  c.ok('and does not leave', await p.run(() => location.pathname === '/' && rd.link.up) && /Disconnect/.test(await shown(p)));
  // leaving
  await p.run(() => rd.menu.open()); await click(p, 'Disconnect');
  await c.soon('Disconnect', () => p.run(() => !rd.link.up && document.querySelector('#cover.on h1')?.textContent === 'Disconnected'));
  await sleep(300);
  c.ok('stays so', await p.run(() => !rd.link.up));
  await p.run(() => document.querySelector('#cover button').click());
  await c.soon('until you connect', () => p.run(() => rd.link.up && !document.querySelector('#cover.on')));
  await p.run(() => rd.menu.open()); await click(p, 'Sign out');
  await c.soon('Sign out ends at the password', () => p.run(() => location.pathname === '/login' && !!document.querySelector('input[type=password]')), 4000);
  await p.go(s.url + '/');
  c.is('and the browser has no way in any more', await p.run(() => location.pathname), '/login');
  c.is('no errors', p.errors.filter((e) => !/401/.test(e)), []);
  c.end();
}

async function files(s, b) {
  const c = new Checks('files'), p = await desktopPage(b, s, LAPTOP);
  const list = () => p.run(() => [...document.querySelectorAll('.list .name')].map((n) => n.textContent));
  await p.run(() => { rd.menu.open(); rd.menu.go(rd.menu.files); });
  await p.run(() => rd.files.upload([new File(['one'], 'one.txt'), new File([new Uint8Array(3e6)], 'large.bin')]));
  await c.soon('two files are sent', async () => JSON.stringify((await list()).sort()) === '["large.bin","one.txt"]');
  c.is('they lie in Downloads', [readFileSync(s.dir + '/home/Downloads/one.txt', 'utf8'), readFileSync(s.dir + '/home/Downloads/large.bin').length], ['one', 3e6]);
  c.ok('and it says so', /2 files are in Downloads/.test(await shown(p)), await shown(p));
  await p.run(() => rd.files.upload([new File(['two'], 'one.txt')]));
  await c.soon('one of the same name replaces nothing', async () => (await list()).length === 3 && readFileSync(s.dir + '/home/Downloads/one.txt', 'utf8') === 'one');
  await click(p, 'Home', '.path button');
  await c.soon('the home folder', async () => (await list()).includes('Docs'));
  await click(p, 'Docs', '.file');
  await c.soon('a folder in it', async () => (await list()).includes('Inside'));
  c.ok('a name is a name, whatever is in it', (await list()).includes('<b>odd & name.txt') && !await p.run(() => document.querySelector('.list .name b')));
  await click(p, 'Inside', '.file');
  await c.soon('and one in that', async () => (await list())[0] === 'a letter.txt');
  mkdirSync(s.dir + '/got', { recursive: true });
  await b.say('Browser.setDownloadBehavior', { behavior: 'allow', downloadPath: s.dir + '/got', browserContextId: (await b.say('Target.getTargetInfo', { targetId: p.target })).targetInfo.browserContextId });
  await click(p, 'a letter.txt', '.file');
  await c.soon('a file is fetched', () => existsSync(s.dir + '/got/a letter.txt') && readFileSync(s.dir + '/got/a letter.txt', 'utf8') === 'Dear reader');
  // dropped on the window
  await p.run(() => { rd.menu.close(); const d = new DataTransfer(); d.items.add(new File(['dropped'], 'dropped.txt')); for (const t of ['dragenter', 'dragover']) document.body.dispatchEvent(new DragEvent(t, { dataTransfer: d, bubbles: true, cancelable: true })); window.d = d; });
  c.ok('over the window it says what happens', await p.run(() => document.querySelector('#drop').classList.contains('on')));
  await p.run(() => document.body.dispatchEvent(new DragEvent('drop', { dataTransfer: d, bubbles: true, cancelable: true })));
  await c.soon('a dropped file is sent', () => existsSync(s.dir + '/home/Downloads/dropped.txt'));
  c.is('no errors', p.errors, []);
  c.end();
}

async function laptop(s, b) {
  const c = new Checks('the menu on a laptop'), p = await desktopPage(b, s, LAPTOP);
  await p.run(() => rd.menu.open());
  c.is('with Full screen in place of the keyboard', await p.run(() => document.querySelector('.tile b').textContent), 'Full screen');
  await click(p, 'Mouse & view');
  c.ok('what is for fingers is left out', await p.run(() => !/Your fingers/.test(document.querySelector('.page:last-child').textContent)));
  await click(p, '200 %'); await p.still();
  c.is('zoom buttons', await p.run(() => Math.round(rd.screen.zoom * 100)), 200);
  c.ok('the slider goes along', await p.run(() => document.querySelector('.page:last-child input.slider').value === '200'));
  await p.run(() => { rd.menu.close(); rd.zoom.to(1); });
  // what is copied there, and what is copied here
  await p.run(() => { rd.menu.open(); rd.menu.go(rd.menu.clipboard); rd.link.ring('clip', { text: 'copied <i>there</i>', size: 18 }); });
  c.is('the clipboard of the desktop', await p.run(() => document.querySelector('.page:last-child textarea').value), 'copied <i>there</i>');
  await p.run(() => rd.link.ring('clip', { secret: true, size: 9 }));
  c.ok('a password is not shown', /hidden/.test(await p.run(() => document.querySelector('.page:last-child textarea').value)));
  await p.run(() => { const t = document.querySelectorAll('.page:last-child textarea')[1]; t.value = 'from here'; });
  await p.did();
  await click(p, 'Send and paste');
  c.is('a text is pasted there', await p.did(), [['clip', 'from here', [125, 47]]]);
  await p.run(() => { rd.menu.open(); rd.menu.go(rd.menu.clipboard); document.querySelectorAll('.page:last-child textarea')[1].value = 'only'; });
  await click(p, 'Ctrl + Shift + V', '.choice button'); await click(p, 'Only send');
  c.is('or only sent', await p.did(), [['clip', 'only', []]]);
  c.is('the way to paste is kept', await p.run(() => rd.clip.keys), [29, 42, 47]);
  // numbers
  await p.run(() => { rd.menu.open(); rd.menu.go(rd.menu.connection); }); await sleep(1100);
  const rows = await p.run(() => Object.fromEntries([...document.querySelectorAll('.page:last-child dt')].map((d) => [d.textContent, d.nextSibling.textContent])));
  c.ok('the numbers are there', /ms/.test(rows['There and back']) && /3840/.test(rows.Desktop) && /H\.264/.test(rows.Video), rows);
  c.is('no errors', p.errors, []);
  c.end();
}
