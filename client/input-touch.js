// Touch input, modelled on Chrome Remote Desktop's mobile apps.
//
// TRACKPAD MODE (default)                     TOUCH MODE (tap where you want)
//   swipe            move the mouse             tap              click there
//   tap              click                      drag             drag from there (select, move windows)
//   2-finger tap     right-click                touch and hold   right-click there (gray circle)
//   3-finger tap     middle-click               2-finger tap     right-click
//   pinch/stretch    zoom                       pinch/stretch    zoom
//   2-finger swipe   scroll                     2-finger drag    pan when zoomed in, scroll when not
//   touch and hold   until a gray circle appears, then drag   (trackpad mode)
//   3-finger swipe up    show keyboard          3-finger swipe down   open the session menu
//
// Physical mice/pens are handled by input-mouse.js on the same layer.
const TAP_MS = 250, SLOP = 10, LONG_PRESS_MS = 500, EDGE_SWIPE = 18;
const SPEED = 1.25;              // cursor screen px per finger px, before acceleration
const SCROLL_STEP = 28;          // finger px per wheel notch

export function init(rd) {
  // ---------- elements ----------
  const layer = document.createElement('div');
  layer.id = 'rd-layer';
  const cursorEl = document.createElement('div');
  cursorEl.id = 'rd-cursor';
  cursorEl.innerHTML = '<svg viewBox="0 0 22 22" width="22" height="22" aria-hidden="true"><path d="M2 1.5 L2 17.5 L6.3 13.6 L9.2 20.3 L12.3 19 L9.4 12.4 L15.2 12.4 Z" fill="#fff" stroke="#111111" stroke-width="1.4" stroke-linejoin="round"/></svg>';
  const ring = document.createElement('div');
  ring.id = 'rd-press-ring';
  document.body.append(layer, cursorEl, ring);
  rd.layer = layer;

  let mode = rd.settings.get('mode', 'trackpad');
  rd.mode = () => mode;
  rd.setMode = (m) => {
    if (m !== 'trackpad' && m !== 'touch') return;
    mode = m; rd.settings.set('mode', m);
    rd.emit('mode', { mode: m });
    refresh();
  };

  // ---------- view: zoom & pan (CSS transform on noVNC's canvas) ----------
  let base = null;   // canvas rect at zoom 1
  const view = rd.view;

  function canvas() { return rd.rfb && rd.rfb._canvas; }

  function measureBase() {
    const c = canvas(); if (!c) return;
    const prev = c.style.transform;
    c.style.transform = 'none';
    const r = c.getBoundingClientRect();
    c.style.transform = prev;
    if (r.width) base = { left: r.left, top: r.top, width: r.width, height: r.height };
  }

  function scale() { return base ? (base.width / rd.fb().w) * view.zoom : 1; }  // screen px per fb px

  function clampPan() {
    if (!base) return;
    if (view.zoom === 1) { view.panX = 0; view.panY = 0; return; }
    const vw = window.innerWidth, vh = window.innerHeight;
    const w = base.width * view.zoom, h = base.height * view.zoom;
    let left = base.left + view.panX, top = base.top + view.panY;
    left = w <= vw ? (vw - w) / 2 : Math.min(0, Math.max(vw - w, left));
    top = h <= vh ? (vh - h) / 2 : Math.min(0, Math.max(vh - h, top));
    view.panX = left - base.left; view.panY = top - base.top;
  }

  function followCursor() {
    if (!base || view.zoom === 1) return;
    const s = scale(), m = 56;
    const sx = base.left + view.panX + rd.cursor.x * s, sy = base.top + view.panY + rd.cursor.y * s;
    const vw = window.innerWidth, vh = window.innerHeight;
    if (sx < m) view.panX += m - sx; else if (sx > vw - m) view.panX -= sx - (vw - m);
    if (sy < m) view.panY += m - sy; else if (sy > vh - m) view.panY -= sy - (vh - m);
    clampPan();
  }

  function applyTransform() {
    const c = canvas(); if (!c) return;
    c.style.transformOrigin = '0 0';
    c.style.transform = view.zoom === 1 ? 'none' : `translate(${view.panX}px, ${view.panY}px) scale(${view.zoom})`;
    const scr = rd.rfb && rd.rfb._screen;
    if (scr) {
      // a scaled canvas would otherwise give noVNC's screen box scrollbars and shift it
      scr.style.overflow = view.zoom === 1 ? '' : 'hidden';
      if (view.zoom !== 1) { scr.scrollLeft = 0; scr.scrollTop = 0; }
    }
    renderCursor();
  }

  // quiet = a re-measure after a resize/keyboard, not the user zooming (keeps the overview map hidden)
  function setZoom(z, fx, fy, quiet = false) {
    if (!base) measureBase();
    if (!base) return;
    const old = view.zoom;
    view.zoom = Math.min(maxZoom(), Math.max(1, z));
    if (view.zoom === 1) { view.panX = 0; view.panY = 0; }
    else if (fx !== undefined) {
      const k = view.zoom / old;
      const lx = fx - (base.left + view.panX), ly = fy - (base.top + view.panY);
      view.panX = fx - base.left - lx * k;
      view.panY = fy - base.top - ly * k;
    }
    clampPan();
    if (mode === 'trackpad') followCursor();
    applyTransform();
    rd.emit('zoom', { zoom: view.zoom, quiet });
  }
  // 1 desktop pixel = 1 screen point; zoom may go to 1.5x that (min 4x) so small text is readable
  function actualZoom() { if (!base) measureBase(); return base ? rd.fb().w / base.width : 1; }
  function maxZoom() { return Math.min(16, Math.max(4, actualZoom() * 1.5)); }
  rd.actualZoom = actualZoom;
  rd.maxZoom = maxZoom;
  rd.setZoom = setZoom;
  rd.fitScreen = () => setZoom(1);
  rd.actualSize = () => {
    if (!base) measureBase();
    if (!base) return;
    const p = rd.fbToClient(rd.cursor.x, rd.cursor.y);
    setZoom(actualZoom(), p.x, p.y);
  };

  function pan(dx, dy) { view.panX += dx; view.panY += dy; clampPan(); applyTransform(); rd.emit('pan', {}); }
  rd.panBy = pan;
  // put desktop point (x, y) in the middle of the window (used by the overview map)
  rd.centerOn = (x, y) => {
    if (!base) measureBase();
    if (!base || view.zoom <= 1.01) return;
    const s = scale();
    view.panX = window.innerWidth / 2 - base.left - x * s;
    view.panY = window.innerHeight / 2 - base.top - y * s;
    clampPan(); applyTransform(); rd.emit('pan', {});
  };
  rd.touchActive = () => touches.size > 0;

  // ---------- local cursor (trackpad mode; wayvnc sends no cursor shapes) ----------
  function renderCursor() {
    const show = mode === 'trackpad' && !rd.mouseActive && rd.connected() && !!base;
    cursorEl.classList.toggle('on', show);
    if (!show) return;
    const p = rd.fbToClient(rd.cursor.x, rd.cursor.y);
    cursorEl.style.transform = `translate(${p.x - 2}px, ${p.y - 1.5}px)`;
  }
  rd.renderCursor = renderCursor;

  function showRing(x, y) {
    ring.style.transform = `translate(${x - 26}px, ${y - 26}px)`;
    ring.classList.remove('on'); void ring.offsetWidth; ring.classList.add('on');
  }
  function hideRing() { ring.classList.remove('on'); }

  function refresh() {
    layer.classList.toggle('on', !!rd.rfb);
    layer.dataset.mode = mode;
    if (mode === 'touch' && view.zoom !== 1) clampPan();
    renderCursor();
    hideNoVncCursor();
  }
  function hideNoVncCursor() {
    // noVNC's own cursor emulation follows touches; we draw our own instead
    try { const c = rd.rfb && rd.rfb._cursor && rd.rfb._cursor._canvas; if (c) c.style.visibility = 'hidden'; } catch (e) {}
  }

  // ---------- pointer helpers ----------
  let moveQueued = false;
  function sendMoveSoon() {
    if (moveQueued) return;
    moveQueued = true;
    requestAnimationFrame(() => { moveQueued = false; rd.sendPointer(rd.cursor.x, rd.cursor.y, rd.buttons); });
  }
  function moveTo(x, y) { rd.cursor.x = x; rd.cursor.y = y; rd.sendPointer(x, y, rd.buttons); renderCursor(); }
  function press(bit) { rd.sendPointer(rd.cursor.x, rd.cursor.y, rd.buttons | bit); }
  function release(bit) { rd.sendPointer(rd.cursor.x, rd.cursor.y, rd.buttons & ~bit); }
  function click(bit) { press(bit); release(bit); }
  const LEFT = 1, MIDDLE = 2, RIGHT = 4;

  function wheel(dx, dy) {
    // RFB buttons 4/5 = up/down, 6/7 = left/right (mask bits 3..6)
    const step = (n, neg, pos) => {
      const bit = n < 0 ? neg : pos;
      for (let i = 0; i < Math.min(10, Math.abs(n)); i++) { press(bit); release(bit); }
    };
    step(dy, 1 << 3, 1 << 4);
    step(dx, 1 << 5, 1 << 6);
  }

  // ---------- gesture state ----------
  const touches = new Map();     // id -> {x, y, x0, y0}
  let gesture = null;            // 'move' | 'drag' | 'scroll' | 'pinch' | 'pan' | 'three' | null
  let startT = 0, maxFingers = 0, moved = false, lastMoveT = 0;
  let longTimer = null, longFired = false;
  let pinch0 = { d: 0, zoom: 1, c: { x: 0, y: 0 } }, scrollAcc = { x: 0, y: 0 };
  let three0 = null, threeDone = false, threeDir = null, edgeSwipe = null;

  const pts = () => [...touches.values()];
  const center = (p) => ({ x: p.reduce((a, t) => a + t.x, 0) / p.length, y: p.reduce((a, t) => a + t.y, 0) / p.length });
  const dist = (p) => Math.hypot(p[0].x - p[1].x, p[0].y - p[1].y);

  function cancelLong() { clearTimeout(longTimer); longTimer = null; }

  // The finger list is rebuilt from e.touches on every event, so a browser that skips a
  // touchstart/touchend for one finger (some emulators do) cannot leave the gesture stuck.
  function sync(e) {
    const live = new Set();
    let added = 0;
    for (const t of e.touches) {
      live.add(t.identifier);
      const s = touches.get(t.identifier);
      if (s) { s.x = t.clientX; s.y = t.clientY; }
      else { touches.set(t.identifier, { x: t.clientX, y: t.clientY, x0: t.clientX, y0: t.clientY }); added++; }
    }
    for (const id of [...touches.keys()]) if (!live.has(id)) touches.delete(id);
    return added;
  }

  function beginGesture() {
    startT = performance.now(); lastMoveT = startT; moved = false; longFired = false;
    maxFingers = 0; threeDone = false; threeDir = null; gesture = null;
  }

  function fingersChanged() {
    const n = touches.size;
    maxFingers = Math.max(maxFingers, n);
    if (n === 1) {
      gesture = 'move';
      const t = pts()[0];
      if (mode === 'touch') {
        const p = rd.clientToFb(t.x, t.y);
        moveTo(p.x, p.y);                       // hover there first, like a finger landing
        longTimer = setTimeout(() => {          // touch and hold = right-click there
          if (moved || touches.size !== 1) return;
          longFired = true; showRing(t.x, t.y); click(RIGHT);
          if (navigator.vibrate) navigator.vibrate(12);
        }, LONG_PRESS_MS);
      } else {
        longTimer = setTimeout(() => {          // touch and hold until the gray circle, then drag
          if (moved || touches.size !== 1) return;
          longFired = true; gesture = 'drag';
          const p = rd.fbToClient(rd.cursor.x, rd.cursor.y);
          showRing(p.x, p.y); press(LEFT);
          if (navigator.vibrate) navigator.vibrate(12);
        }, LONG_PRESS_MS);
      }
    } else if (n >= 2) {
      cancelLong();
      if (gesture === 'drag' || (rd.buttons & LEFT)) { release(LEFT); hideRing(); }
      gesture = null;
      for (const t of touches.values()) { t.x0 = t.x; t.y0 = t.y; }
      if (n === 2) {
        const p = pts();
        pinch0 = { d: dist(p), zoom: view.zoom, c: center(p) };
        scrollAcc = { x: 0, y: 0 };
      } else if (n === 3) {
        three0 = center(pts()); threeDone = false; gesture = 'three';
      }
    }
  }

  function onStart(e) {
    e.preventDefault();
    if (!rd.rfb) return;
    if (rd.mouseActive) { rd.mouseActive = false; rd.emit('mouseactive', { active: false }); }
    if (!base) measureBase();
    if (touches.size === 0) beginGesture();
    const before = touches.size;
    sync(e);
    // a finger starting at the right edge and swiping left opens the session menu
    edgeSwipe = touches.size === 1 && pts()[0].x > window.innerWidth - EDGE_SWIPE ? { x: pts()[0].x, y: pts()[0].y } : null;
    if (touches.size !== before || touches.size === 1) fingersChanged();
  }

  function onMove(e) {
    e.preventDefault();
    if (!rd.rfb) return;
    const before = new Map([...touches].map(([k, v]) => [k, { x: v.x, y: v.y }]));
    if (touches.size === 0) beginGesture();
    const countBefore = touches.size;
    const added = sync(e);
    if (added || touches.size !== countBefore) { fingersChanged(); return; }
    for (const s of touches.values()) if (Math.hypot(s.x - s.x0, s.y - s.y0) > SLOP) moved = true;
    const n = touches.size;
    if (n === 1 && edgeSwipe) {
      const t = pts()[0];
      if (edgeSwipe.x - t.x > 36 && Math.abs(t.y - edgeSwipe.y) < 60) {
        edgeSwipe = null; cancelLong(); gesture = 'edge';
        if (rd.buttons & LEFT) release(LEFT);
        rd.emit('request-menu', {});
        return;
      }
      if (Math.abs(t.y - edgeSwipe.y) > 24 || t.x > edgeSwipe.x + 8) edgeSwipe = null;   // not an edge swipe
      else return;                                   // undecided: send nothing to the desktop yet
    }
    if (gesture === 'edge') return;
    if (n === 1) {
      // one finger left over from a pinch/scroll/3-finger gesture: ignore it until all
      // fingers lift, so a staggered lift never turns into a click or drag on the desktop
      if (maxFingers > 1) return;
      const id = [...touches.keys()][0], t = touches.get(id), b = before.get(id) || t;
      const dx = t.x - b.x, dy = t.y - b.y;
      if (moved && !longFired) cancelLong();
      if (mode === 'touch') {
        if (longFired) return;                                 // right-click already sent
        if (!moved) return;
        if (gesture !== 'drag') { gesture = 'drag'; press(LEFT); }   // drag from where the finger landed
        const p = rd.clientToFb(t.x, t.y);
        rd.cursor.x = p.x; rd.cursor.y = p.y; sendMoveSoon();
        return;
      }
      if (gesture !== 'move' && gesture !== 'drag') return;
      const now = performance.now(), dt = Math.max(1, now - lastMoveT); lastMoveT = now;
      const accel = 1 + Math.min(2.2, (Math.hypot(dx, dy) / dt) * 1.4);
      const s = scale(), { w, h } = rd.fb();
      rd.cursor.x = Math.min(w - 1, Math.max(0, rd.cursor.x + dx * SPEED * accel / s));
      rd.cursor.y = Math.min(h - 1, Math.max(0, rd.cursor.y + dy * SPEED * accel / s));
      followCursor(); applyTransform(); sendMoveSoon();
      if (gesture === 'drag') { const p = rd.fbToClient(rd.cursor.x, rd.cursor.y); ring.style.transform = `translate(${p.x - 26}px, ${p.y - 26}px)`; }
    } else if (n === 2) {
      const p = pts(), d = dist(p), c = center(p);
      const pc = center([...touches.keys()].map(k => before.get(k) || touches.get(k)));
      if (!gesture) {
        const spread = Math.abs(d - pinch0.d);
        const shift = Math.hypot(c.x - pinch0.c.x, c.y - pinch0.c.y);
        if (spread > 24 && spread > shift) gesture = 'pinch';
        else if (shift > 14) gesture = (mode === 'touch' && view.zoom > 1) ? 'pan' : 'scroll';
      }
      if (gesture === 'pinch') {
        setZoom(pinch0.zoom * d / Math.max(1, pinch0.d), c.x, c.y);
        if (view.zoom > 1) pan(c.x - pc.x, c.y - pc.y);
      } else if (gesture === 'pan') {
        pan(c.x - pc.x, c.y - pc.y);
      } else if (gesture === 'scroll') {
        scrollAcc.x += c.x - pc.x; scrollAcc.y += c.y - pc.y;
        const nx = Math.trunc(scrollAcc.x / SCROLL_STEP), ny = Math.trunc(scrollAcc.y / SCROLL_STEP);
        if (nx || ny) {
          wheel(-nx, -ny);          // content follows the fingers, like scrolling on the phone
          scrollAcc.x -= nx * SCROLL_STEP; scrollAcc.y -= ny * SCROLL_STEP;
        }
      }
    } else if (n === 3 && gesture === 'three' && three0 && !threeDone) {
      const c = center(pts());
      const dy = c.y - three0.y, dx = c.x - three0.x;
      if (Math.abs(dy) > 45 && Math.abs(dy) > Math.abs(dx) * 1.5) {
        threeDone = true;
        threeDir = dy < 0 ? 'up' : 'down';      // acted on when the fingers lift (iOS only opens
                                                // the keyboard from the end of a touch)
      }
    }
  }

  function onEnd(e) {
    e.preventDefault();
    sync(e);
    if (touches.size > 0) return;
    cancelLong();
    const dur = performance.now() - startT;
    // a cancelled touch (iOS system gesture, alert, notification) never clicks
    const tap = e.type !== 'touchcancel' && !moved && dur < TAP_MS * (maxFingers > 1 ? 1.6 : 1);
    if (gesture === 'edge') {
      gesture = null; maxFingers = 0; edgeSwipe = null;
      return;
    }
    if (gesture === 'drag') {
      release(LEFT);
      hideRing();
    } else if (longFired) {
      hideRing();
    } else if (tap && maxFingers === 1) {
      click(LEFT);
    } else if (tap && maxFingers === 2) {
      click(RIGHT);
    } else if (e.type !== 'touchcancel' && maxFingers === 3 && !threeDone && !moved && dur < TAP_MS * 2) {
      click(MIDDLE);
    }
    const three = threeDone && e.type !== 'touchcancel' ? threeDir : null;
    gesture = null; maxFingers = 0; three0 = null; threeDir = null;
    if (three === 'up') { rd.emit('request-keyboard', {}); return; }
    if (three === 'down') { rd.emit('request-menu', {}); return; }
    rd.focusRemote();
  }

  layer.addEventListener('touchstart', onStart, { passive: false });
  layer.addEventListener('touchmove', onMove, { passive: false });
  layer.addEventListener('touchend', onEnd, { passive: false });
  layer.addEventListener('touchcancel', onEnd, { passive: false });

  // ---------- keep geometry right ----------
  let roTarget = null;
  const ro = window.ResizeObserver ? new ResizeObserver(() => { measureBase(); setZoom(view.zoom, undefined, undefined, true); }) : null;
  function remeasureSoon() { setTimeout(() => { measureBase(); setZoom(view.zoom, undefined, undefined, true); }, 250); }
  window.addEventListener('resize', remeasureSoon);
  if (window.visualViewport) window.visualViewport.addEventListener('resize', remeasureSoon);

  async function syncCursor() {
    // start where the desktop's pointer really is
    const { w, h } = rd.fb();
    rd.cursor.x = Math.round(w / 2); rd.cursor.y = Math.round(h / 2);
    try {
      const r = await fetch('/cursor', { cache: 'no-store' });
      if (r.ok) {
        const p = await r.json();
        if (Number.isFinite(p.x) && Number.isFinite(p.y)) {
          rd.cursor.x = Math.min(w - 1, Math.max(0, p.x));
          rd.cursor.y = Math.min(h - 1, Math.max(0, p.y));
        }
      }
    } catch (e) {}
    renderCursor();
  }

  rd.on('rfb', () => { base = null; view.zoom = 1; view.panX = 0; view.panY = 0; refresh(); });
  rd.on('connect', () => {
    const c = canvas();
    if (ro && c && c !== roTarget) { if (roTarget) ro.unobserve(roTarget); ro.observe(c); roTarget = c; }
    measureBase(); applyTransform(); syncCursor(); refresh();
    applySmoothing();
  });
  rd.on('disconnect', () => { refresh(); });
  rd.on('mouseactive', () => renderCursor());

  // smooth vs sharp scaling (CRD "Smooth scaling")
  function applySmoothing() {
    const c = canvas(); if (!c) return;
    c.style.imageRendering = rd.settings.get('smooth', true) ? 'auto' : 'pixelated';
  }
  rd.settings.on('smooth', applySmoothing);

  refresh();
}
