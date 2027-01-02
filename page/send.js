import { Ink, clamp, now } from './util.js';

// Hands, mouse and keys on their way to the desktop. Every packet says where the pointer is now and how far was scrolled
// altogether, and repeats the events nobody has confirmed yet: on a line that loses things, nothing is lost.

export const ACT = { down: 1, up: 2, text: 3, press: 4, release: 5, wheel: 6, fling: 7, stop: 8, allUp: 9 };
const clock = () => Math.round(now());
// A place as the other side wants it: in 65536 parts, rounded up, so that a whole unit of the desktop stays that one.
const part = (v) => Math.min(65535, Math.max(0, Math.ceil(v * 65536 - 1e-6)));

export class Sender {
  constructor(link) {
    this.link = link;
    this.n = 0;
    this.id = 0;
    this.open = [];
    this.at = [0.5, 0.5];
    this.scrolled = [0, 0];
    this.keys = new Set();
    link.on('done', (id) => { this.open = this.open.filter((e) => e.id > id); });
    // another connection, and nobody there knows what was before
    link.on('fresh', () => { this.n = this.id = 0; this.open = []; this.scrolled = [0, 0]; this.keys.clear(); this.moved = false; });
    // while a key is down the other side wants to hear that we are still here
    setInterval(() => { if (this.keys.size) this.go(); }, 50);
  }

  go() {
    if (!this.link.up) return;
    const w = this.link.way, loose = w.loose;
    const i = new Ink(64).u8(1).u32(++this.n).u32(clock()).u8((this.moved ? 1 : 0) | 2);
    if (this.moved) i.u16(part(this.at[0])).u16(part(this.at[1]));
    i.i32(this.scrolled[0] * 16).i32(this.scrolled[1] * 16);
    for (const e of this.open) { i.u32(e.id).u32(e.at).u8(e.kind); e.write?.(i); }
    (loose || w.send)(i.done());
    if (!loose) this.open = [];          // this line loses nothing
    else this.repeat();
  }

  // Said twice more a little later, in case the last packet got lost.
  repeat() {
    clearTimeout(this.later);
    const t = this.n;
    this.later = setTimeout(() => { if (this.n === t) { this.go(); this.n === t + 1 && clearTimeout(this.later); if (!this.twice) { this.twice = true; this.repeat(); } else this.twice = false; } }, 30);
  }

  event(kind, write) { this.open.push({ id: ++this.id, at: clock(), kind, write }); }

  // (x and y: of 1 in each direction)
  move(x, y) {
    this.at = [clamp(x, 0, 1), clamp(y, 0, 1)];
    this.moved = true;
    this.go();
  }

  button(b, down, x = this.at[0], y = this.at[1]) {
    this.at = [clamp(x, 0, 1), clamp(y, 0, 1)];
    this.moved = true;
    const [px, py] = this.at;
    this.event(down ? ACT.press : ACT.release, (i) => i.u8(b).u16(part(px)).u16(part(py)));
    this.go();
  }

  click(b = 0, x, y) { this.button(b, true, x, y); this.button(b, false, x, y); }

  scroll(x, y) { this.scrolled[0] += x; this.scrolled[1] += y; this.go(); }
  wheel(x, y) { this.event(ACT.wheel, (i) => i.i8(clamp(x, -100, 100)).i8(clamp(y, -100, 100))); this.go(); }
  fling(x, y) { this.event(ACT.fling, (i) => i.f32(x).f32(y)); this.go(); }
  halt() { this.event(ACT.stop); this.go(); }

  key(code, down) {
    if (down === this.keys.has(code)) return;
    down ? this.keys.add(code) : this.keys.delete(code);
    this.event(down ? ACT.down : ACT.up, (i) => i.u16(code));
    this.go();
  }

  text(s) { if (s) { this.event(ACT.text, (i) => i.text(s)); this.go(); } }
  allUp() { this.keys.clear(); this.event(ACT.allUp); this.go(); }
}
