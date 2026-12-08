// Zoom & pan for small screens looking at a big desktop.
//
//  * Zoom: pinch (touch), trackpad pinch on a Mac (Safari gesture events or Ctrl+wheel in
//    Chrome/Firefox), the zoom bar (- / % / + / fit), menu presets, or keyboard:
//      Ctrl+Alt+=  zoom in     Ctrl+Alt+-  zoom out     Ctrl+Alt+0  fit     Ctrl+Alt+Z  toggle
//    (on a Mac keyboard that is Ctrl+Option). These are kept local, never sent to the desktop.
//  * Move around while zoomed in:
//      - overview map: drag the box (or tap anywhere on the map) to look elsewhere
//      - mouse / trackpad: push the pointer against an edge of the window and the view slides
//      - trackpad mode: the view follows the cursor;  touch mode: drag with two fingers
//  * Quick toggle (Ctrl+Alt+Z or the fit button) flips between "whole screen" and your last zoom.
import { icon } from './icons.js';

const STEPS = [1, 1.25, 1.5, 2, 2.5, 3, 4, 5, 6, 8, 10];
const EDGE = 30;            // px from a window edge that starts edge panning (mouse)
const EDGE_SPEED = 22;      // px per frame at the very edge

export function init(rd) {
  const view = rd.view;
  const clampZ = (z) => Math.min(rd.maxZoom ? rd.maxZoom() : 10, Math.max(1, z));

  // ---------- anchor: where zooming should stay put ----------
  let lastPointer = null;     // client coords of the last mouse position
  function anchor() {
    if (rd.mouseActive && lastPointer) return lastPointer;
    if (rd.mode && rd.mode() === 'trackpad' && rd.connected()) return rd.fbToClient(rd.cursor.x, rd.cursor.y);
    return { x: window.innerWidth / 2, y: window.innerHeight / 2 };
  }

  function zoomTo(z, a = anchor()) {
    z = clampZ(z);
    if (z > 1.01) rd.settings.set('lastZoom', Math.round(z * 100) / 100);
    rd.setZoom(z, a.x, a.y);
  }
  rd.zoomTo = zoomTo;
  rd.zoomStep = (dir) => {
    const z = view.zoom;
    let next = dir > 0 ? STEPS.find(s => s > z + 0.01) : [...STEPS].reverse().find(s => s < z - 0.01);
    if (next === undefined) next = dir > 0 ? STEPS[STEPS.length - 1] : 1;
    zoomTo(next);
  };
  rd.zoomToggle = (a) => {
    if (view.zoom > 1.01) { rd.settings.set('lastZoom', Math.round(view.zoom * 100) / 100); rd.setZoom(1); }
    else zoomTo(rd.settings.get('lastZoom', 2), a || anchor());
  };

  // ---------- zoom bar (shown while zoomed in) ----------
  const bar = document.createElement('div');
  bar.id = 'rd-zoombar';
  bar.innerHTML = '<button type="button" data-a="out" aria-label="Zoom out"></button>' +
    '<button type="button" data-a="pct" class="pct" aria-label="Zoom level">100%</button>' +
    '<button type="button" data-a="in" aria-label="Zoom in"></button>' +
    '<button type="button" data-a="map" class="map" aria-label="Show or hide the overview map"></button>' +
    '<button type="button" data-a="fit" aria-label="Fit whole screen"></button>';
  // drawn icons: the text symbols (− + ▣ ⤢) came out in different sizes, ▣ as an emoji on some phones
  for (const [a, name] of [['out', 'minus'], ['in', 'plus'], ['map', 'map'], ['fit', 'fit']]) bar.querySelector(`[data-a=${a}]`).append(icon(name, 18, 2));
  document.body.append(bar);
  const pct = bar.querySelector('.pct'), mapBtn = bar.querySelector('.map');
  bar.addEventListener('click', (e) => {
    const b = e.target.closest('button'); if (!b) return;
    e.preventDefault();
    const a = b.dataset.a;
    if (a === 'in') rd.zoomStep(1);
    else if (a === 'out') rd.zoomStep(-1);
    else if (a === 'fit') rd.zoomToggle();
    else if (a === 'pct') zoomTo(view.zoom > 1.99 && view.zoom < 2.01 ? (rd.actualZoom ? rd.actualZoom() : 3) : 2);
    else if (a === 'map') rd.settings.set('minimap', !rd.settings.get('minimap', true));
    wake();
    rd.focusRemote();
  });
  for (const t of ['pointerdown', 'touchstart']) bar.addEventListener(t, (e) => e.stopPropagation(), { passive: true });

  // ---------- overview map ----------
  const map = document.createElement('div');
  map.id = 'rd-minimap';
  const mapCanvas = document.createElement('canvas');
  const box = document.createElement('div');
  box.className = 'box';
  map.append(mapCanvas, box);
  document.body.append(map);

  const MAP_W = () => Math.min(200, Math.round(window.innerWidth * 0.42));
  function mapSize() {
    const { w, h } = rd.fb();
    const mw = MAP_W();
    return { mw, mh: Math.round(mw * h / w) };
  }
  function drawMap() {
    if (!map.classList.contains('on')) return;
    const src = rd.rfb && rd.rfb._canvas;
    if (!src || !src.width) return;
    const { mw, mh } = mapSize();
    const dpr = Math.min(2, window.devicePixelRatio || 1);
    if (mapCanvas.width !== mw * dpr) { mapCanvas.width = mw * dpr; mapCanvas.height = mh * dpr; }
    mapCanvas.style.width = mw + 'px'; mapCanvas.style.height = mh + 'px';
    map.style.width = mw + 'px'; map.style.height = mh + 'px';
    try {
      const ctx = mapCanvas.getContext('2d');
      ctx.imageSmoothingQuality = 'medium';
      ctx.drawImage(src, 0, 0, mapCanvas.width, mapCanvas.height);
    } catch (e) {}
    drawBox();
  }
  function drawBox() {
    const { w, h } = rd.fb();
    const { mw, mh } = mapSize();
    const a = rd.clientToFb(0, 0), b = rd.clientToFb(window.innerWidth, window.innerHeight);
    const x0 = Math.max(0, a.x), y0 = Math.max(0, a.y), x1 = Math.min(w, b.x), y1 = Math.min(h, b.y);
    box.style.left = (x0 / w * mw) + 'px'; box.style.top = (y0 / h * mh) + 'px';
    box.style.width = Math.max(6, (x1 - x0) / w * mw) + 'px'; box.style.height = Math.max(6, (y1 - y0) / h * mh) + 'px';
  }
  function mapToFb(cx, cy) {
    const r = mapCanvas.getBoundingClientRect(), { w, h } = rd.fb();
    return { x: (cx - r.left) / r.width * w, y: (cy - r.top) / r.height * h };
  }
  let mapDrag = null;
  map.addEventListener('pointerdown', (e) => {
    e.preventDefault(); e.stopPropagation();
    try { map.setPointerCapture(e.pointerId); } catch (err) {}
    mapDrag = e.pointerId;
    const p = mapToFb(e.clientX, e.clientY);
    rd.centerOn(p.x, p.y); drawBox(); wake();
  });
  map.addEventListener('pointermove', (e) => {
    if (mapDrag !== e.pointerId) return;
    e.preventDefault();
    const p = mapToFb(e.clientX, e.clientY);
    rd.centerOn(p.x, p.y); drawBox(); wake();
  });
  const endMap = (e) => { if (mapDrag === e.pointerId) { mapDrag = null; rd.focusRemote(); } };
  map.addEventListener('pointerup', endMap);
  map.addEventListener('pointercancel', endMap);
  for (const t of ['touchstart', 'touchmove', 'touchend']) map.addEventListener(t, (e) => { e.stopPropagation(); e.preventDefault(); }, { passive: false });

  // ---------- show / fade ----------
  let fadeTimer = null;
  // The zoom bar dims when idle; the overview map goes away completely and comes back
  // with the next zoom, edge-push, zoom-bar tap or map button.
  function wake() {
    bar.classList.remove('dim');
    if (map.classList.contains('gone')) { map.classList.remove('gone'); drawMap(); }
    clearTimeout(fadeTimer);
    fadeTimer = setTimeout(sleep, 3500);
  }
  function sleep() {
    if (mapDrag !== null) { fadeTimer = setTimeout(sleep, 1500); return; }   // still dragging the box
    bar.classList.add('dim'); map.classList.add('gone');
  }
  function refresh() {
    const zoomed = view.zoom > 1.01 && rd.connected();
    bar.classList.toggle('on', zoomed);
    map.classList.toggle('on', zoomed && rd.settings.get('minimap', true));
    mapBtn.classList.toggle('active', rd.settings.get('minimap', true));
    pct.textContent = Math.round(view.zoom * 100) + '%';
    if (zoomed) { drawMap(); }
  }
  rd.on('zoom', (d) => { refresh(); if (!d || !d.quiet) wake(); });
  rd.on('pan', () => { if (map.classList.contains('on')) drawBox(); });
  rd.on('connect', refresh);
  rd.on('disconnect', refresh);
  rd.settings.on('minimap', () => { refresh(); wake(); });
  setInterval(() => { if (map.classList.contains('on') && !map.classList.contains('gone') && !document.hidden) drawMap(); }, 700);
  window.addEventListener('resize', () => setTimeout(refresh, 300));

  // ---------- keyboard shortcuts (local only) ----------
  window.addEventListener('keydown', (e) => {
    if (!(e.ctrlKey && e.altKey) || e.metaKey) return;
    let handled = true;
    switch (e.code) {
      case 'Equal': case 'NumpadAdd': rd.zoomStep(1); break;
      case 'Minus': case 'NumpadSubtract': rd.zoomStep(-1); break;
      case 'Digit0': case 'Numpad0': rd.setZoom(1); break;
      case 'KeyZ': rd.zoomToggle(); break;
      default: handled = false;
    }
    if (handled) { e.preventDefault(); e.stopImmediatePropagation(); }
  }, true);
  window.addEventListener('keyup', (e) => {
    if (e.ctrlKey && e.altKey && ['Equal', 'Minus', 'Digit0', 'KeyZ', 'NumpadAdd', 'NumpadSubtract', 'Numpad0'].includes(e.code)) {
      e.preventDefault(); e.stopImmediatePropagation();
    }
  }, true);

  // ---------- Mac trackpad pinch ----------
  // Safari: proprietary gesture events (also fired for touch pinches on iOS: those are
  // handled by the touch layer, so only use them when no finger is on the screen).
  let gScale0 = 1, gZoom0 = 1;
  document.addEventListener('gesturestart', (e) => {
    e.preventDefault();                       // never let Safari zoom the page itself
    if (rd.touchActive && rd.touchActive()) return;
    gScale0 = e.scale || 1; gZoom0 = view.zoom;
  }, { passive: false });
  document.addEventListener('gesturechange', (e) => {
    e.preventDefault();
    if (rd.touchActive && rd.touchActive()) return;
    const a = lastPointer || { x: e.clientX || window.innerWidth / 2, y: e.clientY || window.innerHeight / 2 };
    zoomTo(gZoom0 * (e.scale || 1) / gScale0, a);
  }, { passive: false });
  document.addEventListener('gestureend', (e) => e.preventDefault(), { passive: false });

  // Chrome/Firefox (and newer Safari): pinch = wheel with ctrlKey but no Ctrl key held.
  let ctrlDown = false;
  window.addEventListener('keydown', (e) => { if (e.key === 'Control') ctrlDown = true; }, true);
  window.addEventListener('keyup', (e) => { if (e.key === 'Control') ctrlDown = false; }, true);
  window.addEventListener('blur', () => { ctrlDown = false; });
  rd.isPinchWheel = (e) => e.ctrlKey && !ctrlDown;
  rd.pinchWheel = (e) => {
    const a = { x: e.clientX, y: e.clientY };
    const d = e.deltaMode === 1 ? e.deltaY * 19 : e.deltaY;
    zoomTo(view.zoom * Math.exp(-d * 0.0125), a);
  };

  // ---------- edge panning for a mouse / trackpad ----------
  let edgeTarget = null, edgeRaf = 0;
  rd.notePointer = (cx, cy) => { lastPointer = { x: cx, y: cy }; };
  rd.edgePan = (cx, cy) => {
    lastPointer = { x: cx, y: cy };
    if (view.zoom <= 1.01 || !rd.settings.get('edgePan', true)) { edgeTarget = null; return; }
    const vw = window.innerWidth, vh = window.innerHeight;
    let dx = 0, dy = 0;
    if (cx < EDGE) dx = (EDGE - cx) / EDGE; else if (cx > vw - EDGE) dx = -(cx - (vw - EDGE)) / EDGE;
    if (cy < EDGE) dy = (EDGE - cy) / EDGE; else if (cy > vh - EDGE) dy = -(cy - (vh - EDGE)) / EDGE;
    edgeTarget = (dx || dy) ? { dx, dy } : null;
    if (edgeTarget && !edgeRaf) edgeRaf = requestAnimationFrame(edgeStep);
  };
  rd.edgeStop = () => { edgeTarget = null; };
  function edgeStep() {
    edgeRaf = 0;
    if (!edgeTarget || view.zoom <= 1.01 || !lastPointer) return;
    const before = { x: view.panX, y: view.panY };
    rd.panBy(edgeTarget.dx * EDGE_SPEED, edgeTarget.dy * EDGE_SPEED);
    if (before.x === view.panX && before.y === view.panY) return;     // reached the end
    // keep the desktop pointer under the local pointer while the view slides
    const p = rd.clientToFb(lastPointer.x, lastPointer.y);
    rd.sendPointer(p.x, p.y, rd.buttons);
    wake();
    edgeRaf = requestAnimationFrame(edgeStep);
  }
}
