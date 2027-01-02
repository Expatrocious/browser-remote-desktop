import { $, IOS, clamp, haptic, make, now, onHold, onTap } from './util.js';
import { icon } from './icons.js';
import { KEY } from './keys.js';

// What lies over the desktop: a word now and then, the tabs at the edge, a row of keys, the arrow keys.

export function toaster() {
  const box = document.body.appendChild(make('div#toast', { role: 'status', 'aria-live': 'polite' }));
  let end;
  const hide = () => box.classList.remove('on');
  return (text, ms = 2400, then = null) => {
    box.replaceChildren(make('span', {}, text));
    if (then) box.append(onTap(make('button', { type: 'button' }, then.label), () => { hide(); then.run(); }));
    box.classList.toggle('acts', !!then);
    box.classList.add('on');
    clearTimeout(end);
    end = setTimeout(hide, then ? Math.max(ms, 6000) : ms);
  };
}

// Two slim tabs at the right edge: the menu, and below it the phone's keyboard. A tap opens, and they can be pushed up
// and down to where they are not in the way. What can be hit is much larger than what can be seen.
export class Tabs {
  constructor(rd) {
    this.rd = rd;
    this.menu = make('button.tab', { type: 'button', 'aria-label': 'Open the menu' }, make('i'));
    this.type = make('button.tab.type', { type: 'button', 'aria-label': 'Open the keyboard' }, make('i', {}, icon('keyboard', 15, 1.9)));
    this.box = document.body.appendChild(make('div#tabs', {}, this.menu, this.type));
    this.grab(this.menu, () => rd.menu.open());
    this.grab(this.type, () => (rd.keys.open ? rd.keys.hide() : rd.keys.show()));
    rd.settings.on('typePill', () => this.place());
    rd.on('mouse', () => this.place());
    rd.link.on('state', () => this.place());
    rd.keys.on('open', () => this.place());
    // tapped into something to write in: this is what comes next
    rd.on('tapped', () => {
      if (rd.keys.open) return;
      if (rd.pointer.now.text && rd.settings.get('typeSelf')) { rd.keys.show(); return; }
      // (where a tap moves the pointer, its shape there comes a little later)
      const look = () => { if (rd.pointer.now.text && !rd.keys.open) this.shine(this.type, 4000); };
      rd.pointer.now.text && rd.settings.get('mode') !== 'touch' ? look() : setTimeout(look, 220 + rd.link.trip);
    });
    this.place();
  }

  grab(tab, act) {
    onHold(tab, (x0, y0, finger) => {
      let moved = false;
      tab.classList.add('down');
      const at = this.at, high = innerHeight - this.rd.screen.low;
      return {
        move: (x, y) => {
          if (Math.abs(y - y0) > (finger ? 14 : 5)) moved = true;
          if (moved) { this.at = clamp(at + (y - y0) / high, 0.12, 0.88); this.box.style.top = this.at * 100 + '%'; }
        },
        end: (x, y, lost) => {
          tab.classList.remove('down');
          if (moved) this.rd.settings.set('tabY', Math.round(this.at * 1000) / 1000);
          else if (!lost) act();
        },
      };
    });
  }

  place() {
    const { rd } = this;
    this.at = clamp(+rd.settings.get('tabY') || 0.5, 0.12, 0.88);
    this.box.style.top = this.at * 100 + '%';
    this.box.classList.toggle('on', rd.link.up);
    this.box.classList.toggle('slim', rd.byMouse);
    this.type.hidden = rd.byMouse || !rd.settings.get('typePill');
    this.type.classList.toggle('open', rd.keys.open);
  }

  shine(tab, ms = 2500) {
    tab.classList.add('shine');
    clearTimeout(tab.timer);
    tab.timer = setTimeout(() => tab.classList.remove('shine'), ms);
  }
}

// The keys a phone's keyboard hasn't got. Ctrl, Alt, Super and Shift stay down for the next key; tapped twice, until they
// are tapped again.
export class KeysBar {
  constructor(rd) {
    this.rd = rd;
    this.box = document.body.appendChild(make('div#keys', { role: 'toolbar', 'aria-label': 'More keys' }));
    for (const t of ['touchstart', 'touchmove', 'touchend', 'pointerdown', 'wheel']) this.box.addEventListener(t, (e) => e.stopPropagation(), { passive: true });
    const plain = (label, code, name, hold = false) => this.box.append(onTap(make('button', { type: 'button', 'aria-label': name || label }, label),
      () => rd.keys.press(code)(), hold ? () => rd.keys.press(code) : null));
    plain('Esc', KEY.Escape);
    plain('Tab', KEY.Tab, 'Tab', true);
    this.mods = {};
    for (const [name, label] of [['Control', 'Ctrl'], ['Alt', 'Alt'], ['Super', 'Super'], ['Shift', 'Shift']]) {
      let last = -1e9;
      const b = onTap(make('button.mod', { type: 'button', 'aria-pressed': 'false' }, label), () => {
        const t = now(), is = rd.keys.sticky[name], again = t - last < 350;
        last = t;
        rd.keys.stick(name, again && is === 1 ? 2 : is ? 0 : 1);
        haptic();
      });
      this.mods[name] = b;
      this.box.append(b);
    }
    for (const [i, code, name] of [['toLeft', KEY.ArrowLeft, 'Left'], ['down', KEY.ArrowDown, 'Down'], ['up', KEY.ArrowUp, 'Up'], ['toRight', KEY.ArrowRight, 'Right']]) plain(icon(i, 18, 2), code, name, true);
    plain('Del', KEY.Delete, 'Delete', true);
    this.type = onTap(make('button.type', { type: 'button' }), () => (rd.keys.open ? rd.keys.hide() : rd.keys.show()));
    this.box.append(this.type);
    rd.keys.on('sticky', (s) => {
      for (const [n, b] of Object.entries(this.mods)) { b.classList.toggle('on', s[n] === 1); b.classList.toggle('lock', s[n] === 2); b.setAttribute('aria-pressed', s[n] > 0); }
    });
    for (const f of [() => rd.settings.on('keysbar', () => this.place()), () => rd.keys.on('open', () => this.place()), () => rd.link.on('state', () => this.place()), () => rd.on('mouse', () => this.place())]) f();
    this.place();
  }

  get on() { return this.box.classList.contains('on'); }

  place() {
    const { rd } = this, open = rd.keys.open;
    this.box.classList.toggle('on', rd.link.up && !!rd.settings.get('keysbar'));
    this.type.hidden = rd.byMouse;
    this.type.replaceChildren(icon(open ? 'keyboardDown' : 'keyboard', 21));
    this.type.setAttribute('aria-label', open ? 'Hide the keyboard' : 'Show the keyboard');
    rd.ring('bars');
  }
}

// Four large arrow keys to put anywhere. Held down they repeat, like real ones.
export class Arrows {
  constructor(rd) {
    this.rd = rd;
    const grip = make('button.grip', { type: 'button', 'aria-label': 'Move the arrow keys' }, icon('grip', 20, 3));
    const hide = onTap(make('button.x', { type: 'button', 'aria-label': 'Hide the arrow keys' }, icon('close', 18, 2)), () => {
      rd.settings.set('arrows', false);
      rd.toast('Hidden. The menu brings them back: Keys & shortcuts', 3500);
    });
    this.box = document.body.appendChild(make('div#arrows', { role: 'toolbar', 'aria-label': 'Arrow keys' }, grip, hide));
    for (const t of ['touchstart', 'pointerdown', 'wheel']) this.box.addEventListener(t, (e) => { e.stopPropagation(); if (e.cancelable) e.preventDefault(); }, { passive: false });
    for (const [name, i] of [['Up', 'up'], ['Left', 'toLeft'], ['Down', 'down'], ['Right', 'toRight']]) {
      const b = make(`button.key.${name.toLowerCase()}`, { type: 'button', 'aria-label': name }, icon(i, 24, 2.1));
      onHold(b, () => {
        b.classList.add('held');
        const up = rd.keys.press(KEY['Arrow' + name]);
        return { end: () => { b.classList.remove('held'); up(); } };
      });
      this.box.append(b);
    }
    onHold(grip, (x0, y0) => {
      const r = this.box.getBoundingClientRect(), dx = x0 - r.left, dy = y0 - r.top;
      return {
        move: (x, y) => { const a = this.room(); this.pos = { x: clamp((x - dx - a.l) / a.w, 0, 1), y: clamp((y - dy - a.t) / a.h, 0, 1) }; this.place(); },
        end: () => { if (this.pos) rd.settings.set('arrowsPos', this.pos); },
      };
    });
    this.pos = rd.settings.get('arrowsPos');
    rd.settings.on('arrows', () => this.place());
    for (const w of ['box', 'cover']) rd.screen.on(w, () => this.place());
    rd.link.on('state', () => this.place());
    rd.on('bars', () => this.place());
    this.place();
  }

  // Where it can go: not under the keyboard and the row of keys, nor behind the phone's round corners.
  room() {
    const s = getComputedStyle(document.documentElement), side = (n) => parseFloat(s.getPropertyValue(n)) || 0;
    const l = 10 + side('--l'), t = 10 + side('--t');
    const low = this.rd.screen.low + ($('#keys.on') ? 52 : 0);
    return { l, t, w: Math.max(1, innerWidth - l - 10 - side('--r') - this.box.offsetWidth), h: Math.max(1, innerHeight - low - t - 10 - this.box.offsetHeight) };
  }

  place() {
    const on = this.rd.link.up && !!this.rd.settings.get('arrows');
    this.box.classList.toggle('on', on);
    if (!on) return;
    const a = this.room(), p = this.pos || { x: 1, y: 1 }, top = Math.round(a.t + a.h * clamp(+p.y, 0, 1));
    // (unless it was put there: not over the tabs)
    const tabs = this.rd.tabs.box.getBoundingClientRect(), beside = !this.pos && top < tabs.bottom && top + this.box.offsetHeight > tabs.top ? tabs.width - 6 : 0;
    this.box.style.left = Math.round(a.l + a.w * clamp(+p.x, 0, 1) - beside) + 'px';
    this.box.style.top = top + 'px';
  }
}

const STOPS = [1, 1.25, 1.5, 2, 2.5, 3, 4, 5, 6, 8, 10, 13, 16];

// How large the picture is, and, while only a part of it can be seen, a small map of all of it.
export class Zoom {
  constructor(rd) {
    this.rd = rd;
    const { screen, settings } = rd;
    const b = (name, label, f) => onTap(make('button', { type: 'button', 'aria-label': label }, icon(name, 19, 2)), () => { f(); this.wake(); });
    this.percent = onTap(make('button.percent', { type: 'button', 'aria-label': 'Actual size' }), () => { this.to(Math.abs(screen.zoom - screen.actual) < 0.02 ? 2 : screen.actual); this.wake(); });
    this.mapped = b('map', 'Overview map', () => settings.set('minimap', !settings.get('minimap')));
    this.bar = make('div#zoom', { role: 'toolbar', 'aria-label': 'Zoom' }, b('minus', 'Smaller', () => this.step(-1)), this.percent, b('plus', 'Larger', () => this.step(1)),
      this.mapped, b('fit', 'The whole desktop', () => this.flip()));
    this.canvas = make('canvas');
    this.seen = make('div.seen');
    this.map = make('div#map', { 'aria-hidden': 'true' }, this.canvas, this.seen);
    document.body.append(this.bar, this.map);
    for (const t of ['touchstart', 'pointerdown', 'wheel']) this.bar.addEventListener(t, (e) => e.stopPropagation(), { passive: true });
    onHold(this.map, (x, y) => {
      const go = (cx, cy) => {
        const r = this.map.getBoundingClientRect(), v = screen.view, { w, h } = screen.size;
        screen.look((cx - r.left) / r.width * w - screen.box.w / 2 / v.scale, (cy - r.top) / r.height * h - (screen.box.h - screen.low) / 2 / v.scale, v.scale);
        this.wake();
      };
      screen.halt();
      go(x, y);
      this.holding = true;
      return { move: go, end: () => { this.holding = false; } };
    });
    let scale = 0;
    screen.on('view', (v) => { if (v.scale !== scale) { scale = v.scale; this.changed(); } else this.frame(); });
    for (const w of ['size', 'box']) screen.on(w, () => this.changed());
    settings.on('minimap', () => this.changed());
    rd.on('pushed', () => this.wake());
    rd.link.on('state', () => this.changed());
    setInterval(() => { if (this.shows && !document.hidden) this.draw(); }, 700);
  }

  get zoomed() { return this.rd.screen.size.w > 0 && this.rd.screen.zoom > 1.01; }
  get shows() { return this.map.classList.contains('on') && !this.map.classList.contains('gone'); }
  get pointer() { const { screen, send } = this.rd; return screen.toGlass(...send.at); }

  changed() {
    const { screen, settings, link } = this.rd, on = this.zoomed && link.up;
    this.bar.classList.toggle('on', on);
    this.map.classList.toggle('on', on && !!settings.get('minimap'));
    this.mapped.classList.toggle('on', !!settings.get('minimap'));
    this.percent.textContent = Math.round(screen.zoom * 100) + '%';
    if (on) {
      clearTimeout(this.noting);
      this.noting = setTimeout(() => { if (this.zoomed) settings.set('lastZoom', Math.round(screen.zoom * 100) / 100); }, 500);
      this.wake();
    }
  }

  // Bright for a moment; then the bar fades and the map goes, so neither is in the way.
  wake() {
    this.bar.classList.remove('dim');
    this.map.classList.remove('gone');
    this.draw();
    clearTimeout(this.fade);
    const rest = () => {
      if (this.holding) { this.fade = setTimeout(rest, 1500); return; }
      this.bar.classList.add('dim');
      this.map.classList.add('gone');
    };
    this.fade = setTimeout(rest, 3500);
  }

  draw() {
    const { screen } = this.rd, { w, h } = screen.size;
    if (!this.shows || !screen.frame || !w) return;
    const wide = Math.min(200, Math.round(innerWidth * 0.42)), high = Math.round(wide * h / w), d = Math.min(2, devicePixelRatio || 1);
    Object.assign(this.map.style, { width: wide + 'px', height: high + 'px' });
    if (this.canvas.width !== wide * d) { this.canvas.width = wide * d; this.canvas.height = high * d; }
    const g = this.canvas.getContext('2d');
    g.imageSmoothingQuality = 'medium';
    try { g.drawImage(screen.frame, 0, 0, this.canvas.width, this.canvas.height); } catch { /* the next one */ }
    this.frame();
  }

  frame() {
    if (!this.shows) return;
    const { screen } = this.rd, { w, h } = screen.size, v = screen.view, of = (a, n) => clamp(a / n, 0, 1);
    const l = of(v.x, w), t = of(v.y, h), r = of(v.x + screen.box.w / v.scale, w), b = of(v.y + (screen.box.h - screen.low) / v.scale, h);
    Object.assign(this.seen.style, { left: l * 100 + '%', top: t * 100 + '%', width: (r - l) * 100 + '%', height: (b - t) * 100 + '%' });
  }

  // Around the pointer if it can be seen, otherwise around the middle.
  to(zoom, at = this.pointer) {
    const { screen } = this.rd, { w, h } = screen.box;
    if (!(at[0] >= 0 && at[0] <= w && at[1] >= 0 && at[1] <= h - screen.low)) at = screen.middle;
    screen.zoomTo(zoom, at);
  }
  step(way) {
    const z = this.rd.screen.aim, next = way > 0 ? STOPS.find((s) => s > z * 1.02) : STOPS.findLast((s) => s < z * 0.98);
    this.to(next || (way > 0 ? z : 1));
  }
  // The whole desktop, and back to where it was larger.
  flip() { this.rd.screen.aim > 1.01 ? this.to(1) : this.to(Math.max(1.25, +this.rd.settings.get('lastZoom') || 2)); }
}
