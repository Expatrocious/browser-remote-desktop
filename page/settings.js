import { Bell } from './util.js';

// What you chose, kept in this browser. (The same place as before the rewrite, so nothing is lost.)
const PLACE = 'rd.settings.v1';
const USUAL = {
  mode: 'trackpad', tabY: 0.5, keymap: {}, sound: false, volume: 1, pasteKeys: 'super+v', clipOffer: true, keysbar: false, arrows: false, arrowsPos: null,
  minimap: true, lastZoom: 1, edgePan: true, captureKeys: true, seenIntro: false, bgPauseMs: 60000, rate: 0, natural: true, speed: 1, stats: false, codecs: null,
};

export const settings = new (class extends Bell {
  constructor() {
    super();
    let kept = {};
    try { kept = JSON.parse(localStorage.getItem(PLACE)) || {}; } catch { /* nothing kept, or nobody lets us keep */ }
    this.all = { ...USUAL, ...kept };
  }
  get(name) { return this.all[name]; }
  set(name, value) {
    if (this.all[name] === value) return;
    this.all[name] = value;
    try { localStorage.setItem(PLACE, JSON.stringify(this.all)); } catch { /* then only for now */ }
    this.ring(name, value);
  }
})();
