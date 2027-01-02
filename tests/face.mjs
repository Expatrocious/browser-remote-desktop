// Signing in with a face instead of the password, with a pretended device inside the browser.
import { Browser, until, sleep } from './browser.mjs';
import { Server, PASSWORD, REPO } from './server.mjs';
import { Checks } from './check.mjs';
import { execFileSync } from 'node:child_process';

const s = await Server.start({ page: REPO + '/page', port: 6196 }), b = await Browser.start();
const url = s.url.replace('127.0.0.1', 'localhost');
const PHONE = { w: 390, h: 844, dots: 3, phone: true };
const seen = "if (!localStorage.getItem('rd.settings.v1')) localStorage.setItem('rd.settings.v1', JSON.stringify({ seen: 1, unkept: 1 }));";

// a device that knows its owner (or doesn't)
async function device(p) {
  await p.say('WebAuthn.enable', {});
  const { authenticatorId: id } = await p.say('WebAuthn.addVirtualAuthenticator', { options: { protocol: 'ctap2', transport: 'internal', hasResidentKey: true, hasUserVerification: true, isUserVerified: true, automaticPresenceSimulation: true } });
  return { knows: (yes) => p.say('WebAuthn.setUserVerified', { authenticatorId: id, isUserVerified: yes }), keys: async () => (await p.say('WebAuthn.getCredentials', { authenticatorId: id })).credentials };
}
const tap = async (p, f) => { const [x, y] = await p.run(`(() => { const r = (${f})().getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`); await p.touch('touchStart', [[x, y]]); await p.touch('touchEnd', []); };
const where = (p) => p.run(() => location.pathname);
const inside = (p, ms = 6000) => until('the desktop', () => p.run(() => location.pathname === '/' && !!window.rd?.screen.newest?.shown), ms).then(() => true, () => false);

try {
  const c = new Checks('a face instead of the password');
  const p = await b.page('about:blank', { ...PHONE, before: `try { ${seen} } catch {}` });
  const d = await device(p);
  await p.go(url + '/login');
  c.is('nobody has a face here yet: only the password', await p.run(() => document.querySelector('.face').hidden), true);
  await p.login(url, PASSWORD);
  await inside(p);
  await c.soon('it offers it once', () => p.run(() => /instead of the password/.test(document.querySelector('#toast.on')?.textContent || '')), 9000);
  await sleep(400);
  await tap(p, "() => document.querySelector('#toast button')");
  await c.soon('one tap turns it on', () => p.run(() => !!rd.face.mine && rd.face.all.length === 1), 4000);
  c.is('the device has the key', (await d.keys()).map((k) => [k.rpId, k.isResidentCredential]), [['localhost', true]]);
  // signed out: it doesn't ask by itself, a tap is enough
  await p.run(() => { rd.signOut(); });
  await until('the way in', async () => await where(p) === '/login');
  await sleep(1200);
  c.is('signed out, nobody is asked for their face', await where(p), '/login');
  c.is('there is a button for it', await p.run(() => [document.querySelector('.face').hidden, /^Sign in with /.test(document.querySelector('.face').textContent)]), [false, true]);
  await d.knows(false);
  await tap(p, "() => document.querySelector('.face')");
  await c.soon('a stranger’s face opens nothing', async () => await where(p) === '/login' && await p.run(() => /Not recognized/.test(document.querySelector('.no').textContent)), 4000);
  await d.knows(true);
  await tap(p, "() => document.querySelector('.face')");
  c.ok('the right one does', await inside(p));
  // what opened the door once does not open it again
  const again = await p.run(async () => {
    const post = (what, body) => fetch('/key/' + what, { method: 'POST', headers: { 'x-rd-request': '1' }, body: JSON.stringify(body) });
    const text = (x) => btoa(String.fromCharCode(...new Uint8Array(x)));
    // (who is in gets questions for adding a device: they don't let anybody in)
    const { question } = await (await post('ask')).json();
    const k = await navigator.credentials.get({ publicKey: { challenge: Uint8Array.from(atob(question.replaceAll('-', '+').replaceAll('_', '/')), (x) => x.charCodeAt(0)), userVerification: 'required' } });
    const said = { id: k.id, client: text(k.response.clientDataJSON), data: text(k.response.authenticatorData), signature: text(k.response.signature) };
    return [(await post('enter', said)).status, (await post('enter', said)).status, (await fetch('/key/enter', { method: 'POST', body: JSON.stringify(said) })).status];
  });
  c.is('an answer to another question, twice, and without our page’s word', again, [401, 401, 403]);
  // the phone is lost: another browser takes it off the list
  const lap = await b.page('about:blank', { w: 1280, h: 800, before: `try { ${seen} } catch {}` });
  await lap.login(url, PASSWORD);
  await inside(lap);
  await lap.run(async () => { await rd.face.ready(); await rd.face.forget(rd.face.all[0].id); });
  await c.soon('a lost phone, taken off the list elsewhere, is out at once', async () => await where(p) === '/login', 4000);
  c.is('whoever did that stays', [await where(lap), await lap.run(() => rd.link.up)], ['/', true]);
  c.is('and it has to use the password', await p.run(() => document.querySelector('.face').hidden), true);
  await p.login(url, PASSWORD);
  await inside(p);
  await p.run(() => rd.face.learn());
  // the session is over: the page comes back by itself with a look
  await p.say('Network.clearBrowserCookies', {});
  await p.go(url + '/');
  c.ok('the session is over: one look, and it is back', await inside(p, 8000));
  // wrong passwords of somebody else don't keep the owner out
  await p.say('Network.clearBrowserCookies', {});
  await p.run(() => { sessionStorage.setItem('rd.out', '1'); });
  const shut = [];
  for (let i = 0; i < 6; i++) shut.push((await fetch(s.url + '/login', { method: 'POST', body: 'password=wrong', headers: { 'content-type': 'application/x-www-form-urlencoded' }, redirect: 'manual' })).status);
  c.is('after five wrong passwords the door is shut for those', shut, [401, 401, 401, 401, 429, 429]);
  await p.go(url + '/login');
  await tap(p, "() => document.querySelector('.face')");
  c.ok('but not for a face', await inside(p));
  // the menu
  const menu = async () => { await p.run(() => { rd.menu.open(); }); await sleep(450); await p.run(() => { [...document.querySelectorAll('#menu .line')].find((l) => /Sign in with/.test(l.textContent)).click(); }); await sleep(450); };
  await menu();
  c.ok('the menu shows that it is on, and the device', await p.run(() => { const e = document.querySelector('#menu .page:last-child'); return e.querySelector('input').checked && e.querySelectorAll('.list .row').length === 1 && /this one/.test(e.querySelector('.list').textContent); }));
  if (process.env.RD_SHOTS) await p.shot(process.env.RD_SHOTS + '/face-menu.png');
  await p.run(() => { document.querySelector('#menu .page:last-child input').click(); });
  await c.soon('off', () => p.run(() => !rd.face.mine && rd.face.all.length === 0), 4000);
  await p.run(() => { document.querySelector('#menu .page:last-child input').click(); });
  await c.soon('and on again', () => p.run(() => !!rd.face.mine && rd.face.all.length === 1), 4000);
  await p.run(() => { document.querySelector('#menu .list button').click(); });
  await c.soon('or taken off the list', () => p.run(() => !rd.face.mine && rd.face.all.length === 0), 4000);
  await p.run(() => { document.querySelector('#menu .page:last-child input').click(); });
  await c.soon('on once more', () => p.run(() => !!rd.face.mine && !rd.menu.working), 4000);
  await p.run(() => { rd.menu.close(); rd.signOut(); });
  await until('the way in', async () => await where(p) === '/login'); await sleep(300);
  if (process.env.RD_SHOTS) await p.shot(process.env.RD_SHOTS + '/face-login.png');
  // another password: every device has to be added again
  const old = (await d.keys()).length;
  const { writeFileSync, readFileSync } = await import('node:fs'), file = s.dir + '/password';
  writeFileSync(file, JSON.stringify({ ...JSON.parse(readFileSync(file)), again: 1 }));
  await sleep(1100);
  await tap(p, "() => document.querySelector('.face')");
  await c.soon('another password: no device is known any more', () => p.run(() => /not known here any more/.test(document.querySelector('.no').textContent)), 4000);
  c.is('and this one doesn’t try again', [await p.run(() => localStorage.getItem('rd.key')), old > 0], [null, true]);
  await p.go(url + '/login');
  c.is('only the password is left', await p.run(() => document.querySelector('.face').hidden), true);
  // behind a mere number no key can be made, and nobody is offered one
  const q = await b.page('about:blank', { ...PHONE, before: `try { ${seen} } catch {}` });
  await device(q);
  await q.go(s.url + '/login');
  c.is('behind a mere number there is none', await q.run(() => document.querySelector('.face').hidden), true);
  c.is('no errors', [p.errors, q.errors, lap.errors].flat().filter((e) => !/40[134]|429/.test(e)), []);
  c.end();
} finally { await b.stop(); await s.stop(); }
