import { clamp, haptic, now } from './util.js';

// What fingers mean.
//
// Like a trackpad (the usual way)               Right where the finger is
//   swipe            move the pointer             tap              click there
//   tap              click                        swipe            scroll (or drag, as chosen)
//   touch and hold   then move: drag              touch and hold   lift: right click, move: drag
//
// Both ways
//   tap with two fingers     right click          swipe with two   scroll, and it rolls on
//   tap with three           middle click         pinch            zoom where the fingers are
//   three fingers up         the keyboard         three down       the menu
//   three to the side        the next space       four up          all windows
//   in from the right edge   the menu

const TAP = 250, SLOP = 10, HOLD = 480, EDGE = 18, SWIPE = 45;
// The pointer makes a little more way than the finger, and the quicker the more.
const GAIN = 1.25;
const SLOWER = Math.log(0.998);

export class Touch {
  constructor(rd) {
    this.rd = rd;
    this.fingers = new Map();
    this.ring = document.body.appendChild(Object.assign(document.createElement('div'), { id: 'ring' }));
    this.rolls = 0;
    const s = rd.screen.stage, on = (t, f) => s.addEventListener(t, (e) => { if (e.cancelable) e.preventDefault(); f.call(this, e); }, { passive: false });
    on('touchstart', this.start);
    on('touchmove', this.move);
    on('touchend', this.end);
    on('touchcancel', this.end);
    rd.link.on('state', (w) => { if (w !== 'on') this.forget(); });
  }

  get busy() { return this.fingers.size > 0; }
  get direct() { return this.rd.settings.get('mode') === 'touch'; }

  // The list is made anew from every event, so a finger that went unnoticed leaves nothing behind.
  sync(e) {
    let new_ = 0;
    const live = new Set();
    for (const t of e.touches) {
      live.add(t.identifier);
      const f = this.fingers.get(t.identifier);
      if (f) { f.px = f.x; f.py = f.y; f.x = t.clientX; f.y = t.clientY; }
      else { this.fingers.set(t.identifier, { x: t.clientX, y: t.clientY, px: t.clientX, py: t.clientY, x0: t.clientX, y0: t.clientY }); new_++; }
    }
    for (const id of [...this.fingers.keys()]) if (!live.has(id)) this.fingers.delete(id);
    return new_;
  }

  get all() { return [...this.fingers.values()]; }
  middle(a = 'x', b = 'y') { const f = this.all, n = f.length; return [f.reduce((s, t) => s + t[a], 0) / n, f.reduce((s, t) => s + t[b], 0) / n]; }
  spread() { const [a, b] = this.all; return Math.hypot(a.x - b.x, a.y - b.y); }

  start(e) {
    const { rd } = this;
    if (rd.byMouse) { rd.byMouse = false; rd.ring('mouse', false); }
    if (!rd.link.up) return;
    rd.pointer.woken();
    rd.screen.halt();
    if (!this.fingers.size) {
      // a touch stops what rolls, and then it is no click
      this.stops = now() < this.rolls;
      if (this.stops) rd.send.halt();
      this.rolls = 0;
      Object.assign(this, { began: e.timeStamp, last: e.timeStamp, moved: false, most: 0, kind: null, at0: [...rd.send.at], swiped: null });
    }
    const before = this.fingers.size;
    this.sync(e);
    const [f] = this.all;
    this.edge = this.fingers.size === 1 && f.x > innerWidth - EDGE ? [f.x, f.y] : null;
    if (this.fingers.size !== before) this.counted();
  }

  // There are more or fewer fingers than before.
  counted() {
    const { rd } = this, n = this.fingers.size;
    this.most = Math.max(this.most, n);
    clearTimeout(this.holding);
    for (const f of this.fingers.values()) { f.x0 = f.x; f.y0 = f.y; }
    if (n === 1 && this.most === 1) {
      const [f] = this.all;
      this.kind = 'move';
      this.holding = setTimeout(() => {
        if (this.moved || this.fingers.size !== 1 || !rd.link.up) return;
        haptic();
        if (this.direct) {
          // now it is either a right click or a drag from here
          this.kind = 'held';
          rd.send.move(...rd.screen.toPart(f.x0, f.y0));
          this.mark(f.x0, f.y0);
        } else {
          this.kind = 'drag';
          rd.send.move(...this.at0);
          rd.pointer.place();
          rd.send.button(0, true);
          this.mark(...rd.screen.toGlass(...rd.send.at));
        }
      }, HOLD);
      return;
    }
    if (this.kind === 'drag') this.drop();
    if (n === 2) { this.kind = null; this.from = this.middle(); this.apart = this.spread(); this.zoom0 = rd.screen.view.scale; this.point = rd.screen.toDesk(...this.from); }
    else if (n === 3 || n === 4) { this.kind = n === 3 ? 'three' : 'four'; this.from = this.middle(); }
    else if (n > 4) this.kind = 'rest';
  }

  mark(x, y) {
    this.ring.style.transform = `translate(${x}px,${y}px)`;
    this.ring.classList.add('on');
  }

  drop() {
    this.rd.send.button(0, false);
    this.ring.classList.remove('on');
    this.kind = 'rest';
  }

  move(e) {
    const { rd } = this, { screen, send } = rd;
    if (!rd.link.up || !this.fingers.size) return;
    const n0 = this.fingers.size, more = this.sync(e), n = this.fingers.size;
    if (more || n !== n0) { this.counted(); return; }
    for (const f of this.fingers.values()) if (Math.hypot(f.x - f.x0, f.y - f.y0) > SLOP) this.moved = true;
    const dt = Math.max(1, e.timeStamp - this.last);
    this.last = e.timeStamp;
    if (n === 1) {
      const [f] = this.all;
      if (this.edge) {
        // in from the right edge: until that is clear, nothing goes to the desktop
        const dx = this.edge[0] - f.x, dy = Math.abs(f.y - this.edge[1]);
        if (dx > 36 && dy < 60) { this.edge = null; clearTimeout(this.holding); this.kind = 'rest'; this.most = 9; rd.menu.open(); return; }
        if (dy > 24 || dx < -8) this.edge = null;
        else return;
      }
      // (a finger left over from several means nothing any more, so lifting them one by one is no click)
      if (this.most > 1) return;
      if (this.moved && this.kind === 'move') clearTimeout(this.holding);
      this.direct ? this.moveThere(f, dt) : this.movePointer(f, dt);
    } else if (n === 2 && this.most === 2) this.moveTwo(dt);
    else if (this.kind === 'three' || this.kind === 'four') {
      const [x, y] = this.middle(), dx = x - this.from[0], dy = y - this.from[1];
      if (this.swiped) return;
      if (Math.abs(dy) > SWIPE && Math.abs(dy) > Math.abs(dx) * 1.5) this.swiped = dy < 0 ? 'up' : 'down';
      else if (this.kind === 'three' && Math.abs(dx) > SWIPE * 1.3 && Math.abs(dx) > Math.abs(dy) * 1.5) {
        this.swiped = 'side';
        // the desktop goes with the fingers
        send.key(125, true); send.wheel(0, dx < 0 ? 1 : -1); send.key(125, false);
      }
    }
  }

  movePointer(f, dt) {
    const { screen, send, settings, pointer } = this.rd;
    if (this.kind !== 'move' && this.kind !== 'drag') return;
    const dx = f.x - f.px, dy = f.y - f.py;
    const gain = settings.get('speed') * GAIN * (1 + Math.min(2.2, Math.hypot(dx, dy) / dt * 1.4)) / screen.view.scale;
    send.move(send.at[0] + dx * gain / screen.size.w, send.at[1] + dy * gain / screen.size.h);
    pointer.touched = now();
    if (screen.zoom > 1.001 || screen.low) screen.reveal([send.at[0] * screen.size.w, send.at[1] * screen.size.h]);
    pointer.place();
    if (this.kind === 'drag') this.mark(...screen.toGlass(...send.at));
  }

  moveThere(f, dt) {
    const { screen, send, settings } = this.rd;
    if (!this.moved) return;
    // (held before: the other one of the two)
    if ((this.kind === 'held') !== (settings.get('swipe') === 'drag') && ['held', 'move'].includes(this.kind)) {
      send.move(...screen.toPart(f.x0, f.y0));
      send.button(0, true);
      this.kind = 'drag';
    }
    if (this.kind === 'drag') { send.move(...screen.toPart(f.x, f.y)); this.mark(f.x, f.y); return; }
    if (this.kind === 'move' || this.kind === 'held') { this.ring.classList.remove('on'); send.move(...screen.toPart(f.x0, f.y0)); this.scrollFrom(f.x - f.x0, f.y - f.y0); } else if (this.kind === 'scroll') this.scrollBy(f.x - f.px, f.y - f.py, dt);
  }

  moveTwo(dt) {
    const { screen } = this.rd, [x, y] = this.middle(), d = this.spread();
    if (!this.kind) {
      const apart = Math.abs(d - this.apart), way = Math.hypot(x - this.from[0], y - this.from[1]);
      if (apart > 18 && apart > way * 1.1) this.kind = 'pinch';
      else if (way > 9 && way > apart * 1.1) {
        if (this.direct) {
          // (a zoomed picture is pushed along, otherwise the page below the fingers scrolls)
          if (screen.zoom > 1.01) this.kind = 'pan';
          else this.rd.send.move(...screen.toPart(...this.from));
        }
        if (!this.kind) { this.scrollFrom(x - this.from[0], y - this.from[1]); return; }
      } else return;
    }
    const [px, py] = this.middle('px', 'py');
    if (this.kind === 'pinch') screen.pin(this.point, [x, y], this.zoom0 * d / Math.max(1, this.apart));
    else if (this.kind === 'pan') { const v = screen.view; screen.look(v.x - (x - px) / v.scale, v.y - (y - py) / v.scale, v.scale); }
    else if (this.kind === 'scroll') this.scrollBy(x - px, y - py, dt);
  }

  // The scrolling begins: with the way the fingers made already, and straight if they went nearly straight.
  scrollFrom(dx, dy) {
    this.kind = 'scroll';
    this.only = Math.abs(dy) > 2 * Math.abs(dx) ? 'y' : Math.abs(dx) > 2 * Math.abs(dy) ? 'x' : '';
    this.trail = [];
    this.scrollBy(dx, dy, 16);
  }

  // What lies below follows the fingers exactly.
  scrollBy(dx, dy, dt) {
    const { screen, send } = this.rd, unit = 1 / (screen.view.scale * screen.dense);
    if (this.only === 'y') dx = 0;
    if (this.only === 'x') dy = 0;
    this.trail.push([this.last, dx, dy, dt]);
    if (dx || dy) send.scroll(-dx * unit, -dy * unit);
  }

  // Let go while moving: it rolls on, and slows down as on an iPhone.
  roll(t) {
    const { screen, send } = this.rd, unit = 1 / (screen.view.scale * screen.dense);
    const late = this.trail.filter((s) => t - s[0] < 90), ms = late.reduce((a, s) => a + s[3], 0);
    this.kind = 'rest';
    if (late.length < 2 || t - late.at(-1)[0] > 50) return;
    const v = [1, 2].map((k) => clamp(-late.reduce((a, s) => a + s[k], 0) / ms, -8, 8) * unit), quick = Math.hypot(...v);
    if (quick / unit < 0.12) return;
    send.fling(...v);
    this.rolls = now() + Math.log(0.03 / quick) / SLOWER;
  }

  end(e) {
    const { rd } = this, { screen, send, pointer } = rd, was = this.fingers.size;
    if (!was) return;
    this.sync(e);
    const n = this.fingers.size, lost = e.type === 'touchcancel';
    if (this.kind === 'scroll' && n < Math.min(2, was)) this.roll(e.timeStamp);
    if (n) { if (n !== was) { clearTimeout(this.holding); if (this.kind === 'pinch' || this.kind === 'pan') this.kind = this.kind + 'ed'; } return; }
    clearTimeout(this.holding);
    const ms = e.timeStamp - this.began, kind = this.kind, tap = !lost && !this.moved && !this.stops && ms < TAP * (this.most > 1 ? 1.6 : 1) && (!kind || kind === 'move');
    const there = this.direct && this.last0(e);
    this.kind = null;
    if (kind === 'drag') { send.button(0, false); this.ring.classList.remove('on'); return; }
    this.ring.classList.remove('on');
    if (lost) return;
    if (kind === 'held') send.click(2, ...send.at);
    else if (tap && this.most === 1) {
      // exactly where the pointer was before the finger trembled
      send.click(0, ...(there || this.at0));
      pointer.place();
      rd.ring('tapped');
    } else if (tap && this.most === 2) send.click(2, ...(there || this.at0));
    else if (this.most === 3 && !this.swiped && !this.moved && ms < TAP * 2) send.click(1, ...(there || this.at0));
    else if (this.swiped) {
      // (only now: iOS opens its keyboard at the end of a touch only)
      if (this.most === 4) { if (this.swiped === 'up') rd.windows.toggle(); }
      else if (this.swiped === 'up') rd.keys.show();
      else if (this.swiped === 'down') rd.menu.open();
    } else if (kind?.startsWith('pinch') && !this.direct) {
      // the pointer comes along if it went out of sight
      const [x, y] = screen.toGlass(...send.at), m = 24;
      if (x < m || y < m || x > innerWidth - m || y > innerHeight - screen.low - m) { send.move(...screen.toPart(...this.from)); pointer.place(); }
    }
  }

  last0(e) { const t = e.changedTouches[0]; return t ? this.rd.screen.toPart(t.clientX, t.clientY) : null; }

  // The line broke: whatever was going on is over.
  forget() {
    clearTimeout(this.holding);
    this.fingers.clear();
    this.kind = null;
    this.rolls = 0;
    this.ring.classList.remove('on');
  }
}
