import { Bell, Ink, now } from './util.js';
import { settings } from './settings.js';

// The connection: messages both ways, over whatever is quickest. It looks after itself: a dead line is noticed by its
// silence, and a new one is tried at once, and again until it works.

const PICTURE = 1, PING = 2, POINTER = 3, SOUND = 4, WORDS = 5, SHAPE = 6, FILM = 7, DONE = 8;
const FIRST = 1, LAST = 2, KEY = 4, STEP = 8;
// So long nothing may come (the other side says something at least every second), before we look for a new line.
const SILENT = 2600;
const text = new TextDecoder();
const letters = new TextEncoder();

export class Link extends Bell {
  constructor(codecs) {
    super();
    this.codecs = codecs;
    this.ways = [];              // open connections; the last one that welcomed us is the one in use
    this.way = null;
    this.wanted = false;
    this.tries = 0;
    this.trip = 0;
    this.questions = new Map();
    this.question = 0;
    this.stats = { bytes: 0, pictures: 0, since: now(), kind: '' };
    setInterval(() => this.watch(), 300);
    addEventListener('online', () => this.hurry());
    document.addEventListener('visibilitychange', () => { if (!document.hidden) this.hurry(); });
    addEventListener('pageshow', () => this.hurry());
  }

  get up() { return !!this.way; }

  start() {
    this.wanted = true;
    this.tries = 0;
    this.dial();
  }

  stop() {
    this.wanted = false;
    clearTimeout(this.again);
    for (const w of this.ways.splice(0)) this.hangUp(w);
    this.way = null;
    this.ring('state', 'off');
  }

  // Something changed for the better: try now, not when the pause is over.
  hurry() {
    if (!this.wanted) return;
    if (this.way && now() - this.way.heard > 1200) this.way.doubt = now();
    if (!this.way && !this.ways.some((w) => now() - w.began < 1500)) { this.tries = 0; this.dial(); }
  }

  dial() {
    clearTimeout(this.again);
    if (!this.wanted) return;
    const w = { began: now(), heard: now(), kind: 'ws', early: new Map(), next: 0, total: 0, hello: false };
    w.ws = new WebSocket(`${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}/talk`);
    w.ws.binaryType = 'arraybuffer';
    w.ws.onopen = () => this.greet(w);
    w.ws.onmessage = (e) => this.hear(w, e.data);
    w.ws.onclose = () => this.lost(w);
    w.send = (data) => { if (w.ws.readyState === 1) w.ws.send(data); };
    w.close = () => w.ws.close();
    this.ways.push(w);
    if (!this.way) this.ring('state', this.tries || this.was ? 'again' : 'first');
  }

  greet(w) {
    w.hello = true;
    w.send(this.words({ do: 'hello', codecs: this.codecs(), rate: settings.get('rate') || undefined }));
  }

  words(o) {
    const t = letters.encode(JSON.stringify(o)), b = new Uint8Array(t.length + 1);
    b[0] = WORDS;
    b.set(t, 1);
    return b;
  }

  hangUp(w) {
    w.gone = true;
    try { w.close(); } catch { /* it is closed */ }
  }

  lost(w) {
    const known = !w.gone;
    w.gone = true;
    this.ways = this.ways.filter((o) => o !== w);
    if (!known) return;
    if (w === this.way) {
      this.way = null;
      this.was = true;
      this.tries = 0;
      for (const [, q] of this.questions) q.no(new Error('the connection was lost'));
      this.questions.clear();
      this.ring('state', 'again');
    }
    if (this.way || !this.wanted) return;
    this.tries++;
    this.stillSignedIn();
    clearTimeout(this.again);
    this.again = setTimeout(() => this.dial(), Math.min(2000, 60 * 2 ** this.tries));
  }

  // Refused, or only out of reach? Only the first needs the password again.
  async stillSignedIn() {
    if (this.asking) return;
    this.asking = true;
    try {
      const r = await fetch('/session', { cache: 'no-store', signal: AbortSignal.timeout(5000) });
      if (r.status === 401) this.ring('state', 'login');
    } catch { /* out of reach */ } finally { this.asking = false; }
  }

  watch() {
    if (!this.wanted || document.hidden) return;
    const t = now();
    // a hidden page hears nothing: give it a moment after it woke up
    if (t - (this.looked || t) > 1500) { for (const w of this.ways) w.heard = Math.max(w.heard, t - SILENT + 900); }
    this.looked = t;
    for (const w of this.ways) {
      if (w !== this.way && t - w.began > 6000) { this.hangUp(w); this.lostQuietly(w); }
    }
    const silent = !this.way || t - this.way.heard > SILENT;
    if (this.way && silent !== !!this.silent) { this.silent = silent; this.ring('state', silent ? 'again' : 'on'); }
    // the old one may still come back; the first of the two that speaks wins
    if (silent && !this.ways.some((w) => w !== this.way && t - w.began < 2500)) this.dial();
  }

  lostQuietly(w) { this.ways = this.ways.filter((o) => o !== w); }

  hear(w, data) {
    if (w.gone) return;
    const t = now();
    w.heard = t;
    const v = new DataView(data), kind = v.getUint8(0);
    switch (kind) {
      case PICTURE: case FILM: this.inOrder(w, v.getUint32(kind === PICTURE ? 2 : 1, true), v, t); break;
      case PING: {
        const b = new Uint8Array(5);
        b.set(new Uint8Array(data, 1, 4), 1);
        b[0] = 2;
        w.send(b);
        this.trip = v.getUint16(5, true) / 10;
        break;
      }
      case POINTER: this.ring('pointer', v.getUint16(1, true) / 65535, v.getUint16(3, true) / 65535, v.getUint8(5)); break;
      case SOUND: this.ring('sound', v); break;
      case SHAPE: this.ring('shape', v); break;
      case DONE: this.ring('done', v.getUint32(1, true)); break;
      case WORDS: this.heed(w, JSON.parse(text.decode(new Uint8Array(data, 1)))); break;
    }
  }

  heed(w, m) {
    if (m.k === 'welcome') {
      // this one works: whatever was there before is not needed any more
      for (const o of this.ways) if (o !== w) this.hangUp(o);
      this.ways = [w];
      this.way = w;
      this.silent = false;
      this.tries = 0;
      this.id = m.id;
      this.ring('fresh');
      this.ring('state', 'on');
    }
    if (m.k === 'bye') { this.stop(); this.ring('state', 'login'); return; }
    if (m.re !== undefined && this.questions.has(m.re)) {
      const q = this.questions.get(m.re);
      this.questions.delete(m.re);
      m.no ? q.no(new Error(m.no)) : q.yes(m);
    }
    this.ring(m.k, m);
  }

  // Pictures build on each other. While we change from one connection to another they may come mixed up.
  inOrder(w, number, v, t) {
    if (number !== w.next) { w.early.set(number, [v, t]); return; }
    for (let next = [v, t]; next; next = w.early.get(w.next)) {
      w.early.delete(w.next);
      w.next = (w.next + 1) >>> 0;
      this.piece(w, ...next);
    }
  }

  piece(w, v, t) {
    if (v.getUint8(0) === FILM) {
      this.ring('film', JSON.parse(text.decode(new Uint8Array(v.buffer, v.byteOffset + 5))));
      return;
    }
    const flags = v.getUint8(1);
    let at = 6;
    if (flags & FIRST) {
      w.now = { film: v.getUint8(6), q: v.getUint8(7), mark: v.getUint32(8, true), made: v.getUint32(12, true) / 10, looked: v.getUint8(16) / 10,
        took: v.getUint8(17) / 4, size: v.getUint32(18, true), key: !!(flags & KEY), step: !!(flags & STEP), got: 0, began: t, first: 0, pieces: 0 };
      w.now.data = new Uint8Array(w.now.size);
      at = 22;
    }
    const p = w.now;
    if (!p) return;
    const part = new Uint8Array(v.buffer, v.byteOffset + at);
    p.data.set(part, p.got);
    p.got += part.length;
    if (!p.pieces++) p.first = part.length;
    w.total += part.length;
    this.stats.bytes += part.length;
    if (flags & LAST) {
      p.there = t;
      w.now = null;
      this.stats.pictures++;
      this.ring('picture', p);
      this.arrived(w, p, t);
    } else if (p.pieces % 8 === 0) this.arrived(w, p, t);
  }

  arrived(w, p, t) {
    w.last = p;
    w.send(new Ink(20).u8(3).f64(w.total).u32(p.got - p.first).f32(t - p.began).u8(Math.min(255, this.behind ? this.behind() : 0)).done());
  }

  // The device has caught up with the pictures that waited.
  caughtUp() {
    const w = this.way;
    if (w?.last) w.send(new Ink(20).u8(3).f64(w.total).u32(0).f32(0).u8(0).done());
  }

  send(data) { this.way?.send(data); }

  say(o) { this.send(this.words(o)); }

  // Asks for something and waits for the answer.
  ask(o, ms = 8000) {
    return new Promise((yes, no) => {
      if (!this.way) { no(new Error('not connected')); return; }
      const id = ++this.question;
      const end = setTimeout(() => { this.questions.delete(id); no(new Error('no answer')); }, ms);
      const then = (f) => (x) => { clearTimeout(end); f(x); };
      this.questions.set(id, { yes: then(yes), no: then(no) });
      this.say({ ...o, id });
    });
  }
}
