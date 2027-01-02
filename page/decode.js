import { Bell, now } from './util.js';

// Makes pictures of what arrives. The browser's own video chip does the work (WebCodecs). Where that can't be, plain
// pictures come instead, one for every place that changed, and are put together here.

const KINDS = ['avc1.640034'], STILLS = 'jpeg';
// A browser that fails at the video so often in a quarter of a minute gets plain pictures.
const ENOUGH = 4;

export class Film extends Bell {
  constructor() {
    super();
    this.waiting = new Map();
    this.n = 0;
    this.broke = [];
    this.kinds = self.VideoDecoder ? [...KINDS, STILLS] : [STILLS];
    // (most can. We don't wait for the answer)
    self.VideoDecoder?.isConfigSupported({ codec: KINDS[0], codedWidth: 3840, codedHeight: 2160 }).then((a) => { if (!a.supported) this.plainly(); }, () => this.plainly());
  }

  // No video for this browser.
  plainly() {
    if (this.kinds.length === 1) return;
    this.kinds = [STILLS];
    this.ring('kinds', this.kinds);
  }

  get behind() { return this.waiting.size; }

  // A new film begins: of another size, monitor or kind.
  film(about) {
    this.about = about;
    this.end();
    this.fresh = true;
    this.ring('film', about);
  }

  end() {
    if (this.decoder && this.decoder.state !== 'closed') this.decoder.close();
    this.decoder = null;
    this.sheet = null;
    this.waiting.clear();
  }

  begin() {
    const me = this.decoder = new VideoDecoder({
      output: (frame) => {
        if (me !== this.decoder) { frame.close(); return; }
        const p = this.waiting.get(frame.timestamp) || {};
        // (whatever was before it and never came out won't come any more)
        for (const t of this.waiting.keys()) if (t <= frame.timestamp) this.waiting.delete(t);
        p.ready = now();
        this.ring('frame', frame, p);
      },
      error: (e) => { if (me === this.decoder) this.trouble(e); },
    });
    me.configure({ codec: this.about.codec, codedWidth: this.about.w, codedHeight: this.about.h, optimizeForLatency: true });
  }

  trouble(e) {
    this.end();
    this.fresh = true;
    this.broke = this.broke.filter((t) => now() - t < 15000).concat(now());
    this.ring('trouble', e, this.broke.length);
    if (this.broke.length >= ENOUGH) this.plainly();
  }

  // Plain pictures: how many, then place and length of each, then they themselves. They are unpacked side by side, and put
  // in their places one packet after the other.
  plain(p) {
    const sheet = this.sheet ||= Object.assign(document.createElement('canvas'), { width: this.about.w, height: this.about.h });
    const v = new DataView(p.data.buffer, p.data.byteOffset, p.data.byteLength), n = v.getUint16(0, true), id = ++this.n;
    const all = [];
    for (let i = 0, at = 2 + 8 * n; i < n; i++) {
      const x = v.getUint16(2 + 8 * i, true), y = v.getUint16(4 + 8 * i, true), size = v.getUint32(6 + 8 * i, true);
      all.push(createImageBitmap(new Blob([p.data.subarray(at, at + size)], { type: 'image/jpeg' })).then((image) => ({ image, x, y })));
      at += size;
    }
    this.waiting.set(id, p);
    p.sent = now();
    p.data = null;
    const before = this.turn, done = Promise.all(all);
    done.catch(() => {});                        // (looked at in its turn)
    this.turn = (async () => {
      await before;
      try {
        for (const { image, x, y } of await done) {
          if (sheet === this.sheet) sheet.getContext('2d', { alpha: false }).drawImage(image, x, y);
          image.close();
        }
        if (sheet !== this.sheet) return;
        this.waiting.delete(id);
        p.ready = now();
        this.ring('frame', sheet, p);
      } catch (e) { if (sheet === this.sheet) this.trouble(e); }
    })();
  }

  picture(p) {
    if (!this.about || p.film !== this.about.film) return;
    if (this.fresh && !p.key) return;              // nothing to build on
    this.fresh = false;
    if (this.about.codec === STILLS) { this.plain(p); return; }
    try {
      if (!this.decoder) this.begin();
      const timestamp = ++this.n * 1000;
      this.waiting.set(timestamp, p);
      p.sent = now();
      this.decoder.decode(new EncodedVideoChunk({ type: p.key ? 'key' : 'delta', timestamp, data: p.data }));
      p.data = null;
    } catch (e) { this.trouble(e); }
  }
}
