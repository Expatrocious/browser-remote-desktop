import { Bell, now } from './util.js';

// The desktop's sound, a few hundredths of a second after the picture.
//
// Browsers let a page make sound only after a tap, and an iPhone takes it away again for calls, other apps and the app
// switcher; then only another tap brings it back. So every tap does, and nothing waits for a permission for ever.

const OPUS = { codec: 'opus', sampleRate: 48000, numberOfChannels: 2 };
const PLAIN = 1, QUIET = 2, TWICE = 4;
const PACKET = 20000;

export class Sound extends Bell {
  constructor(rd) {
    super();
    this.rd = rd;
    this.plays = this.starting = this.needsTap = false;
    this.about = { store: 0, margin: 0, missed: 0 };
    this.healed = this.notes = 0;
    const { link, settings } = rd;
    settings.on('sound', (on) => (on ? this.start() : this.stop()));
    settings.on('volume', (v) => { if (this.gain) this.gain.gain.value = +v; });
    link.on('fresh', () => { if (this.wanted) this.plays ? this.order() : this.start(); });
    link.on('heard', (v) => this.hear(v));
    link.on('sound', (m) => { this.trouble = m.no; this.changed(); });
    for (const t of ['touchend', 'pointerup', 'keydown']) document.addEventListener(t, () => this.tapped(), true);
    document.addEventListener('visibilitychange', () => {
      if (document.hidden || !this.plays) return;
      this.clock = -1;
      this.heard = this.fed = now();          // (nothing was looked after while it was hidden)
      this.wake();
    });
    setInterval(() => this.look(), 1000);
  }

  get wanted() { return !!this.rd.settings.get('sound'); }
  changed() { this.ring('change'); }

  // What the menu says about it.
  get words() {
    if (!this.wanted) return 'Off';
    if (this.trouble) return this.trouble;
    if (this.needsTap || !this.plays) return 'Starts with your next tap';
    return 'Playing';
  }

  async start() {
    if (this.plays || this.starting || !this.rd.link.up) return;
    this.starting = true;
    try {
      // (an iPhone's silent switch is for ringing, not for this)
      if (navigator.audioSession) navigator.audioSession.type = 'playback';
      if (!this.air || this.air.state === 'closed') {
        this.air = new AudioContext({ sampleRate: 48000, latencyHint: 'interactive' });
        this.air.onstatechange = () => this.turned();
        this.air.resume().catch(() => {});                // still within the tap: that is what allows it
        await this.air.audioWorklet.addModule('/worklet.js');
        this.player = new AudioWorkletNode(this.air, 'desktop-sound', { numberOfInputs: 0, outputChannelCount: [2] });
        this.player.port.onmessage = (e) => { this.about = e.data; };
        this.gain = this.air.createGain();
        this.gain.gain.value = +this.rd.settings.get('volume');
        this.player.connect(this.gain).connect(this.air.destination);
      }
      if (!await this.resumed(1500)) { this.needsTap = true; return; }
      if (!this.wanted) return;
      if (this.plain === undefined) this.plain = !(self.AudioDecoder && (await AudioDecoder.isConfigSupported(OPUS).catch(() => null))?.supported);
      this.needsTap = false;
      this.plays = true;
      this.clock = -1;
      this.order();
    } catch (e) {
      this.failed = now();
      this.trouble = 'This browser could not start the sound';
      this.note(`could not start: ${e.message}`);
    } finally {
      this.starting = false;
      this.changed();
    }
  }

  stop() {
    this.plays = this.needsTap = false;
    this.trouble = null;
    this.endDecoder();
    this.player?.port.postMessage({ empty: true });
    if (this.rd.link.up) this.rd.link.say({ do: 'sound', on: false });
    this.air?.suspend().catch(() => {});
    this.changed();
  }

  // Asks the desktop for its sound, from now on.
  order() {
    this.endDecoder();
    this.player.port.postMessage({ empty: true });
    this.last = null;
    this.quiet = true;
    this.heard = this.fed = now();
    this.rd.link.say({ do: 'sound', on: true, plain: this.plain });
  }

  resumed(ms) {
    const a = this.air;
    if (a.state === 'running') return true;
    return new Promise((yes) => {
      const done = () => yes(a.state === 'running');
      setTimeout(done, ms);
      a.resume().then(done, done);
    });
  }

  // ---- what arrives ----
  hear(v) {
    if (!this.plays) return;
    const flags = v.getUint8(1), n = v.getUint32(2, true), lost = this.last === null ? 0 : n - this.last - 1;
    this.heard = now();
    if (lost < 0) return;                       // overtaken by the one after it, which brought it along
    this.last = n;
    let at = 6, before = null;
    if (flags & TWICE) { const long = v.getUint16(6, true); before = long && new Uint8Array(v.buffer, v.byteOffset + 8, long); at = 8 + long; }
    if (flags & QUIET) { this.quiet = true; this.hush(); return; }
    this.quiet = false;
    const data = new Uint8Array(v.buffer, v.byteOffset + at, v.byteLength - at);
    if (flags & PLAIN) { this.feedPlain(data); return; }
    if (lost && before) this.decode(before);
    this.decode(data);
  }

  decode(data) {
    try {
      if (!this.decoder) this.beginDecoder();
      if (this.decoder.decodeQueueSize > 25) return;             // better a hole than to fall behind for good
      this.decoder.decode(new EncodedAudioChunk({ type: 'key', timestamp: this.sent++ * PACKET, duration: PACKET, data }));
    } catch (e) { this.badDecoder(e); }
  }

  beginDecoder() {
    this.sent = this.came = 0;
    const me = this.decoder = new AudioDecoder({
      output: (a) => {
        if (me === this.decoder) {
          const n = a.numberOfFrames, l = new Float32Array(n), r = new Float32Array(n);
          a.copyTo(l, { planeIndex: 0, format: 'f32-planar' });
          a.copyTo(r, { planeIndex: a.numberOfChannels > 1 ? 1 : 0, format: 'f32-planar' });
          this.came++;
          this.feed(l, r);
          if (this.quiet) this.hush();
        }
        a.close();
      },
      error: (e) => { if (me === this.decoder) this.badDecoder(e); },
    });
    me.configure(OPUS);
  }

  endDecoder() {
    if (this.decoder && this.decoder.state !== 'closed') this.decoder.close();
    this.decoder = null;
    this.sent = this.came = 0;
  }

  badDecoder(e) {
    this.note(`decoder: ${e.message}`);
    this.plain = true;
    this.order();
  }

  feedPlain(data) {
    const n = data.length >> 2, v = new DataView(data.buffer, data.byteOffset, data.length), l = new Float32Array(n), r = new Float32Array(n);
    for (let i = 0; i < n; i++) { l[i] = v.getInt16(i * 4, true) / 32768; r[i] = v.getInt16(i * 4 + 2, true) / 32768; }
    this.feed(l, r);
  }

  feed(l, r) {
    this.fed = now();
    this.player.port.postMessage({ l, r }, [l.buffer, r.buffer]);
  }

  // It is quiet over there: that the store runs dry now is no fault. (Once everything before it has been played.)
  hush() { if (this.sent === this.came) this.player.port.postMessage({ quiet: true }); }

  // ---- and what goes wrong ----
  tapped() {
    if (!this.wanted) return;
    if (this.air && !['running', 'closed'].includes(this.air.state)) this.air.resume().catch(() => {});
    if (!this.plays && !this.starting && now() - (this.failed || -1e9) > 10000) this.start();
  }

  turned() {
    if (this.air.state === 'running') {
      this.needsTap = false;
      if (this.wanted && !this.plays) this.start();
    } else if (this.plays && !document.hidden) this.wake();
    this.changed();
  }

  async wake() {
    const a = this.air;
    if (!a || await this.resumed(800) || a !== this.air || !this.plays || a.state === 'running') return;
    this.askForTap();
  }

  askForTap() {
    if (!this.needsTap) this.note('needs a tap');
    this.needsTap = true;
    this.changed();
    if (document.hidden || now() - (this.hinted || -1e9) < 20000) return;
    this.hinted = now();
    this.rd.toast('Tap anywhere to turn the sound back on', 4000);
  }

  look() {
    if (!this.plays || document.hidden || !this.rd.link.up) return;
    const t = now(), a = this.air;
    if (a.state !== 'running') { if (!this.needsTap) this.wake(); return; }
    if (!this.quiet && t - Math.min(this.heard, this.fed) > 2500) {
      // it should be playing and is not: ask for it anew, less often if that does not help
      if (t - (this.ordered || -1e9) < Math.min(20000, 2500 * 2 ** this.healed)) return;
      this.healed++;
      this.ordered = t;
      this.note(t - this.heard > 2500 ? 'nothing came' : 'nothing came out of the decoder');
      this.order();
      return;
    }
    if (this.healed && t - this.ordered > 30000) this.healed = 0;
    // an iPhone's sound clock can stand still after a call, though it says that it runs: then only a new one helps
    if (a.currentTime !== this.clock) { this.clock = a.currentTime; this.ran = t; } else if (t - this.ran > 3000) {
      this.plays = false;
      this.endDecoder();
      a.onstatechange = null;
      a.close().catch(() => {});
      this.air = this.player = this.gain = null;
      this.askForTap();
    }
  }

  // One line for the computer's log, so that it can be found out later.
  note(what) { if (this.notes++ < 40 && this.rd.link.up) this.rd.link.say({ do: 'note', say: `sound: ${what} (${this.air?.state || 'no player'}, ${this.about.store} ms in store, ${this.about.missed} holes)` }); }
}
