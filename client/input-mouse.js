// Physical mouse, trackpad or pen (Bluetooth/USB mouse on Android or iPad, laptop
// trackpads, Apple Pencil): the pointer lands exactly where you point, like Chrome
// Remote Desktop. Works in trackpad and touch mode alike; finger touches stay with
// input-touch.js. Hover, left/middle/right, back/forward and the wheel are all sent.
//
// iPhone note: iOS gives web pages no real mouse pointer on iPhone. A mouse there
// works through AssistiveTouch, which turns clicks into taps, so use Touch mode.
const WHEEL_STEP = 50, WHEEL_LINE = 19, WHEEL_PAGE = 400;

export function init(rd) {
  const layer = rd.layer;
  if (!layer) return;

  rd.mouseActive = false;
  function markActive() {
    if (!rd.mouseActive) { rd.mouseActive = true; rd.emit('mouseactive', { active: true }); }
  }

  // DOM MouseEvent.buttons bits -> RFB mask bits
  function rfbMask(buttons) {
    let m = 0;
    if (buttons & 1) m |= 1;        // left
    if (buttons & 4) m |= 2;        // middle
    if (buttons & 2) m |= 4;        // right
    if (buttons & 8) m |= 1 << 7;   // back
    if (buttons & 16) m |= 1 << 8;  // forward
    return m;
  }

  // wheel buttons are momentary, keep them out of the held mask
  const held = () => rd.buttons & ~0x78;

  let queued = null;
  function flush() {
    if (!queued) return;
    const q = queued; queued = null;
    rd.sendPointer(q.x, q.y, q.mask);
  }
  function moveSoon(x, y, mask) {
    const first = !queued;
    queued = { x, y, mask };
    if (first) requestAnimationFrame(flush);
  }

  function isMouse(e) { return e.pointerType === 'mouse' || e.pointerType === 'pen'; }

  layer.addEventListener('pointermove', (e) => {
    if (!isMouse(e) || !rd.connected()) return;
    markActive();
    if (rd.edgePan) rd.edgePan(e.clientX, e.clientY);     // slide the view when pushed against an edge
    const p = rd.clientToFb(e.clientX, e.clientY);
    const mask = rfbMask(e.buttons);
    if (mask !== held()) { flush(); rd.sendPointer(p.x, p.y, mask); }   // button change: send now
    else moveSoon(p.x, p.y, mask);
  });

  layer.addEventListener('pointerdown', (e) => {
    if (!isMouse(e) || !rd.connected()) return;
    markActive();
    e.preventDefault();                       // no text selection, no middle-click autoscroll
    try { layer.setPointerCapture(e.pointerId); } catch (err) {}
    flush();
    const p = rd.clientToFb(e.clientX, e.clientY);
    rd.sendPointer(p.x, p.y, rfbMask(e.buttons));
    rd.focusRemote();
  });

  function up(e) {
    if (!isMouse(e) || !rd.connected()) return;
    e.preventDefault();
    flush();
    const p = rd.clientToFb(e.clientX, e.clientY);
    rd.sendPointer(p.x, p.y, rfbMask(e.buttons));
    try { layer.releasePointerCapture(e.pointerId); } catch (err) {}
  }
  layer.addEventListener('pointerup', up);
  layer.addEventListener('pointercancel', up);

  // back/forward mouse buttons must not navigate the browser away from the session
  for (const type of ['mouseup', 'mousedown', 'auxclick']) {
    layer.addEventListener(type, (e) => { if (e.button === 3 || e.button === 4 || e.button === 1) e.preventDefault(); });
  }
  layer.addEventListener('contextmenu', (e) => e.preventDefault());

  // wheel / two-finger trackpad scroll (direction follows the device's own setting)
  let accX = 0, accY = 0;
  layer.addEventListener('wheel', (e) => {
    if (!rd.connected()) return;
    e.preventDefault();
    // trackpad pinch (wheel with ctrlKey while no Ctrl key is held) zooms the view locally;
    // a real Ctrl+scroll still goes to the desktop
    if (rd.isPinchWheel && rd.isPinchWheel(e)) { rd.pinchWheel(e); return; }
    const unit = e.deltaMode === 1 ? WHEEL_LINE : e.deltaMode === 2 ? WHEEL_PAGE : 1;
    // a change of direction starts fresh, so leftovers never cancel a new scroll
    if (e.deltaY && Math.sign(e.deltaY) !== Math.sign(accY)) accY = 0;
    if (e.deltaX && Math.sign(e.deltaX) !== Math.sign(accX)) accX = 0;
    accX += e.deltaX * unit; accY += e.deltaY * unit;
    const p = rd.clientToFb(e.clientX, e.clientY);
    const mask = held();
    const steps = (acc, neg, pos) => {
      let n = Math.trunc(acc / WHEEL_STEP);
      const sent = n;
      n = Math.max(-10, Math.min(10, n));
      const bit = n < 0 ? neg : pos;
      for (let i = 0; i < Math.abs(n); i++) {
        rd.sendPointer(p.x, p.y, mask | bit);
        rd.sendPointer(p.x, p.y, mask);
      }
      return sent * WHEEL_STEP;
    };
    accY -= steps(accY, 1 << 3, 1 << 4);
    accX -= steps(accX, 1 << 5, 1 << 6);
  }, { passive: false });

  // a mouse leaving the window releases any held buttons
  layer.addEventListener('pointerleave', (e) => {
    if (rd.edgeStop) rd.edgeStop();
    if (!isMouse(e) || !rd.connected() || !held()) return;
    if (e.buttons === 0) { const p = rd.clientToFb(e.clientX, e.clientY); rd.sendPointer(p.x, p.y, 0); }
  });

  // switching apps / tabs mid-drag can swallow the button release: let go of held buttons
  function releaseAll() {
    queued = null;
    if (held() && rd.connected()) rd.sendPointer(rd.cursor.x, rd.cursor.y, 0);
    if (rd.edgeStop) rd.edgeStop();
  }
  window.addEventListener('blur', releaseAll);
  document.addEventListener('visibilitychange', () => { if (document.hidden) releaseAll(); });

  // show the system pointer over the desktop while a mouse is in use
  rd.on('mouseactive', ({ active }) => layer.classList.toggle('mouse', active));
}
