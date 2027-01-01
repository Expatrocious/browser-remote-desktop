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

const UA = navigator.userAgent;
export const IOS = /iPhone|iPad|iPod/.test(UA) || (/Macintosh/.test(UA) && navigator.maxTouchPoints > 1);
export const MAC = /Macintosh/.test(UA) && !IOS;
export const TOUCH = matchMedia('(pointer: coarse)').matches || IOS;
export const APP = matchMedia('(display-mode: standalone), (display-mode: fullscreen)').matches || navigator.standalone === true;
export const CALM = matchMedia('(prefers-reduced-motion: reduce)');
