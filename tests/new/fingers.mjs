// What fingers mean, in both ways of working.
import { Checks, PHONE, desktopPage, names, near, sleep, sum, swipe, way, withBoth } from './check.mjs';

const C = [456, 210];
await withBoth(6201, async (s, b) => {
  await Promise.all([trackpad(s, b), phone(s, b), zoomed(s, b)]);
});

async function trackpad(s, b) {
  const c = new Checks('like a trackpad'), p = await desktopPage(b, s, PHONE);
  const scale = await p.run(() => rd.screen.view.scale);
  await p.run(() => rd.send.move(0.5, 0.5)); await p.did();
  // the pointer goes with the finger
  await swipe(p, [way([300, 200], [380, 200], 20)], { ms: 16 });
  let d = await p.settled(), end = d.at(-1);
  c.ok('a swipe moves the pointer and does nothing else', names(d).every((n) => n === 'move') && d.length > 10, names(d));
  const px = (end[1] - 0.5) * 3840 * scale;
  c.ok('it makes a little more way than the finger', px > 80 * 1.2 && px < 80 * 3.3, px);
  c.ok('and goes straight', near(end[2], 0.5, 1e-4), end);
  // a tap
  const at = await p.run(() => [...rd.send.at]);
  await swipe(p, [[[200, 100], [203, 102]]]);
  d = await p.settled();
  c.is('a tap is a click', d.filter((x) => x[0] !== 'move').map((x) => x.slice(0, 2)), [['press', 0], ['release', 0]]);
  c.ok('where the pointer was before the finger trembled', d.filter((x) => x[0] !== 'move').every((x) => near(x[2], at[0], 1e-4) && near(x[3], at[1], 1e-4)), d);
  await swipe(p, [[C], [[520, 210]]]);
  c.is('two fingers: a right click', (await p.settled()).map((x) => x.slice(0, 2)), [['press', 2], ['release', 2]]);
  // (lifted one after the other)
  await p.touch('touchStart', [C, [520, 210]]); await sleep(40); await p.touch('touchEnd', [C]); await sleep(30); await p.touch('touchEnd', []);
  c.is('also when they are lifted one after the other', (await p.settled()).map((x) => x.slice(0, 2)), [['press', 2], ['release', 2]]);
  await swipe(p, [[C], [[520, 210]], [[580, 210]]]);
  c.is('three: a middle click', (await p.settled()).map((x) => x.slice(0, 2)), [['press', 1], ['release', 1]]);
  await swipe(p, [[C]], { last: 300 });
  c.is('a long touch without moving is no tap', await p.settled(), []);
  // scrolling
  await swipe(p, [way([400, 300], [400, 200], 20), way([470, 300], [470, 200], 20)], { last: 120 });
  d = await p.settled();
  const unit = 1 / (scale * 1.6);
  c.ok('two fingers scroll, and nothing else', names(d).every((n) => n === 'scroll'), names(d));
  c.ok('what lies below goes exactly with the fingers', near(sum(d, 'scroll', 2), 100 * unit, 0.5) && near(sum(d, 'scroll', 1), 0, 0.01), [sum(d, 'scroll', 2), 100 * unit]);
  await swipe(p, [way([400, 300], [400, 180], 10), way([470, 300], [470, 180], 10)], { ms: 10 });
  d = await p.settled(20);
  c.ok('let go while moving, it rolls on', names(d).at(-1) === 'fling' && d.at(-1)[2] > 0 && Math.abs(d.at(-1)[1]) < 0.01, d.at(-1));
  await swipe(p, [[C]]);
  c.is('a touch stops it, and is no click', await p.settled(), [['stop']]);
  await sleep(50);
  await swipe(p, [way([400, 210], [400, 200.5], 2), way([470, 210], [470, 200.5], 2)], { last: 90 });
  d = await p.settled();
  c.ok('a tiny bit of scrolling is no right click', !names(d).includes('press'), d);
  await swipe(p, [way([300, 200], [420, 206], 12), way([360, 200], [480, 206], 12)], { last: 100 });
  d = await p.settled();
  c.ok('to the side it scrolls to the side only', sum(d, 'scroll', 1) < -100 && sum(d, 'scroll', 2) === 0, [sum(d, 'scroll', 1), sum(d, 'scroll', 2)]);
  // dragging
  const from = await p.run(() => [...rd.send.at]);
  await p.touch('touchStart', [[300, 200]]); await sleep(560);
  c.is('touch and hold presses the button', (await p.did()).filter((x) => x[0] !== 'move').map((x) => x.slice(0, 2)), [['press', 0]]);
  c.ok('and shows it', await p.run(() => document.querySelector('#ring').classList.contains('on')));
  for (const [x, y] of way([300, 200], [360, 230], 6).slice(1)) { await p.touch('touchMove', [[x, y]]); await sleep(8); }
  await p.touch('touchEnd', []);
  d = await p.settled();
  c.ok('then it drags, and lets go at the end', names(d).filter((n) => n === 'move').length >= 5 && d.at(-1)[0] === 'release' && d.at(-1)[2] > from[0] && d.at(-1)[3] > from[1], d.at(-1));
  c.ok('the ring is gone', !await p.run(() => document.querySelector('#ring').classList.contains('on')));
  await p.touch('touchStart', [[300, 200]]); await sleep(560); await p.touch('touchStart', [[300, 200], [400, 200]]); await sleep(30);
  d = await p.did();
  c.is('a second finger ends a drag', names(d, ['move']), ['press', 'release']);
  await p.touch('touchEnd', []); await p.did();
  await p.touch('touchStart', [[300, 200]]); await sleep(560); await p.touch('touchCancel', []);
  c.is('a touch the phone takes away leaves nothing pressed', names(await p.settled(), ['move']), ['press', 'release']);
  // three and four
  await swipe(p, [0, 1, 2].map((i) => way([400 + i * 60, 300], [400 + i * 60, 220], 8)));
  c.ok('three fingers up: the keyboard', await p.run(() => rd.keys.open));
  await p.run(() => { window.noted = 0; rd.windows.toggle = () => { noted++; }; rd.keys.hide(); });
  c.ok('which goes again', !await p.run(() => rd.keys.open));
  await swipe(p, [0, 1, 2].map((i) => way([400 + i * 60, 200], [400 + i * 60, 290], 8)));
  c.ok('three down: the menu', await p.run(() => rd.menu.shown));
  await p.run(() => rd.menu.close()); await sleep(20);
  c.is('neither clicks', await p.settled(), []);
  await swipe(p, [0, 1, 2].map((i) => way([500 + i * 60, 250], [380 + i * 60, 250], 8)));
  c.is('three to the left: the next workspace', await p.settled(), [['space', 1]]);
  await swipe(p, [0, 1, 2].map((i) => way([400 + i * 60, 250], [520 + i * 60, 250], 8)));
  c.is('three to the right: the one before', await p.settled(), [['space', -1]]);
  c.is('which is named', await p.run(() => document.querySelector('#toast.on')?.textContent), 'Workspace 2');
  await swipe(p, [0, 1, 2, 3].map((i) => way([300 + i * 60, 300], [300 + i * 60, 220], 8)));
  c.ok('four up: all windows', await p.run(() => noted === 1));
  c.is('and no click', await p.settled(), []);
  await swipe(p, [way([905, 200], [840, 204], 8)]);
  c.ok('in from the right edge: the menu', await p.run(() => rd.menu.shown));
  await p.run(() => rd.menu.close());
  c.is('with nothing going to the desktop', await p.settled(), []);
  // the line breaks in the middle of it
  await p.touch('touchStart', [[300, 200]]); await sleep(560); await p.did();
  await p.run(() => rd.link.way.close());
  await p.wait('it to come back', () => rd.link.up);
  await p.touch('touchMove', [[340, 200]]); await p.touch('touchEnd', []);
  c.ok('after the line broke nothing goes on by itself', !names(await p.settled()).some((n) => n === 'press' || n === 'release'));
  c.is('no errors', p.errors, []);
  c.end();
}

async function phone(s, b) {
  const c = new Checks('like a phone'), p = await desktopPage(b, s, PHONE, { settings: { mode: 'touch' } });
  const place = (x, y) => p.run((x, y) => rd.screen.toPart(x, y), x, y);
  const same = (d, [x, y]) => near(d[2], x, 1e-4) && near(d[3], y, 1e-4);
  let to = await place(300, 150);
  await swipe(p, [[[300, 150]]]);
  let d = await p.settled();
  c.ok('a tap clicks there', d.length === 2 && d[0][0] === 'press' && d[0][1] === 0 && same(d[0], to) && d[1][0] === 'release', d);
  c.ok('no pointer is drawn', !await p.run(() => document.querySelector('#pointer').classList.contains('on')));
  to = await place(500, 300);
  await swipe(p, [way([500, 300], [500, 240], 12)], { last: 120 });
  d = await p.settled();
  const unit = await p.run(() => 1 / (rd.screen.view.scale * rd.screen.dense));
  c.ok('a swipe scrolls what lies there', d[0][0] === 'move' && near(d[0][1], to[0], 1e-4) && near(sum(d, 'scroll', 2), 60 * unit, 0.5) && !names(d).includes('press'), d.slice(0, 3));
  await swipe(p, [way([500, 300], [500, 150], 8)]);
  c.ok('and rolls on', names(await p.settled(20)).at(-1) === 'fling');
  await swipe(p, [[[500, 200]]]); await p.did();
  to = await place(420, 180);
  await swipe(p, [[[420, 180]]], { last: 560 });
  d = (await p.settled()).filter((x) => x[0] !== 'move');
  c.ok('hold and lift: a right click there', d.length === 2 && d[0][1] === 2 && same(d[0], to), d);
  await swipe(p, [way([420, 180], [480, 200], 8)], { hold: 560 });
  d = await p.settled();
  const press = d.find((x) => x[0] === 'press'), rel = d.at(-1);
  c.ok('hold and move: drags from there', press?.[1] === 0 && same(press, to) && rel[0] === 'release' && same(rel, await place(480, 200)), d);
  await p.run(() => rd.settings.set('swipe', 'drag'));
  await swipe(p, [way([420, 180], [480, 200], 8)]);
  c.is('chosen so, a swipe drags', names(await p.settled(), ['move']), ['press', 'release']);
  await swipe(p, [way([420, 180], [420, 120], 8)], { hold: 560, last: 100 });
  d = await p.settled();
  c.ok('and then it is holding first that scrolls', names(d).includes('scroll') && !names(d).includes('press'), names(d));
  await swipe(p, [[[420, 180]]], { last: 560 });
  c.is('holding alone stays a right click', (await p.settled()).filter((x) => x[0] !== 'move').map((x) => x[1]), [2, 2]);
  await swipe(p, [[[300, 150]], [[360, 150]]]);
  d = await p.settled();
  c.ok('two fingers: a right click there', d.length === 2 && d[0][1] === 2, d);
  c.is('no errors', p.errors, []);
  c.end();
}

async function zoomed(s, b) {
  const c = new Checks('zooming with fingers'), p = await desktopPage(b, s, PHONE);
  const view = () => p.run(() => ({ ...rd.screen.view, zoom: rd.screen.zoom, box: rd.screen.box }));
  const under = (x, y) => p.run((x, y) => rd.screen.toDesk(x, y), x, y);
  const a = await under(500, 200);
  await swipe(p, [way([480, 200], [400, 200], 12), way([520, 200], [600, 200], 12)], { ms: 12 });
  let v = await view(), d = await p.settled(), z = await under(500, 200);
  c.ok('a pinch makes it larger', near(v.zoom, 5, 0.5) || v.zoom > 3, v.zoom);
  c.ok('the place under the fingers stays there', near(a[0], z[0], 4) && near(a[1], z[1], 4), [a, z]);
  c.ok('no click, no scrolling', !names(d).some((n) => n !== 'move'), names(d));
  c.ok('the bar with the numbers shows', await p.run(() => document.querySelector('#zoom').classList.contains('on') && document.querySelector('#map').classList.contains('on')));
  c.ok('the pointer came along', await p.run(() => { const [x, y] = rd.screen.toGlass(...rd.send.at); return x > 0 && y > 0 && x < innerWidth && y < innerHeight; }));
  await p.shot?.('/dev/null').catch(() => {});
  // the picture follows the pointer to the edge
  const before = await view();
  for (let i = 0; i < 4; i++) await swipe(p, [way([200, 200], [420, 200], 10)], { ms: 8 });
  v = await view();
  c.ok('the picture goes with the pointer', v.x > before.x + 100, [before.x, v.x]);
  c.ok('which stays in sight', await p.run(() => { const [x] = rd.screen.toGlass(...rd.send.at); return x > 0 && x <= innerWidth + 0.5; }));
  await p.did();
  await swipe(p, [way([350, 200], [480, 200], 12), way([650, 200], [520, 200], 12)], { ms: 12 });
  await p.run(() => { rd.zoom.to(1); });
  await p.still();
  v = await view();
  c.ok('back to the whole desktop', near(v.zoom, 1, 0.001), v.zoom);
  c.ok('the bar is gone', !await p.run(() => document.querySelector('#zoom').classList.contains('on')));
  // like a phone: two fingers push a zoomed picture along
  await p.run(() => { rd.settings.set('mode', 'touch'); rd.screen.zoomTo(3, rd.screen.middle, false); });
  const w0 = await view();
  await swipe(p, [way([400, 250], [340, 220], 10), way([460, 250], [400, 220], 10)]);
  v = await view();
  c.ok('like a phone, two fingers push the picture along', near((v.x - w0.x) * v.scale, 60, 12) && near((v.y - w0.y) * v.scale, 30, 12), [(v.x - w0.x) * v.scale, (v.y - w0.y) * v.scale]);
  c.ok('and nothing is scrolled there', !names(await p.settled()).includes('scroll'));
  // turned around
  await p.run(() => { rd.screen.zoomTo(3, rd.screen.middle, false); rd.screen.look(1000, 800, rd.screen.view.scale); });
  const m0 = await p.run(() => rd.screen.toDesk(...rd.screen.middle));
  await p.say('Emulation.setDeviceMetricsOverride', { width: 420, height: 912, deviceScaleFactor: 2, mobile: true });
  await sleep(250);
  const m1 = await p.run(() => rd.screen.toDesk(...rd.screen.middle));
  c.ok('turned around, the same place stays in the middle', near(m0[0], m1[0], 30), [m0, m1]);
  await p.run(() => rd.zoom.to(1)); await p.still();
  v = await view();
  c.ok('upright it fits the width', near(v.scale * 3840, 420, 1), v.scale * 3840);
  c.is('no errors', p.errors, []);
  c.end();
}
