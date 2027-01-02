import { Bell, Ink, now } from './util.js';
import { settings } from './settings.js';

// The connection: messages both ways, over whatever is quickest. It looks after itself: a dead line is noticed by its
// silence, and a new one is tried at once, and again until it works.
//
// It always begins as a WebSocket, which works everywhere. If the browser and the computer can also talk directly
// (WebTransport), the same conversation moves over to that as soon as it works.

const PICTURE = 1, PING = 2, POINTER = 3, SOUND = 4, WORDS = 5, SHAPE = 6, FILM = 7, DONE = 8;
const FIRST = 1, LAST = 2, WHOLE = 4, STEP = 8;
// So long nothing may come (the other side says something at least every second), before we look for a new line.
const SILENT = 2600;
// A direct line that broke so often in so many milliseconds is left alone for a while.
const BROKEN = 2, WITHIN = 120000;
const reader = new TextDecoder();
const letters = new TextEncoder();

export class Link extends Bell {
  constructor(codecs) {
    super();
    this.codecs = codecs;
    this.ways = [];              // open connections
    this.way = null;             // the one in use
    this.wanted = false;
    this.tries = 0;
    this.trip = 0;
    this.rate = 0;
    this.broke = [];
    this.questions = new Map();
    this.question = 0;
    this.stats = { bytes: 0, pictures: 0, since: now() };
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
    if (!this.wanted || this.way) return;
    if (!this.ways.some((w) => now() - w.began < 1500)) { this.tries = 0; this.dial(); }
  }

  // The line may have died while nobody looked. `surely`: most likely it has, so a new one is tried at once; whichever
  // works is used.
  doubt(surely) {
    if (!this.wanted || !this.way) { this.hurry(); return; }
    for (const w of this.ways) w.heard = now() - SILENT + (surely ? -1 : 350);
    this.looked = now();
    if (surely) this.watch();
  }

  dial() {
    clearTimeout(this.again);
    if (!this.wanted) return;
    // (`talk` is the conversation: what it counts goes on when it moves to another line)
    const w = { kind: 'web', began: now(), heard: now(), talk: { next: 0, early: new Map(), total: 0 } };
    const ws = new WebSocket(`${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}/talk`);
    ws.binaryType = 'arraybuffer';
    ws.onopen = () => w.send(this.words({ do: 'hello', codecs: this.codecs(), rate: settings.get('rate') || undefined, saver: settings.get('saver') || undefined }));
    ws.onmessage = (e) => this.hear(w, new DataView(e.data));
    ws.onclose = () => this.lost(w);
    w.send = (data) => { if (ws.readyState === 1) ws.send(data); };
    w.close = () => ws.close();
    this.ways.push(w);
    if (!this.way) this.ring('state', this.tries || this.was ? 'again' : 'first');
  }

  // Tries the direct line for the conversation that goes over `old`. Nobody notices if there is none.
  async direct(old, { name, port, hash, ticket }) {
    const t0 = now();
    this.broke = this.broke.filter((t) => t0 - t < WITHIN);
    if (!self.WebTransport || settings.get('direct') === false || this.broke.length >= BROKEN || !(hash || location.hostname === name)) return;
    const w = { kind: 'direct', began: t0, heard: t0, talk: old.talk, held: [] };
    let line;
    try {
      line = new WebTransport(`https://${location.hostname}:${port}/talk?talk=${old.id}&ticket=${ticket}`, {
        requireUnreliable: true, congestionControl: 'low-latency',
        ...(hash ? { serverCertificateHashes: [{ algorithm: 'sha-256', value: Uint8Array.from(atob(hash), (c) => c.charCodeAt(0)) }] } : {}),
      });
      const end = () => { if (w.used && !w.gone) this.broke.push(now()); this.lost(w); };
      line.closed.then(end, end);
      w.close = () => line.close();
      const slow = setTimeout(() => this.hangUp(w), 6000);
      await line.ready;
      const both = await line.createBidirectionalStream();
      clearTimeout(slow);
      if (old.gone || old !== this.way) { this.hangUp(w); return; }
      const sure = both.writable.getWriter(), loose = (line.datagrams.createWritable?.() ?? line.datagrams.writable).getWriter();
      const no = () => {};                       // (that it is closed we hear from `closed`)
      w.send = (m) => {
        const b = new Uint8Array(m.length + 4);
        new DataView(b.buffer).setUint32(0, m.length, true);
        b.set(m, 4);
        sure.write(b).catch(no);
      };
      w.loose = (m) => { loose.write(m).catch(no); };
      this.ways.push(w);
      // With the first word the other side moves over, and says so on the old line.
      w.send(this.count(w));
      this.read(w, both.readable);
      this.readLoose(w, line.datagrams.readable.getReader());
      const streams = line.incomingUnidirectionalStreams.getReader();
      const { value: pictures } = await streams.read();
      if (pictures) this.read(w, pictures);
    } catch { this.hangUp(w); this.lostQuietly(w); }
  }

  // A stream of messages, each with its length in front.
  async read(w, stream) {
    const r = stream.getReader();
    let rest = null;
    try {
      for (;;) {
        const { value, done } = await r.read();
        if (done || w.gone) return;
        let b = value;
        if (rest) { b = new Uint8Array(rest.length + value.length); b.set(rest); b.set(value, rest.length); }
        let at = 0;
        while (b.length - at >= 4) {
          const n = new DataView(b.buffer, b.byteOffset + at, 4).getUint32(0, true);
          if (b.length - at < 4 + n) break;
          this.hear(w, new DataView(b.buffer, b.byteOffset + at + 4, n));
          at += 4 + n;
        }
        rest = at < b.length ? b.subarray(at) : null;
      }
    } catch { /* (that it is closed we hear from `closed`) */ }
  }

  async readLoose(w, r) {
    try {
      for (;;) {
        const { value, done } = await r.read();
        if (done || w.gone) return;
        this.hear(w, new DataView(value.buffer, value.byteOffset, value.length));
      }
    } catch { /* the same */ }
  }

  // The conversation has moved to this line.
  moved(w) {
    const old = this.way;
    w.used = true;
    w.id = old.id;
    this.way = w;
    // What was said on the old one comes before what is said here: wait for its last word, but not for ever.
    setTimeout(() => this.release(w), 1000);
    setTimeout(() => { if (!old.gone) { this.hangUp(old); this.lostQuietly(old); } }, 3000);
    this.ring('state', 'on');
  }

  release(w) {
    const held = w.held;
    w.held = null;
    for (const v of held || []) this.hear(w, v);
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

  lostQuietly(w) { this.ways = this.ways.filter((o) => o !== w); }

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

  // One message. (It may lie in the middle of a larger piece of memory.)
  hear(w, v) {
    if (w.gone) return;
    const t = now(), kind = v.getUint8(0);
    w.heard = t;
    if (w.kind === 'direct' && this.way !== w && this.way?.talk === w.talk) this.moved(w);
    if (w.held && (kind === POINTER || kind === WORDS || kind === SHAPE)) { w.held.push(v); return; }
    switch (kind) {
      case PICTURE: case FILM: this.inOrder(w, v.getUint32(kind === PICTURE ? 2 : 1, true), v, t); break;
      case PING:
        // (with what is there altogether, should the message about that have got lost)
        (w.loose || w.send)(new Ink(13).u8(2).u32(v.getUint32(1, true)).f64(w.talk.total).done());
        this.trip = v.getUint16(5, true) / 10;
        this.rate = v.getUint16(7, true) * 10;       // bytes a millisecond
        // (the next time it begins with what this line carried)
        if (t - (this.noted || this.stats.since) > 20000) { this.noted = t; settings.set('rate', this.rate); }
        break;
      case POINTER: this.ring('pointer', v.getUint16(1, true) / 65535, v.getUint16(3, true) / 65535, v.getUint8(5)); break;
      case SOUND: this.ring('heard', v); break;
      case SHAPE: this.ring('shape', v); break;
      case DONE: this.ring('done', v.getUint32(1, true)); break;
      case WORDS: this.heed(w, JSON.parse(reader.decode(new Uint8Array(v.buffer, v.byteOffset + 1, v.byteLength - 1)))); break;
    }
  }

  heed(w, m) {
    switch (m.k) {
      case 'welcome':
        // this one works: whatever was there before is not needed any more
        for (const o of this.ways) if (o !== w) this.hangUp(o);
        this.ways = [w];
        this.way = w;
        this.silent = false;
        this.tries = 0;
        this.id = w.id = m.id;
        this.ring('fresh');
        this.ring('state', 'on');
        if (m.second) this.direct(w, m.second);
        break;
      case 'over': {
        const other = this.ways.find((o) => o !== w && o.talk === w.talk);
        if (other && this.way === w) this.moved(other);
        this.hangUp(w);
        this.lostQuietly(w);
        if (other) this.release(other);
        return;
      }
      case 'bye':
        this.stop();
        this.ring('state', 'login');
        return;
    }
    if (m.re !== undefined && this.questions.has(m.re)) {
      const q = this.questions.get(m.re);
      this.questions.delete(m.re);
      m.no ? q.no(new Error(m.no)) : q.yes(m);
    }
    this.ring(m.k, m);
  }

  // Pictures build on each other. While we change from one line to another they may come mixed up.
  inOrder(w, number, v, t) {
    const k = w.talk;
    if (number !== k.next) { k.early.set(number, [v, t]); return; }
    for (let next = [v, t]; next; next = k.early.get(k.next)) {
      k.early.delete(k.next);
      k.next = (k.next + 1) >>> 0;
      this.piece(k, ...next);
    }
  }

  piece(k, v, t) {
    if (v.getUint8(0) === FILM) {
      this.ring('film', JSON.parse(reader.decode(new Uint8Array(v.buffer, v.byteOffset + 5, v.byteLength - 5))));
      return;
    }
    const flags = v.getUint8(1);
    let at = 6;
    if (flags & FIRST) {
      k.now = { film: v.getUint8(6), q: v.getUint8(7), mark: v.getUint32(8, true), made: v.getUint32(12, true) / 10, looked: v.getUint8(16) / 10,
        took: v.getUint8(17) / 4, size: v.getUint32(18, true), key: !!(flags & WHOLE), step: !!(flags & STEP), got: 0, began: t, first: 0, pieces: 0 };
      k.now.data = new Uint8Array(k.now.size);
      at = 22;
    }
    const p = k.now;
    if (!p) return;
    const part = new Uint8Array(v.buffer, v.byteOffset + at, v.byteLength - at);
    p.data.set(part, p.got);
    p.got += part.length;
    if (!p.pieces++) p.first = part.length;
    k.total += part.length;
    this.stats.bytes += part.length;
    if (flags & LAST) {
      p.there = t;
      k.now = null;
      this.stats.pictures++;
      this.ring('picture', p);
      this.arrived(p.got - p.first, t - p.began);
    } else if (p.pieces % 8 === 0) this.arrived(p.got - p.first, t - p.began);
  }

  // How much of the pictures is there, and how long the last one took from its first piece on.
  count(w, rest = 0, took = 0) {
    return new Ink(20).u8(3).f64(w.talk.total).u32(rest).f32(took).u8(Math.min(255, this.behind?.() ?? 0)).done();
  }

  arrived(rest, took) {
    const w = this.way;
    if (w) (w.loose || w.send)(this.count(w, rest, took));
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
