// Small things that are needed in many places.
export const $ = (s, from = document) => from.querySelector(s);
export const $$ = (s, from = document) => [...from.querySelectorAll(s)];
export const clamp = (v, a, b) => Math.min(b, Math.max(a, v));
export const now = () => performance.now();
export const wait = (ms) => new Promise((r) => setTimeout(r, ms));

// make('button.tile#x', {title: 'A'}, 'text', child, ...)
export function make(what, about = {}, ...inside) {
  const [, tag, rest] = /^(\w*)(.*)$/.exec(what);
  const e = document.createElement(tag || 'div');
  for (const m of rest.matchAll(/([.#])([\w-]+)/g)) m[1] === '.' ? e.classList.add(m[2]) : (e.id = m[2]);
  for (const [k, v] of Object.entries(about)) {
    if (k.startsWith('on')) e.addEventListener(k.slice(2), v);
    else if (k in e && typeof v !== 'string') e[k] = v;
    else if (v !== undefined && v !== null) e.setAttribute(k, v);
  }
  e.append(...inside.flat().filter((i) => i !== null && i !== undefined));
  return e;
}

// Tells everybody who listens.
export class Bell {
  constructor() { this.ears = new Map(); }
  on(what, f) {
    if (!this.ears.has(what)) this.ears.set(what, new Set());
    this.ears.get(what).add(f);
    return () => this.ears.get(what).delete(f);
  }
  ring(what, ...args) { for (const f of this.ears.get(what) || []) f(...args); }
}

// Writes numbers one after the other, smallest byte first.
export class Ink {
  constructor(size = 256) { this.v = new DataView(new ArrayBuffer(size)); this.n = 0; }
  room(n) {
    if (this.n + n <= this.v.byteLength) return;
    const b = new Uint8Array(Math.max(this.v.byteLength * 2, this.n + n));
    b.set(new Uint8Array(this.v.buffer, 0, this.n));
    this.v = new DataView(b.buffer);
  }
  u8(x) { this.room(1); this.v.setUint8(this.n, x); this.n += 1; return this; }
  i8(x) { this.room(1); this.v.setInt8(this.n, x); this.n += 1; return this; }
  u16(x) { this.room(2); this.v.setUint16(this.n, Math.round(x), true); this.n += 2; return this; }
  u32(x) { this.room(4); this.v.setUint32(this.n, x >>> 0, true); this.n += 4; return this; }
  i32(x) { this.room(4); this.v.setInt32(this.n, x | 0, true); this.n += 4; return this; }
  f32(x) { this.room(4); this.v.setFloat32(this.n, x, true); this.n += 4; return this; }
  f64(x) { this.room(8); this.v.setFloat64(this.n, x, true); this.n += 8; return this; }
  text(s) { const b = new TextEncoder().encode(s); this.u16(b.length); this.room(b.length); new Uint8Array(this.v.buffer).set(b, this.n); this.n += b.length; return this; }
  done() { return new Uint8Array(this.v.buffer.slice(0, this.n)); }
}

// What a finger or a mouse does with a button that lies over the desktop: it must not take the keyboard away from the
// typing box, a row of them can still be pushed along, and the tap never goes on to what lies below. `hold`: what it does
// when it is held, until the function that gives back is called.
export function onTap(e, f, hold) {
  let t = null, last = -1e9, holds = null, timer;
  const quiet = { passive: true };
  const end = () => { clearTimeout(timer); holds?.(); t = holds = null; e.classList.remove('down'); };
  const begin = (v) => {
    clearTimeout(timer);
    e.classList.add('down');
    if (hold) timer = setTimeout(() => { holds = hold(); }, 320);
    t = v;
  };
  e.addEventListener('touchstart', (v) => {
    v.stopPropagation();
    const p = v.touches.length === 1 && v.changedTouches[0];
    if (!p) end();
    else begin({ id: p.identifier, x: p.clientX, y: p.clientY });
  }, quiet);
  e.addEventListener('touchmove', (v) => {
    v.stopPropagation();
    if (holds) return;
    for (const p of v.changedTouches) if (t && p.identifier === t.id && Math.hypot(p.clientX - t.x, p.clientY - t.y) > 10) end();
  }, quiet);
  e.addEventListener('touchend', (v) => {
    v.stopPropagation();
    if (!t) return;
    const held = !!holds;
    end();
    if (v.cancelable) v.preventDefault();
    last = now();
    if (!held) f(v);
  }, { passive: false });
  e.addEventListener('touchcancel', end, quiet);
  e.addEventListener('pointerdown', (v) => {
    v.stopPropagation();
    if (v.pointerType === 'touch') return;
    v.preventDefault();
    if (hold) { begin({}); const up = () => { if (holds) last = now(); end(); removeEventListener('pointerup', up, true); }; addEventListener('pointerup', up, true); }
  });
  e.addEventListener('click', (v) => { v.stopPropagation(); if (now() - last > 500) f(v); });
  e.addEventListener('contextmenu', (v) => v.preventDefault());
  return e;
}

// Something that is held with one finger or the mouse: `begin(x, y)` gives what `move(x, y)` and `end(x, y, lost)` do.
export function onHold(e, begin) {
  let id = null, act = null;
  const stop = (v) => { v.stopPropagation(); if (v.cancelable) v.preventDefault(); };
  const mine = (v) => act && [...v.changedTouches].find((t) => t.identifier === id);
  e.addEventListener('touchstart', (v) => {
    stop(v);
    if (act) return;
    const t = v.changedTouches[0];
    id = t.identifier;
    act = begin(t.clientX, t.clientY, true);
  }, { passive: false });
  e.addEventListener('touchmove', (v) => { stop(v); const t = mine(v); if (t) act.move?.(t.clientX, t.clientY); }, { passive: false });
  const end = (x, y, lost) => { const a = act; act = id = null; a?.end?.(x, y, lost); };
  for (const k of ['touchend', 'touchcancel']) e.addEventListener(k, (v) => { stop(v); const t = mine(v); if (t) end(t.clientX, t.clientY, k === 'touchcancel'); }, { passive: false });
  e.addEventListener('pointerdown', (v) => {
    v.stopPropagation();
    if (v.pointerType === 'touch') return;
    v.preventDefault();
    if (act || v.button) return;
    try { e.setPointerCapture(v.pointerId); } catch { /* it is gone already */ }
    act = begin(v.clientX, v.clientY, false);
  });
  e.addEventListener('pointermove', (v) => { if (v.pointerType !== 'touch') { v.stopPropagation(); act?.move?.(v.clientX, v.clientY); } });
  for (const k of ['pointerup', 'pointercancel']) e.addEventListener(k, (v) => { if (v.pointerType !== 'touch') { v.stopPropagation(); end(v.clientX, v.clientY, k === 'pointercancel'); } });
  // (without a pointer: the keyboard of this device, or a voice)
  e.addEventListener('click', (v) => { v.stopPropagation(); if (v.detail === 0) begin(0, 0, false)?.end?.(0, 0, false); });
  e.addEventListener('contextmenu', (v) => v.preventDefault());
  return e;
}

// The little knock a phone can give.
let knock;
export function haptic() {
  if (navigator.vibrate) { navigator.vibrate(10); return; }
  if (!IOS) return;
  // (Safari has no word for it, but a switch that is turned knocks)
  if (!knock) {
    knock = make('label.knock', { 'aria-hidden': 'true' }, make('input', { type: 'checkbox', switch: '', tabindex: '-1' }));
    document.body.append(knock);
  }
  knock.click();
}

const UA = navigator.userAgent;
export const IOS = /iPhone|iPad|iPod/.test(UA) || (/Macintosh/.test(UA) && navigator.maxTouchPoints > 1);
export const MAC = /Macintosh/.test(UA) && !IOS;
export const TOUCH = matchMedia('(pointer: coarse)').matches || IOS;
export const APP = matchMedia('(display-mode: standalone), (display-mode: fullscreen)').matches || navigator.standalone === true;
export const CALM = matchMedia('(prefers-reduced-motion: reduce)');
// How this computer is called in the page's address (a number says nothing).
export const NAME = /^([\d[]|localhost$)/.test(location.hostname) ? 'Desktop' : location.hostname.split('.')[0];
