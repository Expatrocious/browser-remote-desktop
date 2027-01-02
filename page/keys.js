import { $, Bell, IOS, MAC, now } from './util.js';

// Keys: of a real keyboard by their place, so every shortcut works; of a phone's keyboard as the characters they write.

const PLACES = {};
'Escape Digit1 Digit2 Digit3 Digit4 Digit5 Digit6 Digit7 Digit8 Digit9 Digit0 Minus Equal Backspace Tab KeyQ KeyW KeyE KeyR KeyT KeyY KeyU KeyI KeyO KeyP BracketLeft BracketRight Enter ControlLeft KeyA KeyS KeyD KeyF KeyG KeyH KeyJ KeyK KeyL Semicolon Quote Backquote ShiftLeft Backslash KeyZ KeyX KeyC KeyV KeyB KeyN KeyM Comma Period Slash ShiftRight NumpadMultiply AltLeft Space CapsLock F1 F2 F3 F4 F5 F6 F7 F8 F9 F10 NumLock ScrollLock Numpad7 Numpad8 Numpad9 NumpadSubtract Numpad4 Numpad5 Numpad6 NumpadAdd Numpad1 Numpad2 Numpad3 Numpad0 NumpadDecimal'
  .split(' ').forEach((c, i) => { PLACES[c] = i + 1; });
Object.assign(PLACES, {
  IntlBackslash: 86, F11: 87, F12: 88, IntlRo: 89, Convert: 92, KanaMode: 93, NonConvert: 94, NumpadEnter: 96, ControlRight: 97, NumpadDivide: 98, PrintScreen: 99,
  AltRight: 100, Home: 102, ArrowUp: 103, PageUp: 104, ArrowLeft: 105, ArrowRight: 106, End: 107, ArrowDown: 108, PageDown: 109, Insert: 110, Delete: 111,
  AudioVolumeMute: 113, AudioVolumeDown: 114, AudioVolumeUp: 115, VolumeMute: 113, VolumeDown: 114, VolumeUp: 115, NumpadEqual: 117, Pause: 119, NumpadComma: 121,
  Lang1: 122, Lang2: 123, IntlYen: 124, MetaLeft: 125, MetaRight: 126, OSLeft: 125, OSRight: 126, ContextMenu: 127, BrowserBack: 158, BrowserForward: 159,
  MediaTrackNext: 163, MediaPlayPause: 164, MediaTrackPrevious: 165, MediaStop: 166, F13: 183, F14: 184, F15: 185, F16: 186, F17: 187, F18: 188, F19: 189, F20: 190,
});
export const KEY = PLACES;

// What a US keyboard writes there: the desktop's has the same letters in the same places.
const WRITES = {};
for (const [codes, plain, shifted] of [
  ['Backquote Digit1 Digit2 Digit3 Digit4 Digit5 Digit6 Digit7 Digit8 Digit9 Digit0 Minus Equal', '`1234567890-=', '~!@#$%^&*()_+'],
  ['KeyQ KeyW KeyE KeyR KeyT KeyY KeyU KeyI KeyO KeyP BracketLeft BracketRight Backslash', 'qwertyuiop[]\\', 'QWERTYUIOP{}|'],
  ['KeyA KeyS KeyD KeyF KeyG KeyH KeyJ KeyK KeyL Semicolon Quote', "asdfghjkl;'", 'ASDFGHJKL:"'],
  ['KeyZ KeyX KeyC KeyV KeyB KeyN KeyM Comma Period Slash Space', 'zxcvbnm,./ ', 'ZXCVBNM<>? ']]) codes.split(' ').forEach((c, i) => { WRITES[c] = plain[i] + shifted[i]; });

// Keys that can mean something else, as you choose.
export const MEANS = { Super: [125, 126], Control: [29, 97], Alt: [56, 100], Shift: [42, 54], CapsLock: [58, 58], Escape: [1, 1], None: null };
export const TURNED = { MetaLeft: 'Super', MetaRight: 'Super', AltLeft: 'Alt', AltRight: 'Alt', ControlLeft: 'Control', ControlRight: 'Control', CapsLock: 'CapsLock' };
// iOS likes to write curly quotes; on a desktop they are nearly always wrong.
const STRAIGHT = { '‘': "'", '’': "'", '‚': "'", '‛': "'", '′': "'", '“': '"', '”': '"', '„': '"', '‟': '"', '″': '"' };
const WRITTEN = new Set(['insertText', 'insertReplacementText', 'insertFromPaste', 'insertFromDrop', 'insertFromYank', 'insertFromDictation']);
// The phone must believe there is something to delete, or its delete key does nothing.
const FILL = '_'.repeat(100);

export class Keys extends Bell {
  constructor(rd) {
    super();
    this.rd = rd;
    this.box = $('#typing');
    this.held = new Map();                 // what is down here, and as what it went there
    this.sticky = { Control: 0, Alt: 0, Super: 0, Shift: 0 };     // 1: for the next key, 2: until it is tapped again
    this.known = new Set();
    this.reset();
    addEventListener('keydown', (e) => this.down(e), true);
    addEventListener('keyup', (e) => this.up(e), true);
    addEventListener('blur', () => this.letGo());
    document.addEventListener('visibilitychange', () => { if (document.hidden) this.letGo(); });
    this.box.addEventListener('beforeinput', (e) => this.before(e));
    this.box.addEventListener('compositionend', (e) => { this.write(e.data || ''); this.reset(); });
    this.box.addEventListener('input', (e) => { if (!e.isComposing) this.reset(); });
    for (const t of ['focus', 'blur']) this.box.addEventListener(t, () => setTimeout(() => this.covered(), 60));
    for (const t of ['resize', 'scroll']) visualViewport?.addEventListener(t, () => this.covered());
    addEventListener('paste', (e) => this.pasted(e), true);
    document.addEventListener('beforepaste', (e) => { if (!this.elsewhere(e.target)) e.preventDefault(); });
    rd.link.on('fresh', () => this.held.clear());
  }

  // ---- the phone's keyboard ----
  get open() { return document.activeElement === this.box; }
  // (has to be called at the end of a touch: iOS opens its keyboard at no other time)
  show() { this.box.focus({ preventScroll: true }); this.ring('open', true); this.covered(); }
  hide() { this.box.blur(); this.ring('open', false); }
  focus() { if (this.elsewhere(document.activeElement) && !this.open) document.activeElement.blur?.(); }
  reset() {
    if (this.box.value !== FILL) this.box.value = FILL;
    try { this.box.setSelectionRange(FILL.length, FILL.length); } catch { /* not now */ }
  }

  covered() {
    const v = visualViewport, low = v && this.open ? Math.round(innerHeight - v.height - v.offsetTop) : 0;
    const was = this.rd.screen.low;
    this.rd.screen.cover(low > 60 ? low : 0);
    const { send, screen } = this.rd;
    // what you are writing in was clicked just before: it has to stay in sight
    if (low > 60 && !was && screen.size.w) screen.reveal([send.at[0] * screen.size.w, send.at[1] * screen.size.h]);
    if (this.was !== this.open) { this.was = this.open; this.ring('open', this.open); }
  }

  before(e) {
    if (!this.rd.link.up || e.isComposing) return;
    const t = e.inputType;
    const press = (...k) => () => this.around(() => this.rd.send.chord(...k));
    let run = null;
    if (WRITTEN.has(t)) {
      const text = (typeof e.data === 'string' && e.data) || e.dataTransfer?.getData('text/plain') || '';
      if (t === 'insertFromPaste') run = () => this.rd.clip.paste(text);
      else if (text) run = () => this.write(text);
    } else if (t === 'insertLineBreak' || t === 'insertParagraph') run = press(KEY.Enter);
    else if (t === 'deleteContentBackward') run = press(KEY.Backspace);
    else if (t === 'deleteContentForward') run = press(KEY.Delete);
    else if (t.startsWith('delete') && /Word|Line/.test(t)) run = press(KEY.ControlLeft, t.endsWith('Forward') ? KEY.Delete : KEY.Backspace);
    else if (t.startsWith('history')) run = () => {};          // (a shaken phone wants to undo in our box)
    if (!run) return;
    e.preventDefault();
    run();
  }

  write(text) {
    text = [...text.replace(/\r\n?/g, '\n')].slice(0, 2000).map((c) => STRAIGHT[c] || c).join('');
    if (!text) return;
    this.around(() => this.rd.send.text(text));
    // What no key writes (an emoji) is offered as something to paste.
    const odd = [...new Set(text)].filter((c) => c > '~' && !this.known.has(c));
    if (!odd.length) return;
    this.rd.link.ask({ do: 'typeable', text: odd.join('') }).then(({ not }) => {
      for (const c of odd) if (!not.includes(c)) this.known.add(c);
      const left = [...text].filter((c) => not.includes(c)).join('');
      if (left) this.rd.toast(`“${left.length > 24 ? left.slice(0, 24) + '…' : left}” is on no key there`, 6000, { label: 'Paste it', run: () => this.rd.clip.paste(left) });
    }).catch(() => {});
  }

  // ---- modifiers that stay down for the next key ----
  stick(name, how) { this.sticky[name] = how; this.ring('sticky', this.sticky); }
  stuck() { return Object.keys(this.sticky).filter((n) => this.sticky[n]); }
  around(f) {
    const on = this.stuck();
    for (const n of on) this.rd.send.key(MEANS[n][0], true);
    f();
    for (const n of on.reverse()) this.rd.send.key(MEANS[n][0], false);
    this.used();
  }
  used() {
    let any = false;
    for (const n of this.stuck()) if (this.sticky[n] === 1) { this.sticky[n] = 0; any = true; }
    if (any) this.ring('sticky', this.sticky);
  }

  // A key of ours on the glass, held as long as the finger is on it.
  press(code) {
    const on = this.stuck();
    for (const n of on) this.rd.send.key(MEANS[n][0], true);
    this.rd.send.key(code, true);
    return () => {
      this.rd.send.key(code, false);
      for (const n of on.reverse()) this.rd.send.key(MEANS[n][0], false);
      this.used();
    };
  }

  // ---- a real keyboard ----
  // Somebody writes in one of our own fields, or uses the menu.
  elsewhere(t) { return !!t && t !== this.box && (/^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName) || t.isContentEditable || !!t.closest?.('#menu.on, #sheet')); }

  means(code) {
    const turned = { ...TURNED, ...this.rd.settings.get('keymap') }[code];
    if (turned) return MEANS[turned]?.[/Right$/.test(code) ? 1 : 0] ?? 0;
    return PLACES[code];
  }

  down(e) {
    if (this.elsewhere(e.target) || this.rd.menu.shown) return;
    if (this.local(e)) { e.preventDefault(); e.stopImmediatePropagation(); return; }
    const { link, send } = this.rd;
    if (!link.up) return;
    // The phone's own keyboard: Safari makes up a place for what it writes. The text itself comes in `beforeinput`.
    const short = e.ctrlKey || e.altKey || e.metaKey;
    const writes = e.isComposing || e.keyCode === 229 || ['Process', 'Unidentified', 'Dead'].includes(e.key) || (e.key?.length > 0 && !/^[A-Z][A-Za-z0-9]+$/.test(e.key));
    if (e.target === this.box && !short && writes) return;
    const code = this.means(e.code);
    if (code === undefined || e.isComposing) return;
    // pasting: first have a look at what was copied here (see `pasted`)
    if (this.wantsPaste(e)) { this.pasting = { at: now(), keys: this.pasteKeys(e) }; setTimeout(() => this.paste(), 40); return; }
    e.preventDefault();
    if (!code) return;
    this.rd.clip.copying(e);
    if (e.code === 'CapsLock' && MAC) { send.chord(code); return; }          // (a Mac tells of it once only)
    // Another layout here than there: then what it writes counts, not where the key lies.
    if (!short && e.key && [...e.key].length === 1 && WRITES[e.code] && !WRITES[e.code].includes(e.key.toLowerCase()) && !WRITES[e.code].includes(e.key)) { this.write(e.key); return; }
    if (e.repeat && this.held.has(e.code)) return;                            // (the desktop repeats by itself)
    const modifier = TURNED[e.code] || e.code.startsWith('Shift');
    // A Mac never says when a key is let go that was pressed together with Cmd.
    if ((MAC || IOS) && e.metaKey && !modifier) { this.around(() => send.chord(code)); return; }
    if (!modifier && this.stuck().length) { this.around(() => send.chord(code)); return; }
    this.held.set(e.code, code);
    send.key(code, true);
  }

  up(e) {
    const code = this.held.get(e.code);
    if (code === undefined) return;
    e.preventDefault();
    this.held.delete(e.code);
    this.rd.send.key(code, false);
  }

  letGo() {
    if (!this.held.size) return;
    this.held.clear();
    this.rd.send.allUp();
  }

  // Ctrl+Alt with + - 0 Z is for the picture here, and never goes to the desktop.
  local(e) {
    if (!e.ctrlKey || !e.altKey || e.metaKey) return false;
    const z = this.rd.zoom, f = { Equal: () => z.step(1), NumpadAdd: () => z.step(1), Minus: () => z.step(-1), NumpadSubtract: () => z.step(-1), Digit0: () => z.to(1), Numpad0: () => z.to(1), KeyZ: () => z.flip() }[e.code];
    f?.();
    return !!f;
  }

  // ---- pasting: what was copied on this device goes over first ----
  wantsPaste(e) {
    if (e.altKey || e.repeat) return false;
    return e.code === 'KeyV' && (e.metaKey !== e.ctrlKey) || e.code === 'Insert' && e.shiftKey && !e.ctrlKey && !e.metaKey;
  }
  pasteKeys(e) { return [e.metaKey && this.means('MetaLeft'), e.ctrlKey && this.means('ControlLeft'), e.shiftKey && 42, PLACES[e.code]].filter(Boolean); }
  // The browser would not show us what was copied: then only the keys go over.
  paste() {
    const p = this.pasting;
    if (!p) return;
    this.pasting = null;
    this.rd.send.chord(p.keys.at(-1));
  }
  pasted(e) {
    const p = this.pasting;
    if (this.elsewhere(e.target) || !p) return;
    this.pasting = null;
    e.preventDefault();
    this.rd.clip.pasted(e.clipboardData, p.keys) || this.rd.send.chord(p.keys.at(-1));
  }
}
