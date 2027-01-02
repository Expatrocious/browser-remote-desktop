import { Bell } from './util.js';

// What you chose, kept in this browser. (The same place and the same names as before the rewrite, so nothing is lost.)
const PLACE = 'rd.settings.v1';
const USUAL = {
  mode: 'trackpad',          // or 'touch': right where the finger is
  swipe: 'scroll',           // what one finger does there; or 'drag'
  speed: 1, speedWheel: 1, edgePan: true,
  keymap: {}, captureKeys: true, pasteKeys: 'super', clipOffer: true,
  tabY: 0.5, typePill: true, typeSelf: false, keysbar: false, arrows: false, arrowsPos: null,
  minimap: true, lastZoom: 2, smooth: true,
  sound: false, volume: 1,
  direct: true, saver: false, rate: 0, bgPauseMs: 60000,
  seenIntro: false, seen: 0, faceOffered: false,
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
