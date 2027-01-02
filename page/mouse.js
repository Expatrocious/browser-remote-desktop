import { MAC, now } from './util.js';

// A mouse, a laptop's trackpad or a pen: the pointer is where you point.
// (On an iPhone there is none for web pages; what iOS makes of a mouse there are taps.)

const RIM = 30, PUSH = 22;
const BUTTON = [0, 1, 2, 3, 4];

export class Mouse {
  constructor(rd) {
    this.rd = rd;
    this.held = 0;
    this.ctrl = false;
    const s = rd.screen.stage, on = (t, f, o) => s.addEventListener(t, (e) => f.call(this, e), o);
    // (the first one comes before the next refresh of the display, where a browser has it)
    if ('onpointerrawupdate' in window) on('pointerrawupdate', this.move);
    on('pointermove', this.move);
    on('pointerdown', this.press);
    on('pointerup', this.press);
    on('pointercancel', this.release);
    on('pointerleave', () => { this.pushing = null; });
    on('wheel', this.wheel, { passive: false });
    for (const t of ['mousedown', 'mouseup', 'auxclick', 'contextmenu', 'dragstart']) on(t, (e) => e.preventDefault());
    addEventListener('blur', () => this.release());
    document.addEventListener('visibilitychange', () => { if (document.hidden) this.release(); });
    for (const t of ['keydown', 'keyup']) addEventListener(t, (e) => { if (e.key === 'Control') this.ctrl = t === 'keydown'; }, true);
    addEventListener('blur', () => { this.ctrl = false; });
    // a trackpad's pinch in Safari
    let before = 1;
    for (const t of ['gesturestart', 'gesturechange', 'gestureend']) {
      document.addEventListener(t, (e) => {
        e.preventDefault();
        if (rd.touch.busy) return;
        if (t === 'gesturestart') { before = 1; this.pinching = null; } else if (t === 'gesturechange') { this.pinch(this.at || [e.clientX, e.clientY], e.scale / before); before = e.scale; }
      }, { passive: false });
    }
  }

  // Larger or smaller, in many small steps: what lay under the pointer at the first one stays there.
  pinch(at, by) {
    const { screen } = this.rd, t = now(), p = this.pinching;
    if (!p || t - p.t > 300 || Math.hypot(at[0] - p.at[0], at[1] - p.at[1]) > 3) { screen.halt(); this.pinching = { at, point: screen.toDesk(...at) }; }
    this.pinching.t = t;
    screen.pin(this.pinching.point, at, screen.view.scale * by);
  }

  ours(e) {
    if (e.pointerType === 'touch' || !this.rd.link.up) return false;
    if (!this.rd.byMouse) { this.rd.byMouse = true; this.rd.ring('mouse', true); this.rd.pointer.place(); }
    return true;
  }

  move(e) {
    if (!this.ours(e)) return;
    const { screen, send, pointer } = this.rd;
    if (this.at && this.at[0] === e.clientX && this.at[1] === e.clientY && e.buttons === this.held) return;
    this.at = [e.clientX, e.clientY];
    pointer.woken();
    const to = screen.toPart(...this.at);
    if (e.buttons !== this.held) this.buttons(e.buttons, to);
    else send.move(...to);
    this.push();
  }

  press(e) {
    if (!this.ours(e)) return;
    e.preventDefault();
    if (e.type === 'pointerdown') try { e.target.setPointerCapture(e.pointerId); } catch { /* it is gone */ }
    this.at = [e.clientX, e.clientY];
    this.buttons(e.buttons, this.rd.screen.toPart(...this.at));
    if (e.type === 'pointerdown') this.rd.keys.focus();
  }

  // The browser's bits: left, right, middle, back, forward.
  buttons(now_, at) {
    [0, 2, 1, 3, 4].forEach((b, i) => { if ((now_ ^ this.held) & (1 << i)) this.rd.send.button(BUTTON[b], !!(now_ & (1 << i)), ...at); });
    this.held = now_;
  }

  // Another program came in front in the middle of it: nothing may stay pressed.
  release() {
    this.pushing = null;
    if (this.held) this.buttons(0, this.rd.send.at);
  }

  wheel(e) {
    e.preventDefault();
    if (!this.rd.link.up) return;
    const { screen, send, settings } = this.rd, unit = e.deltaMode === 1 ? 19 : e.deltaMode === 2 ? 400 : 1;
    const dx = e.deltaX * unit, dy = e.deltaY * unit;
    // (a pinch on a trackpad arrives as a wheel with Ctrl that nobody holds)
    if (e.ctrlKey && !this.ctrl) { this.pinch([e.clientX, e.clientY], Math.exp(-dy * 0.0125)); return; }
    // A wheel has notches, a trackpad has not.
    const notch = (d, w) => (!MAC && Math.abs(d) >= 50 && w && w % 120 === 0 ? -w / 120 : 0);
    const nx = notch(dx, e.wheelDeltaX), ny = notch(dy, e.wheelDeltaY);
    if (nx || ny) { send.wheel(nx, ny); return; }
    const k = settings.get('speedWheel') / (screen.view.scale * screen.dense);
    send.scroll(dx * k, dy * k);
  }

  // Pushed against an edge, a zoomed picture slides on.
  push() {
    const { screen, settings } = this.rd;
    const near = (v, n) => (v < RIM ? (v - RIM) / RIM : v > n - RIM ? (v - n + RIM) / RIM : 0);
    const dx = near(this.at[0] - screen.box.l, screen.box.w), dy = near(this.at[1] - screen.box.t, screen.box.h);
    this.pushing = screen.zoom > 1.01 && settings.get('edgePan') && (dx || dy) ? [dx, dy] : null;
    if (!this.pushing || this.turn) return;
    let last = now();
    const step = () => {
      this.turn = 0;
      if (!this.pushing || !this.rd.link.up) return;
      const t = now(), k = PUSH * (t - last) / 16.7, v = screen.view;
      last = t;
      screen.look(v.x + this.pushing[0] * k / v.scale, v.y + this.pushing[1] * k / v.scale, v.scale);
      if (screen.view.x === v.x && screen.view.y === v.y) return;
      this.rd.send.move(...screen.toPart(...this.at));
      this.rd.ring('pushed');
      this.turn = requestAnimationFrame(step);
    };
    this.turn = requestAnimationFrame(step);
  }
}
