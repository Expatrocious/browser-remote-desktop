import { $, APP, CALM, IOS, MAC, NAME, TOUCH, make, now, onTap } from './util.js';
import { icon } from './icons.js';
import { KEY, MEANS } from './keys.js';
import { FACE } from './face.js';
import { size } from './files.js';

// The menu: a sheet from the right. What is needed often is a large tile on top; everything else lies one step deeper.

const S = 125, C = 29, A = 56, U = 42;
// Names as people would look for them. What the desktop has no such shortcut for is left out.
const OFTEN = [
  ['Search', [S, KEY.Space]], ['System menu', [S, KEY.Escape]], ['Terminal', [S, KEY.Enter]], ['Browser', [S, U, KEY.KeyB]], ['Files', [S, U, KEY.KeyF]],
  ['Close window', [S, KEY.KeyW]], ['Full screen', [S, KEY.KeyF]], ['Float or tile', [S, KEY.KeyT]], ['Switch app', [S, KEY.Tab]], ['Switch window', [A, KEY.Tab]],
  ['Clipboard history', [S, C, KEY.KeyV]], ['Emojis', [S, C, KEY.KeyE]], ['Screenshot', [KEY.PrintScreen]], ['All shortcuts', [S, KEY.KeyK]], ['Lock screen', [S, C, KEY.KeyL]],
  ['Clear notifications', [S, U, KEY.Comma]], ['Super alone', [S], true], ['Esc', [KEY.Escape], true], ['Copy', [C, KEY.KeyC], true], ['Paste', [C, KEY.KeyV], true],
  ['Paste in a terminal', [C, U, KEY.KeyV], true], ['Close all windows', [C, A, KEY.Delete]],
];
const SIGNS = { [S]: 'Super', [C]: 'Ctrl', [A]: 'Alt', [U]: 'Shift', 28: 'Enter', 57: 'Space', 12: '−', 13: '=', 26: '[', 27: ']', 39: ';', 40: '’', 41: '`', 43: '\\', 51: ',', 52: '.', 53: '/',
  99: 'Print', 14: 'Backspace', 111: 'Del', 103: '↑', 108: '↓', 105: '←', 106: '→', 113: 'Mute', 114: 'Volume −', 115: 'Volume +', 163: 'Next', 164: 'Play', 165: 'Previous', 224: 'Darker', 225: 'Brighter' };
const NAMES = Object.fromEntries(Object.entries(KEY).map(([n, c]) => [c, n.replace(/^(Key|Digit)/, '')]).reverse());
const written = (codes) => codes.map((c) => SIGNS[c] || NAMES[c] || '?').join(' + ');

export class Menu {
  constructor(rd) {
    this.rd = rd;
    this.shown = false;
    this.pages = [];
    this.opened = -1e9;
    // (the tap that opened it must not close it again)
    this.scrim = make('div#scrim', { onclick: () => { if (now() - this.opened > 450) this.close(); } });
    this.box = make('aside#menu', { role: 'dialog', 'aria-label': 'Menu', inert: true });
    document.body.append(this.scrim, this.box);
    for (const e of [this.box, this.scrim]) for (const t of ['touchstart', 'touchmove', 'touchend', 'pointerdown', 'wheel', 'contextmenu']) e.addEventListener(t, (v) => v.stopPropagation(), { passive: true });
    addEventListener('keydown', (e) => {
      if (!this.shown || e.key !== 'Escape') return;
      e.preventDefault();
      e.stopImmediatePropagation();
      this.pages.length > 1 ? this.back() : this.close();
    }, true);
    this.news();
  }

  // What can change while it is open.
  news() {
    const { link, sound, windows, clip, face, settings, keys, screen } = this.rd, again = () => this.refresh?.();
    link.on('privacy', (m) => { this.private = m; again(); });
    link.on('monitors', (m) => { this.monitors = m; again(); });
    link.on('state', again);
    for (const b of [sound, windows, clip, face]) b.on('change', again);
    for (const s of ['sound', 'keysbar', 'arrows', 'minimap', 'mode']) settings.on(s, again);
    keys.on('open', again);
    screen.on('view', () => { if (this.shown && !this.soon) this.soon = setTimeout(() => { this.soon = 0; again(); }, 60); });
    setInterval(() => { if (this.shown) again(); }, 1000);
  }

  // ---- opening, going deeper, and back ----
  open() {
    if (this.shown) return;
    this.shown = true;
    this.opened = now();
    this.rd.keys.hide();
    this.pages = [];
    this.box.replaceChildren();
    this.go(this.first, true);
    this.box.inert = false;
    for (const e of [this.box, this.scrim]) e.classList.add('on');
    this.rd.ring('menu', true);
  }

  close() {
    if (!this.shown) return;
    this.shown = false;
    this.refresh = null;
    this.box.inert = true;
    document.activeElement?.blur?.();
    for (const e of [this.box, this.scrim]) e.classList.remove('on');
    this.rd.ring('menu', false);
    setTimeout(() => { if (!this.shown) this.box.replaceChildren(); }, 320);
  }

  // `page` fills a box, and gives what keeps it up to date.
  go(page, first = false) {
    const before = this.pages.at(-1), e = make('section.page'), p = { page, e };
    this.pages.push(p);
    p.refresh = page.call(this, e);
    this.box.append(e);
    this.refresh = p.refresh;
    p.refresh?.();
    if (first) return;
    before.e.inert = true;
    this.slide(e, before.e, 1);
  }

  back() {
    if (this.pages.length < 2) return;
    const old = this.pages.pop(), to = this.pages.at(-1);
    to.e.inert = false;
    this.refresh = to.refresh;
    to.refresh?.();
    this.slide(to.e, old.e, -1).then(() => old.e.remove());
  }

  slide(into, out, way) {
    into.hidden = false;
    const how = { duration: CALM.matches ? 1 : 260, easing: 'cubic-bezier(.22,1,.36,1)' };
    const near = { transform: 'none', opacity: 1 }, right = { transform: 'translateX(100%)', opacity: 1 }, left = { transform: 'translateX(-24%)', opacity: 0 };
    into.animate([way > 0 ? right : left, near], how);
    return out.animate([near, way > 0 ? left : right], how).finished.then(() => { if (this.pages.at(-1)?.e !== out) out.hidden = true; }, () => {});
  }

  // ---- building blocks ----
  head(title) {
    return make('header', {},
      make('button.round', { type: 'button', 'aria-label': 'Back', onclick: () => this.back() }, icon('left', 20, 2.1)),
      make('h2', {}, title),
      make('button.round', { type: 'button', 'aria-label': 'Close', onclick: () => this.close() }, icon('close', 19, 2.1)));
  }
  body(e, title, ...inside) { const b = make('div.body', {}, ...inside); e.append(this.head(title), b); return b; }
  row(label, control, hint) { return make('div.row', {}, make('div.what', {}, make('span', {}, label), hint ? make('small', {}, hint) : null), control); }
  button(label, f, kind = '') { return make(`button.button${kind && '.' + kind}`, { type: 'button', onclick: f }, label); }
  buttons(...b) { return make('div.buttons', {}, ...b); }
  title(t) { return make('h3', {}, t); }
  hint(t) { return make('p.hint', {}, t); }

  toggle(name, label, hint, f) {
    const { settings } = this.rd, i = make('input', { type: 'checkbox', role: 'switch' });
    i.checked = !!settings.get(name);
    i.addEventListener('change', () => { settings.set(name, i.checked); f?.(i.checked); });
    return make('label.row', {}, make('div.what', {}, make('span', {}, label), hint ? make('small', {}, hint) : null), i);
  }

  choice(name, options, f) {
    const { settings } = this.rd, box = make('div.choice', { role: 'radiogroup' });
    const show = () => { for (const b of box.children) { const on = b.value === settings.get(name); b.classList.toggle('on', on); b.setAttribute('aria-checked', on); } };
    for (const [value, label] of options) box.append(make('button', { type: 'button', role: 'radio', value, onclick: () => { settings.set(name, value); show(); f?.(value); } }, label));
    show();
    return box;
  }

  slider(about, value, f) {
    const i = make('input.slider', { type: 'range', ...about }), fill = () => i.style.setProperty('--fill', `${(i.value - i.min) / (i.max - i.min) * 100}%`);
    i.value = value;
    i.addEventListener('input', () => { fill(); f(+i.value); });
    i.show = (v) => { if (document.activeElement !== i || !i.matches(':active')) { i.value = v; fill(); } };
    fill();
    return i;
  }

  // ---- the first page ----
  first(e) {
    const { rd } = this, { link, settings, sound, windows, screen } = rd;
    const dot = make('i.dot'), words = make('span');
    e.append(make('header.first', {}, make('div.who', {}, make('h1', {}, NAME), make('p', {}, dot, words)),
      make('button.round', { type: 'button', 'aria-label': 'Close', onclick: () => this.close() }, icon('close', 19, 2.1))));
    const tile = (name, label, f) => make('button.tile', { type: 'button', onclick: f }, make('span.sign', {}, icon(name, 22)), make('b', {}, label), make('small'));
    const later = (f) => () => { this.close(); f(); };
    const t = {
      keyboard: TOUCH && !rd.byMouse && onTap(tile('keyboard', 'Keyboard', null), later(() => rd.keys.show())),
      full: !TOUCH && document.fullscreenEnabled && tile('full', 'Full screen', later(() => this.full())),
      windows: tile('windows', 'All windows', later(() => windows.toggle())),
      paste: tile('paste', 'Paste', async () => { if (await rd.clip.pasteFromHere()) this.close(); else this.go(this.clipboard); }),
      sound: tile('sound', 'Sound', () => settings.set('sound', !settings.get('sound'))),
      private: tile('shield', 'Privacy', () => this.hide()),
      zoom: tile('zoom', 'Zoom', later(() => rd.zoom.flip())),
    };
    const tiles = make('div.tiles', {}, ...Object.values(t).filter(Boolean));
    const line = (name, label, page) => { const s = make('small'), b = make('button.line', { type: 'button', onclick: () => this.go(page) }, make('span.sign', {}, icon(name, 19)), make('span', {}, label), s, icon('right', 15, 2.2)); b.says = (w) => { s.textContent = w; }; return b; };
    const l = {
      keys: line('bolt', 'Keys & shortcuts', this.shortcuts), clip: line('clipboard', 'Clipboard', this.clipboard), files: line('files', 'Files', this.files), monitors: line('monitor', 'Displays', this.displays),
      private: line('shield', 'Privacy screen', this.privacy), hand: line('hand', TOUCH ? 'Touch & pointer' : 'Mouse & view', this.pointing), picture: line('sliders', 'Sound & connection', this.connection),
      face: line('face', `Sign in with ${FACE}`, this.signing), help: line('help', 'Help', this.help),
    };
    e.append(make('div.body', {}, tiles, make('nav.lines', {}, ...Object.values(l))), make('footer', {},
      this.button('Disconnect', () => { this.close(); rd.leave(); }),
      this.button('Sign out', () => rd.signOut())));
    const say = (b, on, small) => { b.classList.toggle('on', !!on); b.lastChild.textContent = small; };
    return () => {
      const on = link.up && !link.silent, p = this.private || {}, m = this.monitors;
      dot.className = `dot ${on ? 'ok' : 'busy'}`;
      words.textContent = on ? `Connected${link.trip ? ` · ${Math.round(link.trip)} ms` : ''}${link.way?.kind === 'direct' ? ' · direct' : ''}` : 'Reconnecting…';
      if (t.keyboard) say(t.keyboard, false, 'or the lower tab');
      if (t.full) say(t.full, !!document.fullscreenElement, document.fullscreenElement ? 'On' : 'Off');
      t.windows.hidden = !windows.there;
      say(t.windows, windows.open, windows.open ? 'Close them' : TOUCH ? 'four fingers up' : 'at once');
      say(t.paste, false, TOUCH ? 'from this phone' : 'from here');
      say(t.sound, sound.wanted, sound.wanted ? (sound.plays ? 'On' : 'Tap anywhere') : 'Off');
      t.sound.firstChild.replaceChildren(icon(sound.wanted ? 'sound' : 'silent', 22));
      t.private.hidden = l.private.hidden = !p.available;
      say(t.private, p.on, this.hiding ? 'One moment…' : p.on ? 'On' : 'Off');
      t.private.firstChild.replaceChildren(icon(p.on ? 'shieldOn' : 'shield', 22));
      say(t.zoom, rd.zoom.zoomed, `${Math.round(screen.zoom * 100)} %`);
      l.monitors.hidden = !m || m.all.length < 2;
      l.monitors.says(m?.all.find((o) => o.name === m.now)?.label || '');
      l.private.says(p.on ? 'On' : '');
      l.face.hidden = !rd.face.there;
      l.face.says(rd.face.mine ? 'On' : 'Off');
    };
  }

  full() {
    const d = document;
    if (d.fullscreenElement) { d.exitFullscreen(); return; }
    d.documentElement.requestFullscreen({ navigationUI: 'hide' }).catch(() => this.rd.toast('This browser did not allow it'));
  }

  // ---- the privacy screen ----
  async hide(action) {
    const p = this.private || {}, { toast, link } = this.rd;
    if (this.hiding) return;
    action ||= p.on ? 'off' : p.keep ? 'on' : 'on-timed';
    this.hiding = true;
    this.refresh?.();
    try {
      const m = await link.ask({ do: 'privacy', action }, 60000);
      toast({
        on: 'The screens at the computer are covered, and stay so', 'on-timed': 'The screens at the computer are covered', off: 'Uncovered, and locked: type your password there', 'off-unlocked': 'The screens are uncovered',
        'keep-on': 'It stays on when you disconnect', 'keep-off': 'It ends a few minutes after you disconnect',
      }[action], action === 'off' ? 5000 : 2800);
      this.private = m;
    } catch (e) { toast(`That did not work: ${e.message}`, 5000); } finally { this.hiding = false; this.refresh?.(); }
  }

  privacy(e) {
    const state = this.hint(''), keep = make('input', { type: 'checkbox', role: 'switch' });
    keep.addEventListener('change', () => this.hide(keep.checked ? 'keep-on' : 'keep-off'));
    const turn = this.button('', () => this.hide(this.private?.on ? 'off' : keep.checked ? 'on' : 'on-timed'), 'main'), open = this.button('Turn off without locking', () => this.hide('off-unlocked'));
    this.body(e, 'Privacy screen', this.hint('Covers the monitors at the computer and switches off its keyboard and mouse. You go on working here.'), state, this.buttons(turn, open),
      make('label.row', {}, make('div.what', {}, make('span', {}, 'Stay covered when I disconnect'), make('small', {}, 'Otherwise it locks and ends a few minutes after you leave')), keep));
    return () => {
      const p = this.private || {};
      state.textContent = this.hiding ? 'One moment…' : p.on ? (p.keep ? 'It is on, and stays on when you disconnect.' : 'It is on, and ends a few minutes after you disconnect.') : 'It is off.';
      turn.textContent = p.on ? 'Turn off and lock' : 'Turn on';
      open.hidden = !p.on;
      for (const b of [turn, open, keep]) b.disabled = !!this.hiding;
      if (!this.hiding) keep.checked = !!p.keep;
    };
  }

  // ---- keys ----
  press(name, codes) {
    const { rd } = this;
    if (!rd.link.up) { rd.toast('Not connected'); return; }
    rd.send.chord(...codes);
    rd.toast(name, 1400);
  }

  shortcuts(e) {
    const { rd } = this, { settings } = rd;
    const key = ([name, codes]) => make('button.key', { type: 'button', onclick: () => { this.close(); this.press(name, codes); } }, make('b', {}, name), make('small', {}, written(codes)));
    const often = make('div.keys'), found = make('div.keys'), search = make('input.field', { type: 'search', placeholder: 'Search all shortcuts', autocomplete: 'off', autocapitalize: 'off', spellcheck: 'false', enterkeyhint: 'search' });
    const fill = () => {
      const all = this.all || [], same = (codes) => all.find((a) => a[1].length === codes.length && a[1].every((c) => codes.includes(c)));
      // (with other keys than usual here, if the desktop itself calls something by that name)
      const here = ([name, codes, always]) => (always || !all.length || same(codes) ? [name, codes] : all.find((a) => a[0].toLowerCase() === name.toLowerCase()));
      often.replaceChildren(...OFTEN.map(here).filter(Boolean).map(key));
      const q = search.value.trim().toLowerCase();
      found.replaceChildren(...(q ? all.filter(([n, c]) => `${n} ${written(c)}`.toLowerCase().includes(q)).slice(0, 60).map(key) : []));
      often.hidden = !!q;
      found.hidden = !q;
      if (q && !found.children.length) found.append(this.hint('The desktop has no such shortcut.'));
    };
    search.addEventListener('input', fill);
    const spaces = (label, hint, codes) => this.row(label, make('div.numbers', {}, ...[1, 2, 3, 4, 5].map((n) => make('button', { type: 'button', 'aria-label': `${label} ${n}`, onclick: () => this.press(`${label} ${n}`, [...codes, n + 1]) }, String(n)))), hint);
    const map = make('details', {}, make('summary', {}, 'What the keys of a keyboard mean'));
    const kept = () => ({ MetaLeft: 'Super', MetaRight: 'Super', AltLeft: 'Alt', AltRight: 'Alt', ControlLeft: 'Control', ControlRight: 'Control', CapsLock: 'CapsLock', ...settings.get('keymap') });
    const names = MAC || IOS ? { Meta: '⌘ Command', Alt: '⌥ Option', Control: '⌃ Control' } : { Meta: 'Windows / Super', Alt: 'Alt', Control: 'Ctrl' };
    for (const code of ['MetaLeft', 'MetaRight', 'AltLeft', 'AltRight', 'ControlLeft', 'ControlRight', 'CapsLock']) {
      const s = make('select', {}, ...Object.keys(MEANS).map((m) => make('option', { value: m }, { None: 'Nothing', Control: 'Ctrl', CapsLock: 'Caps Lock' }[m] || m)));
      s.value = kept()[code];
      s.addEventListener('change', () => settings.set('keymap', { ...kept(), [code]: s.value }));
      const [, what, side] = /^(.*?)(Left|Right)?$/.exec(code);
      map.append(this.row(names[what] ? `${names[what]}, ${side.toLowerCase()}` : 'Caps Lock', s));
    }
    this.body(e, 'Keys & shortcuts', search, often, found, spaces('Workspace', 'Go there', [S]), spaces('Move window', 'to another workspace', [S, U]),
      this.toggle('keysbar', 'Extra keys', 'A row with Esc, Tab, Ctrl, Alt, Super, Shift and arrows'), this.toggle('arrows', 'Arrow keys', 'Four large ones you can put anywhere'),
      navigator.keyboard?.lock ? this.toggle('captureKeys', 'System shortcuts in full screen', 'Cmd+Tab, Super and Alt+Tab go to the desktop') : null, map);
    fill();
    rd.link.ask({ do: 'shortcuts' }).then((m) => { this.all = m.all; fill(); }).catch(() => {});
  }

  // ---- the clipboard ----
  clipboard(e) {
    const { rd } = this, { clip } = rd, there = make('textarea.field', { readonly: '', rows: 3, placeholder: 'What you copy on the desktop shows up here' }), picture = make('img.picture', { alt: 'The copied picture', hidden: '' });
    const own = make('textarea.field', { rows: 3, placeholder: 'Write or paste something for the desktop' });
    const send = (f) => () => { if (own.value) { f(own.value); this.close(); } else rd.toast('There is nothing to send yet'); };
    this.body(e, 'Clipboard', this.title('Copied on the desktop'), there, picture, this.buttons(this.button('Copy to this device', () => (clip.last ? clip.copyHere() : rd.toast('Nothing was copied there yet')))),
      this.title('For the desktop'), own, this.buttons(this.button('Only send', send((t) => { clip.send(t); rd.toast('It lies on the desktop’s clipboard'); })), this.button('Send and paste', send((t) => clip.paste(t)), 'main')),
      this.title('How it is pasted there'), this.choice('pasteKeys', [['super', 'Super + V'], ['ctrl-shift', 'Ctrl + Shift + V'], ['ctrl', 'Ctrl + V']]),
      this.hint('Super + V pastes everywhere on Omarchy, in terminals too. On other desktops: Ctrl + Shift + V in terminals, Ctrl + V elsewhere.'),
      this.toggle('clipOffer', 'Offer what is copied there', 'A short note with “Copy here”'));
    let shown;
    return () => {
      const m = clip.last;
      if (shown === m) return;
      shown = m;
      there.hidden = !!m?.picture;
      picture.hidden = !m?.picture;
      if (m?.picture) picture.src = `/clip?picture=1&${now()}`;
      there.value = m?.secret ? '(hidden: it comes from a password manager)' : m?.text ?? '';
      if (m && !m.secret && !m.picture && typeof m.text !== 'string') clip.text().then((t) => { if (shown === m) there.value = t.slice(0, 200000); }, () => {});
    };
  }

  // ---- files ----
  files(e) {
    const { rd } = this, { files } = rd, where = make('div.path'), list = make('div.list');
    this.body(e, 'Files', this.buttons(this.button('Send files to the computer…', () => files.choose(), 'main')), this.hint(TOUCH ? 'They go to Downloads.' : 'They go to Downloads. You can also drop them on the window.'),
      this.title('On the computer'), where, list);
    const show = async (dir) => {
      let d;
      try { d = await files.list(dir); } catch (x) {
        if (dir) { show(''); return; }
        list.replaceChildren(this.hint(`This folder can’t be shown: ${x.message}`));
        return;
      }
      const step = (name, to) => make('button', { type: 'button', onclick: () => show(to) }, name), parts = d.dir ? d.dir.split('/') : [];
      where.replaceChildren(step('Home', ''), ...parts.flatMap((p, i) => [icon('right', 12, 2.4), step(p, parts.slice(0, i + 1).join('/'))]));
      const day = (t) => new Date(t * 1000).toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: '2-digit' });
      list.replaceChildren(...d.entries.map((f) => {
        const path = (d.dir ? d.dir + '/' : '') + f.name;
        return make('button.file', { type: 'button', onclick: () => (f.dir ? show(path) : files.get(path, f.name, f.size)) }, make('span.sign', {}, icon(f.dir ? 'files' : 'file', 19)),
          make('span.name', {}, f.name), make('small', {}, f.dir ? '' : `${size(f.size)} · ${day(f.mtime)}`));
      }));
      if (!d.entries.length) list.append(this.hint('This folder is empty.'));
      if (d.truncated) list.append(this.hint('These are the first 500.'));
      list.parentElement.scrollTop = 0;
    };
    files.changed = () => { if (e.isConnected) show(files.at); };
    show(files.at);
  }

  // ---- monitors ----
  displays(e) {
    const list = make('div.list'), note = this.hint('');
    this.body(e, 'Displays', list, note);
    let was = '';
    return () => {
      const m = this.monitors || { all: [] }, is = JSON.stringify(m);
      if (is === was) return;
      was = is;
      list.replaceChildren(...m.all.map((o) => make(`button.file${o.name === m.now ? '.on' : ''}`, { type: 'button', onclick: () => this.rd.link.ask({ do: 'watch', name: o.name }).catch((x) => this.rd.toast(x.message)) },
        make('span.sign', {}, icon('monitor', 19)), make('span.name', {}, o.label), make('small', {}, `${o.description ? o.description + ' · ' : ''}${o.w} × ${o.h}`))));
      note.textContent = m.privacy ? 'The privacy screen is on: these are private copies, the monitors themselves only show the cover.' : '';
    };
  }

  // ---- pointer and view ----
  pointing(e) {
    const { rd } = this, { settings, screen, zoom } = rd, percent = make('small');
    const all = this.slider({ min: 100, max: 400, step: 5, 'aria-label': 'Zoom' }, 100, (v) => zoom.to(v / 100, screen.middle));
    const swipe = this.row('One finger', this.choice('swipe', [['scroll', 'Scrolls'], ['drag', 'Drags']]), 'To do the other: touch and hold first');
    const mode = this.choice('mode', [['trackpad', 'Like a trackpad'], ['touch', 'Like a phone']], (m) => { rd.toast(m === 'touch' ? 'Tap where you want to click' : 'Swipe to move the pointer, tap to click'); rd.pointer.place(); });
    this.body(e, TOUCH ? 'Touch & pointer' : 'Mouse & view',
      ...(TOUCH ? [this.title('Your fingers work'), mode, swipe,
        this.row('Pointer speed', this.slider({ min: 0.5, max: 2.5, step: 0.1, 'aria-label': 'Pointer speed' }, settings.get('speed'), (v) => settings.set('speed', v))),
        this.toggle('typePill', 'Keyboard tab', 'The lower of the two at the right edge'), this.toggle('typeSelf', 'Keyboard opens by itself', 'When you tap into text')] : []),
      this.title('Zoom'), this.row(percent, all), this.buttons(...[['Fit', 1], ['150 %', 1.5], ['200 %', 2], ['300 %', 3]].map(([n, z]) => this.button(n, () => zoom.to(z, screen.middle))), this.button('Actual size', () => zoom.to(screen.actual, screen.middle))),
      this.toggle('minimap', 'Overview map', 'While zoomed in: a small map to look elsewhere'), this.toggle('smooth', 'Smooth when enlarged', 'Off: every pixel as a square'),
      ...(TOUCH && !rd.byMouse ? [] : [this.toggle('edgePan', 'Slide at the edges', 'While zoomed in: push the pointer against an edge'),
        this.row('Scrolling speed', this.slider({ min: 0.3, max: 3, step: 0.1, 'aria-label': 'Scrolling speed' }, settings.get('speedWheel'), (v) => settings.set('speedWheel', v)))]));
    return () => {
      percent.textContent = `${Math.round(screen.zoom * 100)} %`;
      all.max = Math.round(screen.most * 100);
      all.show(screen.zoom * 100);
      swipe.hidden = settings.get('mode') !== 'touch';
    };
  }

  // ---- sound, connection, numbers ----
  connection(e) {
    const { rd } = this, { settings, link, screen, film, sound } = rd, list = make('dl'), state = this.hint('');
    this.body(e, 'Sound & connection', this.toggle('sound', 'Hear the desktop', 'On this device'), this.row('Volume', this.slider({ min: 0, max: 1, step: 0.05, 'aria-label': 'Volume' }, settings.get('volume'), (v) => settings.set('volume', v))), state,
      this.toggle('saver', 'Use less data', 'Coarser while things move, and fewer pictures a second'),
      self.WebTransport ? this.toggle('direct', 'Direct line', 'Quicker on a phone network. Off: everything goes through the web server') : null,
      this.title('At the moment'), list);
    let pictures = link.stats.pictures, bytes = link.stats.bytes, at = now();
    return () => {
      const t = now(), s = (t - at) / 1000, p = screen.newest || {};
      if (s < 0.9 && list.children.length) return;
      const per = [(link.stats.pictures - pictures) / s, (link.stats.bytes - bytes) * 8 / 1000 / s];
      [pictures, bytes, at] = [link.stats.pictures, link.stats.bytes, t];
      state.textContent = `Sound: ${sound.words}`;
      const a = film.about || {}, rows = [
        ['There and back', link.trip ? `${link.trip.toFixed(link.trip < 10 ? 1 : 0)} ms` : '…'], ['Way', link.way?.kind === 'direct' ? 'direct (WebTransport)' : 'through the web server'],
        ['The line carries', link.rate ? `${Math.round(link.rate * 8 / 1000)} Mbit/s` : '…'], ['Now', `${Math.round(per[0])} pictures, ${per[1] < 1000 ? `${Math.round(per[1])} kbit` : `${(per[1] / 1000).toFixed(1)} Mbit`} a second`],
        ['Desktop', `${screen.size.w} × ${screen.size.h}`], ['Video', `${{ avc1: 'H.264', jpeg: 'plain pictures' }[a.codec?.split('.')[0]] || '…'}${film.ms ? `, unpacked in ${film.ms.toFixed(1)} ms` : ''}${p.q ? `, q ${p.q}` : ''}`],
        ['Sound', sound.plays ? `${sound.plain ? 'plain' : 'Opus'}, ${sound.about.store} ms in store, ${sound.about.missed} holes` : 'off'], ['Page', PAGE],
      ];
      list.replaceChildren(...rows.flatMap(([k, v]) => [make('dt', {}, k), make('dd', {}, v)]));
    };
  }

  // ---- a face instead of the password ----
  signing(e) {
    const { face, toast } = this.rd, turn = make('input', { type: 'checkbox', role: 'switch' }), others = make('div.list');
    const went = (f) => { this.working = true; this.refresh?.(); f.then(() => {}, (x) => toast(x.name === 'NotAllowedError' ? 'Not recognized, so nothing was changed' : x.name === 'InvalidStateError' ? 'This device has a key for this computer already' : `That did not work: ${x.message}`, 4500)).finally(() => { this.working = false; this.refresh?.(); }); };
    turn.addEventListener('change', () => went(turn.checked ? face.learn() : face.forget()));
    const title = this.title('Devices that can sign in');
    this.body(e, 'Signing in', make('label.row', {}, make('div.what', {}, make('span', {}, `Sign in with ${FACE}`), make('small', {}, 'On this device. The password goes on working')), turn), title, others,
      this.hint('This computer never learns what you look like. The device recognizes you and then opens with a key that works here only. If you lose a device, remove it here: that signs it out at once, and every browser that used the password.'));
    face.ready().catch(() => {});
    return () => {
      turn.checked = !!face.mine;
      turn.disabled = !!this.working;
      title.hidden = others.hidden = !face.all.length;
      others.replaceChildren(...face.all.map((k) => this.row(k.name || 'A device', this.button('Remove', () => went(face.forget(k.id))), `${k.id === face.mine ? 'this one, ' : ''}since ${new Date(k.since * 1000).toLocaleDateString()}`)));
    };
  }

  // ---- help ----
  help(e) {
    const table = (title, rows) => [this.title(title), make('table', {}, ...rows.map(([a, b]) => make('tr', {}, make('th', {}, a), make('td', {}, b))))];
    const fingers = [
      ...table('Like a trackpad', [['Swipe', 'moves the pointer'], ['Tap', 'clicks'], ['Touch and hold, then move', 'drags: windows, or to select text']]),
      ...table('Like a phone', [['Tap', 'clicks there'], ['Swipe', 'scrolls'], ['Touch and hold', 'then lift: right click. Then move: drag']]),
      ...table('Always', [['Two fingers', 'scroll; a tap is a right click; pinch to zoom'], ['Three fingers', 'up: keyboard. Down: this menu. To the side: next workspace. A tap: middle click'], ['Four fingers up', 'all windows'],
        ['The tabs at the right edge', 'the menu and the keyboard. Push them up or down if they are in the way']])];
    this.body(e, 'Help', ...(TOUCH ? fingers : []),
      ...table('Mouse and keyboard', [['Pinch on a trackpad', 'zooms. So do Ctrl+Alt with + and −; Ctrl+Alt+0 shows all, Ctrl+Alt+Z goes back and forth'],
        [MAC || IOS ? '⌘ C and ⌘ V' : 'Ctrl+C and Ctrl+V', 'work across both computers'], ['⌘ Command', 'is the Super key, ⌥ Option is Alt. Change it in Keys & shortcuts'], ['Keys your browser keeps', 'are in Keys & shortcuts, or use full screen (hold Esc to leave it)']]),
      ...(IOS && !APP ? table('On an iPhone', [['Without Safari’s bars', 'Share → Add to Home Screen, then open it from there'], ['Mouse', 'iOS gives web pages no pointer: turn on AssistiveTouch and choose “Like a phone”']]) : []));
  }
}
