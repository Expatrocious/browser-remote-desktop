// A mouse, a trackpad, a window of any size; and the buttons of our own for both.
import { Checks, LAPTOP, PHONE, desktopPage, names, near, sleep, sum, until, withBoth } from './check.mjs';

await withBoth(6203, async (s, b) => { await Promise.all([mouse(s, b), zoom(s, b), mixed(s, b)]); });

async function mouse(s, b) {
  const c = new Checks('a mouse'), p = await desktopPage(b, s, LAPTOP);
  // every unit of the desktop can be met exactly
  await p.mouse('mouseMoved', 640, 400);
  let d = await p.did();
  c.ok('the pointer is where the mouse is', near(d.at(-1)[1], 0.5, 2e-4) && near(d.at(-1)[2], 0.5, 1e-3), d);
  c.ok('each place is told once', d.length === 1, d.length);
  const button = { left: 1, right: 2, middle: 4, back: 8, forward: 16 };
  for (const [name, n] of [['left', 0], ['middle', 1], ['right', 2], ['back', 3], ['forward', 4]]) {
    await p.mouse('mousePressed', 500, 300, { button: name, buttons: button[name], clickCount: 1 });
    await p.mouse('mouseReleased', 500, 300, { button: name, buttons: 0, clickCount: 1 });
    c.is(`the ${name} button`, (await p.did()).filter((x) => x[0] !== 'move').map((x) => x.slice(0, 2)), [['press', n], ['release', n]]);
  }
  await p.mouse('mousePressed', 500, 300, { button: 'left', buttons: 1, clickCount: 1 });
  for (let i = 1; i <= 5; i++) await p.mouse('mouseMoved', 500 + i * 20, 300, { button: 'left', buttons: 1 });
  await p.mouse('mousePressed', 600, 300, { button: 'right', buttons: 3, clickCount: 1 });
  await p.mouse('mouseReleased', 600, 300, { button: 'right', buttons: 1, clickCount: 1 });
  await p.mouse('mouseReleased', 600, 300, { button: 'left', buttons: 0, clickCount: 1 });
  c.is('dragging, and a second button in between', (await p.did()).filter((x) => x[0] !== 'move').map((x) => x.slice(0, 2)), [['press', 0], ['press', 2], ['release', 2], ['release', 0]]);
  await p.mouse('mousePressed', 500, 300, { button: 'left', buttons: 1, clickCount: 1 });
  await p.run(() => window.dispatchEvent(new Event('blur')));
  c.is('another window comes in front: nothing stays pressed', names(await p.did(), ['move']), ['press', 'release']);
  await p.mouse('mouseReleased', 500, 300, { button: 'left', buttons: 0, clickCount: 1 }); await p.did();
  // scrolling: notches of a wheel, and the small steps of a trackpad
  await p.mouse('mouseWheel', 500, 300, { deltaX: 0, deltaY: 120 }); await p.mouse('mouseWheel', 500, 300, { deltaX: 0, deltaY: -120 });
  c.is('a wheel turns in notches', (await p.settled()).filter((x) => x[0] !== 'move'), [['wheel', 0, 1], ['wheel', 0, -1]]);
  for (let i = 0; i < 5; i++) await p.mouse('mouseWheel', 500, 300, { deltaX: 0, deltaY: 7 });
  d = await p.settled();
  const unit = await p.run(() => 1 / (rd.screen.view.scale * rd.screen.dense));
  c.ok('a trackpad scrolls as far as the fingers go', near(sum(d, 'scroll', 2), 35 * unit, 0.2) && !names(d).includes('wheel'), d);
  await p.run(() => rd.settings.set('speedWheel', 2)); await p.mouse('mouseWheel', 500, 300, { deltaX: 9, deltaY: 0 });
  c.ok('or faster, as you like it; also to the side', near(sum(await p.settled(), 'scroll', 1), 18 * unit, 0.2));
  // its own buttons
  c.ok('no second tab for a keyboard nobody needs', await p.run(() => document.querySelector('.tab.type').hidden));
  c.ok('the pointer is the browser’s', await p.run(() => getComputedStyle(rd.screen.stage).cursor.includes('url(') && !document.querySelector('#pointer').classList.contains('on')));
  const [x, y] = await p.run(() => { const r = rd.tabs.menu.getBoundingClientRect(); return [r.right - 5, r.y + r.height / 2]; });
  await p.mouse('mouseMoved', x, y); await p.did();
  const click = async (x, y) => { await p.mouse('mousePressed', x, y, { button: 'left', buttons: 1, clickCount: 1 }); await p.mouse('mouseReleased', x, y, { button: 'left', buttons: 0, clickCount: 1 }); };
  await click(x, y);
  c.ok('a click on the tab opens the menu', await p.run(() => rd.menu.shown));
  await sleep(480); await click(200, 300); await sleep(20);
  c.ok('a click beside it closes it', !await p.run(() => rd.menu.shown));
  c.is('neither clicks there', names(await p.did(), ['move']), []);
  // the tab can be pushed along the edge
  await p.mouse('mousePressed', x, y, { button: 'left', buttons: 1, clickCount: 1 });
  for (let i = 1; i <= 8; i++) await p.mouse('mouseMoved', x, y - i * 20, { button: 'left', buttons: 1 });
  await p.mouse('mouseReleased', x, y - 160, { button: 'left', buttons: 0, clickCount: 1 });
  c.ok('the tab can be pushed along the edge', near(await p.run(() => rd.settings.get('tabY')), 0.3, 0.02) && !await p.run(() => rd.menu.shown), await p.run(() => rd.settings.get('tabY')));
  c.is('and that, too, stays here', names(await p.did(), ['move']), []);
  c.is('no errors', p.errors, []);
  c.end();
}

async function zoom(s, b) {
  const c = new Checks('zooming with a mouse'), p = await desktopPage(b, s, LAPTOP);
  const view = () => p.run(() => ({ ...rd.screen.view, zoom: rd.screen.zoom, aim: rd.screen.aim }));
  await p.mouse('mouseMoved', 800, 300);
  const a = await p.run(() => rd.screen.toDesk(800, 300));
  for (let i = 0; i < 10; i++) await p.mouse('mouseWheel', 800, 300, { deltaX: 0, deltaY: -10, modifiers: 2 });
  await sleep(40);
  let v = await view(), z = await p.run(() => rd.screen.toDesk(800, 300));
  c.ok('a pinch on a trackpad zooms', near(v.zoom, Math.exp(1.25), 0.1), v.zoom);
  c.ok('around the pointer', near(a[0], z[0], 2) && near(a[1], z[1], 2), [a, z]);
  c.is('and scrolls nothing', names(await p.did(), ['move']), []);
  // pushed against the edge
  const before = await view();
  await p.mouse('mouseMoved', 1275, 200); await until('it to slide', () => p.run(() => did.length > 5), 3000).catch(() => {});
  v = await view();
  c.ok('pushed against an edge, the picture slides on', v.x > before.x + 50, [before.x, v.x]);
  let d = await p.did();
  c.ok('and the pointer with it', d.length > 5 && d.at(-1)[1] > d[0][1], [d[0], d.at(-1)]);
  await p.mouse('mouseMoved', 640, 400); const still = await view(); await sleep(60);
  c.is('until it comes away from there', (await view()).x, still.x);
  // the bar
  const on = (n) => p.run((n) => { [...document.querySelectorAll('#zoom button')].find((b) => b.getAttribute('aria-label') === n).click(); }, n);
  await on('The whole desktop'); await p.still();
  c.is('the last button shows the whole desktop', (await view()).zoom, 1);
  await p.run(() => rd.zoom.to(1.5)); await p.still();
  await on('Larger'); await on('Larger');
  c.is('quick presses all count', (await view()).aim, 2.5); await p.still();
  c.is('and it gets there', Math.round((await view()).zoom * 100), 250);
  await on('Actual size'); await p.still();
  c.ok('actual size: a unit of the desktop is one here', near(await p.run(() => rd.screen.view.scale * rd.screen.dense), 1, 0.001));
  // the map
  c.ok('the map shows where you are', await p.run(() => { const r = document.querySelector('#map .seen').getBoundingClientRect(), m = document.querySelector('#map').getBoundingClientRect(); return r.width > 10 && r.width < m.width && r.x >= m.x - 2 && r.right <= m.right + 2; }));
  const m = await p.run(() => { const r = document.querySelector('#map').getBoundingClientRect(); return [r.x, r.y, r.width, r.height]; });
  await p.mouse('mousePressed', m[0] + m[2] * 0.9, m[1] + m[3] * 0.1, { button: 'left', buttons: 1, clickCount: 1 }); await p.mouse('mouseReleased', m[0] + m[2] * 0.9, m[1] + m[3] * 0.1, { button: 'left', buttons: 0, clickCount: 1 });
  await sleep(30);
  v = await view();
  c.ok('a click on it goes there', v.y < 5 && v.x > 1500, v);
  await p.did();
  // large, and small
  await p.run(() => rd.zoom.to(1)); await p.still();
  await p.say('Emulation.setDeviceMetricsOverride', { width: 3000, height: 1600, deviceScaleFactor: 1, mobile: false }); await sleep(200);
  c.ok('a large window shows it larger', near(await p.run(() => rd.screen.view.scale * 2160), 1600, 1));
  await p.say('Emulation.setDeviceMetricsOverride', { width: 500, height: 400, deviceScaleFactor: 1, mobile: false }); await sleep(200);
  c.ok('a small one all of it', near(await p.run(() => rd.screen.view.scale * 3840), 500, 1));
  c.is('no errors', p.errors, []);
  c.end();
}

// A tablet with a mouse: whatever is used last counts.
async function mixed(s, b) {
  const c = new Checks('fingers and a mouse'), p = await desktopPage(b, s, { ...PHONE, w: 1100, h: 800 });
  c.ok('fingers: our own pointer is drawn', await p.run(() => document.querySelector('#pointer').classList.contains('on') && !document.querySelector('.tab.type').hidden));
  await p.run(() => rd.screen.stage.dispatchEvent(new PointerEvent('pointermove', { pointerType: 'mouse', clientX: 300, clientY: 300, bubbles: true })));
  c.ok('a mouse: the browser’s', await p.run(() => rd.byMouse && !document.querySelector('#pointer').classList.contains('on') && document.querySelector('.tab.type').hidden));
  await p.touch('touchStart', [[500, 400]]);
  c.is('and fingers again, as soon as one touches', await p.run(() => ({ byMouse: rd.byMouse, pointer: document.querySelector('#pointer').classList.contains('on'), noKeys: document.querySelector('.tab.type').hidden })), { byMouse: false, pointer: true, noKeys: false });
  await p.touch('touchEnd', []);
  c.is('no errors', p.errors, []);
  c.end();
}
