import { Bell, now } from './util.js';

// Makes pictures of what arrives. The browser's own video chip does the work (WebCodecs).

const KINDS = ['avc1.640034'];

export class Film extends Bell {
  constructor() {
    super();
    this.waiting = new Map();
    this.n = 0;
    this.broke = [];
  }

  static kinds() { return KINDS; }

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
  }

  picture(p) {
    if (!this.about || p.film !== this.about.film) return;
    if (this.fresh && !p.key) return;              // nothing to build on
    this.fresh = false;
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
