// The sound's part that runs beside everything else: a small store that is played evenly, however unevenly things arrive.
// It finds out by itself how small the store can be on this line: as much as was missing at the worst, and never more.

const RATE = 48000, MS = RATE / 1000;
const ROOM = RATE * 2;
// The least that should lie there at the worst moment: to begin with, and between what it may become.
const USUAL = 25 * MS, LOW = 8 * MS, HIGH = 200 * MS;
// More than this too much is cut out at once, not caught up with little by little.
const FAR = 140 * MS;
const SOFT = 120;             // so many steps it takes to fade in or out

class Player extends AudioWorkletProcessor {
  constructor() {
    super();
    this.l = new Float32Array(ROOM);
    this.r = new Float32Array(ROOM);
    this.margin = USUAL;
    this.missed = this.cut = this.ticks = 0;
    this.empty();
    this.port.onmessage = ({ data: d }) => {
      if (d.l) this.add(d.l, d.r);
      else if (d.quiet) this.quiet = true;
      else if (d.empty) this.empty();
    };
  }

  empty() {
    this.put = 0;              // so much was put in since the beginning, and so much taken out
    this.got = 0;
    this.playing = false;
    this.quiet = true;         // nothing is expected
    this.loud = 0;
    this.speed = 1;
    this.least = Infinity;
    this.calm = this.seen = 0;
  }

  add(l, r) {
    for (let i = 0; i < l.length; i++) { const at = (this.put + i) % ROOM; this.l[at] = l[i]; this.r[at] = r[i]; }
    this.put += l.length;
    this.quiet = false;
    // it came in one heap after a hole: what is too much goes, so the sound never stays behind the picture
    if (this.put - this.got > this.margin + FAR + l.length) {
      const to = this.put - this.margin - l.length;
      this.cut += to - this.got;
      this.old = { at: this.got, left: 2 * SOFT };
      this.got = to;
      this.least = Infinity;
    }
  }

  // Between four neighbours: what is a little too fast or too slow sounds as good as what is not.
  at(a, x) {
    const i = Math.floor(x), f = x - i, n = (k) => a[(i + k + ROOM) % ROOM];
    if (f < 1e-6) return n(0);
    const p = n(-1), q = n(0), s = n(1), t = n(2);
    return q + 0.5 * f * (s - p + f * (2 * p - 5 * q + 4 * s - t + f * (3 * (q - s) + t - p)));
  }

  process(_, [[l, r = l]]) {
    const n = l.length, step = (RATE / sampleRate) * this.speed;
    const there = () => this.put - this.got;
    if (!this.playing) {
      if (there() > 0 && (this.quiet || there() >= this.margin + 20 * MS)) { this.playing = true; this.loud = 0; this.least = Infinity; }
      else { l.fill(0); r.fill(0); this.tell(n); return true; }
    }
    for (let i = 0; i < n; i++) {
      const left = there();
      if (left < 3) {
        l.fill(0, i);
        r.fill(0, i);
        this.playing = false;
        this.got = this.put;
        // (that it ends where it gets quiet is as it should be)
        if (!this.quiet) { this.missed++; this.margin = Math.min(HIGH, this.margin + 15 * MS); this.calm = 0; }
        break;
      }
      this.loud = left < SOFT ? Math.min(this.loud, left / SOFT) : Math.min(1, this.loud + 1 / SOFT);
      let a = this.at(this.l, this.got), b = this.at(this.r, this.got);
      if (this.old) {
        const o = this.old, k = o.left / (2 * SOFT);
        a = a * (1 - k) + this.at(this.l, o.at) * k;
        b = b * (1 - k) + this.at(this.r, o.at) * k;
        o.at += step;
        if (--o.left <= 0) this.old = null;
      }
      l[i] = a * this.loud;
      r[i] = b * this.loud;
      this.got += step;
    }
    if (!this.quiet) this.least = Math.min(this.least, there());
    this.steer(n);
    this.tell(n);
    return true;
  }

  // Twice a second: was there more in store than needed, or less? Then a little faster or slower, by at most one percent.
  steer(n) {
    this.seen += n;
    if (this.seen < sampleRate / 2) return;
    this.seen = 0;
    if (this.least === Infinity) return;
    const off = (this.least - this.margin) / MS;
    this.speed = Math.abs(off) < 4 ? 1 : 1 + Math.max(-0.006, Math.min(0.01, off * 0.0002));
    this.least = Infinity;
    if (++this.calm >= 20 && this.margin > LOW) { this.calm = 0; this.margin -= 3 * MS; }
  }

  tell(n) {
    this.ticks += n;
    if (this.ticks < sampleRate) return;
    this.ticks = 0;
    this.port.postMessage({ store: Math.round((this.put - this.got) / MS), margin: Math.round(this.margin / MS), missed: this.missed, cut: Math.round(this.cut / MS), playing: this.playing });
  }
}
registerProcessor('desktop-sound', Player);
