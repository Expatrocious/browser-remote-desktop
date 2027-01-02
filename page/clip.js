import { Bell } from './util.js';

// One clipboard for both: what is copied there can be pasted here, and the other way round.

const PASTE = { super: [125, 47], 'ctrl-shift': [29, 42, 47], ctrl: [29, 47] };
const SHORT = 12000;
const kilo = (n) => (n < 1e6 ? `${Math.max(1, Math.round(n / 1000))} KB` : `${(n / 1e6).toFixed(1)} MB`);

export class Clip extends Bell {
  constructor(rd) {
    super();
    this.rd = rd;
    this.last = null;            // what was copied last over there
    this.here = null;            // the text last seen on this device's clipboard
    this.free = null;            // whether this browser lets us write to it without a tap
    rd.link.on('clip', (m) => this.copied(m));
  }

  // ---- from there ----
  copied(m) {
    this.last = m;
    this.ring('change');
    if (m.old || !(m.text?.trim() || m.picture || m.size)) return;
    if (this.waits) { this.waits(m); return; }
    if (!m.secret && this.free !== false && document.hasFocus()) {
      this.take().then(() => { this.free = true; }, () => { this.free = false; this.offer(m); });
    } else this.offer(m);
  }

  get label() {
    const m = this.last;
    if (!m) return '';
    if (m.secret) return 'Something hidden';
    if (m.picture) return 'A picture';
    if (m.text === undefined || m.text === null) return `${kilo(m.size)} of text`;
    const t = m.text.trim().replace(/\s+/g, ' ');
    return `“${t.length > 44 ? t.slice(0, 44) + '…' : t}”`;
  }

  offer(m) {
    if (!this.rd.settings.get('clipOffer') || this.last !== m) return;
    this.rd.toast(`Copied there: ${this.label}`, 7000, { label: 'Copy here', run: () => this.copyHere() });
  }

  copyHere() { return this.take().then(() => this.rd.toast('Copied to this device'), () => this.rd.toast('This browser did not allow it')); }

  async text() {
    const m = this.last;
    return m.text ?? (await this.get('/clip')).text();
  }

  async get(where) {
    const r = await fetch(where, { cache: 'no-store' });
    if (!r.ok) throw new Error('it could not be fetched');
    return r;
  }

  // (What is fetched may take its time: the browser wants to be asked at once, within the tap.)
  take() {
    const m = this.last;
    if (!m || !navigator.clipboard) return Promise.reject(new Error('nothing to copy'));
    if (m.picture) return navigator.clipboard.write([new ClipboardItem({ 'image/png': this.get('/clip?picture=1').then((r) => r.blob()) })]);
    if (typeof m.text === 'string') return navigator.clipboard.writeText(m.text).then(() => { this.here = m.text; });
    return navigator.clipboard.write([new ClipboardItem({ 'text/plain': this.text().then((t) => { this.here = t; return new Blob([t], { type: 'text/plain' }); }) })]);
  }

  // Cmd+C here is a copy over there, and belongs on this device as well. Safari allows that only now, while the key goes
  // down; what it is follows a moment later.
  copying(e) {
    if (this.free || e.repeat || e.altKey || !(e.metaKey || e.ctrlKey) || !['KeyC', 'KeyX', 'Insert'].includes(e.code) || !self.ClipboardItem || !navigator.clipboard?.write) return;
    const wait = new Promise((yes, no) => {
      const end = setTimeout(() => { this.waits = null; no(new Error('nothing was copied')); }, 1500);
      this.waits = (m) => {
        clearTimeout(end);
        this.waits = null;
        if (m.picture || m.secret) { this.offer(m); no(new Error('not a text')); return; }
        this.text().then((t) => { this.here = t; yes(new Blob([t], { type: 'text/plain' })); }, no);
      };
    });
    wait.catch(() => {});
    navigator.clipboard.write([new ClipboardItem({ 'text/plain': wait })]).catch(() => {});
  }

  // ---- from here ----
  get keys() { return PASTE[this.rd.settings.get('pasteKeys')] || PASTE.super; }

  // Puts a text on the desktop's clipboard, and pastes it there.
  async paste(text, keys = this.keys) {
    if (!text) return;
    this.here = text;
    try {
      if (text.length < SHORT) await this.rd.link.ask({ do: 'clip', text, keys });
      else await this.post(new Blob([text], { type: 'text/plain' }), keys);
    } catch (e) { this.rd.toast(`It could not be pasted: ${e.message}`, 4000); }
  }

  send(text) { return this.paste(text, []); }

  async post(data, keys) {
    const r = await fetch(`/clip?keys=${keys.join(',')}`, { method: 'POST', headers: { 'X-RD-Request': '1', 'Content-Type': data.type }, body: data });
    if (!r.ok) throw new Error(await r.text() || 'the computer did not take it');
  }

  async pastePicture(blob, keys = this.keys) {
    this.rd.toast(`Pasting a picture (${kilo(blob.size)})`, 1500);
    try { await this.post(blob, keys); } catch (e) { this.rd.toast(`It could not be pasted: ${e.message}`, 4000); }
  }

  // Cmd+V: the browser shows us what was copied on this device. Is it newer than what lies over there, it goes first.
  // False: nothing new here, the keys alone are enough.
  pasted(data, keys) {
    const text = data?.getData('text/plain') || '', files = [...(data?.files || [])], picture = files.find((f) => f.type.startsWith('image/'));
    if (!text && picture && files.length === 1) { this.pastePicture(picture, keys); return true; }
    if (!text && files.length) { this.rd.files.upload(files); return true; }
    if (!text || text === this.here || text === this.last?.text) return false;
    this.paste(text, keys);
    return true;
  }

  // The button: what was copied on this device is pasted over there.
  async pasteFromHere() {
    const { rd } = this;
    try {
      if (navigator.clipboard.read) {
        for (const i of await navigator.clipboard.read()) {
          const kind = i.types.find((t) => t.startsWith('image/'));
          if (i.types.includes('text/plain')) { const t = await (await i.getType('text/plain')).text(); if (t) { this.paste(t); return true; } }
          if (kind) { this.pastePicture(await i.getType(kind)); return true; }
        }
      } else {
        const t = await navigator.clipboard.readText();
        if (t) { this.paste(t); return true; }
      }
      rd.toast('Nothing was copied on this device');
      return true;
    } catch { return false; }
  }
}
