// Hardware keyboard support (Bluetooth/USB keyboard on the phone, or a laptop):
//  * key mappings by physical key, like Chrome Remote Desktop's "Configure key mappings".
//    Defaults suit Omarchy: Cmd/Windows key -> Super, Option/Alt -> Alt, Ctrl -> Ctrl.
//    (Plain noVNC swaps Apple keys: left Cmd would arrive as Alt and Option as AltGr.)
//  * keys typed while nothing is focused still reach the desktop (focus fallback).
//  * sticky modifiers for the on-screen keyboard: tap Ctrl/Alt/Super/Shift once and the
//    next key gets it (double-tap = locked until tapped again).
export const TARGETS = ['Super', 'Control', 'Alt', 'Shift', 'CapsLock', 'Escape', 'None'];
export const SOURCES = [
  ['MetaLeft', 'Left ⌘ Cmd / Windows'],
  ['MetaRight', 'Right ⌘ Cmd / Windows'],
  ['AltLeft', 'Left ⌥ Option / Alt'],
  ['AltRight', 'Right ⌥ Option / AltGr'],
  ['ControlLeft', 'Left Ctrl'],
  ['ControlRight', 'Right Ctrl'],
  ['CapsLock', 'Caps Lock'],
];
export const DEFAULT_MAP = {
  MetaLeft: 'Super', MetaRight: 'Super', AltLeft: 'Alt', AltRight: 'Alt',
  ControlLeft: 'Control', ControlRight: 'Control', CapsLock: 'CapsLock',
};

export function init(rd) {
  const K = rd.KeyTable;
  const SIDE = {     // target -> [left/right keysym, left/right code]
    Super: [[K.XK_Super_L, 'MetaLeft'], [K.XK_Super_R, 'MetaRight']],
    Control: [[K.XK_Control_L, 'ControlLeft'], [K.XK_Control_R, 'ControlRight']],
    Alt: [[K.XK_Alt_L, 'AltLeft'], [K.XK_Alt_R, 'AltRight']],
    Shift: [[K.XK_Shift_L, 'ShiftLeft'], [K.XK_Shift_R, 'ShiftRight']],
    CapsLock: [[K.XK_Caps_Lock, 'CapsLock'], [K.XK_Caps_Lock, 'CapsLock']],
    Escape: [[K.XK_Escape, 'Escape'], [K.XK_Escape, 'Escape']],
  };
  rd.keyFor = (target, right = false) => (SIDE[target] || SIDE.Control)[right ? 1 : 0];

  const keymap = () => Object.assign({}, DEFAULT_MAP, rd.settings.get('keymap', {}));

  // ---- sticky modifiers (one-shot / locked) ----
  const sticky = { Control: 0, Alt: 0, Shift: 0, Super: 0 };   // 0 off, 1 next key, 2 locked
  rd.sticky = sticky;
  rd.setSticky = (name, state) => { sticky[name] = state; rd.emit('sticky', { ...sticky }); };
  const MODCODES = new Set(['ShiftLeft', 'ShiftRight', 'ControlLeft', 'ControlRight', 'AltLeft', 'AltRight',
    'MetaLeft', 'MetaRight', 'CapsLock', 'OSLeft', 'OSRight']);
  let stickyHeld = [];      // modifiers we pressed for the current key

  function patch(rfb) {
    if (!rfb || rfb.__rdPatched) return;
    const original = rfb.sendKey.bind(rfb);
    rfb.__rdPatched = true;
    rfb.sendKey = (keysym, code, down) => {
      // 1) key mappings by physical key
      if (code && Object.prototype.hasOwnProperty.call(DEFAULT_MAP, code)) {
        const target = keymap()[code];
        if (target === 'None') return;
        if (target && SIDE[target]) {
          [keysym, code] = SIDE[target][/Right$/.test(code) ? 1 : 0];
        }
      }
      // 2) sticky modifiers wrap the next non-modifier key
      const isMod = MODCODES.has(code || '');
      if (!isMod && down) {
        stickyHeld = Object.keys(sticky).filter(n => sticky[n]).map(n => SIDE[n][0]);
        stickyHeld.forEach(([k, c]) => original(k, c, true));
      }
      original(keysym, code, down);
      if (!isMod && !down && stickyHeld.length) {
        stickyHeld.slice().reverse().forEach(([k, c]) => original(k, c, false));
        stickyHeld = [];
        let changed = false;
        for (const n of Object.keys(sticky)) if (sticky[n] === 1) { sticky[n] = 0; changed = true; }
        if (changed) rd.emit('sticky', { ...sticky });
      }
    };
  }

  // ---- focus fallback: keys pressed while the page body has focus ----
  // noVNC listens on its canvas only. If focus is lost (e.g. iOS after closing a menu),
  // forward keys from the document through a second noVNC Keyboard, skipping anything
  // typed into real text fields and anything the canvas already handled.
  const proxy = {
    map: new Map(),
    addEventListener(type, fn, opts) {
      const wrapped = (e) => {
        const t = e.target;
        if (rd.rfb && t === rd.rfb._canvas) return;               // noVNC handles it
        if (t && (t.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName))) return;
        if (t && t.closest && t.closest('#rd-panel, #rd-dialog')) return;
        if (!rd.connected()) return;
        fn(e);
      };
      this.map.set(fn, wrapped);
      document.addEventListener(type, wrapped, opts);
    },
    removeEventListener(type, fn, opts) { document.removeEventListener(type, this.map.get(fn), opts); },
  };
  const fallback = new rd.Keyboard(proxy);
  fallback.onkeyevent = (keysym, code, down) => { if (rd.rfb) rd.rfb.sendKey(keysym, code, down); };
  fallback.grab();

  rd.on('rfb', ({ rfb }) => patch(rfb));
  rd.on('connect', () => { patch(rd.rfb); setTimeout(() => rd.focusRemote(), 50); });
  window.addEventListener('focus', () => setTimeout(() => rd.focusRemote(), 50));
  if (rd.rfb) patch(rd.rfb);
}
