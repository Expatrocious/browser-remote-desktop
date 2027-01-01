// Remote desktop client add-on for noVNC 1.6.0, styled after Chrome Remote Desktop.
// Loaded into vnc.html by webvnc.py. Imports noVNC's own modules (same instances as
// the page), builds a shared context `rd`, and starts the feature modules:
//   ui.js            session menu (edge tab + side panel), toasts, help, clipboard, displays
//   input-touch.js   trackpad mode and touch mode gestures, zoom, local cursor
//   input-mouse.js   physical mouse / trackpad / pen (absolute, hover, wheel, all buttons)
//   input-keys.js    hardware keyboard focus + key mappings + sticky modifiers
//   zoom.js          zoom bar, overview map, Mac trackpad pinch, edge panning, zoom keys
//   windows.js       show all windows (the desktop's Mission Control style overview)
//   audio.js         desktop sound (Opus/PCM over /api/audio, AudioWorklet player)
//   cursor.js        the desktop's cursor shape for the drawn pointer and a mouse (/api/cursor)
//   files.js         upload to / download from the PC
//   video.js         the picture as video, with a way back to still pictures
import UI from '../app/ui.js';
import RFB from '../core/rfb.js';
import KeyTable from '../core/input/keysym.js';
import Keyboard from '../core/input/keyboard.js';
import * as ui from './ui.js';
import * as touch from './input-touch.js';
import * as mouse from './input-mouse.js';
import * as keys from './input-keys.js';
import * as zoom from './zoom.js';
import * as windows from './windows.js';
import * as audio from './audio.js';
import * as files from './files.js';
import * as cursor from './cursor.js';
import * as video from './video.js';

const SETTINGS_KEY = 'rd.settings.v1';

function loadSettings() {
  try { return JSON.parse(localStorage.getItem(SETTINGS_KEY) || '{}') || {}; } catch (e) { return {}; }
}

const store = loadSettings();
const listeners = new Map();

const rd = {
  UI, RFB, KeyTable, Keyboard,
  bus: new EventTarget(),
  coarse: window.matchMedia('(pointer: coarse)').matches || ('ontouchstart' in window),
  isIOS: /iPad|iPhone|iPod/.test(navigator.userAgent) || (navigator.platform === 'MacIntel' && navigator.maxTouchPoints > 1),
  isIPhone: /iPhone|iPod/.test(navigator.userAgent),
  standalone: window.matchMedia('(display-mode: standalone)').matches ||
              window.matchMedia('(display-mode: fullscreen)').matches || navigator.standalone === true,

  settings: {
    get(key, def) { return Object.prototype.hasOwnProperty.call(store, key) ? store[key] : def; },
    set(key, val) {
      store[key] = val;
      try { localStorage.setItem(SETTINGS_KEY, JSON.stringify(store)); } catch (e) {}
      (listeners.get(key) || []).forEach(fn => { try { fn(val); } catch (e) { console.error(e); } });
    },
    on(key, fn) { if (!listeners.has(key)) listeners.set(key, []); listeners.get(key).push(fn); },
  },

  _rfb: null,
  get rfb() { return this._rfb; },
  connected() {
    const r = this._rfb;
    return !!r && r._rfbConnectionState === 'connected' && !r._viewOnly;
  },
  fb() {
    const r = this._rfb;
    return { w: (r && r._fbWidth) || 1, h: (r && r._fbHeight) || 1 };
  },

  // ---- pointer (framebuffer pixels) ----
  cursor: { x: 0, y: 0 },
  buttons: 0,
  sendPointer(x, y, mask = this.buttons) {
    const { w, h } = this.fb();
    x = Math.round(Math.min(w - 1, Math.max(0, x)));
    y = Math.round(Math.min(h - 1, Math.max(0, y)));
    this.cursor.x = x; this.cursor.y = y; this.buttons = mask;
    if (!this.connected()) return;
    const r = this._rfb;
    r._mouseButtonMask = mask;
    r._mousePos = { x, y };
    if ((mask & 0x7f80) && r._extendedPointerEventSupported) {
      RFB.messages.extendedPointerEvent(r._sock, x, y, mask);
    } else {
      RFB.messages.pointerEvent(r._sock, x, y, mask & 0x7f);
    }
  },

  // ---- keys ----
  // sendKey goes through the key mappings / sticky modifiers (input-keys.js patches rfb.sendKey);
  // rawKey bypasses them (used for combos the user picked explicitly).
  sendKey(keysym, code, down) { if (this.connected()) this._rfb.sendKey(keysym, code, down); },
  rawKey(keysym, code, down) { if (this.connected()) RFB.prototype.sendKey.call(this._rfb, keysym, code, down); },
  sendCombo(combo) {
    // combo: [[keysym, code], ...] pressed in order, released in reverse
    if (!this.connected()) return false;
    combo.forEach(([k, c]) => this.rawKey(k, c, true));
    combo.slice().reverse().forEach(([k, c]) => this.rawKey(k, c, false));
    return true;
  },
  editableFocused() {
    const a = document.activeElement;
    if (!a || a === document.body) return false;
    return a.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(a.tagName);
  },
  focusRemote() {
    const r = this._rfb;
    if (!r || this.editableFocused()) return;
    try { r.focus({ preventScroll: true }); } catch (e) { try { r.focus(); } catch (e2) {} }
  },

  // ---- view (owned by input-touch.js) ----
  view: { zoom: 1, panX: 0, panY: 0 },
  canvasRect() {
    // where the desktop is drawn on screen (input-touch.js draws it into #rd-view)
    const r = this.viewRect && this.viewRect();
    if (r) return r;
    const c = this._rfb && this._rfb._canvas;
    return c ? c.getBoundingClientRect() : null;
  },
  clientToFb(cx, cy) {
    const r = this.canvasRect(), { w, h } = this.fb();
    if (!r || !r.width) return { x: 0, y: 0 };
    return { x: (cx - r.left) * w / r.width, y: (cy - r.top) * h / r.height };
  },
  fbToClient(x, y) {
    const r = this.canvasRect(), { w, h } = this.fb();
    if (!r || !r.width) return { x: 0, y: 0 };
    return { x: r.left + x * r.width / w, y: r.top + y * r.height / h };
  },

  toast() {},       // replaced by ui.js
  emit(type, detail) { this.bus.dispatchEvent(new CustomEvent(type, { detail })); },
  on(type, fn) { this.bus.addEventListener(type, e => fn(e.detail, e)); },
};
window.__rd = rd;   // handy for debugging from the browser console

// ---- follow noVNC's RFB object across reconnects ----
let wasConnected = false;
function watchRfb() {
  const r = UI.rfb || null;
  if (r !== rd._rfb) {
    rd._rfb = r;
    if (r) {
      r.addEventListener('connect', () => onConnect());
      r.addEventListener('disconnect', (e) => { wasConnected = false; rd.emit('disconnect', e.detail || {}); });
      r.addEventListener('clipboard', (e) => rd.emit('clipboard', { text: e.detail.text }));
      rd.emit('rfb', { rfb: r });
      if (r._rfbConnectionState === 'connected') onConnect();
    }
  }
}
function onConnect() {
  if (wasConnected) return;
  wasConnected = true;
  rd.emit('connect', { rfb: rd._rfb });
}
setInterval(watchRfb, 300);

// ---- session watch: back to the login page when the login expires ----
setInterval(async () => {
  try {
    const t0 = performance.now();
    const r = await fetch('/session', { cache: 'no-store' });
    rd.lastPing = Math.round(performance.now() - t0);
    if (r.status === 401) location.href = '/login';
  } catch (e) {}
}, 4000);

// ---- pause while in the background ----
// A remote desktop tab left open in the background (a Mac browser tab, the phone's app
// switcher) keeps the PC capturing its screen. Hyprland 0.56.2 crashes, taking every
// open app with it, when a monitor is unplugged while a capture is live (fixed upstream
// in hyprwm/Hyprland#16533, not yet in Omarchy). So after a minute in the background
// the session disconnects, and it reconnects by itself when the page is shown again.
rd.pausedInBackground = false;
let hiddenSince = document.hidden ? Date.now() : 0;
function backgroundCheck() {
  if (!document.hidden || !hiddenSince) return;
  if (Date.now() - hiddenSince < rd.settings.get('bgPauseMs', 60000)) return;
  const r = rd._rfb;
  if (r && r._rfbConnectionState === 'connected') {
    rd.pausedInBackground = true;
    try { UI.disconnect(); } catch (e) { console.error(e); }
  } else if (UI.reconnectCallback) {
    // an automatic reconnect is pending: don't let it connect again in the background
    clearTimeout(UI.reconnectCallback);
    UI.reconnectCallback = null;
    UI.inhibitReconnect = true;
    rd.pausedInBackground = true;
  }
}
function resumeFromBackground(tries = 0) {
  if (typeof UI.rfb !== 'undefined') {           // the old connection is still closing
    if (tries < 50) setTimeout(() => resumeFromBackground(tries + 1), 100);
    return;
  }
  rd.toast('Reconnecting…');
  try { UI.connect(); } catch (e) { console.error(e); }
}
// connect again by hand (a new picture encoding needs a fresh start)
rd.reconnect = () => {
  try { UI.disconnect(); } catch (e) { console.error(e); }
  resumeFromBackground();
};
document.addEventListener('visibilitychange', () => {
  if (document.hidden) { hiddenSince = Date.now(); return; }
  hiddenSince = 0;
  if (rd.pausedInBackground) { rd.pausedInBackground = false; resumeFromBackground(); }
});
setInterval(backgroundCheck, 10000);
rd.backgroundCheck = backgroundCheck;          // for tests

// ---- keep the browser's back gesture/button from leaving the session ----
try {
  history.pushState({ rd: 1 }, '');
  window.addEventListener('popstate', () => {
    history.pushState({ rd: 1 }, '');
    rd.toast('To leave, open the menu and tap Disconnect');
  });
} catch (e) {}

// ---- start the modules ----
video.init(rd);   // first: the menu asks it
ui.init(rd);
touch.init(rd);
mouse.init(rd);
keys.init(rd);
zoom.init(rd);
windows.init(rd);
audio.init(rd);
files.init(rd);
cursor.init(rd);
watchRfb();
