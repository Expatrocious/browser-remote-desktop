// Session menu modelled on Chrome Remote Desktop: a tab on the right edge (or a
// three-finger swipe down) opens a side panel with Session options, Input controls,
// Send keys, Clipboard, Displays, Picture quality, Stats and Help, plus Disconnect.
// Also: toasts, an extra-keys bar above the phone keyboard, and the key-mapping dialog.
import { SOURCES, TARGETS, DEFAULT_MAP } from './input-keys.js';
import keysyms from '../core/input/keysymdef.js';
import { EXTRAS } from './keymap-extras.js';
import { icon } from './icons.js';

const host = (location.hostname.split('.')[0] || 'desktop');

function el(tag, attrs = {}, ...kids) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (k === 'class') e.className = v;
    else if (k === 'text') e.textContent = v;
    else if (k.startsWith('on')) e.addEventListener(k.slice(2), v);
    else if (v !== false && v !== null && v !== undefined) e.setAttribute(k, v === true ? '' : v);
  }
  for (const kid of kids.flat()) if (kid) e.append(kid.nodeType ? kid : document.createTextNode(kid));
  return e;
}

export function init(rd) {
  const K = rd.KeyTable;

  // ---------- toast ----------
  const toastEl = el('div', { id: 'rd-toast', role: 'status', 'aria-live': 'polite' });
  document.body.append(toastEl);
  let toastTimer = null;
  rd.toast = (text, ms = 2200, action = null) => {
    toastEl.replaceChildren(el('span', { text }));
    if (action) {
      toastEl.append(el('button', { type: 'button', text: action.label, onclick: (e) => { e.stopPropagation(); action.run(); hideToast(); } }));
    }
    toastEl.classList.add('on');
    toastEl.classList.toggle('interactive', !!action);
    clearTimeout(toastTimer);
    toastTimer = setTimeout(hideToast, action ? Math.max(ms, 6000) : ms);
  };
  function hideToast() { toastEl.classList.remove('on', 'interactive'); }

  // ---------- edge tab ----------
  // A slim pill on the right edge (CRD's tab, but smaller); tap it to open the menu, drag
  // it up or down to move it out of the way. Its touch area is much bigger than the pill
  // and runs to the very edge of the screen (rd.css has the sizes; 11/23 and 11/24 user
  // asks: easier to hit). A finger may wobble a little during a tap: only a clear
  // up/down move counts as a drag.
  const handle = el('button', { id: 'rd-handle', type: 'button', 'aria-label': 'Open session menu' },
    el('span', { class: 'grip', 'aria-hidden': 'true' }), el('span', { class: 'chev', 'aria-hidden': 'true' }, icon('chevronLeft', 12, 3)));
  document.body.append(handle);
  const handleTop = (f) => `calc(${(f * 100).toFixed(2)}% - var(--rd-handle-h) / 2)`;
  function placeHandle() {
    const f = Math.min(0.9, Math.max(0.1, +rd.settings.get('tabY', 0.5) || 0.5));
    handle.style.top = handleTop(f);
  }
  placeHandle();
  let hDrag = null, peekTimer = null;
  function peek(ms = 2500) {
    handle.classList.add('peek');
    clearTimeout(peekTimer);
    peekTimer = setTimeout(() => handle.classList.remove('peek'), ms);
  }
  handle.addEventListener('pointerdown', (e) => {
    e.preventDefault(); e.stopPropagation();
    hDrag = { id: e.pointerId, y0: e.clientY, moved: false, slop: e.pointerType === 'mouse' ? 5 : 14 };
    try { handle.setPointerCapture(e.pointerId); } catch (err) {}
    handle.classList.add('press');
    peek(4000);
  });
  handle.addEventListener('pointermove', (e) => {
    if (e.pointerType === 'mouse' && !hDrag) peek();
    if (!hDrag || hDrag.id !== e.pointerId) return;
    if (Math.abs(e.clientY - hDrag.y0) > hDrag.slop) hDrag.moved = true;
    if (hDrag.moved) {
      const f = Math.min(0.9, Math.max(0.1, e.clientY / window.innerHeight));
      handle.style.top = handleTop(f);
      hDrag.f = f;
    }
  });
  const hEnd = (e) => {
    if (!hDrag || hDrag.id !== e.pointerId) return;
    const d = hDrag; hDrag = null;
    handle.classList.remove('press');
    if (d.moved) { if (d.f) rd.settings.set('tabY', Math.round(d.f * 1000) / 1000); }
    else openPanel();
  };
  handle.addEventListener('pointerup', hEnd);
  handle.addEventListener('pointercancel', () => { hDrag = null; handle.classList.remove('press'); });
  for (const t of ['touchstart', 'touchmove']) handle.addEventListener(t, (e) => e.stopPropagation(), { passive: true });
  // A tap opens the menu on pointerup; the browser's own click for that tap would then land
  // on the scrim that just appeared under the finger and shut the menu again (seen 11/23:
  // open and close in the same 2 ms, so tapping the tab looked like it did nothing).
  // Cancelling touchend drops that click.
  handle.addEventListener('touchend', (e) => { e.stopPropagation(); if (e.cancelable) e.preventDefault(); }, { passive: false });

  // ---------- panel ----------
  // ignore a click in the first moments after opening: it belongs to the tap that opened it
  let panelOpenedAt = -1e9;
  const scrim = el('div', { id: 'rd-scrim', onclick: () => { if (performance.now() - panelOpenedAt > 450) closePanel(); } });
  const panel = el('aside', { id: 'rd-panel', 'aria-label': 'Session menu', 'aria-hidden': 'true' });
  document.body.append(scrim, panel);

  const statusDot = el('span', { class: 'rd-dot busy' });
  const statusText = el('span', { class: 'rd-status-text', text: 'Connecting…' });
  panel.append(el('header', {},
    el('div', { class: 'rd-title' }, el('strong', { text: host }), el('span', { class: 'rd-status' }, statusDot, statusText)),
    el('button', { type: 'button', class: 'rd-icon-btn', 'aria-label': 'Close menu', onclick: () => closePanel() }, icon('close', 20, 2.2)),
  ));
  const body = el('div', { class: 'rd-body' });
  panel.append(body);

  // Opening a section eases its contents in. Done here, not in CSS: Chrome stops restyling a
  // closed section's contents, so a CSS animation only played the first time it opened.
  const reduceMotion = window.matchMedia('(prefers-reduced-motion: reduce)');
  function section(title, open = false) {
    const det = el('details', { class: 'rd-section', open });
    det.append(el('summary', { text: title }));
    const content = el('div', { class: 'rd-section-body' });
    det.append(content);
    det.addEventListener('toggle', () => {
      if (!det.open || reduceMotion.matches || !content.animate) return;
      content.animate([{ opacity: 0, transform: 'translateY(-4px)' }, { opacity: 1, transform: 'none' }],
        { duration: 260, easing: 'cubic-bezier(0.22, 1, 0.36, 1)' });
    });
    body.append(det);
    return content;
  }
  function row(label, control, hint) {
    return el('div', { class: 'rd-row' }, el('div', { class: 'rd-row-label' }, el('span', { text: label }), hint ? el('small', { text: hint }) : null), control);
  }
  function toggle(key, def, onchange) {
    const input = el('input', { type: 'checkbox', role: 'switch' });
    input.checked = !!rd.settings.get(key, def);
    input.addEventListener('change', () => { rd.settings.set(key, input.checked); if (onchange) onchange(input.checked); });
    rd.settings.on(key, (v) => { input.checked = !!v; });   // stays right when changed elsewhere (the pad's ×)
    return el('label', { class: 'rd-switch' }, input, el('span', { class: 'rd-switch-ui', 'aria-hidden': 'true' }));
  }
  function segmented(options, current, onpick) {
    const wrap = el('div', { class: 'rd-seg', role: 'radiogroup' });
    const btns = options.map(([value, label]) => {
      const b = el('button', { type: 'button', role: 'radio', text: label, onclick: () => { set(value); onpick(value); } });
      b.dataset.value = value;
      return b;
    });
    function set(v) { btns.forEach(b => { const on = b.dataset.value === v; b.classList.toggle('on', on); b.setAttribute('aria-checked', on); }); }
    wrap.append(...btns); set(current);
    wrap.set = set;
    return wrap;
  }
  const button = (text, onclick, cls = '') => el('button', { type: 'button', class: `rd-btn ${cls}`, text, onclick });
  // Sliders paint the part left of the knob in the accent colour (rd.css reads --fill).
  const fillRange = (r) => {
    const min = +r.min || 0, max = +r.max || 100, v = Math.min(max, Math.max(min, +r.value));
    r.style.setProperty('--fill', `${max > min ? ((v - min) / (max - min)) * 100 : 0}%`);
  };
  document.addEventListener('input', (e) => { if (e.target.classList && e.target.classList.contains('rd-range')) fillRange(e.target); }, true);
  const slots = {};
  rd.ui = {
    row, button, fillRange,
    btns: (...b) => el('div', { class: 'rd-btns' }, ...b),
    switchFor: (input) => el('label', { class: 'rd-switch' }, input, el('span', { class: 'rd-switch-ui', 'aria-hidden': 'true' })),
    slot: (name) => slots[name] || null,
  };

  // ===== Show all windows (12/1, user request): the first thing in the menu =====
  // The desktop's Mission Control style overview (windows.js). Shown once the bridge says the
  // desktop has it; the four-finger swipe up is the shortcut, so the button names it.
  {
    const icon = el('span', { class: 'rd-quick-icon', 'aria-hidden': 'true' });
    icon.innerHTML = '<svg viewBox="0 0 24 24" width="22" height="22"><rect x="2.5" y="4" width="8.5" height="6.5" rx="1.6"/>' +
      '<rect x="13" y="4" width="8.5" height="6.5" rx="1.6"/><rect x="2.5" y="13.5" width="8.5" height="6.5" rx="1.6"/>' +
      '<rect x="13" y="13.5" width="8.5" height="6.5" rx="1.6"/></svg>';
    const quick = el('button', { type: 'button', id: 'rd-show-windows', class: 'rd-quick', hidden: true,
      onclick: () => { closePanel(); if (rd.showAllWindows) setTimeout(() => rd.showAllWindows(), 60); } },
      icon, el('span', { class: 'rd-quick-text' }, el('span', { text: 'Show all windows' }), el('small', { text: 'or swipe up with four fingers' })));
    body.append(quick);
    rd.on('overview-available', ({ ok }) => { quick.hidden = !ok; });
    // while it is up, the same button closes it (12/1 later, user request)
    rd.on('overview', ({ open }) => {
      const [title, hint] = quick.querySelector('.rd-quick-text').children;
      title.textContent = open ? 'Close all windows view' : 'Show all windows';
      hint.textContent = 'or swipe up with four fingers';
      quick.classList.toggle('on', open);
    });
  }

  // ===== Privacy screen =====
  // Covers physical displays with the screensaver and disables local keyboard/mouse while this
  // remote view keeps working. Supports staying locked after disconnect or unlocking in place.
  {
    const s = section('Privacy screen', true);
    const state = { on: false, keep: true, busy: false };
    const status = el('span', { class: 'rd-note', text: 'Checking…' });
    const keep = el('input', { type: 'checkbox', role: 'switch', checked: true });
    const toggle = button('Turn on', () => act(state.on ? 'off' : (keep.checked ? 'on' : 'on-timed')), 'primary');
    const plainOff = button('Turn off without locking', () => act('off-unlocked'));
    plainOff.style.display = 'none';

    function paint(data) {
      if (data && typeof data.on === 'boolean') state.on = data.on;
      if (data && typeof data.keep === 'boolean') state.keep = state.on ? data.keep : (data.keep || !state.on);
      status.dataset.on = state.on ? '1' : '0';
      status.textContent = state.busy ? 'Working…'
        : state.on ? (state.keep ? 'On, stays on if you disconnect' : 'On, ends a few minutes after you disconnect')
        : 'Off';
      toggle.textContent = state.on ? 'Turn off and lock' : 'Turn on';
      toggle.disabled = state.busy;
      plainOff.style.display = state.on ? '' : 'none';
      plainOff.disabled = state.busy;
      keep.checked = state.keep;
      keep.disabled = state.busy;
    }

    async function load() {
      try {
        const r = await fetch('/api/privacy', { cache: 'no-store' });
        if (!r.ok) throw new Error(r.status);
        const data = await r.json();
        const details = s.closest('details');
        if (details) details.hidden = !data.available;
        if (!data.available) return;
        paint(data);
      } catch (e) { status.textContent = e.message || 'Could not read privacy status'; }
    }

    async function act(action) {
      state.busy = true;
      paint();
      try {
        const res = await fetch('/api/privacy', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json', 'X-RD-Request': '1' },
          body: JSON.stringify({ action }),
        });
        const data = await res.json().catch(() => ({}));
        if (!res.ok) throw new Error(data.error || 'failed');
        paint(data);
        if (action === 'on' || action === 'on-timed') rd.toast(data.on ? 'Privacy screen on' : 'Could not turn on privacy screen');
        else if (action === 'off') rd.toast(data.on ? 'Could not turn it off' : 'Privacy screen off. The computer is locked: type your password to unlock.', 5000);
        else if (action === 'off-unlocked') rd.toast(data.on ? 'Could not turn it off' : 'Privacy screen off');
        else rd.toast(data.keep ? 'It will stay on after you disconnect' : 'It will end a few minutes after you disconnect');
      } catch (e) {
        status.textContent = e.message || 'Could not reach the computer';
        rd.toast('Could not update privacy screen');
      }
      state.busy = false;
      paint();
      setTimeout(loadDisplays, 800);
      setTimeout(load, 1200);
    }

    keep.addEventListener('change', () => {
      state.keep = keep.checked;
      act(keep.checked ? 'keep-on' : 'keep-off');
    });

    s.append(
      row('Physical screens', status),
      row('Keep locked when I disconnect', rd.ui.switchFor(keep)),
      el('p', { class: 'rd-note', text: 'On: the cover stays up after you disconnect so physical monitors never show the desktop. Off: it locks and ends a few minutes after you leave.' }),
      rd.ui.btns(toggle, plainOff)
    );
    rd.on('privacy-refresh', paint);
    rd.on('panel', ({ open }) => { if (open) load(); });
    rd.on('connect', load);
    load();
  }

  // ===== Session options =====
  {
    const s = section('Session options', true);
    const fsSupported = !!(document.fullscreenEnabled || document.webkitFullscreenEnabled);
    if (rd.standalone) {
      s.append(row('Full screen', el('span', { class: 'rd-note', text: 'On (home-screen app)' })));
    } else if (fsSupported) {
      const fs = el('input', { type: 'checkbox', role: 'switch' });
      fs.addEventListener('change', () => {
        const d = document;
        if (fs.checked) {
          const p = (d.documentElement.requestFullscreen || d.documentElement.webkitRequestFullscreen).call(d.documentElement);
          if (p && p.catch) p.catch(() => { fs.checked = false; });
        } else {
          const p = (d.exitFullscreen || d.webkitExitFullscreen).call(d);
          if (p && p.catch) p.catch(() => {});
        }
      });
      // In full screen, Chrome/Edge can send system shortcuts (Cmd+Tab, Super, Alt+Tab...) to
      // the desktop with the Keyboard Lock API, like CRD. Hold Esc to leave full screen.
      document.addEventListener('fullscreenchange', async () => {
        fs.checked = !!document.fullscreenElement;
        const kb = navigator.keyboard;
        if (!kb || !kb.lock) return;
        try {
          if (document.fullscreenElement && rd.settings.get('captureKeys', true)) {
            await kb.lock();
            rd.toast('Full screen: shortcuts go to the desktop. Hold Esc to exit.', 3500);
          } else kb.unlock();
        } catch (e) {}
      });
      s.append(row('Full screen', rd.ui.switchFor(fs)));
      if (navigator.keyboard && navigator.keyboard.lock) {
        s.append(row('Send system shortcuts in full screen', toggle('captureKeys', true), 'Cmd+Tab, Super and Alt+Tab reach the PC (Chrome/Edge)'));
      }
    } else {
      s.append(row('Full screen', el('span', { class: 'rd-note', text: 'See tip' }),
        rd.isIOS ? 'Safari → Share → Add to Home Screen, then open Desktop from your home screen' : 'Not available in this browser'));
    }
    s.append(row('Smooth scaling', toggle('smooth', true), 'Turn off for crisper text when zoomed in'));
  }

  // ===== Zoom =====
  {
    const s = section('Zoom', true);
    const slider = el('input', { type: 'range', min: '100', max: '400', step: '5', class: 'rd-range', 'aria-label': 'Zoom' });
    const label = el('span', { class: 'rd-note', text: '100%' });
    const syncZoom = () => {
      const max = Math.round((rd.maxZoom ? rd.maxZoom() : 4) * 100);
      slider.max = String(max);
      slider.value = String(Math.round((rd.view.zoom || 1) * 100));
      label.textContent = slider.value + '%';
      fillRange(slider);
    };
    slider.addEventListener('input', () => { if (rd.zoomTo) rd.zoomTo(+slider.value / 100); label.textContent = slider.value + '%'; });
    rd.on('zoom', syncZoom); rd.on('connect', syncZoom); rd.on('panel', ({ open }) => { if (open) syncZoom(); });
    s.append(el('div', { class: 'rd-zoomrow' }, slider, label));
    s.append(el('div', { class: 'rd-btns' },
      button('Fit', () => rd.setZoom && rd.setZoom(1)),
      button('150%', () => rd.zoomTo && rd.zoomTo(1.5)),
      button('200%', () => rd.zoomTo && rd.zoomTo(2)),
      button('300%', () => rd.zoomTo && rd.zoomTo(3)),
      button('Actual size', () => rd.actualSize && rd.actualSize())));
    s.append(row('Overview map', toggle('minimap', true), 'While zoomed in: drag the box on the little map to look elsewhere'));
    s.append(row('Slide at the edges', toggle('edgePan', true), 'With a mouse or trackpad: push the pointer against an edge to move the view'));
    s.append(el('small', { class: 'rd-hint', text: 'Pinch to zoom (also on a Mac trackpad). Keyboard: Ctrl+Alt + = / \u2212 / 0, and Ctrl+Alt+Z flips between the whole screen and your last zoom.' }));
  }

  // ===== Input controls =====
  let modeSeg;
  {
    const s = section('Input controls', true);
    modeSeg = segmented([['trackpad', 'Trackpad'], ['touch', 'Touch']], rd.settings.get('mode', 'trackpad'), (m) => {
      rd.setMode && rd.setMode(m);
      rd.toast(m === 'trackpad' ? 'Trackpad mode: swipe to move, tap to click' : 'Touch mode: tap where you want to click');
    });
    s.append(row('Mouse mode', modeSeg, 'Trackpad: move a cursor like a laptop trackpad. Touch: tap exactly where you want.'));
    s.append(row('Keyboard', el('div', { class: 'rd-btns' }, button('Show keyboard', () => { closePanel(); showKeyboard(); }), button('Key mappings…', () => openKeymap())),
      'A Bluetooth keyboard works directly. Swipe up with 3 fingers to show the on-screen keyboard.'));
    s.append(row('Extra keys bar', toggle('keysbar', false), 'Esc, Tab, Ctrl, Alt, Super, Shift and arrows. Only shown while this is on (above the phone keyboard when it is open).'));
    s.append(row('Arrow keys', toggle('arrows', false), 'A big ← ↑ ↓ → pad you can drag anywhere. Hold a key to repeat it. Hide it here or with its ×.'));
  }
  rd.on('mode', ({ mode }) => modeSeg && modeSeg.set(mode));

  // ===== Send keys =====
  // Omarchy runs on shortcuts, and on a phone or another computer many of them never
  // reach the desktop (the device keeps Cmd+Space, Cmd+Tab... for itself). Every
  // essential one is a button here, named by what it does (11/23, user request: everything
  // important must be doable with the mouse over the remote desktop). Matches the
  // desktop's bindings (`omarchy menu keybindings --print`).
  {
    const s = section('Send keys');
    const kc = (ch) => [ch.charCodeAt(0), 'Key' + ch.toUpperCase()];
    const dg = (n) => [0x30 + n, 'Digit' + n];
    const SUPER = [K.XK_Super_L, 'MetaLeft'], CTRL = [K.XK_Control_L, 'ControlLeft'], ALT = [K.XK_Alt_L, 'AltLeft'], SHIFT = [K.XK_Shift_L, 'ShiftLeft'];
    const combos = [
      ['Omarchy menu', 'Super + Space', [SUPER, [K.XK_space, 'Space']]],
      ['System menu', 'Super + Esc: lock, restart, shut down', [SUPER, [K.XK_Escape, 'Escape']]],
      ['Terminal', 'Super + Enter', [SUPER, [K.XK_Return, 'Enter']]],
      ['Browser', 'Super + Shift + B', [SUPER, SHIFT, kc('b')]],
      ['Files', 'Super + Shift + F', [SUPER, SHIFT, kc('f')]],
      ['Close window', 'Super + W', [SUPER, kc('w')]],
      ['Full screen', 'Super + F', [SUPER, kc('f')]],
      ['Float / tile', 'Super + T', [SUPER, kc('t')]],
      ['Next window', 'Super + Tab', [SUPER, [K.XK_Tab, 'Tab']]],
      ['Switch window', 'Alt + Tab', [ALT, [K.XK_Tab, 'Tab']]],
      ['Clipboard history', 'Super + Ctrl + V', [SUPER, CTRL, kc('v')]],
      ['Emojis', 'Super + Ctrl + E', [SUPER, CTRL, kc('e')]],
      ['Screenshot', 'Print Screen', [[K.XK_Print, 'PrintScreen']]],
      ['All shortcuts', 'Super + K', [SUPER, kc('k')]],
      ['Lock screen', 'Super + Ctrl + L', [SUPER, CTRL, kc('l')]],
      ['Clear notifications', 'Super + Shift + ,', [SUPER, SHIFT, [0x2c, 'Comma']]],
      ['Super key', 'Super alone', [SUPER]],
      ['Esc', null, [[K.XK_Escape, 'Escape']]],
      ['Copy', 'Ctrl + C', [CTRL, kc('c')]],
      ['Paste', 'Ctrl + V', [CTRL, kc('v')]],
      ['Paste in terminal', 'Ctrl + Shift + V', [CTRL, SHIFT, kc('v')]],
      ['Close all windows', 'Ctrl + Alt + Del', () => rd.rfb && rd.connected() && rd.rfb.sendCtrlAltDel(), 'danger'],
    ];
    const grid = el('div', { class: 'rd-keygrid' });
    for (const [label, sub, combo, cls] of combos) {
      grid.append(el('button', { type: 'button', class: 'rd-key' + (cls ? ' ' + cls : ''), onclick: () => {
        const ok = typeof combo === 'function' ? (combo(), rd.connected()) : rd.sendCombo(combo);
        rd.toast(ok ? `Sent ${sub || label}` : 'Not connected');
      } }, el('strong', { text: label }), sub ? el('small', { text: sub }) : null));
    }
    s.append(grid);
    // workspaces: Super + 1..5 goes there, Super + Shift + 1..5 takes the window along
    const wsRow = (title, hint, mods) => el('div', { class: 'rd-wsrow' },
      el('div', { class: 'rd-row-label' }, el('span', { text: title }), el('small', { text: hint })),
      el('div', { class: 'rd-ws' }, ...[1, 2, 3, 4, 5].map((n) => el('button', { type: 'button', class: 'rd-key rd-wsbtn', 'aria-label': `${title} ${n}`, text: String(n),
        onclick: () => rd.toast(rd.sendCombo([...mods, dg(n)]) ? `${title} ${n}` : 'Not connected') }))));
    s.append(wsRow('Go to workspace', 'Super + 1 to 5', [SUPER]), wsRow('Move window to workspace', 'Super + Shift + 1 to 5', [SUPER, SHIFT]));
  }

  // ===== Sound / Files (filled by audio.js and files.js) =====
  slots.sound = section('Sound');
  slots.files = section('Files');

  // ---------- paste on the desktop ----------
  // Pastes what was just put on the desktop's clipboard. The PC only takes UTF-8 text after a
  // round trip (noVNC offers it, the server asks for it), so wait about two round trips first,
  // or the old clipboard is pasted. Default key: Omarchy's universal paste, Super+V, which
  // works in terminals and apps alike. 12/1, user report: "Send and paste" pressed Ctrl+V
  // after 0.12 s; in a terminal Ctrl+V is bash's "insert the next key literally", so the paste
  // that followed showed up as ^[[200~text~ (its bracketed-paste markers typed out).
  const PASTE_KEYS = {
    super: [[K.XK_Super_L, 'MetaLeft'], [0x76, 'KeyV']],
    'ctrl-shift': [[K.XK_Control_L, 'ControlLeft'], [K.XK_Shift_L, 'ShiftLeft'], [0x56, 'KeyV']],
    ctrl: [[K.XK_Control_L, 'ControlLeft'], [0x76, 'KeyV']],
  };
  function pasteOnDesktop() {
    const wait = Math.min(1500, Math.max(300, 2 * (rd.lastPing || 100) + 150));
    setTimeout(() => rd.sendCombo(PASTE_KEYS[rd.settings.get('pasteKeys', 'super')] || PASTE_KEYS.super), wait);
  }
  rd.pasteOnDesktop = pasteOnDesktop;

  // ===== Clipboard =====
  let remoteClip = '';
  const remoteBox = el('textarea', { class: 'rd-text', readonly: true, rows: 3, placeholder: 'Copy something on the desktop and it shows up here' });
  const localBox = el('textarea', { class: 'rd-text', rows: 3, placeholder: 'Type or paste text to send to the desktop' });
  {
    const s = section('Clipboard');
    s.append(el('div', { class: 'rd-label', text: 'Copied on the desktop' }), remoteBox,
      el('div', { class: 'rd-btns' }, button('Copy to this device', () => copyToDevice(remoteBox.value))));
    s.append(el('div', { class: 'rd-label', text: 'Send to the desktop' }), localBox,
      el('div', { class: 'rd-btns' },
        button('Paste from this device', async () => {
          try { localBox.value = await navigator.clipboard.readText(); } catch (e) { rd.toast('This browser would not share its clipboard. Paste into the box instead.'); }
        }),
        button('Send', () => sendClip(false)),
        button('Send and paste', () => sendClip(true), 'primary')));
    s.append(row('Paste with', segmented([['super', 'Super+V'], ['ctrl-shift', 'Ctrl+Shift+V'], ['ctrl', 'Ctrl+V']],
      rd.settings.get('pasteKeys', 'super'), (v) => rd.settings.set('pasteKeys', v)),
      'Super+V is Omarchy’s paste for every app, terminals included. Elsewhere: Ctrl+Shift+V in terminals, Ctrl+V in apps'));
    s.append(el('small', { class: 'rd-hint', text: 'Text copied on the desktop is offered here automatically. "Send and paste" also pastes it on the desktop.' }));
  }
  async function copyToDevice(text) {
    if (!text) { rd.toast('Nothing copied on the desktop yet'); return; }
    try { await navigator.clipboard.writeText(text); rd.toast('Copied to this device'); }
    catch (e) { remoteBox.focus(); remoteBox.select(); rd.toast('Selected: use Copy from the menu'); }
  }
  function sendClip(paste) {
    const text = localBox.value;
    if (!text) { rd.toast('Nothing to send'); return; }
    if (!rd.connected()) { rd.toast('Not connected'); return; }
    rd.rfb.clipboardPasteFrom(text);
    if (paste) {
      closePanel();
      pasteOnDesktop();
    }
    rd.toast(paste ? 'Sent and pasted' : 'Sent to the desktop clipboard');
  }
  rd.on('clipboard', ({ text }) => {
    if (typeof text !== 'string' || text === remoteClip) return;
    remoteClip = text; remoteBox.value = text;
    if (rd.settings.get('clipOffer', true) && text.trim()) {
      const preview = text.length > 40 ? text.slice(0, 40) + '…' : text;
      rd.toast(`Desktop copied “${preview}”`, 6000, { label: 'Copy here', run: () => copyToDevice(text) });
    }
  });

  // ===== Displays =====
  const displayBox = el('div', { class: 'rd-displays' });
  {
    const s = section('Displays');
    s.append(displayBox);
  }
  async function loadDisplays() {
    try {
      const r = await fetch('/api/displays', { cache: 'no-store' });
      if (!r.ok) throw new Error(r.status);
      const d = await r.json();
      displayBox.replaceChildren();
      const outs = Array.isArray(d.outputs) ? d.outputs : [];
      if (d.privacy) displayBox.append(el('small', { class: 'rd-hint', text: 'Privacy screen is on: these are private copies of your monitors. Physical screens show only the cover.' }));
      if (outs.length <= 1) {
        const shown = outs[0] ? (outs[0].label || outs[0].name) : '';
        displayBox.append(el('small', { class: 'rd-hint', text: outs.length ? `Showing ${shown} (${outs[0].width}×${outs[0].height}). Connect another monitor to choose between them.` : 'No displays found.' }));
        return;
      }
      for (const o of outs) {
        const b = el('button', { type: 'button', class: 'rd-display' + (o.name === d.current ? ' on' : ''), onclick: () => pickDisplay(o.name) },
          el('strong', { text: o.label || o.name }), el('small', { text: `${o.description || ''} ${o.width}×${o.height}`.trim() }));
        displayBox.append(b);
      }
    } catch (e) {
      displayBox.replaceChildren(el('small', { class: 'rd-hint', text: 'Could not list displays.' }));
    }
  }
  async function pickDisplay(name) {
    try {
      const r = await fetch('/api/displays', { method: 'POST', headers: { 'Content-Type': 'application/json', 'X-RD-Request': '1' }, body: JSON.stringify({ name }) });
      rd.toast(r.ok ? `Showing ${name}` : 'Could not switch display');
      setTimeout(loadDisplays, 600);
    } catch (e) { rd.toast('Could not switch display'); }
  }

  // ===== Picture quality =====
  const QUALITY = { best: [9, 1], balanced: [6, 2], saver: [2, 9] };
  function applyQuality() {
    const r = rd.rfb; if (!r) return;
    const [q, c] = QUALITY[rd.settings.get('quality', 'balanced')] || QUALITY.balanced;
    try { r.qualityLevel = q; r.compressionLevel = c; } catch (e) {}
  }
  {
    const s = section('Picture quality');
    s.append(row('Quality', segmented([['best', 'Best'], ['balanced', 'Balanced'], ['saver', 'Data saver']], rd.settings.get('quality', 'balanced'),
      (v) => { rd.settings.set('quality', v); applyQuality(); }), 'Data saver helps on a slow mobile connection'));
    if (rd.video && rd.video.possible) s.append(row('Picture sent as', segmented([['on', 'Video'], ['off', 'Still pictures']], rd.video.on() ? 'on' : 'off',
      (v) => rd.video.set(v === 'on')), 'Video is quicker. Still pictures work in every browser'));
  }
  rd.on('connect', applyQuality);

  // ===== Stats for nerds =====
  const stats = el('dl', { class: 'rd-stats' });
  { section('Stats for nerds').append(stats); }
  function renderStats() {
    const { w, h } = rd.fb();
    const items = [
      ['Status', rd.connected() ? 'Connected' : 'Not connected'],
      ['Desktop size', rd.connected() ? `${w} × ${h}` : '—'],
      ['Round trip', rd.lastPing ? `${rd.lastPing} ms` : '—'],
      ['Zoom', `${Math.round((rd.view.zoom || 1) * 100)}%`],
      ['Mouse mode', rd.mode ? rd.mode() : '—'],
      ['Mouse attached', rd.mouseActive ? 'yes' : 'no'],
      ['Picture', `${rd.settings.get('quality', 'balanced')}, ${rd.video && rd.video.running() ? 'video' : 'still pictures'}`],
      ['Sound', rd.audio && rd.audio.running ? `${rd.audio.codec}, ${(rd.audioStats || {}).bufferedMs || 0} ms buffer, ${(rd.audioStats || {}).underruns || 0} gaps` : 'off'],
      ['Connection', `${location.protocol === 'https:' ? 'HTTPS' : 'HTTP'} via ${location.host}`],
    ];
    stats.replaceChildren(...items.flatMap(([k, v]) => [el('dt', { text: k }), el('dd', { text: v })]));
  }

  // ===== Help =====
  {
    const s = section('Help');
    const table = (title, rows) => el('div', { class: 'rd-help' }, el('div', { class: 'rd-label', text: title }),
      el('table', {}, ...rows.map(([a, b]) => el('tr', {}, el('th', { text: a }), el('td', { text: b })))));
    s.append(
      table('Trackpad mode', [['Swipe', 'Move the mouse'], ['Tap', 'Click'], ['Tap with 2 fingers', 'Right-click'],
        ['Tap with 3 fingers', 'Middle-click'], ['Pinch and stretch', 'Zoom where your fingers are'], ['Swipe with 2 fingers', 'Scroll'],
        ['Touch and hold until a gray circle appears, then drag', 'Drag (select text, move windows)']]),
      table('Touch mode', [['Tap', 'Click there'], ['Drag', 'Drag from there'], ['Touch and hold', 'Right-click there'],
        ['Tap with 2 fingers', 'Right-click'], ['Pinch and stretch', 'Zoom'], ['Drag with 2 fingers', 'Pan when zoomed in, scroll otherwise']]),
      table('Anywhere', [['Swipe up with 4 fingers', 'Show all windows (tap one to bring it to the front)'],
        ['Swipe up with 3 fingers', 'Show the keyboard'], ['Swipe down with 3 fingers', 'Open this menu'],
        ['Swipe in from the right edge', 'Open this menu'], ['Tab on the right edge', 'Tap on or near it: open this menu. Drag up or down: move it'],
        ['Arrow keys pad', 'Input controls → Arrow keys. Hold a key to repeat it; drag the dots to move the pad']]),
      table('Zoomed in', [['Overview map (bottom left)', 'Drag the box or tap to look elsewhere'], ['Trackpad mode', 'The view follows the cursor'],
        ['Touch mode', 'Drag with two fingers to move around'], ['Mouse or Mac trackpad', 'Push the pointer against an edge; pinch to zoom'],
        ['Ctrl+Alt+Z', 'Whole screen \u2194 your last zoom'], ['Ctrl+Alt + = / \u2212 / 0', 'Zoom in / out / fit']]),
      table('Mouse and keyboard', [
        ['Android, iPad, laptop', 'Mouse points directly, with hover, right-click and scroll wheel'],
        ['iPhone', 'iOS has no mouse pointer for web pages: turn on Settings → Accessibility → Touch → AssistiveTouch, use Touch mode, and set the secondary button to Long Press for right-click'],
        ['Keyboard', '\u2318 Cmd sends Super (Omarchy), \u2325 Option sends Alt. Change it in Key mappings. Shortcuts the phone or browser keeps for itself (like \u2318 Tab, \u2318 W) are in Send keys.'],
        ['Mac', 'Pinch on the trackpad to zoom. In Chrome, full screen also sends \u2318 Tab and other system shortcuts to the PC (hold Esc to leave).'],
      ]),
    );
  }

  // ===== footer =====
  panel.append(el('footer', {},
    button('Disconnect', async () => {
      closePanel();
      const privacyOn = document.querySelector('#rd-panel [data-on="1"]');
      const keep = [...document.querySelectorAll('#rd-panel input[type="checkbox"]')].find((el) => el.closest('.rd-row') && /Keep locked/.test(el.closest('.rd-row').textContent));
      if (privacyOn && keep && keep.checked) {
        await fetch('/api/privacy', { method: 'POST', headers: { 'Content-Type': 'application/json', 'X-RD-Request': '1' }, body: JSON.stringify({ action: 'keep-on' }) }).catch(() => {});
      }
      rd.UI.disconnect();
    }, 'danger'),
    el('form', { method: 'post', action: '/logout', class: 'rd-inline' }, el('button', { type: 'submit', class: 'rd-btn', text: 'Sign out' })),
  ));

  // ---------- open / close ----------
  let statsTimer = null;
  function openPanel() {
    panelOpenedAt = performance.now();
    panel.classList.add('on'); scrim.classList.add('on'); handle.classList.add('hidden');
    panel.setAttribute('aria-hidden', 'false');
    renderStats(); loadDisplays();
    clearInterval(statsTimer); statsTimer = setInterval(renderStats, 2000);
    rd.emit('panel', { open: true });
  }
  function closePanel() {
    panel.classList.remove('on'); scrim.classList.remove('on'); handle.classList.remove('hidden');
    panel.setAttribute('aria-hidden', 'true');
    clearInterval(statsTimer);
    if (document.activeElement && panel.contains(document.activeElement)) document.activeElement.blur();
    rd.emit('panel', { open: false });
    setTimeout(() => rd.focusRemote(), 30);
  }
  rd.openPanel = openPanel; rd.closePanel = closePanel;
  rd.on('request-menu', () => openPanel());
  document.addEventListener('keydown', (e) => { if (e.key === 'Escape' && panel.classList.contains('on')) { e.preventDefault(); closePanel(); } }, true);

  // ---------- connection status ----------
  function setStatus(text, ok) { statusText.textContent = text; statusDot.classList.toggle('ok', !!ok); statusDot.classList.remove('busy'); }
  rd.on('connect', () => {
    setStatus('Connected', true);
    handle.classList.add('ready');
    peek(3000);
    if (!rd.settings.get('seenIntro', false)) {
      rd.settings.set('seenIntro', true);
      rd.toast('Tap the tab on the right for the menu. Swipe to move, tap to click.', 4500);
    }
  });
  rd.on('disconnect', () => setStatus('Disconnected', false));

  // ---------- noVNC's disconnected screen (restyled in rd.css) ----------
  // After Disconnect noVNC shows its own logo and a Connect button. Say what happened instead.
  {
    const dlg = document.getElementById('noVNC_connect_dlg');
    if (dlg && !dlg.querySelector('.rd-conn-icon')) {
      dlg.prepend(el('span', { class: 'rd-conn-icon', 'aria-hidden': 'true' }, icon('monitor', 28, 1.9)),
        el('h2', { text: 'Disconnected' }), el('p', { text: 'Your desktop is still running. Tap Connect to see it again.' }));
    }
  }

  // ---------- tab title ----------
  // noVNC names the tab after the VNC server ("WayVNC - noVNC"); name it after the computer.
  const pageTitle = `${host} · Remote desktop`;
  const setTitle = () => { if (document.title !== pageTitle) document.title = pageTitle; };
  setTitle();
  rd.on('rfb', ({ rfb }) => rfb.addEventListener('desktopname', () => setTimeout(setTitle, 0)));
  rd.on('connect', () => setTimeout(setTitle, 0));

  // ---------- on-screen keyboard + extra keys bar ----------
  const kbInput = () => document.getElementById('noVNC_keyboardinput');
  function keyboardOpen() { const i = kbInput(); return !!i && document.activeElement === i; }
  function showKeyboard() {
    try { rd.UI.showVirtualKeyboard(); } catch (e) {}
    const i = kbInput();
    if (i && document.activeElement !== i) { try { i.focus(); } catch (e) {} }
    updateKeysBar();
  }
  function hideKeyboard() {
    try { rd.UI.hideVirtualKeyboard(); } catch (e) {}
    const i = kbInput();
    if (i && document.activeElement === i) i.blur();
    updateKeysBar();
    setTimeout(() => rd.focusRemote(), 30);
  }
  rd.showKeyboard = showKeyboard;
  rd.hideKeyboard = hideKeyboard;
  rd.on('request-keyboard', () => showKeyboard());

  // Phone keyboard: send the characters typed, never key positions guessed from them.
  // On iOS every tap on the on-screen keyboard first fires a keydown whose `code` and
  // `keyCode` Safari makes up from the character (WebKit gives an on-screen key the
  // position of the unshifted key and ignores Shift). noVNC's own handler on this box
  // sent that position, and wayvnc types a key position as it is (QEMU extended key
  // events: the character itself is dropped), so symbols on the 123 page came out as
  // other keys: "?" as "/", "!" as "1" or "\" (user reports 11/23 and 11/24). noVNC also
  // cancelled the keydown, so the browser never reported the text and the 11/23 fix
  // below never ran for real taps (its tests typed with insertText, which has no keydown).
  // Now a key press that produces text never reaches noVNC and is not cancelled: the
  // browser reports the text in beforeinput, it goes out as characters (keysyms), and
  // wayvnc picks the key and adds Shift itself. Cancelling beforeinput leaves the hidden
  // box untouched, so noVNC's before/after comparison never runs for these. Named keys
  // (Enter, Backspace, Tab, Esc, arrows) and shortcuts with Ctrl, Alt or Cmd still go
  // through noVNC by physical key; IME composition (Japanese, Chinese...) still goes
  // through noVNC's comparison.
  {
    const box = kbInput();
    if (box) {
      for (const [k, v] of Object.entries({ autocorrect: 'off', autocapitalize: 'off', autocomplete: 'off', spellcheck: 'false' })) box.setAttribute(k, v);
      box.style.fontSize = '16px';   // iOS zooms the whole page into text boxes smaller than 16px
      let sentAt = -1e9;
      // 1) Key presses that type text skip noVNC. Capture on window runs before noVNC's
      //    listener on the box; no preventDefault, so the browser goes on to beforeinput.
      //    Key-ups still reach noVNC: it only releases keys it pressed itself.
      const typesText = (e) => {
        if (e.ctrlKey || e.altKey || e.metaKey) return false;          // a shortcut: by physical key
        const k = e.key;
        if (e.isComposing || e.keyCode === 229 || k === 'Process' || k === 'Unidentified' || k === 'Dead') return true;
        // anything but a named key (Enter, ArrowLeft, F5, Shift...) is text: one character,
        // a space, or an emoji made of several code points
        return typeof k === 'string' && k.length > 0 && !/^[A-Z][A-Za-z0-9]+$/.test(k);
      };
      window.addEventListener('keydown', (e) => { if (e.target === box && typesText(e)) e.stopImmediatePropagation(); }, true);

      // 2) What the browser is about to insert goes to the desktop as characters.
      // A keyboard always types straight quotes; iOS Smart Punctuation would send curly
      // ones, which the desktop's keymap does not have.
      const PLAIN = { '‘': "'", '’': "'", '‚': "'", '‛': "'", '′': "'",
        '“': '"', '”': '"', '„': '"', '‟': '"', '″': '"' };
      // While sticky Ctrl/Alt/Super/Shift (extra keys bar) are on, a character is part of a
      // shortcut, so it goes by key position on the desktop's US layout: wayvnc keeps held
      // modifiers for a position, but drops them when it has to change Shift for a character
      // (sticky Ctrl + Shift + "v" would type a plain "v").
      const US = new Map([[' ', ['Space', false]]]);
      for (let i = 0; i < 26; i++) {
        const c = String.fromCharCode(97 + i), code = 'Key' + c.toUpperCase();
        US.set(c, [code, false]); US.set(c.toUpperCase(), [code, true]);
      }
      [...'1234567890'].forEach((d, i) => { US.set(d, ['Digit' + d, false]); US.set('!@#$%^&*()'[i], ['Digit' + d, true]); });
      for (const [plain, shifted, code] of [['-', '_', 'Minus'], ['=', '+', 'Equal'], ['[', '{', 'BracketLeft'], [']', '}', 'BracketRight'],
        ['\\', '|', 'Backslash'], [';', ':', 'Semicolon'], ["'", '"', 'Quote'], ['`', '~', 'Backquote'], [',', '<', 'Comma'],
        ['.', '>', 'Period'], ['/', '?', 'Slash']]) { US.set(plain, [code, false]); US.set(shifted, [code, true]); }
      const stickyOn = () => Object.values(rd.sticky || {}).some(Boolean);
      function typeChar(ch) {
        if (ch === '\n') { rd.rfb.sendKey(K.XK_Return, 'Enter'); return; }
        if (ch === '\t') { rd.rfb.sendKey(K.XK_Tab, 'Tab'); return; }
        const keysym = keysyms.lookup(ch.codePointAt(0));
        if (!keysym) return;
        const pos = stickyOn() && US.get(ch);
        if (!pos) { rd.rfb.sendKey(keysym, undefined); return; }   // a character: wayvnc finds the key
        const addShift = pos[1] && !rd.sticky.Shift;
        if (addShift) rd.rfb.sendKey(K.XK_Shift_L, 'ShiftLeft', true);
        rd.rfb.sendKey(keysym, pos[0]);
        if (addShift) rd.rfb.sendKey(K.XK_Shift_L, 'ShiftLeft', false);
      }
      // The desktop's keyboard (wayvnc) is the US layout plus the extra characters listed in
      // keymap-extras.js, generated with that layout (€ £ ¥ •, accents, Cyrillic...; 11/24,
      // ../keymap/make-keymap.py). Anything else (emoji, other scripts) gets a toast offering
      // to paste it instead (Omarchy's universal paste, Super+V, also works in terminals).
      // Only on request: it replaces what is on the desktop's clipboard.
      const typeable = (ch) => ch === '\n' || ch === '\t' || (ch >= ' ' && ch <= '~') || EXTRAS.has(ch);
      function offerPaste(text) {
        const shown = text.length > 24 ? text.slice(0, 24) + '…' : text;
        rd.toast(`“${shown}” isn’t on the PC’s keyboard`, 6000, { label: 'Paste it', run: () => {
          if (!rd.connected()) { rd.toast('Not connected'); return; }
          rd.rfb.clipboardPasteFrom(text);
          pasteOnDesktop();
        } });
      }
      const TEXT_INPUTS = new Set(['insertText', 'insertReplacementText', 'insertFromPaste', 'insertFromDrop', 'insertFromYank']);
      box.addEventListener('beforeinput', (e) => {
        if (!rd.rfb || !rd.connected() || e.isComposing) return;
        const t = e.inputType;
        let run = null;
        if (TEXT_INPUTS.has(t)) {
          let text = (typeof e.data === 'string' && e.data) || (e.dataTransfer && e.dataTransfer.getData('text/plain')) || '';
          text = Array.from(text.replace(/\r\n?/g, '\n')).slice(0, 2000).map((ch) => PLAIN[ch] || ch);   // a paste is typed key by key: keep it sane
          // all or nothing, so the order of what was typed never gets mixed up
          if (text.length) run = text.every(typeable) ? () => text.forEach(typeChar) : () => offerPaste(text.join(''));
        } else if (t === 'insertLineBreak' || t === 'insertParagraph') {
          run = () => rd.rfb.sendKey(K.XK_Return, 'Enter');
        } else if (t === 'deleteContentBackward') {
          run = () => rd.rfb.sendKey(K.XK_BackSpace, 'Backspace');
        } else if (t === 'deleteContentForward') {
          run = () => rd.rfb.sendKey(K.XK_Delete, 'Delete');
        } else if (t === 'deleteWordBackward') {
          run = () => rd.sendCombo([[K.XK_Control_L, 'ControlLeft'], [K.XK_BackSpace, 'Backspace']]);
        } else if (t === 'historyUndo' || t === 'historyRedo') {
          e.preventDefault();          // iOS shake / three-finger swipe: keep the hidden box as it is
          return;
        }
        if (!run) return;
        e.preventDefault();
        sentAt = performance.now();
        run();
      });
      // If a browser changes the box anyway, keep noVNC from sending it a second time.
      document.addEventListener('input', (e) => {
        if (e.target !== box || performance.now() - sentAt > 150) return;
        e.stopImmediatePropagation();
        try { rd.UI.keyboardinputReset(); } catch (err) {}
      }, true);
    }
  }

  const bar = el('div', { id: 'rd-keys', role: 'toolbar', 'aria-label': 'Extra keys' });
  document.body.append(bar);
  const MODS = [['Control', 'Ctrl'], ['Alt', 'Alt'], ['Super', '⌘ Super'], ['Shift', '⇧ Shift']];
  // [label, key, icon]: the arrows are drawn (text arrows came out thin and small on some phones)
  const PLAIN = [
    ['Esc', [K.XK_Escape, 'Escape']], ['Tab', [K.XK_Tab, 'Tab']],
    ['Left arrow', [K.XK_Left, 'ArrowLeft'], 'arrowLeft'], ['Up arrow', [K.XK_Up, 'ArrowUp'], 'arrowUp'],
    ['Down arrow', [K.XK_Down, 'ArrowDown'], 'arrowDown'], ['Right arrow', [K.XK_Right, 'ArrowRight'], 'arrowRight'],
    ['Del', [K.XK_Delete, 'Delete']],
  ];
  const plainBtn = ([label, k, ico]) => addBarBtn(ico ? { class: 'arrow', 'aria-label': label } : { text: label },
    () => { rd.sendKey(k[0], k[1], true); rd.sendKey(k[0], k[1], false); }, ico ? icon(ico, 18, 2.1) : null);
  const modBtns = {};
  const btnActions = new WeakMap();
  let lastModTap = {};
  let lastTouchTapAt = -1e9;
  let barTap = null;
  function addBarBtn(props, fn, ...kids) {
    const b = el('button', Object.assign({ type: 'button' }, props), ...kids);
    btnActions.set(b, fn);
    bar.append(b);
    return b;
  }
  // Touch handling: do NOT preventDefault on touchstart — cancelling touchstart suppresses
  // click on touch screens (which broke every button on iPhone) and blocks horizontal pan-x
  // scrolling. Instead, fire clean taps on touchend with preventDefault (keeps the phone
  // keyboard open and suppresses ghost click) while letting sideways drags scroll the bar.
  bar.addEventListener('pointerdown', (e) => {
    e.stopPropagation();
    if (e.pointerType !== 'touch') e.preventDefault();   // mouse clicks keep desktop/keyboard focus
  });
  bar.addEventListener('touchstart', (e) => {
    e.stopPropagation();
    if (e.touches.length !== 1) {
      if (barTap && barTap.btn) barTap.btn.classList.remove('pressed');
      barTap = null;
      return;
    }
    const t = e.touches[0];
    const btn = e.target.closest('button');
    if (btn && bar.contains(btn)) {
      barTap = { id: t.identifier, btn, x: t.clientX, y: t.clientY, scrollLeft: bar.scrollLeft, moved: false };
      btn.classList.add('pressed');
    } else {
      barTap = null;
    }
  }, { passive: true });
  bar.addEventListener('touchmove', (e) => {
    e.stopPropagation();
    if (!barTap || barTap.moved) return;
    for (const t of e.touches) {
      if (t.identifier === barTap.id) {
        if (Math.hypot(t.clientX - barTap.x, t.clientY - barTap.y) > 10 || Math.abs(bar.scrollLeft - barTap.scrollLeft) > 2) {
          barTap.moved = true;
          barTap.btn.classList.remove('pressed');
        }
        break;
      }
    }
  }, { passive: true });
  bar.addEventListener('touchend', (e) => {
    e.stopPropagation();
    if (!barTap) return;
    let ended = null;
    for (const t of e.changedTouches) if (t.identifier === barTap.id) { ended = t; break; }
    if (!ended) return;
    const tap = barTap;
    barTap = null;
    tap.btn.classList.remove('pressed');
    if (tap.moved || Math.hypot(ended.clientX - tap.x, ended.clientY - tap.y) > 10 || Math.abs(bar.scrollLeft - tap.scrollLeft) > 2) return;
    if (e.cancelable) e.preventDefault();   // keep phone keyboard focused & suppress trailing click
    lastTouchTapAt = performance.now();
    const fn = btnActions.get(tap.btn);
    if (fn) fn();
  }, { passive: false });
  bar.addEventListener('touchcancel', (e) => {
    e.stopPropagation();
    if (barTap && barTap.btn) barTap.btn.classList.remove('pressed');
    barTap = null;
  }, { passive: true });
  bar.addEventListener('click', (e) => {
    e.stopPropagation();
    if (performance.now() - lastTouchTapAt < 500) return;   // already handled by touchend
    const btn = e.target.closest('button');
    const fn = btn && btnActions.get(btn);
    if (fn) { e.preventDefault(); fn(); }
  });
  bar.addEventListener('contextmenu', (e) => e.preventDefault());

  PLAIN.slice(0, 2).forEach(plainBtn);
  for (const [name, label] of MODS) {
    const b = addBarBtn({ class: 'mod', text: label }, () => {
      const now = performance.now();
      const st = rd.sticky[name];
      let next;
      if (st === 0) next = (now - (lastModTap[name] || 0) < 350) ? 2 : 1;
      else if (st === 1 && now - (lastModTap[name] || 0) < 350) next = 2;
      else next = 0;
      lastModTap[name] = now;
      rd.setSticky(name, next);
    });
    modBtns[name] = b;
  }
  PLAIN.slice(2).forEach(plainBtn);
  // shows the phone keyboard when it is closed, hides it when it is open
  const kbBtn = addBarBtn({ class: 'kb', 'aria-label': 'Show keyboard' }, () => (keyboardOpen() ? hideKeyboard() : showKeyboard()), icon('keyboardShow', 22, 1.8));
  rd.on('sticky', (s) => { for (const [n, b] of Object.entries(modBtns)) { b.classList.toggle('on', s[n] === 1); b.classList.toggle('lock', s[n] === 2); } });

  // Shown only while "Extra keys bar" is switched on in the menu: whether or not the
  // phone keyboard is open, never because of it.
  function updateKeysBar() {
    const show = rd.connected() && !!rd.settings.get('keysbar', false) && !panel.classList.contains('on');
    bar.classList.toggle('on', show);
    const open = keyboardOpen();
    if (kbBtn.dataset.open !== String(open)) {
      kbBtn.dataset.open = String(open);
      kbBtn.replaceChildren(icon(open ? 'keyboardHide' : 'keyboardShow', 22, 1.8));
      kbBtn.setAttribute('aria-label', open ? 'Hide keyboard' : 'Show keyboard');
    }
    positionBar();
  }
  rd.updateKeysBar = updateKeysBar;
  // Sit on top of the phone keyboard when it is open (iOS leaves fixed elements behind
  // it). Only at the very bottom does the bar need room for the home indicator.
  let barFrame = 0;
  function positionBar() {
    cancelAnimationFrame(barFrame);
    const place = () => {
      const vv = window.visualViewport;
      const lift = vv ? Math.max(0, Math.round(window.innerHeight - (vv.height + vv.offsetTop))) : 0;
      bar.style.transform = lift > 0 ? `translateY(${-lift}px)` : '';
      bar.classList.toggle('lifted', lift > 0);
      if (rd.placeArrows) rd.placeArrows();     // the arrow keys pad stays above the bar and keyboard
    };
    place();
    barFrame = requestAnimationFrame(place);
  }
  document.addEventListener('focusin', () => setTimeout(updateKeysBar, 50));
  document.addEventListener('focusout', () => setTimeout(updateKeysBar, 150));
  if (window.visualViewport) {
    window.visualViewport.addEventListener('resize', positionBar);
    window.visualViewport.addEventListener('scroll', positionBar);
  }
  rd.settings.on('keysbar', updateKeysBar);
  rd.on('connect', updateKeysBar); rd.on('disconnect', updateKeysBar); rd.on('panel', updateKeysBar);

  // ---------- arrow keys pad (11/23, user request: arrow keys from the phone, on and off) ----------
  // A floating pad laid out like a laptop's arrow keys, switched on and off in Input
  // controls or hidden with its ×. A key stays pressed while the finger is down, so
  // holding one repeats it the way a real key does, and sticky Ctrl/Shift from the extra
  // keys bar apply (Shift + hold → selects). Drag the dotted grip to move it; it keeps
  // clear of the phone keyboard and the extra keys bar. Everything runs on pointer
  // events: touchstart is cancelled so the phone keyboard stays open, which also means
  // no click events on touch screens.
  const arrows = el('div', { id: 'rd-arrows', role: 'toolbar', 'aria-label': 'Arrow keys' });
  const aGrip = el('button', { type: 'button', class: 'grip', 'aria-label': 'Move the arrow keys' });
  aGrip.innerHTML = '<svg viewBox="0 0 12 18" width="12" height="18" aria-hidden="true">' +
    [3, 9].map(x => [3, 9, 15].map(y => `<circle cx="${x}" cy="${y}" r="1.7"/>`).join('')).join('') + '</svg>';
  const aClose = el('button', { type: 'button', class: 'x', 'aria-label': 'Hide the arrow keys' }, icon('close', 20, 2));
  const safeBox = el('div', { id: 'rd-safe', 'aria-hidden': 'true' });   // measures the screen's safe area
  arrows.append(aGrip);
  const held = new Map();                    // pointerId -> { keysym, code, btn }
  function arrowUp(id) {
    const h = held.get(id);
    if (!h) return;
    held.delete(id);
    h.btn.classList.remove('held');
    rd.sendKey(h.keysym, h.code, false);
  }
  function arrowsReleaseAll() { for (const id of [...held.keys()]) arrowUp(id); }
  for (const [name, ico, keysym, code] of [['up', 'arrowUp', K.XK_Up, 'ArrowUp'], ['left', 'arrowLeft', K.XK_Left, 'ArrowLeft'],
    ['down', 'arrowDown', K.XK_Down, 'ArrowDown'], ['right', 'arrowRight', K.XK_Right, 'ArrowRight']]) {
    const b = el('button', { type: 'button', class: `key ${name}`, 'aria-label': `${name} arrow` }, icon(ico, 26, 2.2));
    b.addEventListener('pointerdown', (e) => {
      e.preventDefault(); e.stopPropagation();
      if (!rd.connected()) { rd.toast('Not connected'); return; }
      arrowUp(e.pointerId);
      try { b.setPointerCapture(e.pointerId); } catch (err) {}
      held.set(e.pointerId, { keysym, code, btn: b });
      b.classList.add('held');     // not 'down': that is the Down key's class
      rd.sendKey(keysym, code, true);
    });
    for (const t of ['pointerup', 'pointercancel', 'lostpointercapture']) b.addEventListener(t, (e) => arrowUp(e.pointerId));
    // keyboard or screen reader activation (no pointer): one press
    b.addEventListener('click', (e) => { if (e.detail === 0 && rd.connected()) { rd.sendKey(keysym, code, true); rd.sendKey(keysym, code, false); } });
    arrows.append(b);
  }
  arrows.append(aClose);
  document.body.append(arrows, safeBox);
  arrows.addEventListener('pointerdown', (e) => { e.preventDefault(); e.stopPropagation(); });   // nothing reaches the desktop
  arrows.addEventListener('touchstart', (e) => { e.stopPropagation(); if (e.cancelable) e.preventDefault(); }, { passive: false });
  for (const t of ['touchmove', 'touchend', 'touchcancel']) arrows.addEventListener(t, (e) => e.stopPropagation(), { passive: true });
  arrows.addEventListener('contextmenu', (e) => e.preventDefault());

  const clamp01 = (v) => (Number.isFinite(+v) ? Math.min(1, Math.max(0, +v)) : 1);
  function arrowsArea() {
    const s = safeBox.getBoundingClientRect(), vv = window.visualViewport, m = 10;
    let { left, top, right, bottom } = s;
    if (vv) {
      left = Math.max(left, vv.offsetLeft); top = Math.max(top, vv.offsetTop);
      right = Math.min(right, vv.offsetLeft + vv.width); bottom = Math.min(bottom, vv.offsetTop + vv.height);
    }
    if (bar.classList.contains('on')) bottom = Math.min(bottom, bar.getBoundingClientRect().top);
    return { left: left + m, top: top + m, w: right - left - 2 * m, h: bottom - top - 2 * m };
  }
  function placeArrows(fx, fy) {
    if (!arrows.classList.contains('on')) return;
    const a = arrowsArea(), pos = rd.settings.get('arrowsPos', null) || {};
    const x = fx === undefined ? clamp01(pos.x ?? 1) : fx, y = fy === undefined ? clamp01(pos.y ?? 1) : fy;
    arrows.style.left = `${Math.round(a.left + Math.max(0, a.w - arrows.offsetWidth) * x)}px`;
    arrows.style.top = `${Math.round(a.top + Math.max(0, a.h - arrows.offsetHeight) * y)}px`;
  }
  rd.placeArrows = () => placeArrows();
  let aDrag = null;
  aGrip.addEventListener('pointerdown', (e) => {
    e.preventDefault(); e.stopPropagation();
    const r = arrows.getBoundingClientRect();
    aDrag = { id: e.pointerId, dx: e.clientX - r.left, dy: e.clientY - r.top };
    try { aGrip.setPointerCapture(e.pointerId); } catch (err) {}
    arrows.classList.add('dragging');
  });
  aGrip.addEventListener('pointermove', (e) => {
    if (!aDrag || aDrag.id !== e.pointerId) return;
    const a = arrowsArea(), fw = a.w - arrows.offsetWidth, fh = a.h - arrows.offsetHeight;
    aDrag.fx = fw > 0 ? clamp01((e.clientX - aDrag.dx - a.left) / fw) : 1;
    aDrag.fy = fh > 0 ? clamp01((e.clientY - aDrag.dy - a.top) / fh) : 1;
    placeArrows(aDrag.fx, aDrag.fy);
  });
  const aDragEnd = (e) => {
    if (!aDrag || aDrag.id !== e.pointerId) return;
    const d = aDrag;
    aDrag = null;
    arrows.classList.remove('dragging');
    if (d.fx !== undefined) rd.settings.set('arrowsPos', { x: Math.round(d.fx * 1000) / 1000, y: Math.round(d.fy * 1000) / 1000 });
  };
  aGrip.addEventListener('pointerup', aDragEnd);
  aGrip.addEventListener('pointercancel', aDragEnd);
  const hideArrows = () => {
    rd.settings.set('arrows', false);
    rd.toast('Arrow keys hidden. Turn them back on in the menu, under Input controls.', 3500);
  };
  let closeArmed = null;
  aClose.addEventListener('pointerdown', (e) => { e.preventDefault(); e.stopPropagation(); closeArmed = e.pointerId; });
  aClose.addEventListener('pointerup', (e) => { if (closeArmed === e.pointerId) { closeArmed = null; hideArrows(); } });
  aClose.addEventListener('pointercancel', () => { closeArmed = null; });
  aClose.addEventListener('click', (e) => { if (e.detail === 0) hideArrows(); });

  function updateArrows() {
    const show = rd.connected() && !!rd.settings.get('arrows', false) && !panel.classList.contains('on');
    if (!show) arrowsReleaseAll();
    arrows.classList.toggle('on', show);
    placeArrows();
  }
  rd.updateArrows = updateArrows;
  rd.settings.on('arrows', updateArrows);
  rd.on('connect', updateArrows); rd.on('disconnect', updateArrows); rd.on('panel', updateArrows);
  window.addEventListener('resize', () => placeArrows());
  // a key must never stay held down on the desktop
  window.addEventListener('blur', arrowsReleaseAll);
  document.addEventListener('visibilitychange', () => { if (document.hidden) arrowsReleaseAll(); });

  // ---------- key mapping dialog (CRD "Configure key mappings") ----------
  const dialog = el('div', { id: 'rd-dialog', role: 'dialog', 'aria-modal': 'true', 'aria-label': 'Key mappings' });
  document.body.append(dialog);
  function openKeymap() {
    const map = Object.assign({}, DEFAULT_MAP, rd.settings.get('keymap', {}));
    const selects = {};
    const rows = SOURCES.map(([code, label]) => {
      const sel = el('select', {}, ...TARGETS.map(t => el('option', { value: t, text: t === 'None' ? 'Nothing' : t === 'Control' ? 'Ctrl' : t })));
      sel.value = map[code];
      selects[code] = sel;
      return el('label', { class: 'rd-map-row' }, el('span', { text: label }), sel);
    });
    dialog.replaceChildren(el('div', { class: 'rd-dialog-card' },
      el('h2', { text: 'Key mappings' }),
      el('p', { class: 'rd-hint', text: 'Choose what each key on your keyboard sends to the desktop.' }),
      ...rows,
      el('div', { class: 'rd-btns end' },
        button('Reset', () => { for (const [c] of SOURCES) selects[c].value = DEFAULT_MAP[c]; }),
        button('Cancel', () => closeDialog()),
        button('Save', () => {
          const out = {};
          for (const [c] of SOURCES) out[c] = selects[c].value;
          rd.settings.set('keymap', out);
          closeDialog();
          rd.toast('Key mappings saved');
        }, 'primary'))));
    dialog.classList.add('on');
    const first = dialog.querySelector('select');
    if (first && !rd.coarse) first.focus({ preventScroll: true });
  }
  const closeDialog = () => { if (!dialog.classList.contains('on')) return false; dialog.classList.remove('on'); if (!panel.classList.contains('on')) rd.focusRemote(); return true; };
  dialog.addEventListener('click', (e) => { if (e.target === dialog) closeDialog(); });
  // Esc closes the dialog first (it used to stay open, and the Esc closed the menu behind it)
  // (on window, which hears the key before the menu's own Esc handler on document)
  window.addEventListener('keydown', (e) => { if (e.key === 'Escape' && closeDialog()) { e.preventDefault(); e.stopImmediatePropagation(); } }, true);

  // keep the panel's own typing away from the desktop
  for (const box of [panel, dialog]) {
    for (const t of ['keydown', 'keyup', 'keypress']) box.addEventListener(t, (e) => { if (e.key !== 'Escape') e.stopPropagation(); });
  }
}
